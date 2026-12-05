//! System Info: the PC's identity card. Under its name, model and
//! system, each part with its own figures (the processor's speeds and
//! caches, each GPU and disk, the memory's type and slots), and a button
//! that copies the whole card as text, for asking for help.

use egui::Ui;

use crate::core_page::{CorePage, PageCtx};
use crate::platform::Action;
use crate::sampler::Snapshot;
use crate::widgets::parts::{self, BandArea, Mark, StatusBand};
use crate::widgets::{cpu_brand, fmt_bytes, fmt_uptime, local_ip};

/// System Info keeps no state: every fact comes from the snapshot, plus on
/// Linux the facts read from `/proc`, `/sys` and `/etc` ([`crate::system_info::linux`]).
/// `extra` stands in for those facts in tests.
#[derive(Default)]
pub struct SystemInfoPage {
    extra: Option<Vec<(&'static str, String)>>,
}

/// `fields` with each of `extra` replacing the field of its name, else appended.
pub(crate) fn merge_fields(mut fields: Vec<(&'static str, String)>, extra: Vec<(&'static str, String)>) -> Vec<(&'static str, String)> {
    for (k, v) in extra {
        match fields.iter_mut().find(|(n, _)| *n == k) {
            Some(slot) => slot.1 = v,
            None => fields.push((k, v)),
        }
    }
    fields
}

impl SystemInfoPage {
    /// The page showing `facts` in place of the machine's own, field by
    /// field (see [`merge_fields`]): tests draw the same facts anywhere.
    #[cfg(test)]
    pub(crate) fn over(facts: Vec<(&'static str, String)>) -> Self {
        SystemInfoPage { extra: Some(facts) }
    }
}

impl CorePage for SystemInfoPage {
    fn title(&self) -> Option<&'static str> {
        Some("System Info")
    }

    fn draw(&mut self, ui: &mut Ui, ctx: &PageCtx, actions: &mut Vec<Action>) {
        let fields = merge_fields(base_fields(ctx.snapshot, ctx.availability), self.extra.clone().unwrap_or_else(crate::system_info::fields));
        let sections = system_sections(&fields);
        let (computer, identity) = (field(&fields, "Computer name"), identity(&fields));
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            StatusBand::new(Mark::None, computer).sub(&identity).actions_width(120.0).show(ui, |ui, area| {
                if matches!(area, BandArea::Actions) && parts::header_button(ui, "Copy all", true).clicked() {
                    actions.push(Action::Copy(card_text(computer, &identity, &sections)));
                }
            });
            for section in &sections {
                ui.add_space(14.0);
                parts::field_card(ui, section.group, section.title, &section.fields);
            }
        });
    }
}

/// The value of the field `name`, empty when there is none.
fn field<'a>(fields: &'a [(&str, String)], name: &str) -> &'a str {
    fields.iter().find(|(k, _)| *k == name).map(|(_, v)| v.as_str()).unwrap_or_default()
}

/// What the PC is, under its name: its model (or else its board, or its
/// maker) and its system, "MacBook Air (Mac16,12) · macOS Tahoe".
fn identity(fields: &[(&str, String)]) -> String {
    let model = ["Model", "Board", "Vendor"].into_iter().map(|k| field(fields, k)).find(|v| !v.is_empty()).unwrap_or_default();
    [model, field(fields, "Operating system")].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" \u{b7} ")
}

/// The card as text, for the clipboard: the name and what the PC is, then
/// each section's title and its fields, a value of several lines indented
/// under its first.
pub(crate) fn card_text(computer: &str, identity: &str, sections: &[Section]) -> String {
    let mut out = format!("{computer}\n{identity}\n");
    for s in sections {
        out.push_str(&format!("\n{}\n", s.title));
        for (k, v) in &s.fields {
            let lead = format!("  {k}: ");
            let indent = " ".repeat(lead.chars().count());
            for (i, line) in v.lines().enumerate() {
                out.push_str(if i == 0 { &lead } else { &indent });
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

/// The facts every system gives through the snapshot and the sensors' read
/// of the machine; a fact the system does not give is left out.
fn base_fields(s: &Snapshot, availability: crate::availability::Availability) -> Vec<(&'static str, String)> {
    let machine = s.machine.as_deref();
    let ghz = |mhz: u64| if mhz == 0 { String::new() } else { format!("{:.2} GHz", mhz as f64 / 1000.0) };
    let joined = |parts: Vec<String>, sep: &str| parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(sep);
    let dot = " \u{b7} ";
    let cache = machine.map(|m| joined([("L1", m.cpu.l1), ("L2", m.cpu.l2), ("L3", m.cpu.l3)].into_iter().filter(|(_, b)| *b > 0).map(|(n, b)| format!("{n} {}", fmt_bytes(b))).collect(), dot));
    let virtualization = machine.and_then(|m| m.cpu.virtualization).map(|on| if on { "Enabled" } else { "Disabled" }.to_string());
    let memory_type = machine.map(|m| joined(vec![m.mem.kind.unwrap_or_default().to_string(), m.mem.speed_mts.map(|v| format!("{v} MT/s")).unwrap_or_default()], dot));
    let slots = machine.filter(|m| m.mem.slots > 0).map(|m| format!("{} of {} used", m.mem.used_slots, m.mem.slots));
    let graphics = machine.map(|m| {
        let gpus = m.gpus.iter().map(|g| joined(vec![g.name.clone(), if g.dedicated > 0 { fmt_bytes(g.dedicated) } else { String::new() }, if g.driver.is_empty() { String::new() } else { format!("driver {}", g.driver) }], dot));
        gpus.collect::<Vec<_>>().join("\n")
    });
    // The physical disks when the sensors name them, else the mounted drives.
    let disks = match machine.filter(|m| !m.disks.is_empty()) {
        Some(m) => m.disks.iter().map(|d| joined(vec![d.model.clone(), d.bus.to_string(), fmt_bytes(d.capacity), if d.system { "system disk".into() } else { String::new() }], dot)).collect::<Vec<_>>(),
        None => s.disks.iter().map(|d| joined(vec![d.mount.clone(), d.fs.clone(), fmt_bytes(d.total)], dot)).collect(),
    }
    .join("\n");
    let fields = [
        ("Computer name", sysinfo::System::host_name()),
        ("Operating system", sysinfo::System::long_os_version()),
        ("Version", sysinfo::System::os_version()),
        ("Kernel", sysinfo::System::kernel_version()),
        ("Architecture", Some(sysinfo::System::cpu_arch())),
        ("Processor", Some(cpu_brand())),
        ("Cores", sysinfo::System::physical_core_count().map(|c| c.to_string())),
        ("Logical processors", Some(s.cpu_per_core.len().to_string())),
        ("Base speed", machine.map(|m| ghz(m.cpu.base_mhz as u64))),
        ("Speed", Some(speed(s.cpu_freq_mhz, availability))),
        ("Cache", cache),
        ("Virtualization", virtualization),
        ("Installed memory", Some(fmt_bytes(s.mem_total))),
        ("Memory type", memory_type),
        ("Slots", slots),
        (crate::system_info::SWAP_LABEL, Some(fmt_bytes(s.swap_total))),
        ("Graphics", graphics),
        ("Disks", Some(disks)),
        ("Local IP", Some(local_ip())),
        ("Network adapters", Some(s.net.len().to_string())),
        ("Up time", Some(fmt_uptime(s.uptime))),
    ];
    fields.into_iter().filter_map(|(k, v)| v.filter(|v| !v.is_empty()).map(|v| (k, v))).collect()
}

/// The processor's clock as System Info shows it; empty when the system
/// does not give it (no clocks, or a speed of 0).
fn speed(mhz: u64, availability: crate::availability::Availability) -> String {
    if mhz == 0 || !availability.is_available(crate::availability::SystemFacility::CpuClocks) {
        return String::new();
    }
    format!("{:.2} GHz", mhz as f64 / 1000.0)
}

/// A System Info card: its group, its title and its fields.
pub(crate) struct Section<'a> {
    pub group: &'a str,
    pub title: &'a str,
    pub fields: Vec<(&'a str, String)>,
}

/// Which card each System Info field sits in: the parts of the PC first,
/// then its system, its network and its security.
const SECTIONS: &[(&str, &str, &[&str])] = &[
    ("Hardware", "Processor", &["Processor", "Architecture", "Cores", "Logical processors", "Base speed", "Speed", "Cache", "Virtualization"]),
    ("Hardware", "Memory", &["Installed memory", "Memory type", "Slots", crate::system_info::SWAP_LABEL]),
    ("Hardware", "Graphics", &["Graphics"]),
    ("Hardware", "Storage", &["Disks"]),
    ("Hardware", "Motherboard & firmware", &["Model", "Vendor", "Board", "BIOS"]),
    ("Software", "Operating system", &["Computer name", "Operating system", "Version", "Kernel", "Session", "Desktop", "Up time"]),
    ("Network", "Network", &["Local IP", "Network adapters"]),
    ("Security", "Security", &["System Integrity Protection", "Gatekeeper"]),
];

/// The page's fields in their cards; a card with no field is left out.
pub(crate) fn system_sections<'a>(fields: &[(&'a str, String)]) -> Vec<Section<'a>> {
    SECTIONS
        .iter()
        .map(|(group, title, keys)| Section {
            group,
            title,
            fields: keys.iter().filter_map(|k| fields.iter().find(|(f, _)| f == k).cloned()).collect(),
        })
        .filter(|s| !s.fields.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_page::testing::draw;
    use crate::sampler::{NetRow, Snapshot};
    use crate::settings::Settings;
    use crate::theme;

    fn snapshot() -> Snapshot {
        Snapshot {
            cpu_per_core: vec![0.0; 12],
            cpu_freq_mhz: 3_600,
            mem_total: 16 * 1024 * 1024 * 1024,
            swap_total: 4 * 1024 * 1024 * 1024,
            uptime: 90_061,
            net: vec![NetRow::default(), NetRow::default()],
            seq: 3,
            ..Default::default()
        }
    }

    /// The page with the snapshot's fields only: no facts of the machine
    /// the tests run on.
    fn snapshot_page() -> SystemInfoPage {
        SystemInfoPage { extra: Some(Vec::new()) }
    }

    #[test]
    fn it_draws_the_machine_facts_of_a_snapshot_without_the_app() {
        let drawn = draw(&mut snapshot_page(), &Settings::default(), &snapshot());
        let has = |t: &str| drawn.texts.iter().any(|s| s == t);
        for card in ["Operating system", "Processor", "Memory", "Network"] {
            assert!(has(card), "card {card}: {:?}", drawn.texts);
        }
        assert!(has("Logical processors") && has("12"), "{:?}", drawn.texts);
        assert!(has("Speed") && has("3.60 GHz"), "{:?}", drawn.texts);
        assert!(has("Installed memory") && has("16.0 GB"), "{:?}", drawn.texts);
        assert!(has("Network adapters") && has("2"), "{:?}", drawn.texts);
        assert!(has("Up time"), "{:?}", drawn.texts);
    }

    /// A machine as the sensors read it: one GPU, two disks, the memory's
    /// type and slots and the processor's caches.
    fn machine_snapshot() -> Snapshot {
        use crate::perfdata::{CpuInfo, DiskInfo, GpuInfo, MemInfo, StaticInfo};
        const GB: u64 = 1024 * 1024 * 1024;
        let machine = StaticInfo {
            cpu: CpuInfo { cores: 6, l1: 384 * 1024, l2: 6 * 1024 * 1024, l3: 32 * 1024 * 1024, base_mhz: 4_700, virtualization: Some(true), ..Default::default() },
            mem: MemInfo { speed_mts: Some(6_000), kind: Some("DDR5"), used_slots: 2, slots: 4, ..Default::default() },
            disks: vec![
                DiskInfo { model: "Samsung SSD 980 PRO 2TB".into(), bus: "NVMe", capacity: 2 * 1024 * GB, system: true, ..Default::default() },
                DiskInfo { model: "WDC WD40EZRZ".into(), bus: "SATA", capacity: 4 * 1024 * GB, ..Default::default() },
            ],
            gpus: vec![GpuInfo { name: "NVIDIA GeForce RTX 4070".into(), dedicated: 12 * GB, driver: "560.35".into(), ..Default::default() }],
            ..Default::default()
        };
        Snapshot { machine: Some(std::sync::Arc::new(machine)), ..snapshot() }
    }

    /// The page with a host name, a board and a system, and no other fact
    /// of the machine the tests run on.
    fn named_page() -> SystemInfoPage {
        SystemInfoPage::over(vec![
            ("Computer name", "workstation".into()),
            ("Operating system", "Ubuntu 24.04.1 LTS".into()),
            ("Vendor", "ASUS".into()),
            ("Board", "ASUSTeK COMPUTER INC. PRIME B450M-A".into()),
        ])
    }

    #[test]
    fn the_card_gives_each_part_its_figures_not_counts() {
        let drawn = draw(&mut named_page(), &Settings::default(), &machine_snapshot());
        let has = |t: &str| drawn.texts.iter().any(|s| s == t);
        for t in [
            "workstation",
            "ASUSTeK COMPUTER INC. PRIME B450M-A \u{b7} Ubuntu 24.04.1 LTS",
            "Graphics",
            "NVIDIA GeForce RTX 4070 \u{b7} 12.0 GB \u{b7} driver 560.35",
            "Samsung SSD 980 PRO 2TB \u{b7} NVMe \u{b7} 2.0 TB \u{b7} system disk\nWDC WD40EZRZ \u{b7} SATA \u{b7} 4.0 TB",
            "DDR5 \u{b7} 6000 MT/s",
            "2 of 4 used",
            "Base speed",
            "4.70 GHz",
            "L1 384 KB \u{b7} L2 6.0 MB \u{b7} L3 32.0 MB",
            "Virtualization",
            "Enabled",
            "Copy all",
        ] {
            assert!(has(t), "{t}: {:?}", drawn.texts);
        }
        assert!(!has("Drives"), "a count of drives says less than the drives: {:?}", drawn.texts);
    }

    #[test]
    fn copy_all_puts_the_whole_card_on_the_clipboard_as_text() {
        use crate::list_pages::testing::{click, Env};
        let mut env = Env::new();
        env.snapshot = machine_snapshot();
        let ui = crate::test_ui::context(theme::Mode::Dark);
        let actions = click(&ui, &mut named_page(), &env.ctx(), "Copy all");
        let [Action::Copy(text)] = actions.as_slice() else { panic!("one copy: {actions:?}") };
        assert!(text.starts_with("workstation\nASUSTeK COMPUTER INC. PRIME B450M-A \u{b7} Ubuntu 24.04.1 LTS\n"), "{text}");
        for line in [
            "\nProcessor\n",
            "  Base speed: 4.70 GHz\n",
            "\nGraphics\n  Graphics: NVIDIA GeForce RTX 4070 \u{b7} 12.0 GB \u{b7} driver 560.35\n",
            "  Disks: Samsung SSD 980 PRO 2TB \u{b7} NVMe \u{b7} 2.0 TB \u{b7} system disk\n         WDC WD40EZRZ \u{b7} SATA \u{b7} 4.0 TB\n",
            "  Installed memory: 16.0 GB\n",
        ] {
            assert!(text.contains(line), "{line:?} in:\n{text}");
        }
    }

    #[test]
    fn it_asks_nothing_of_the_app() {
        assert!(draw(&mut snapshot_page(), &Settings::default(), &snapshot()).actions.is_empty());
    }

    #[test]
    fn system_info_keeps_every_field_in_one_card() {
        let keys = [
            "Computer name", "Operating system", "Version", "Kernel", "Architecture", "Processor", "Cores",
            "Logical processors", "Speed", "Base speed", "Cache", "Virtualization", "Installed memory", "Memory type", "Slots",
            crate::system_info::SWAP_LABEL, "Graphics", "Disks", "Local IP", "Network adapters", "Up time", "Vendor", "Board", "BIOS",
        ];
        let fields: Vec<(&str, String)> = keys.iter().map(|k| (*k, format!("value of {k}"))).collect();
        let sections = system_sections(&fields);
        let shown: Vec<(&str, String)> = sections.iter().flat_map(|s| s.fields.clone()).collect();
        assert_eq!(shown.len(), keys.len());
        for k in keys {
            assert_eq!(shown.iter().filter(|(f, v)| *f == k && *v == format!("value of {k}")).count(), 1, "{k}");
        }
        let titles: Vec<&str> = sections.iter().map(|s| s.title).collect();
        assert_eq!(titles, ["Processor", "Memory", "Graphics", "Storage", "Motherboard & firmware", "Operating system", "Network"]);
    }

    fn linux_page(tree: &str, env: &'static [(&'static str, &'static str)]) -> SystemInfoPage {
        let lookup = move |k: &str| env.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        let extra = crate::system_info::linux::LinuxFacts::read(&crate::fs_root::fixture(tree), &lookup).fields();
        SystemInfoPage { extra: Some(extra) }
    }

    #[test]
    fn on_linux_the_page_shows_the_facts_read_through_the_root() {
        let mut page = linux_page("desktop", &[("XDG_SESSION_TYPE", "wayland"), ("XDG_CURRENT_DESKTOP", "GNOME")]);
        let drawn = draw(&mut page, &Settings::default(), &snapshot());
        let has = |t: &str| drawn.texts.iter().any(|s| s == t);
        for t in ["Board", "Ubuntu 24.04.1 LTS", "6.8.0-45-generic", "Wayland", "GNOME", "workstation", "1:01:01:01", "ASUS", "American Megatrends Inc. 3801"] {
            assert!(has(t), "{t}: {:?}", drawn.texts);
        }
        assert!(has("Logical processors"), "the snapshot's own fields stay");
    }

    #[test]
    fn on_linux_a_fact_the_system_does_not_expose_is_hidden() {
        let drawn = draw(&mut linux_page("arm-board", &[]), &Settings::default(), &snapshot());
        let has = |t: &str| drawn.texts.iter().any(|s| s == t);
        assert!(has("Raspberry Pi 4 Model B Rev 1.4"), "{:?}", drawn.texts);
        for t in ["Session", "Desktop", "Vendor", "BIOS"] {
            assert!(!has(t), "{t} must not be drawn: {:?}", drawn.texts);
        }
    }

    fn mac_page() -> SystemInfoPage {
        use crate::system_info::macos::{disk_line, parse_hardware, MacFacts, Security};
        use crate::system_info::macos::tests::{sysctl, NOW, PROFILE};
        let disks = vec![disk_line("APPLE SSD AP0512Z", "NVMe", 500_277_790_720)];
        let extra = MacFacts::read(&sysctl, NOW, parse_hardware(PROFILE), Security { sip: Some(true), gatekeeper: Some(true) }, disks).fields();
        SystemInfoPage { extra: Some(extra) }
    }

    #[test]
    fn on_macos_the_page_shows_the_system_the_mac_its_disks_and_its_security() {
        let snap = Snapshot { cpu_freq_mhz: 0, ..snapshot() };
        let drawn = draw(&mut mac_page(), &Settings::default(), &snap);
        let has = |t: &str| drawn.texts.iter().any(|s| s == t);
        for t in [
            "macOS Tahoe", "26.6.1 (25G76)", "Darwin 25.6.0", "studio.local", "1:01:01:01", "MacBook Air (Mac16,12)", "Apple M4", "16 GB",
            "LPDDR5", "APPLE SSD AP0512Z \u{b7} NVMe \u{b7} 465.9 GB",
        ] {
            assert!(has(t), "{t}: {:?}", drawn.texts);
        }
        // The Security card is the last one; how far the test frame draws depends on
        // the system's fonts, so the card is checked in the sections, not on screen.
        let fields = mac_page().extra.unwrap();
        let security = system_sections(&fields).into_iter().find(|c| c.title == "Security").expect("a Security card");
        assert_eq!(security.fields, [("System Integrity Protection", "Enabled".to_string()), ("Gatekeeper", "Enabled".to_string())]);
        for t in ["Vendor", "BIOS", "Session", "Desktop", "\u{2014}"] {
            assert!(!has(t), "{t} must not be drawn: {:?}", drawn.texts);
        }
    }

    #[test]
    fn a_clock_speed_the_system_does_not_give_is_left_out_not_zero() {
        let drawn = draw(&mut mac_page(), &Settings::default(), &Snapshot { cpu_freq_mhz: 0, ..snapshot() });
        assert!(!drawn.texts.iter().any(|s| s == "Speed" || s == "0.00 GHz"), "{:?}", drawn.texts);
    }

    #[test]
    fn without_the_processor_clocks_the_speed_is_left_out() {
        use crate::availability::{Availability, SystemFacility};
        let without_clocks = Availability::everything_without(&[SystemFacility::CpuClocks]);
        let drawn = crate::core_page::testing::draw_as(&mut snapshot_page(), &Settings::default(), &snapshot(), without_clocks);
        assert!(!drawn.texts.iter().any(|s| s == "Speed" || s == "3.60 GHz"), "{:?}", drawn.texts);
        assert!(drawn.texts.iter().any(|s| s == "Cores"), "the rest stays: {:?}", drawn.texts);
    }

    #[test]
    fn extra_facts_replace_the_field_of_their_name_and_add_the_others() {
        let merged = merge_fields(vec![("Kernel", "old".into()), ("Cores", "4".into())], vec![("Kernel", "new".into()), ("Board", "b".into())]);
        assert_eq!(merged, [("Kernel", "new".to_string()), ("Cores", "4".to_string()), ("Board", "b".to_string())]);
    }
}
