//! The kernel's hardware-monitoring sensors (`/sys/class/hwmon`): the
//! temperatures, fans, voltages and powers each chip exposes.
//!
//! - The reader ([`chips`], [`chip`]) is plain: it lists the chips under
//!   a root and each chip's sensors in the units the app shows (°C, RPM, V,
//!   W). A GPU provider reuses [`chip`] on the hwmon folder of its card
//!   (`/sys/class/drm/card<N>/device/hwmon/hwmon<M>`).
//! - The provider ([`Hwmon`], Linux only) turns the chips into rows: the
//!   processor's chips under the CPU (its package temperature in the usual
//!   row), the others each under a device named after the chip. The GPU
//!   drivers' chips ([`GPU_CHIPS`]) are left to the GPU rows, the disks'
//!   ([`DISK_CHIPS`]) to the disk rows.
//!
//! Every read goes through an [`FsRoot`]. A chip or a sensor that cannot be
//! read never hides the others.

use std::time::Instant;

use super::model::{Device, DeviceKind, Group, Reading, Unit};
use super::provider::Provider;
use crate::fs_root::FsRoot;

/// The provider's name in "Sources on this PC" / "Read from".
pub const SOURCE: &str = "Hardware monitoring (Linux)";
/// Why a sensor the chip lists has no value.
pub const UNREADABLE: &str = "the sensor did not answer";
/// The chips of the GPU drivers: their sensors belong in the GPU rows.
pub const GPU_CHIPS: &[&str] = &["amdgpu", "radeon", "nouveau", "i915", "xe"];
/// The chips of the disks (NVMe controllers, drivetemp's SATA disks): their
/// temperatures belong in the disk rows.
pub const DISK_CHIPS: &[&str] = &["nvme", "drivetemp"];
/// The chips of the processor: their sensors sit under the CPU.
pub const CPU_CHIPS: &[&str] = &["k10temp", "zenpower", "coretemp", "cpu_thermal"];

/// What a sensor measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Temperature,
    Fan,
    Voltage,
    Power,
}

/// One sensor of a chip.
#[derive(Clone, Debug, PartialEq)]
pub struct Sensor {
    pub kind: Kind,
    /// The kernel's name for it: `temp1`, `fan2`, `in0`, `power1`.
    pub file: String,
    /// The number in its name.
    pub index: u32,
    /// Its `_label`, when the chip gives one.
    pub label: Option<String>,
    /// °C, RPM, V or W; `None` when it could not be read.
    pub value: Option<f64>,
}

/// One hardware-monitoring chip.
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    /// Its folder under the root (`sys/class/hwmon/hwmon2`).
    pub dir: String,
    /// Its `name` (`k10temp`, `nct6798`).
    pub name: String,
    pub sensors: Vec<Sensor>,
}

/// Every chip of `sys/class/hwmon`; a chip without a readable name is left out.
pub fn chips(root: &FsRoot) -> Vec<Chip> {
    let mut dirs = root.list_dir(CLASS);
    // hwmon2 before hwmon10.
    dirs.sort_by_key(|d| (number_after(d, "hwmon"), d.clone()));
    dirs.iter().filter_map(|d| chip(root, &format!("{CLASS}/{d}"))).collect()
}

/// The chip in the folder `dir` (relative to the root); `None` when it has
/// no readable name. A sensor whose value cannot be read is kept, without it.
pub fn chip(root: &FsRoot, dir: &str) -> Option<Chip> {
    let name = root.read(&format!("{dir}/name"))?;
    let files = root.list_dir(dir);
    let mut sensors: Vec<Sensor> = files
        .iter()
        .filter_map(|f| {
            let (stem, _) = f.split_once('_')?;
            let (kind, prefix) = kind_of(stem)?;
            let index = stem[prefix.len()..].parse().ok()?;
            // A power sensor gives its value as `_input` or as `_average`.
            let input = format!("{stem}_input");
            let value_file = if kind == Kind::Power && !files.contains(&input) { format!("{stem}_average") } else { input };
            (*f == value_file).then(|| {
                let value = root.read(&format!("{dir}/{f}")).and_then(|t| t.parse::<f64>().ok()).map(|raw| raw / scale(kind));
                Sensor { kind, file: stem.to_string(), index, label: root.read(&format!("{dir}/{stem}_label")), value }
            })
        })
        .collect();
    sensors.sort_by_key(|s| (s.kind, s.index));
    Some(Chip { dir: dir.to_string(), name, sensors })
}

const CLASS: &str = "sys/class/hwmon";

/// The kind of a sensor named `stem` (`temp1`, `in0`) and its prefix.
fn kind_of(stem: &str) -> Option<(Kind, &'static str)> {
    let kinds = [(Kind::Temperature, "temp"), (Kind::Fan, "fan"), (Kind::Voltage, "in"), (Kind::Power, "power")];
    kinds.into_iter().find(|(_, p)| stem.strip_prefix(p).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())))
}

/// What the kernel's raw value is divided by: millidegrees, millivolts, microwatts.
fn scale(kind: Kind) -> f64 {
    match kind {
        Kind::Temperature | Kind::Voltage => 1e3,
        Kind::Fan => 1.0,
        Kind::Power => 1e6,
    }
}

fn number_after(name: &str, prefix: &str) -> u32 {
    name.strip_prefix(prefix).and_then(|n| n.parse().ok()).unwrap_or(u32::MAX)
}

/// The word of a sensor kind in the name of an unlabelled row ("nct6798 Fan 2").
fn word(kind: Kind) -> &'static str {
    match kind {
        Kind::Temperature => "Temperature",
        Kind::Fan => "Fan",
        Kind::Voltage => "Voltage",
        Kind::Power => "Power",
    }
}

/// Where a sensor kind sits in the tree.
fn group_and_unit(kind: Kind) -> (Group, Unit) {
    match kind {
        Kind::Temperature => (Group::Temperatures, Unit::Celsius),
        Kind::Fan => (Group::Fans, Unit::Rpm),
        Kind::Voltage => (Group::Voltages, Unit::Volt),
        Kind::Power => (Group::Powers, Unit::Watt),
    }
}

/// The package sensor of a CPU chip: the die temperature where the chip
/// gives it (AMD's Tdie, else Tctl; Intel's Package id 0), or the only
/// temperature of a chip that labels none.
fn package_sensor(chip: &Chip) -> Option<&Sensor> {
    let temps: Vec<&Sensor> = chip.sensors.iter().filter(|s| s.kind == Kind::Temperature).collect();
    for wanted in ["Tdie", "Tctl", "Package id 0"] {
        if let Some(s) = temps.iter().find(|s| s.label.as_deref() == Some(wanted)) {
            return Some(s);
        }
    }
    match temps[..] {
        [only] if only.label.is_none() => Some(only),
        _ => None,
    }
}

/// The readings of the chips: CPU chips under the CPU, the GPU drivers'
/// left out, every other chip a device of its own named after it. Ids hold
/// the chip's name (and its rank among chips of that name), not the hwmon
/// number, which may change at the next boot.
pub fn readings(chips: &[Chip], cpu_name: &str, at: Instant) -> Vec<Reading> {
    let mut out = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for chip in chips.iter().filter(|c| !GPU_CHIPS.contains(&c.name.as_str()) && !DISK_CHIPS.contains(&c.name.as_str())) {
        let rank = seen.iter().filter(|n| **n == chip.name).count() + 1;
        seen.push(&chip.name);
        let key = if rank == 1 { format!("hwmon.{}", chip.name) } else { format!("hwmon.{}.{rank}", chip.name) };
        let on_cpu = CPU_CHIPS.contains(&chip.name.as_str());
        let device = if on_cpu {
            Device::cpu(cpu_name)
        } else {
            let kind = if chip.name == "acpitz" { DeviceKind::ThermalZone } else { DeviceKind::Motherboard };
            Device::new(kind, &key, &chip.name)
        };
        let package = if on_cpu { package_sensor(chip) } else { None };
        for s in &chip.sensors {
            let (group, unit) = group_and_unit(s.kind);
            let (id, name) = if package.is_some_and(|p| std::ptr::eq(p, s)) {
                (super::cpu::PACKAGE_TEMPERATURE.to_string(), "CPU Package".to_string())
            } else {
                (format!("{key}.{}", s.file), s.label.clone().unwrap_or_else(|| format!("{} {} {}", chip.name, word(s.kind), s.index)))
            };
            out.push(Reading::measure(&id, device.clone(), group, &name, unit, SOURCE, at).with(s.value, UNREADABLE));
        }
    }
    out
}

/// The provider list's factory: built on Linux only.
pub fn factory() -> Option<super::provider::Factory> {
    #[cfg(target_os = "linux")]
    return Some(std::sync::Arc::new(|| Box::new(Hwmon::at(FsRoot::system(), &super::cpu::cpu_name()))));
    #[cfg(not(target_os = "linux"))]
    None
}

/// The provider: reads every chip at each read (a chip may come and go).
pub struct Hwmon {
    root: FsRoot,
    cpu_name: String,
}

impl Hwmon {
    pub fn at(root: FsRoot, cpu_name: &str) -> Self {
        Hwmon { root, cpu_name: cpu_name.into() }
    }
}

impl Provider for Hwmon {
    fn name(&self) -> &'static str {
        SOURCE
    }

    fn read(&mut self, at: Instant) -> Vec<Reading> {
        readings(&chips(&self.root), &self.cpu_name, at)
    }
}

/// A hwmon tree built for a test under the system's temporary folder,
/// removed when dropped.
#[cfg(test)]
pub(crate) mod fixture {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::fs_root::FsRoot;

    pub struct Tree(PathBuf);

    impl Tree {
        pub fn empty() -> Self {
            static N: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!("upm-hwmon-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Tree(dir)
        }

        /// Writes `text` at `rel`, making its folders.
        pub fn file(self, rel: &str, text: &str) -> Self {
            let path = self.0.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, format!("{text}\n")).unwrap();
            self
        }

        /// Makes the folder `rel` (a file that cannot be read as text).
        pub fn folder(self, rel: &str) -> Self {
            std::fs::create_dir_all(self.0.join(rel)).unwrap();
            self
        }

        pub fn root(&self) -> FsRoot {
            FsRoot::at(self.path())
        }

        pub fn path(&self) -> &Path {
            &self.0
        }

        /// A desktop: an AMD processor, a Nuvoton board chip, an AMD card,
        /// an ACPI zone whose sensor fails and a chip with no name.
        pub fn desktop() -> Self {
            Tree::empty()
                .file("sys/class/hwmon/hwmon0/name", "k10temp")
                .file("sys/class/hwmon/hwmon0/temp1_input", "45250")
                .file("sys/class/hwmon/hwmon0/temp1_label", "Tctl")
                .file("sys/class/hwmon/hwmon0/temp3_input", "38000")
                .file("sys/class/hwmon/hwmon0/temp3_label", "Tccd1")
                .file("sys/class/hwmon/hwmon1/name", "nct6798")
                .file("sys/class/hwmon/hwmon1/temp1_input", "32000")
                .file("sys/class/hwmon/hwmon1/temp1_label", "SYSTIN")
                .file("sys/class/hwmon/hwmon1/temp2_input", "40500")
                .file("sys/class/hwmon/hwmon1/in0_input", "1032")
                .file("sys/class/hwmon/hwmon1/in0_label", "Vcore")
                .file("sys/class/hwmon/hwmon1/in10_input", "3328")
                .file("sys/class/hwmon/hwmon1/in2_input", "12096")
                .file("sys/class/hwmon/hwmon1/fan1_input", "1200")
                .file("sys/class/hwmon/hwmon1/fan2_input", "850")
                .file("sys/class/hwmon/hwmon1/fan2_label", "CPU Fan")
                .file("sys/class/hwmon/hwmon1/pwm1", "128")
                .file("sys/class/hwmon/hwmon2/name", "amdgpu")
                .file("sys/class/hwmon/hwmon2/temp1_input", "51000")
                .file("sys/class/hwmon/hwmon2/temp1_label", "edge")
                .file("sys/class/hwmon/hwmon3/name", "acpitz")
                .folder("sys/class/hwmon/hwmon3/temp1_input")
                .folder("sys/class/hwmon/hwmon4")
                .file("sys/class/hwmon/hwmon4/temp1_input", "99000")
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::fixture::Tree;
    use super::*;
    use crate::sensors::cpu::PACKAGE_TEMPERATURE;
    use crate::sensors::model::Frame;
    use crate::sensors::provider::Factory;
    use crate::sensors::service::SensorService;

    const CPU: &str = "AMD Ryzen 5 7600X";

    /// The frame the sensor service builds over a hwmon provider on `tree`.
    fn frame_of(tree: &Tree) -> Arc<Frame> {
        let root = tree.root();
        let factory: Factory = Arc::new(move || Box::new(Hwmon::at(root.clone(), CPU)));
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

    /// Each device of `kind` as (name, [(group, [(row, value)])]).
    #[allow(clippy::type_complexity)]
    fn devices(frame: &Frame, kind: DeviceKind) -> Vec<(String, Vec<(&'static str, Vec<(String, Option<f64>)>)>)> {
        frame
            .devices
            .iter()
            .filter(|d| d.device.kind == kind)
            .map(|d| (d.device.name.clone(), d.groups.iter().map(|g| (g.group.name(), g.readings.iter().map(|r| (r.name.clone(), r.value)).collect())).collect()))
            .collect()
    }

    #[test]
    fn the_processor_chip_fills_the_cpu_package_temperature_and_lists_its_other_sensors_by_label() {
        let tree = Tree::desktop();
        let frame = frame_of(&tree);
        let package = frame.reading(PACKAGE_TEMPERATURE).expect("the CPU package temperature row");
        assert_eq!((package.value, package.device.clone(), package.source), (Some(45.25), Device::cpu(CPU), SOURCE));
        assert_eq!(devices(&frame, DeviceKind::Cpu), vec![(CPU.to_string(), vec![("Temperatures", vec![("CPU Package".to_string(), Some(45.25)), ("Tccd1".to_string(), Some(38.0))])])]);
    }

    #[test]
    fn a_board_chip_shows_its_temperatures_voltages_and_fans_with_their_labels_or_its_name() {
        let tree = Tree::desktop();
        let frame = frame_of(&tree);
        let row = |name: &str, v: f64| (name.to_string(), Some(v));
        assert_eq!(
            devices(&frame, DeviceKind::Motherboard),
            vec![(
                "nct6798".to_string(),
                vec![
                    ("Temperatures", vec![row("SYSTIN", 32.0), row("nct6798 Temperature 2", 40.5)]),
                    ("Voltages", vec![row("Vcore", 1.032), row("nct6798 Voltage 2", 12.096), row("nct6798 Voltage 10", 3.328)]),
                    ("Fans", vec![row("nct6798 Fan 1", 1200.0), row("CPU Fan", 850.0)]),
                ]
            )],
            "numbered in order (in2 before in10); pwm1 is a fan control, not a sensor"
        );
        let fan = frame.reading("hwmon.nct6798.fan1").expect("an id from the chip's name, stable across boots");
        assert_eq!((fan.unit, fan.group), (Unit::Rpm, Group::Fans));
        assert_eq!(frame.reading("hwmon.nct6798.in0").unwrap().unit, Unit::Volt);
    }

    #[test]
    fn a_chip_that_fails_to_read_does_not_hide_the_others() {
        let tree = Tree::desktop();
        let frame = frame_of(&tree);
        let zone = devices(&frame, DeviceKind::ThermalZone);
        assert_eq!(zone, vec![("acpitz".to_string(), vec![("Temperatures", vec![("acpitz Temperature 1".to_string(), None)])])], "the sensor that did not answer is grey");
        assert_eq!(frame.reading("hwmon.acpitz.temp1").unwrap().text(), UNREADABLE);
        assert!(frame.readings().all(|r| r.value != Some(99.0)), "the chip with no name is left out");
        assert!(frame.reading(PACKAGE_TEMPERATURE).is_some() && !devices(&frame, DeviceKind::Motherboard).is_empty(), "the others are shown");
    }

    #[test]
    fn the_gpu_drivers_chips_are_left_to_the_gpu_rows() {
        let tree = Tree::desktop();
        let frame = frame_of(&tree);
        assert!(frame.readings().all(|r| r.value != Some(51.0)), "amdgpu's edge temperature is not a board row");
    }

    #[test]
    fn two_chips_of_the_same_name_keep_apart() {
        let tree = Tree::empty()
            .file("sys/class/hwmon/hwmon0/name", "spd5118")
            .file("sys/class/hwmon/hwmon0/temp1_input", "41850")
            .file("sys/class/hwmon/hwmon1/name", "spd5118")
            .file("sys/class/hwmon/hwmon1/temp1_input", "36850");
        let frame = frame_of(&tree);
        assert_eq!(frame.reading("hwmon.spd5118.temp1").unwrap().value, Some(41.85));
        assert_eq!(frame.reading("hwmon.spd5118.2.temp1").unwrap().value, Some(36.85));
        assert_eq!(devices(&frame, DeviceKind::Motherboard).len(), 2);
    }

    #[test]
    fn the_disks_chips_are_left_to_the_disk_rows() {
        let tree = Tree::empty()
            .file("sys/class/hwmon/hwmon0/name", "nvme")
            .file("sys/class/hwmon/hwmon0/temp1_input", "41850")
            .file("sys/class/hwmon/hwmon0/temp1_label", "Composite")
            .file("sys/class/hwmon/hwmon1/name", "drivetemp")
            .file("sys/class/hwmon/hwmon1/temp1_input", "33000")
            .file("sys/class/hwmon/hwmon2/name", "nct6798")
            .file("sys/class/hwmon/hwmon2/temp1_input", "32000");
        let frame = frame_of(&tree);
        assert!(frame.readings().all(|r| r.value != Some(41.85) && r.value != Some(33.0)), "no board row for a disk's temperature");
        assert_eq!(devices(&frame, DeviceKind::Motherboard).len(), 1, "the board chip stays");
    }

    #[test]
    fn an_intel_processor_package_and_an_unlabelled_arm_sensor_fill_the_package_row() {
        let intel = Tree::empty()
            .file("sys/class/hwmon/hwmon5/name", "coretemp")
            .file("sys/class/hwmon/hwmon5/temp1_input", "52000")
            .file("sys/class/hwmon/hwmon5/temp1_label", "Package id 0")
            .file("sys/class/hwmon/hwmon5/temp2_input", "49000")
            .file("sys/class/hwmon/hwmon5/temp2_label", "Core 0");
        let frame = frame_of(&intel);
        assert_eq!(frame.reading(PACKAGE_TEMPERATURE).unwrap().value, Some(52.0));
        assert_eq!(frame.reading("hwmon.coretemp.temp2").unwrap().name, "Core 0");
        let arm = Tree::empty().file("sys/class/hwmon/hwmon0/name", "cpu_thermal").file("sys/class/hwmon/hwmon0/temp1_input", "47236");
        assert_eq!(frame_of(&arm).reading(PACKAGE_TEMPERATURE).unwrap().value, Some(47.236));
    }

    #[test]
    fn the_reader_gives_a_chips_sensors_in_the_units_shown_power_included() {
        let tree = Tree::empty()
            .file("card/hwmon/hwmon7/name", "amdgpu")
            .file("card/hwmon/hwmon7/temp1_input", "51000")
            .file("card/hwmon/hwmon7/temp1_label", "edge")
            .file("card/hwmon/hwmon7/power1_average", "35000000")
            .file("card/hwmon/hwmon7/fan1_input", "0");
        let gpu = chip(&tree.root(), "card/hwmon/hwmon7").expect("a chip");
        assert_eq!(gpu.name, "amdgpu");
        let sensors: Vec<_> = gpu.sensors.iter().map(|s| (s.kind, s.file.as_str(), s.label.as_deref(), s.value)).collect();
        assert_eq!(sensors, vec![(Kind::Temperature, "temp1", Some("edge"), Some(51.0)), (Kind::Fan, "fan1", None, Some(0.0)), (Kind::Power, "power1", None, Some(35.0))]);
        assert_eq!(chip(&tree.root(), "card/hwmon/nothing"), None);
        assert!(chips(&tree.root()).is_empty(), "no sys/class/hwmon under this root");
    }
}
