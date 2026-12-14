//! The System Info page's tests.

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
    SystemInfoPage::over(Vec::new())
}

/// "N cores · " for the machine the tests run on: without the machine's
/// facts the page counts the cores the system reports, and the
/// snapshot has none of its own.
fn host_cores() -> String {
    sysinfo::System::physical_core_count().filter(|c| *c > 0).map(|c| format!("{c} cores \u{b7} ")).unwrap_or_default()
}

#[test]
fn it_draws_the_machine_facts_of_a_snapshot_without_the_app() {
    let drawn = draw(&mut snapshot_page(), &Settings::default(), &snapshot());
    let has = |t: &str| drawn.texts.iter().any(|s| s == t);
    for band in ["Operating system", "Processor", "Memory"] {
        assert!(has(band), "band {band}: {:?}", drawn.texts);
    }
    assert!(has(&format!("{}12 threads \u{b7} 3.60 GHz", host_cores())), "the logical processors under the figure: {:?}", drawn.texts);
    assert!(has("Speed") && has("3.60 GHz"), "{:?}", drawn.texts);
    assert!(has("16.0 GB") && has("usable by the system"), "what the system can use, called so: {:?}", drawn.texts);
    assert!(!has("Network"), "the network's rows sit in the system's band: {:?}", drawn.texts);
    assert!(has("Network adapters") && has("2"), "{:?}", drawn.texts);
    assert!(has("Up time"), "{:?}", drawn.texts);
}

#[test]
fn it_draws_its_words_in_italian_and_copies_them_so() {
    crate::i18n::apply_choice("it");
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let lent = crate::core_page::testing::Lent::default();
    let (settings, snap) = (Settings::default(), machine_snapshot());
    let mut page = named_page();
    let drawn = crate::core_page::testing::draw_in(&ctx, &mut page, &lent.ctx(&settings, &snap));
    let title = page.title();
    let copied = crate::core_page::testing::click(&mut page, &settings, &snap, "Copia tutto");
    crate::i18n::apply_choice("");
    let has = |t: &str| drawn.texts.iter().any(|s| s == t);
    assert_eq!(title, Some("Informazioni di sistema"));
    for wanted in ["Copia tutto", "Mostra come testo", "Processore", "Memoria", "Grafica", "Archiviazione", "Scheda madre e firmware", "Sistema operativo", "Schede di rete", "Tempo di attività", "Virtualizzazione", "Abilitato", "6000 MT/s \u{b7} 2 di 4 slot occupati", "2 dischi"] {
        assert!(has(wanted), "{wanted} is drawn in Italian: {:?}", drawn.texts);
    }
    for english in ["Copy all", "Processor", "Network adapters", "Enabled"] {
        assert!(!has(english), "{english} is left in English: {:?}", drawn.texts);
    }
    let Some(Action::Copy(text)) = copied.first() else { panic!("Copy all copies: {copied:?}") };
    assert!(text.contains("\nProcessore\n") && text.contains("  Nome del computer: workstation"), "{text}");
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
            DiskInfo { model: "Samsung SSD 980 PRO 2TB".into(), bus: "NVMe", capacity: 2_000_398_934_016, device: "nvme0n1".into(), system: true, ..Default::default() },
            DiskInfo { model: "WDC WD40EZRZ".into(), bus: "SATA", capacity: 4_000_787_030_016, device: "sda".into(), ..Default::default() },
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
        ("Processor", "AMD Ryzen 5 7600X 6-Core Processor".into()),
    ])
}

#[test]
fn the_card_gives_each_part_its_figures_not_counts() {
    let drawn = draw(&mut named_page(), &Settings::default(), &machine_snapshot());
    let has = |t: &str| drawn.texts.iter().any(|s| s == t);
    for t in [
        "workstation",
        "ASUS PRIME B450M-A \u{b7} Ubuntu 24.04.1 LTS \u{b7} up 1:01:01:01",
        "Graphics",
        "RTX 4070",
        "NVIDIA GeForce RTX 4070",
        "12.0 GB \u{b7} driver 560.35",
        "Samsung SSD 980 PRO 2TB",
        "NVMe \u{b7} 2.0 TB \u{b7} system disk",
        "WDC WD40EZRZ",
        "SATA \u{b7} 4.0 TB",
        "Ryzen 5 7600X",
        "16.0 GB DDR5",
        "6000 MT/s \u{b7} 2 of 4 slots used",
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
fn each_part_has_its_figure_and_its_measure_drawn_to_its_true_count() {
    let drive = |mount: &str| crate::sampler::DiskRow { name: "/dev/nvme0n1p2".into(), mount: mount.into(), total: 1_000_000_000_000, free: 500_000_000_000, ..Default::default() };
    // One btrfs file system mounted twice is one drive.
    let snap = Snapshot { disks: vec![drive("/"), drive("/home")], ..machine_snapshot() };
    let mut fields = base_fields(&snap, crate::availability::Availability::everything());
    fields = merge_fields(fields, vec![("Processor", "AMD Ryzen 5 7600X 6-Core Processor".into()), ("Vendor", "ASUS".into()), ("Board", "ASUSTeK COMPUTER INC. PRIME B450M-A".into()), ("BIOS", "AMI 3801".into())]);
    let bands = bands(&system_sections(&fields), &snap);
    let of = |p: Part| bands.iter().find(|b| b.part == p).unwrap_or_else(|| panic!("{p:?} in {bands:?}"));
    let cpu = of(Part::Processor);
    assert_eq!((cpu.figure.as_str(), cpu.sub.as_str()), ("Ryzen 5 7600X", "6 cores \u{b7} 12 threads \u{b7} base 4.70 GHz"));
    assert_eq!(cpu.measure, Some(Measure::Ticks { lit: 6, total: 12 }), "a tick per logical processor, the cores bright");
    let mem = of(Part::Memory);
    assert_eq!((mem.figure.as_str(), mem.measure), ("16.0 GB DDR5", Some(Measure::Slots { used: 2, total: 4 })));
    let gpu = of(Part::Graphics);
    assert_eq!((gpu.figure.as_str(), gpu.sub.as_str()), ("RTX 4070", "12.0 GB \u{b7} driver 560.35"));
    let disk = of(Part::Storage);
    assert_eq!((disk.figure.as_str(), disk.sub.as_str()), ("6.0 TB", "2 disks \u{b7} 500 GB free"), "sizes as on the box, one free space");
    let fill = disk.disks[0].1.expect("the system disk's drive is mounted");
    assert!((fill - 0.75).abs() < 0.01, "all but its free space is taken: {fill}");
    assert_eq!(disk.disks[1], ("WDC WD40EZRZ \u{b7} SATA \u{b7} 4.0 TB".to_string(), None), "nothing mounted from it: no bar");
    let board = of(Part::Board);
    assert_eq!((board.figure.as_str(), board.sub.as_str()), ("PRIME B450M-A", "ASUS"));
    assert_eq!(board.rows, [("BIOS".to_string(), "AMI 3801".to_string())], "the board and its maker are said once");
}

#[test]
fn a_top_speed_read_for_want_of_a_base_clock_is_called_one() {
    use crate::perfdata::{CpuInfo, StaticInfo};
    let machine = StaticInfo { cpu: CpuInfo { cores: 6, base_mhz: 5_420, base_is_top: true, ..Default::default() }, ..Default::default() };
    let snap = Snapshot { machine: Some(std::sync::Arc::new(machine)), ..snapshot() };
    let fields = base_fields(&snap, crate::availability::Availability::everything());
    assert_eq!(field(&fields, "Max speed"), "5.42 GHz");
    assert_eq!(field(&fields, "Base speed"), "", "not a base clock");
    let bands = bands(&system_sections(&fields), &snap);
    assert!(bands[0].sub.ends_with("up to 5.42 GHz"), "{}", bands[0].sub);
}

#[test]
fn disk_sizes_count_in_thousands_as_on_the_box() {
    assert_eq!(decimal_size(2_000_398_934_016), "2.0 TB");
    assert_eq!(decimal_size(512_110_190_592), "512 GB");
    assert_eq!(decimal_size(31_000_000_000), "31.0 GB");
    assert_eq!(decimal_size(900), "900 B");
}

#[test]
fn a_part_the_system_does_not_describe_has_no_measure() {
    let fields = base_fields(&snapshot(), crate::availability::Availability::everything());
    let bands = bands(&system_sections(&fields), &snapshot());
    let mem = bands.iter().find(|b| b.part == Part::Memory).expect("memory");
    assert_eq!(mem.measure, None, "no slots read, no empty slots drawn");
    assert!(!bands.iter().any(|b| b.part == Part::Graphics), "no GPU read, no Graphics band");
}

#[test]
fn names_lose_their_makers_words_but_keep_the_model() {
    assert_eq!(short_cpu("AMD Ryzen 5 7600X 6-Core Processor"), "Ryzen 5 7600X");
    assert_eq!(short_cpu("Intel(R) Core(TM) i7-12700K"), "Core i7-12700K");
    assert_eq!(short_cpu("Intel(R) Core(TM) i5-8250U CPU @ 1.60GHz"), "Core i5-8250U");
    assert_eq!(short_cpu("Apple M4"), "Apple M4");
    assert_eq!(short_gpu("NVIDIA GeForce RTX 4070"), "RTX 4070");
    assert_eq!(short_gpu("AMD Radeon RX 7800 XT"), "Radeon RX 7800 XT");
    assert_eq!(board_name("ASUSTeK COMPUTER INC. TUF GAMING B650-PLUS", "ASUS"), "TUF GAMING B650-PLUS");
    assert_eq!(board_name("Micro-Star International Co., Ltd. MAG B550 TOMAHAWK", "MSI"), "Micro-Star International Co., Ltd. MAG B550 TOMAHAWK", "a maker name it cannot match stays");
    assert_eq!(board_name("PRIME B450M-A", "ASUS"), "PRIME B450M-A");
}

#[test]
fn show_as_text_shows_what_copy_all_copies_and_hide_text_hides_it() {
    use crate::list_pages::testing::{click, texts, Env};
    let mut env = Env::new();
    env.snapshot = machine_snapshot();
    let ui = crate::test_ui::context(theme::Mode::Dark);
    let mut page = named_page();
    let is_card = |w: &String| w.starts_with("workstation\n") && w.contains("\nProcessor\n");
    assert!(!texts(&ui, &mut page, &env.ctx()).iter().any(is_card));
    click(&ui, &mut page, &env.ctx(), "Show as text");
    assert!(texts(&ui, &mut page, &env.ctx()).iter().any(is_card), "the card's text on the page");
    click(&ui, &mut page, &env.ctx(), "Hide text");
    assert!(!texts(&ui, &mut page, &env.ctx()).iter().any(is_card));
}

#[test]
fn copy_all_puts_the_whole_card_on_the_clipboard_as_text() {
    use crate::list_pages::testing::{click, Env};
    let mut env = Env::new();
    env.snapshot = machine_snapshot();
    let ui = crate::test_ui::context(theme::Mode::Dark);
    let actions = click(&ui, &mut named_page(), &env.ctx(), "Copy all");
    let [Action::Copy(text)] = actions.as_slice() else { panic!("one copy: {actions:?}") };
    assert!(text.starts_with("workstation\nASUS PRIME B450M-A \u{b7} Ubuntu 24.04.1 LTS\n"), "{text}");
    for line in [
        "\nProcessor\n",
        "  Base speed: 4.70 GHz\n",
        "\nGraphics\n  Graphics: NVIDIA GeForce RTX 4070 \u{b7} 12.0 GB \u{b7} driver 560.35\n",
        "  Disks: Samsung SSD 980 PRO 2TB \u{b7} NVMe \u{b7} 2.0 TB \u{b7} system disk\n         WDC WD40EZRZ \u{b7} SATA \u{b7} 4.0 TB\n",
        "  Usable memory: 16.0 GB\n",
        "  Slots: 2 of 4 used\n",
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
    SystemInfoPage::over(extra)
}

#[test]
fn on_linux_the_page_shows_the_facts_read_through_the_root() {
    let mut page = linux_page("desktop", &[("XDG_SESSION_TYPE", "wayland"), ("XDG_CURRENT_DESKTOP", "GNOME")]);
    let drawn = draw(&mut page, &Settings::default(), &snapshot());
    let has = |t: &str| drawn.texts.iter().any(|s| s == t);
    for t in ["PRIME B450M-A", "Ubuntu 24.04.1 LTS", "6.8.0-45-generic \u{b7} GNOME on Wayland", "workstation", "1:01:01:01", "ASUS", "BIOS maker", "American Megatrends Inc.", "3801 \u{b7} 2024-03-15"] {
        assert!(has(t), "{t}: {:?}", drawn.texts);
    }
    assert!(has("Architecture"), "the snapshot's own fields stay");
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
    SystemInfoPage::over(extra)
}

#[test]
fn on_macos_the_page_shows_the_system_the_mac_its_disks_and_its_security() {
    let snap = Snapshot { cpu_freq_mhz: 0, ..snapshot() };
    let drawn = draw(&mut mac_page(), &Settings::default(), &snap);
    let has = |t: &str| drawn.texts.iter().any(|s| s == t);
    for t in [
        "macOS Tahoe", "26.6.1 (25G76)", "Darwin 25.6.0", "studio.local", "1:01:01:01", "MacBook Air (Mac16,12)", "Apple M4", "16 GB LPDDR5",
        "APPLE SSD AP0512Z", "NVMe \u{b7} 465.9 GB",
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
    assert!(drawn.texts.iter().any(|s| *s == format!("{}12 threads", host_cores())), "the rest stays: {:?}", drawn.texts);
}

#[test]
fn extra_facts_replace_the_field_of_their_name_and_add_the_others() {
    let merged = merge_fields(vec![("Kernel", "old".into()), ("Cores", "4".into())], vec![("Kernel", "new".into()), ("Board", "b".into())]);
    assert_eq!(merged, [("Kernel", "new".to_string()), ("Cores", "4".to_string()), ("Board", "b".to_string())]);
}
