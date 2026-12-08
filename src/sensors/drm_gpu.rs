//! Linux: the clocks, power and temperature of AMD and Intel cards, read
//! from their kernel drivers under `/sys/class/drm/card<N>`. NVIDIA cards
//! are left to NVML ([`super::nvml`]).
//!
//! - AMD (amdgpu): the clocks are the levels of `device/pp_dpm_sclk` and
//!   `device/pp_dpm_mclk` marked current (`*`), the highest level the
//!   maximum; without them, the card's hwmon `freq1_input` / `freq2_input`.
//!   The load is `device/gpu_busy_percent`.
//! - The card's hardware-monitoring chip (`device/hwmon/hwmon<M>`, read
//!   with [`hwmon::chip`]) gives the temperature (`edge`, else the first),
//!   the hot spot (`junction`), the power (`power1_average` or
//!   `power1_input`) and its limit (`power1_cap`).
//!
//! Each card is a device of its own, keyed by its DRM number (`card1`).
//! Every read goes through an [`FsRoot`]; a value a driver does not give is
//! grey with [`NOT_REPORTED`].

use std::collections::HashMap;
use std::time::Instant;

use super::gpu::{GpuSample, AMD, INTEL};
use super::hwmon::{self, Kind};
use super::model::{Device, Reading};
use super::provider::Provider;
use crate::fs_root::FsRoot;
use crate::system_info::linux::{card_name, IdLists, PciDevice};

/// The provider's name in "Sources on this PC" / "Read from".
pub const SOURCE: &str = "Graphics drivers (Linux)";
/// Why a value of a card has no figure: its driver does not give it.
pub const NOT_REPORTED: &str = "the graphics driver does not report it";

const DRM: &str = "sys/class/drm";

/// One AMD or Intel card of `sys/class/drm`.
#[derive(Clone, Debug, PartialEq)]
struct Card {
    /// `card1`.
    name: String,
    /// What the card is called: its model in the PCI ID list, as System
    /// Info names it, else its maker and number ("AMD graphics (card1)").
    shown: String,
}

impl Card {
    fn device(&self) -> Device {
        Device::gpu(&self.name, &self.shown)
    }
}

/// The AMD and Intel cards (`card<N>`, not their connectors nor render
/// nodes), by number. NVIDIA's and other makers' cards are left out.
fn cards(root: &FsRoot) -> Vec<Card> {
    let mut names: Vec<String> = root.list_dir(DRM).into_iter().filter(|n| n.strip_prefix("card").is_some_and(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit()))).collect();
    names.sort_by_key(|n| n[4..].parse::<u32>().unwrap_or(u32::MAX));
    let ids = IdLists::new(root);
    names
        .into_iter()
        .filter_map(|name| {
            let pci = PciDevice::read(root, &format!("{DRM}/{name}/device"))?;
            let maker = match pci.vendor {
                AMD => "AMD",
                INTEL => "Intel",
                _ => return None,
            };
            let shown = card_name(&ids, &pci).unwrap_or_else(|| format!("{maker} graphics ({name})"));
            Some(Card { name, shown })
        })
        .collect()
}

/// The current and the highest level of a DPM clock table (`1: 1802Mhz *`), in MHz.
fn dpm(table: &str) -> (Option<f64>, Option<f64>) {
    let levels: Vec<(f64, bool)> = table
        .lines()
        .filter_map(|l| {
            let (_, rest) = l.split_once(':')?;
            let mhz = rest.trim().trim_end_matches('*').trim().to_ascii_lowercase();
            Some((mhz.strip_suffix("mhz")?.trim().parse().ok()?, l.trim_end().ends_with('*')))
        })
        .collect();
    let current = levels.iter().find(|(_, now)| *now).map(|(v, _)| *v);
    let max = levels.iter().map(|(v, _)| *v).reduce(f64::max);
    (current, max)
}

/// One read of `card`, and the energy its hwmon chip has counted (in
/// joules), when it counts energy.
fn sample(root: &FsRoot, card: &Card) -> (GpuSample, Option<f64>) {
    let dev = format!("{DRM}/{}/device", card.name);
    let number = |rel: &str| root.read(rel).and_then(|t| t.trim().parse::<f64>().ok());
    let mut s = GpuSample { load_percent: number(&format!("{dev}/gpu_busy_percent")).map(|p| p.clamp(0.0, 100.0)), ..Default::default() };
    if let Some(table) = root.read(&format!("{dev}/pp_dpm_sclk")) {
        (s.graphics_mhz, s.graphics_max_mhz) = dpm(&table);
    }
    if let Some(table) = root.read(&format!("{dev}/pp_dpm_mclk")) {
        (s.memory_mhz, s.memory_max_mhz) = dpm(&table);
    }
    // Intel: i915's GT clocks on the card folder, xe's per tile and GT
    // (the first one's); the actual clock before the requested one.
    let first = |rels: &[String]| rels.iter().find_map(|r| number(r));
    let card_dir = format!("{DRM}/{}", card.name);
    let xe = format!("{dev}/tile0/gt0/freq0");
    s.graphics_mhz = s.graphics_mhz.or_else(|| first(&[format!("{card_dir}/gt_act_freq_mhz"), format!("{xe}/act_freq"), format!("{card_dir}/gt_cur_freq_mhz"), format!("{xe}/cur_freq")]));
    s.graphics_max_mhz = s.graphics_max_mhz.or_else(|| first(&[format!("{card_dir}/gt_max_freq_mhz"), format!("{xe}/max_freq")]));
    let mut energy = None;
    let mut dirs = root.list_dir(&format!("{dev}/hwmon"));
    dirs.sort();
    if let Some(chip) = dirs.iter().find_map(|d| hwmon::chip(root, &format!("{dev}/hwmon/{d}"))) {
        let dir = &chip.dir;
        // hwmon gives clocks in Hz.
        s.graphics_mhz = s.graphics_mhz.or_else(|| number(&format!("{dir}/freq1_input")).map(|hz| hz / 1e6));
        s.memory_mhz = s.memory_mhz.or_else(|| number(&format!("{dir}/freq2_input")).map(|hz| hz / 1e6));
        let temps: Vec<&hwmon::Sensor> = chip.sensors.iter().filter(|x| x.kind == Kind::Temperature).collect();
        let labelled = |label: &str| temps.iter().find(|x| x.label.as_deref() == Some(label)).and_then(|x| x.value);
        s.temperature_c = labelled("edge").or_else(|| labelled("pkg")).or_else(|| temps.first().and_then(|x| x.value));
        s.hotspot_c = labelled("junction");
        s.power_w = chip.sensors.iter().find(|x| x.kind == Kind::Power).and_then(|x| x.value);
        // amdgpu's limit is `power1_cap`, Intel's `power1_max` (microwatts).
        s.power_limit_w = first(&[format!("{dir}/power1_cap"), format!("{dir}/power1_max")]).map(|uw| uw / 1e6);
        // Intel's drivers count energy (microjoules) instead of giving a power.
        energy = number(&format!("{dir}/energy1_input")).map(|uj| uj / 1e6);
    }
    (s, energy)
}

/// The provider list's factory: built on Linux only.
pub fn factory() -> Option<super::provider::Factory> {
    #[cfg(target_os = "linux")]
    return Some(std::sync::Arc::new(|| Box::new(DrmGpu::at(FsRoot::system()))));
    #[cfg(not(target_os = "linux"))]
    None
}

/// The provider: lists the cards at each read (a card may come and go).
pub struct DrmGpu {
    root: FsRoot,
    /// The energy each card had counted at the last read (joules), by card.
    energy: HashMap<String, (Instant, f64)>,
}

impl DrmGpu {
    pub fn at(root: FsRoot) -> Self {
        DrmGpu { root, energy: HashMap::new() }
    }
}

impl Provider for DrmGpu {
    fn name(&self) -> &'static str {
        SOURCE
    }

    fn availability(&mut self) -> Result<(), String> {
        if cards(&self.root).is_empty() {
            return Err("no AMD or Intel GPU".into());
        }
        Ok(())
    }

    /// Only a PC with an AMD or Intel card lists it.
    fn for_this_pc(&mut self) -> bool {
        !cards(&self.root).is_empty()
    }

    fn read(&mut self, at: Instant) -> Vec<Reading> {
        let mut out = Vec::new();
        for card in cards(&self.root) {
            let (mut s, energy) = sample(&self.root, &card);
            if let Some(joules) = energy {
                // The power is the energy used since the last read; a counter
                // that went back (wrapped, reset) gives none this time.
                if let Some((then, before)) = self.energy.insert(card.name.clone(), (at, joules)) {
                    let secs = at.saturating_duration_since(then).as_secs_f64();
                    if s.power_w.is_none() && secs > 0.0 && joules >= before {
                        s.power_w = Some((joules - before) / secs);
                    }
                }
            }
            out.extend(s.readings(&card.device(), SOURCE, NOT_REPORTED, at));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use crate::sensors::gpu::{metric, BOARD_POWER, GRAPHICS_CLOCK, MEMORY_CLOCK, TEMPERATURE};
    use crate::sensors::hwmon::fixture::Tree;
    use crate::sensors::model::{Device, DeviceKind, Frame};
    use crate::sensors::provider::Factory;
    use crate::sensors::service::SensorService;

    /// The frame the sensor service builds over this provider on `tree`.
    fn frame_of(tree: &Tree) -> Arc<Frame> {
        let root = tree.root();
        let factory: Factory = Arc::new(move || Box::new(DrmGpu::at(root.clone())));
        let service = SensorService::new(vec![factory]);
        let interest = service.interest();
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(frame) = interest.latest() {
                return frame;
            }
            assert!(Instant::now() < end, "timed out waiting for the first frame");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn value(frame: &Frame, card: &Device, what: &str) -> Option<f64> {
        frame.reading(&metric(card, what)).unwrap_or_else(|| panic!("no row {what} of {}", card.key)).value
    }

    /// An AMD card (card1) with its DPM clock tables and its hwmon chip.
    fn amd() -> Tree {
        let dev = "sys/class/drm/card1/device";
        Tree::empty()
            .file(&format!("{dev}/vendor"), "0x1002")
            .file(&format!("{dev}/device"), "0x744c")
            .file(&format!("{dev}/gpu_busy_percent"), "37")
            .file(&format!("{dev}/pp_dpm_sclk"), "0: 500Mhz\n1: 1802Mhz *\n2: 2500Mhz")
            .file(&format!("{dev}/pp_dpm_mclk"), "0: 96Mhz\n1: 1249Mhz *")
            .file(&format!("{dev}/hwmon/hwmon4/name"), "amdgpu")
            .file(&format!("{dev}/hwmon/hwmon4/temp1_input"), "51000")
            .file(&format!("{dev}/hwmon/hwmon4/temp1_label"), "edge")
            .file(&format!("{dev}/hwmon/hwmon4/temp2_input"), "63000")
            .file(&format!("{dev}/hwmon/hwmon4/temp2_label"), "junction")
            .file(&format!("{dev}/hwmon/hwmon4/power1_average"), "35000000")
            .file(&format!("{dev}/hwmon/hwmon4/power1_cap"), "303000000")
            .file("sys/class/drm/card1-DP-1/status", "connected")
            .file("sys/class/drm/renderD128/dev", "226:128")
    }

    #[test]
    fn an_amd_card_shows_its_clocks_power_and_temperature_in_the_gpu_rows() {
        let frame = frame_of(&amd());
        let card = Device::gpu("card1", "AMD graphics (card1)");
        let gpus: Vec<_> = frame.devices.iter().filter(|d| d.device.kind == DeviceKind::Gpu).map(|d| d.device.clone()).collect();
        assert_eq!(gpus, vec![card.clone()], "one card: connectors and render nodes are not cards");
        assert_eq!(value(&frame, &card, GRAPHICS_CLOCK), Some(1802e6), "the DPM level marked current");
        assert_eq!(value(&frame, &card, "clock.graphics_max_hz"), Some(2500e6), "the highest DPM level");
        assert_eq!(value(&frame, &card, MEMORY_CLOCK), Some(1249e6));
        assert_eq!(value(&frame, &card, BOARD_POWER), Some(35.0));
        assert_eq!(value(&frame, &card, "power.limit_w"), Some(303.0));
        assert_eq!(value(&frame, &card, TEMPERATURE), Some(51.0), "the edge sensor");
        assert_eq!(value(&frame, &card, "temperature.hotspot_c"), Some(63.0), "the junction sensor");
        assert_eq!(value(&frame, &card, "utilization.gpu_percent"), Some(37.0));
        let clock = frame.reading(&metric(&card, GRAPHICS_CLOCK)).unwrap();
        assert_eq!(clock.source, SOURCE);
        assert_eq!(frame.reading(&metric(&card, "utilization.encoder_percent")).unwrap().text(), NOT_REPORTED, "what the driver does not give is grey with the reason");
    }

    #[test]
    fn a_card_the_pci_id_list_names_is_shown_by_the_name_it_is_sold_by() {
        let ids = "1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t744c  Navi 31 [Radeon RX 7900 XT/7900 XTX/7900M]\n8086  Intel Corporation\n";
        let frame = frame_of(&amd().file("usr/share/hwdata/pci.ids", ids));
        let names: Vec<String> = frame.devices.iter().filter(|d| d.device.kind == DeviceKind::Gpu).map(|d| d.device.name.clone()).collect();
        assert_eq!(names, ["AMD Radeon RX 7900 XT/7900 XTX/7900M"], "the PCI ID list's name, as System Info shows it");
    }

    #[test]
    fn an_amd_card_without_clock_tables_takes_its_clocks_from_hwmon() {
        let dev = "sys/class/drm/card0/device";
        let tree = Tree::empty()
            .file(&format!("{dev}/vendor"), "0x1002")
            .file(&format!("{dev}/hwmon/hwmon2/name"), "amdgpu")
            .file(&format!("{dev}/hwmon/hwmon2/freq1_input"), "2100000000")
            .file(&format!("{dev}/hwmon/hwmon2/freq1_label"), "sclk")
            .file(&format!("{dev}/hwmon/hwmon2/freq2_input"), "1000000000")
            .file(&format!("{dev}/hwmon/hwmon2/power1_input"), "12500000")
            .file(&format!("{dev}/hwmon/hwmon2/temp1_input"), "44000");
        let frame = frame_of(&tree);
        let card = Device::gpu("card0", "AMD graphics (card0)");
        assert_eq!(value(&frame, &card, GRAPHICS_CLOCK), Some(2100e6));
        assert_eq!(value(&frame, &card, MEMORY_CLOCK), Some(1000e6));
        assert_eq!(value(&frame, &card, BOARD_POWER), Some(12.5), "power1_input when there is no average");
        assert_eq!(value(&frame, &card, TEMPERATURE), Some(44.0), "the only temperature, unlabelled");
    }

    /// An Intel card (card0) on the i915 driver: its GT clocks on the card
    /// folder and a hwmon chip that counts energy.
    fn i915(energy_uj: u64) -> Tree {
        let card = "sys/class/drm/card0";
        Tree::empty()
            .file(&format!("{card}/device/vendor"), "0x8086")
            .file(&format!("{card}/gt_act_freq_mhz"), "1100")
            .file(&format!("{card}/gt_cur_freq_mhz"), "1150")
            .file(&format!("{card}/gt_max_freq_mhz"), "2400")
            .file(&format!("{card}/device/hwmon/hwmon6/name"), "i915")
            .file(&format!("{card}/device/hwmon/hwmon6/energy1_input"), &energy_uj.to_string())
            .file(&format!("{card}/device/hwmon/hwmon6/power1_max"), "190000000")
    }

    #[test]
    fn an_intel_card_shows_its_clock_and_power_limit_and_no_temperature_its_driver_does_not_expose() {
        let frame = frame_of(&i915(5_000_000));
        let card = Device::gpu("card0", "Intel graphics (card0)");
        assert_eq!(value(&frame, &card, GRAPHICS_CLOCK), Some(1100e6), "the actual clock, not the requested one");
        assert_eq!(value(&frame, &card, "clock.graphics_max_hz"), Some(2400e6));
        assert_eq!(value(&frame, &card, "power.limit_w"), Some(190.0));
        assert_eq!(value(&frame, &card, TEMPERATURE), None);
        assert_eq!(frame.reading(&metric(&card, TEMPERATURE)).unwrap().text(), NOT_REPORTED);
        assert_eq!(value(&frame, &card, BOARD_POWER), None, "energy needs two reads to make a power");
    }

    #[test]
    fn an_intel_cards_power_is_the_energy_it_used_between_two_reads() {
        let earlier = i915(5_000_000);
        let mut provider = DrmGpu::at(earlier.root());
        let t = Instant::now();
        provider.read(t);
        let later = i915(17_500_000);
        provider.root = later.root();
        let rows = provider.read(t + Duration::from_secs(2));
        let power = rows.iter().find(|r| r.id == metric(&Device::gpu("card0", ""), BOARD_POWER)).expect("the power row");
        assert_eq!(power.value, Some(6.25), "12.5 J in 2 s");
    }

    #[test]
    fn an_xe_card_shows_its_clock_and_package_temperature() {
        let card = "sys/class/drm/card1";
        let tree = Tree::empty()
            .file(&format!("{card}/device/vendor"), "0x8086")
            .file(&format!("{card}/device/tile0/gt0/freq0/act_freq"), "2050")
            .file(&format!("{card}/device/tile0/gt0/freq0/cur_freq"), "2100")
            .file(&format!("{card}/device/tile0/gt0/freq0/max_freq"), "2450")
            .file(&format!("{card}/device/hwmon/hwmon3/name"), "xe")
            .file(&format!("{card}/device/hwmon/hwmon3/temp2_input"), "48000")
            .file(&format!("{card}/device/hwmon/hwmon3/temp2_label"), "pkg")
            .file(&format!("{card}/device/hwmon/hwmon3/temp3_input"), "55000")
            .file(&format!("{card}/device/hwmon/hwmon3/temp3_label"), "vram");
        let frame = frame_of(&tree);
        let card = Device::gpu("card1", "Intel graphics (card1)");
        assert_eq!(value(&frame, &card, GRAPHICS_CLOCK), Some(2050e6));
        assert_eq!(value(&frame, &card, "clock.graphics_max_hz"), Some(2450e6));
        assert_eq!(value(&frame, &card, TEMPERATURE), Some(48.0), "the package sensor");
    }

    #[test]
    fn an_nvidia_card_is_left_to_nvml() {
        let tree = Tree::empty()
            .file("sys/class/drm/card0/device/vendor", "0x10de")
            .file("sys/class/drm/card0/device/hwmon/hwmon1/name", "nouveau")
            .file("sys/class/drm/card0/device/hwmon/hwmon1/temp1_input", "40000");
        let mut provider = DrmGpu::at(tree.root());
        assert!(provider.availability().is_err());
        assert!(!provider.for_this_pc(), "a PC with only an NVIDIA card does not list this source");
        assert!(provider.read(Instant::now()).is_empty());
        let both = amd().file("sys/class/drm/card0/device/vendor", "0x10de");
        let frame = frame_of(&both);
        let gpus: Vec<_> = frame.devices.iter().filter(|d| d.device.kind == DeviceKind::Gpu).map(|d| d.device.key.clone()).collect();
        assert_eq!(gpus, vec!["card1".to_string()], "the AMD card only");
    }
}
