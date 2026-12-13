//! The page's rows and side panel, Settings › Power & Freq and the requirements.

use super::*;

#[test]
fn the_open_rows_are_remembered_when_the_page_comes_back() {
    let (ctx, _) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.start(&ctx);
    shown(&mut p);
    p.view.toggle("d:cpu");
    p.page_hidden();
    shown(&mut p);
    assert!(p.view.collapsed.contains("d:cpu"));
}

#[test]
fn the_panel_shows_core_average_until_a_sensor_is_selected() {
    assert_eq!(PowerFreq::default().selected(), CORE_AVERAGE);
}

#[test]
fn a_custom_cpu_colour_reaches_power_and_freq() {
    use crate::sensors::model::{Device, DeviceKind, Group, Reading, Unit};
    let (settings, cpu) = crate::test_ui::custom_cpu();
    let disk = Device::new(DeviceKind::Disk, "disk0", "SSD");
    let speed = Reading::measure("disk.read", disk, Group::Speed, "Read Speed", Unit::BytesPerSec, "test", Instant::now()).with(Some(1e6), "");
    let frame = Frame::build(1, &[vec![speed]], Vec::new());
    let p = PowerFreq::default();
    let rows = tree_view(Some(&frame), &p.stats, &p.view).unwrap();
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (1000.0, 400.0), vec![], |ui| {
        p.tree_rows(ui, Some(&rows), 900.0, &settings.theme());
    });
    let drawn = crate::test_ui::colours(&out);
    assert!(drawn.contains(&cpu), "the Speed group in the CPU colour");
    assert!(!drawn.contains(&crate::theme::GRAPHS.cpu), "no default CPU colour left");
}

#[test]
fn with_no_sensor_selected_the_panel_shows_the_shared_empty_text() {
    let mut p = PowerFreq::default();
    p.select("no.such.sensor");
    let frame = made_up_frame();
    let (settings, snap) = (Settings::default(), Snapshot::default());
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (400.0, 600.0), vec![], |ui| {
        p.side_panel(ui, Some(&frame), &mut PageContext::new(&settings, &snap));
    });
    let texts: Vec<String> = crate::test_ui::flat_shapes(&out)
        .iter()
        .filter_map(|s| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None })
        .collect();
    assert!(texts.iter().any(|t| t == crate::i18n::t(crate::widgets::parts::EMPTY_DETAIL)), "{texts:?}");
}

/// The words of one frame of the side panel and of the status band, with
/// a Ryzen sensor that needs administrator rights.
fn side_and_band_words(availability: Availability) -> Vec<String> {
    use crate::sensors::model::SourceStatus;
    use crate::sensors::amd_addon::{NEEDS_ADMIN, SOURCE};
    let cpu = Device::cpu("AMD Ryzen 5 7600X");
    let rows = vec![Reading::measure(PACKAGE_TEMPERATURE, cpu, Group::Temperatures, "CPU Package", Unit::Celsius, SOURCE, Instant::now()).with(None, NEEDS_ADMIN)];
    let sources = vec![SourceStatus { name: SOURCE, problem: Some(NEEDS_ADMIN.into()) }];
    let frame = Frame::build(1, &[rows, made_up_frame().readings().cloned().collect()], sources);
    let (context, _) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.start(&context.on(availability));
    let (settings, snap) = (Settings::default(), Snapshot::default());
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (1000.0, 900.0), vec![], |ui| {
        let top = status(&frame, false);
        p.status_band(ui, Some((&frame, &top)), crate::theme::of_ui(ui).primary);
        p.side_panel(ui, Some(&frame), &mut PageContext::new(&settings, &snap));
    });
    p.stop();
    crate::test_ui::texts(&out)
}

#[test]
fn an_unavailable_feature_is_hidden_while_the_power_and_freq_page_stays() {
    let link = tr(words::POWER_OPTIONS_LABEL);
    let offers = |words: &[String]| (words.iter().any(|w| w.contains("Restart as administrator")), words.iter().any(|w| w == link));
    let everything = side_and_band_words(Availability::everything());
    assert_eq!(offers(&everything), (true, true), "{everything:?}");
    let words = side_and_band_words(Availability::everything_without(&[SystemFacility::Elevation, SystemFacility::PowerOptionsPanel]));
    assert_eq!(offers(&words), (false, false), "{words:?}");
    assert!(words.iter().any(|w| w == "Sources on this PC"), "the page stays: {words:?}");
}

#[test]
fn with_italian_active_the_page_and_its_settings_speak_italian() {
    crate::i18n::apply_choice("it");
    let page = side_and_band_words(Availability::everything());
    let mut p = PowerFreq::default();
    let settings = settings_words(&mut p);
    crate::i18n::apply_choice("");
    for word in ["Fonti su questo PC", "Riavvia come amministratore", "Copia lettura"] {
        // The administrator button's text follows its shield icon.
        assert!(page.iter().any(|w| w.trim_start() == word), "{word}: {page:?}");
    }
    // Group headings are drawn in capitals.
    for word in ["LETTURE", "Mostra un riquadro in Riepilogo"] {
        assert!(settings.iter().any(|w| w == word), "{word}: {settings:?}");
    }
}

/// The words of one frame of Settings › Power & Freq.
pub(super) fn settings_words(p: &mut PowerFreq) -> Vec<String> {
    let (settings, snap) = (Settings::default(), Snapshot::default());
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (1000.0, 900.0), vec![], |ui| p.settings_section(ui, &mut PageContext::new(&settings, &snap)));
    crate::test_ui::texts(&out)
}

#[test]
fn without_notifications_the_alerts_are_hidden_and_not_watched() {
    let shown = |words: &[String]| words.iter().any(|w| w == "Alerts" || w == "Add alert");
    let (ctx, _) = AddonContext::recording();
    let mut everything = PowerFreq::default();
    everything.start(&ctx);
    let words = settings_words(&mut everything);
    everything.stop();
    assert!(shown(&words), "offered where the system shows notifications: {words:?}");
    let ctx = ctx.on(Availability::everything_without(&[SystemFacility::Notifications]));
    let mut p = PowerFreq::default();
    p.load_settings(&serde_json::json!({ "alerts": [always_triggered()] }));
    p.start(&ctx);
    let words = settings_words(&mut p);
    assert!(!shown(&words), "an alert is a notification: hidden, never greyed out: {words:?}");
    assert!(words.iter().any(|w| w == "Show readings that are not available"), "the rest of Settings stays: {words:?}");
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(p.threads(), 0, "saved alerts are not watched");
    p.add_alert();
    assert_eq!(p.alerts().len(), 1, "nor added");
    assert_eq!(p.settings()["alerts"], serde_json::json!([always_triggered()]), "the saved alerts are kept");
    p.stop();
}

/// What Settings › Add-ons reads for Power & Freq on this system.
pub(super) fn requirements_here() -> Requirements {
    PowerFreq::default().requirements()
}

#[cfg(windows)]
#[test]
fn on_windows_the_requirements_and_the_power_settings_link_are_as_they_were() {
    let r = requirements_here();
    assert_eq!((r.admin, r.network, r.note), (true, false, None), "administrator for some sensors, no internet");
    assert_eq!(r.programs.iter().map(|p| tr(*p)).collect::<Vec<_>>(), ["the hardware makers' libraries (NVML, ADLX, IGCL, AMD's SDK, Intel DTT) if installed"]);
    assert!(side_and_band_words(Availability::this_system()).iter().any(|w| w == "Open Windows power options"));
}

#[cfg(target_os = "linux")]
#[test]
fn on_linux_the_requirements_name_only_what_linux_loads_and_ask_no_administrator() {
    let r = requirements_here();
    assert_eq!((r.admin, r.network, r.note), (false, false, None), "the app asks for no administrator rights on Linux");
    assert_eq!(
        r.programs.iter().map(|p| tr(*p)).collect::<Vec<_>>(),
        ["NVIDIA's management library (NVML) if installed", "gdbus, to read and switch the power profile", "smartctl (smartmontools) for the disks' health, if installed"],
        "no Windows vendor library; gdbus for the power profile service; smartctl for the disks' health"
    );
    // Linux has no power settings panel yet (the link is hidden there);
    // its words, where a system has one, are Linux's.
    let words = side_and_band_words(Availability::everything());
    assert!(words.iter().any(|w| w == "Open power settings"), "{words:?}");
}

#[cfg(target_os = "macos")]
#[test]
fn on_macos_the_requirements_and_the_power_settings_link_are_as_they_were() {
    let r = requirements_here();
    assert!(!r.admin, "no sensor asks for administrator on a Mac");
    assert_eq!((r.network, r.programs), (false, &["pmset"][..]));
    assert_eq!(r.note, Some("Clocks, temperatures, fans and CPU and GPU power need root on macOS: they are not shown."));
    assert!(side_and_band_words(Availability::this_system()).iter().any(|w| w == "Open power settings"));
}

#[test]
fn the_selected_sensor_is_remembered() {
    let mut p = PowerFreq::default();
    p.load_settings(&serde_json::json!({ "other": 1 }));
    p.select("cpu.core3.parked");
    let saved = p.settings();
    assert_eq!(saved["other"], 1, "other settings are kept");
    let mut again = PowerFreq::default();
    again.load_settings(&saved);
    assert_eq!(again.selected(), "cpu.core3.parked");
}

#[test]
fn its_settings_come_back_after_turning_it_off_and_on() {
    let (ctx, _) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.load_settings(&serde_json::json!({ "other": 1 }));
    p.start(&ctx);
    p.select("cpu.core3.parked");
    p.view.toggle("d:cpu");
    p.view.toggle("g:cpu/Clocks");
    p.prefs = Prefs { summary_tile: true, show_unavailable: false, smart_probe: true, ..Prefs::default() };
    p.stop();
    let saved = p.settings();
    assert_eq!(saved["other"], 1, "other settings are kept");
    let mut again = PowerFreq::default();
    again.load_settings(&saved);
    again.start(&ctx);
    assert_eq!(again.selected(), "cpu.core3.parked");
    assert_eq!(again.view.collapsed, p.view.collapsed, "the same rows are closed");
    assert_eq!(again.prefs, Prefs { summary_tile: true, show_unavailable: false, smart_probe: true, ..Prefs::default() });
}
