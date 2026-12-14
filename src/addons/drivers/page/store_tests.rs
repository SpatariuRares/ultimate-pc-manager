//! Tests of the driver store tab.

use super::*;
use crate::addons::drivers::windows_listing::parse_store;

/// The recorded `pnputil /enum-drivers /devices /format xml`.
const FIXTURE: &str = include_str!("../fixtures/pnputil-enum-drivers.xml");

use crate::addons::drivers::fake::FakeAdapter;

mod jobs;

/// A page on the Driver store tab with the recorded packages, each
/// measured at 1 MB.
fn page() -> DriversPage {
    let mut packages = parse_store(FIXTURE).expect("the recording parses");
    packages.iter_mut().for_each(|p| p.size = Some(1_048_576));
    let (ctx, _) = AddonContext::recording();
    let hub = Hub::new(ctx.clone(), Arc::new(FakeAdapter::default()));
    hub.lock().store = packages.into();
    let mut page = DriversPage::new(hub, ctx);
    page.drv_ui.started = true;
    page.drv_ui.scope = Scope::Store;
    page
}

fn frame(page: &mut DriversPage) -> Vec<String> {
    fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
            _ => {}
        }
    }
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 900.0))), ..Default::default() };
    let mut out = Vec::new();
    for _ in 0..2 {
        out.clear();
        let output = ctx.run(input.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| page.ui(ui, &mut Vec::new()));
        });
        output.shapes.iter().for_each(|s| texts(&s.shape, &mut out));
    }
    out
}

#[test]
fn the_tab_sits_after_kernel_modules_with_its_count() {
    let mut page = page();
    let t = frame(&mut page);
    let at = |what: &str| t.iter().position(|x| x == what).unwrap_or_else(|| panic!("{what} is shown: {t:?}"));
    // Each tab is its name and its count.
    assert!(at("Kernel modules  0") + 1 == at("Driver store  16"), "{t:?}");
}

#[test]
fn the_four_figures_say_packages_third_party_old_and_disk_space() {
    let mut page = page();
    let t = frame(&mut page);
    let at = t.iter().position(|x| x == "packages").expect("the strip is shown");
    // Each figure draws its value, then its words.
    let pairs: Vec<(&str, &str)> = (0..5).map(|i| (t[at - 1 + i * 2].as_str(), t[at + i * 2].as_str())).collect();
    assert_eq!(pairs, [("16", "packages"), ("12", "third-party"), ("5", "old"), ("16.0 MB", "used"), ("5.0 MB", "can be freed")]);
    assert!(t.iter().any(|x| x.starts_with("Read without administrator rights")));
}

#[test]
fn an_unmeasured_store_says_unknown_for_disk_space() {
    let f = StoreFigures { packages: 3, third_party: 3, old: 1, bytes: None, freeable: None };
    let words = store_figure_words(&f);
    assert_eq!(words.last().unwrap(), &("unknown".to_string(), "used"), "never 0 B");
    assert_eq!(words.len(), 4, "nothing is said about what can be freed");
}

#[test]
fn rows_show_the_columns_and_the_flags() {
    let mut page = page();
    let t = frame(&mut page);
    for want in ["oem146.inf", "amdfendr.inf", "System", "24.30.0.2", "2024-10-28", "In use", "Old", "1 device"] {
        assert!(t.iter().any(|x| x == want), "{want} is shown: {t:?}");
    }
    // A long provider may be cut to its column.
    assert!(t.iter().any(|x| x.starts_with("Advanced Micro Devices")), "{t:?}");
    for header in ["Package", "Provider", "Class", "Version", "Date", "Signer", "Used by"] {
        assert!(t.iter().any(|x| x == header), "{header}");
    }
}

#[test]
fn inbox_packages_are_flagged_and_the_filter_finds_them() {
    let mut page = page();
    page.drv_ui.search = "microsoft".into();
    let t = frame(&mut page);
    assert_eq!(t.iter().filter(|x| *x == "Inbox").count(), 4, "{t:?}");
    assert!(!t.iter().any(|x| x == "oem146.inf"), "the rest is filtered out");
    page.drv_ui.search = "gigabit".into();
    let t = frame(&mut page);
    assert!(t.iter().any(|x| x == "oem50.inf"), "a device's name matches: {t:?}");
}

#[test]
fn a_filter_that_matches_nothing_says_so_and_keeps_the_figures() {
    let mut page = page();
    page.drv_ui.search = "no such package".into();
    let t = frame(&mut page);
    assert!(t.iter().any(|x| x == crate::i18n::t(STORE_NO_MATCH)));
    assert!(t.iter().any(|x| x == "packages"), "the figures still describe the store");
}

#[test]
fn the_rows_are_worked_out_once_per_read_and_filter_change() {
    let mut page = page();
    for _ in 0..5 {
        frame(&mut page);
    }
    assert_eq!(page.store_builds(), 1, "five frames, nothing changed");
    page.drv_ui.search = "nv".into();
    frame(&mut page);
    frame(&mut page);
    assert_eq!(page.store_builds(), 2, "the filter changed once");
    let mut again = parse_store(FIXTURE).unwrap();
    again.pop();
    page.drv.lock().store = again.into();
    frame(&mut page);
    frame(&mut page);
    assert_eq!(page.store_builds(), 3, "a new read");
    page.drv_ui.scope = Scope::Kernel;
    frame(&mut page);
    assert_eq!(page.store_builds(), 3, "the other tabs build nothing for the store");
}

#[test]
fn a_selected_package_shows_its_details_and_copy_details() {
    let mut page = page();
    page.drv_ui.selected_store = Some("oem50.inf".into());
    let t = frame(&mut page);
    for want in ["Original INF", "axusbeth.inf", "Signer", "Microsoft Windows Hardware Compatibility Publisher", "Used by", "ASIX USB to Gigabit Ethernet Family Adapter", "Old, In use", "Copy details", "1.0 MB"] {
        assert!(t.iter().any(|x| x == want), "{want} is shown: {t:?}");
    }
}

#[test]
fn copy_details_uses_fixed_labels_in_order() {
    let packages = parse_store(FIXTURE).unwrap();
    let list = StoreList::build(&packages.into(), "");
    let at = list.packages.iter().position(|p| p.published == "oem10.inf").unwrap();
    let text = store_details(&list.packages[at], list.flags[at]);
    let labels: Vec<&str> = text.lines().map(|l| l.split(':').next().unwrap()).collect();
    assert_eq!(labels, ["Package", "Original INF", "Provider", "Class", "Version", "Date", "Signer", "Size", "Used by", "Flags"]);
    assert!(text.contains("Used by: No device\n") && text.contains("Flags: Inbox\n") && text.contains("Size: \u{2014}\n"), "{text}");
}

#[test]
fn an_inbox_package_says_it_is_not_offered_for_removal() {
    let mut page = page();
    page.drv_ui.selected_store = Some("oem10.inf".into());
    let t = frame(&mut page);
    assert!(t.iter().any(|x| x == crate::i18n::t(WORDS.store_inbox_note)), "{t:?}");
    page.drv_ui.selected_store = Some("oem130.inf".into());
    assert!(!frame(&mut page).iter().any(|x| x == crate::i18n::t(WORDS.store_inbox_note)));
}

#[test]
fn reading_and_failing_have_their_own_notes() {
    let mut page = page();
    page.drv.lock().store = Vec::new().into();
    page.drv.lock().store_reading = true;
    assert!(frame(&mut page).iter().any(|x| x == "Reading the driver store\u{2026}"));
    {
        let mut st = page.drv.lock();
        st.store_reading = false;
        st.store_error = Some("pnputil is missing".into());
    }
    let t = frame(&mut page);
    assert!(t.iter().any(|x| x == "The driver store could not be read") && t.iter().any(|x| x == "pnputil is missing"), "{t:?}");
    page.drv.lock().store_error = None;
    assert!(frame(&mut page).iter().any(|x| x == "The driver store holds no packages"));
}

#[test]
fn the_filter_box_has_the_stores_hint_there_and_its_own_elsewhere() {
    let mut page = page();
    assert!(frame(&mut page).iter().any(|x| x == crate::i18n::t(STORE_FILTER_HINT)));
    page.drv_ui.scope = Scope::Hardware;
    let t = frame(&mut page);
    assert!(t.iter().any(|x| x == "Find a driver or maker") && !t.iter().any(|x| x == crate::i18n::t(STORE_FILTER_HINT)));
}

#[test]
fn the_other_tabs_keep_their_rows_and_show_disconnected_only_where_it_applies() {
    let mut page = page();
    page.drv.lock().devices = vec![DeviceDriver { instance_id: "a".into(), name: "Alpha GPU".into(), class: "Display".into(), provider: "Acme".into(), third_party: true, present: true, ..Default::default() }].into();
    page.drv_ui.scope = Scope::Hardware;
    let t = frame(&mut page);
    assert!(t.iter().any(|x| x == "Alpha GPU") && t.iter().any(|x| x == "Show disconnected"));
    page.drv_ui.scope = Scope::Store;
    let t = frame(&mut page);
    assert!(!t.iter().any(|x| x == "Show disconnected" || x == "Alpha GPU"));
}

#[test]
fn the_store_tab_is_saved_by_name_and_the_old_names_still_read() {
    assert_eq!(serde_json::to_value(Scope::Store).unwrap(), "store");
    assert!(serde_json::from_value::<Scope>(serde_json::json!("store")).unwrap() == Scope::Store);
    assert!(serde_json::from_value::<Scope>(serde_json::json!("builtin")).unwrap() == Scope::Builtin);
    assert!(serde_json::from_value::<Scope>(serde_json::json!("kernel")).unwrap() == Scope::Kernel);
}

// ------------------------------------------------ removal and backup (#28, #29)

use crate::addons::drivers::action::{Outcome, PackageRuns, Ran};
use crate::addons::drivers::fake::Asked;
use crate::platform::RecordingRunner;

fn page_with_runner() -> (DriversPage, Arc<RecordingRunner>) {
    let (page, runner, _) = page_with_fake();
    (page, runner)
}

/// [`page_with_runner`], with the adapter fake its actions are asked of.
fn page_with_fake() -> (DriversPage, Arc<RecordingRunner>, Arc<FakeAdapter>) {
    let mut packages = parse_store(FIXTURE).expect("the recording parses");
    packages.iter_mut().for_each(|p| p.size = Some(1_048_576));
    let (ctx, runner) = AddonContext::recording();
    let fake = Arc::new(FakeAdapter::default());
    let hub = Hub::new(ctx.clone(), fake.clone());
    hub.lock().store = packages.into();
    let mut page = DriversPage::new(hub, ctx);
    page.drv_ui.started = true;
    page.drv_ui.scope = Scope::Store;
    (page, runner, fake)
}

/// The adapter's answer for a store job that did every package in `names`.
fn all_done(names: &[String], restore_note: Option<&str>) -> Outcome<PackageRuns> {
    let runs = names.iter().map(|n| store::PackageRun { name: n.clone(), result: Ok(()) }).collect();
    Outcome::Ran(Ran { restore_note: restore_note.map(str::to_string), restart: false, value: Ok(runs) })
}

/// One egui context kept over several frames, so clicks reach the page.
struct Screen {
    ctx: egui::Context,
    time: f64,
}

impl Screen {
    fn new() -> Self {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        Screen { ctx, time: 0.0 }
    }

    fn step(&mut self, page: &mut DriversPage, events: Vec<egui::Event>) -> Vec<(Pos2, String)> {
        fn texts(shape: &egui::Shape, out: &mut Vec<(Pos2, String)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.pos, t.galley.text().to_string())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                _ => {}
            }
        }
        self.time += 0.1;
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 900.0))), time: Some(self.time), events, ..Default::default() };
        let output = self.ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| page.ui(ui, &mut Vec::new()));
        });
        let mut out = Vec::new();
        output.shapes.iter().for_each(|s| texts(&s.shape, &mut out));
        out
    }

    fn settle(&mut self, page: &mut DriversPage) -> Vec<(Pos2, String)> {
        self.step(page, vec![]);
        self.step(page, vec![])
    }

    fn click(&mut self, page: &mut DriversPage, at: Pos2) -> Vec<(Pos2, String)> {
        let m = egui::Modifiers::NONE;
        let button = egui::PointerButton::Primary;
        self.step(page, vec![egui::Event::PointerMoved(at)]);
        self.step(page, vec![egui::Event::PointerButton { pos: at, button, pressed: true, modifiers: m }]);
        self.step(page, vec![egui::Event::PointerButton { pos: at, button, pressed: false, modifiers: m }]);
        self.settle(page)
    }
}

/// Where the last text equal to `what` is drawn (a dialog is drawn after
/// the page under it).
fn last(texts: &[(Pos2, String)], what: &str) -> Pos2 {
    texts.iter().rev().find(|(_, t)| t == what).unwrap_or_else(|| panic!("{what:?} is not drawn: {texts:?}")).0 + vec2(8.0, 8.0)
}

fn drawn(texts: &[(Pos2, String)], what: &str) -> bool {
    texts.iter().any(|(_, t)| t == what)
}

/// The tick box of the row whose package name is drawn at `name`.
fn tick_of(name: Pos2) -> Pos2 {
    Pos2::new(name.x - 8.0 - STORE_TICK_W + 14.0, name.y + 6.0)
}

fn wait_for_the_job(page: &DriversPage) {
    for _ in 0..1000 {
        if page.drv.lock().busy.is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the job did not finish");
}

fn admin(label: &str) -> String {
    format!("      {label}")
}

/// A firmware update as fwupd offers it on Linux: no device of the list
/// matches it, the search tells the installed version.
#[cfg(target_os = "linux")]
fn firmware_update() -> DriverUpdate {
    DriverUpdate {
        id: "04e17fcf7d3de91da49a163ffe4907855c3648be".into(),
        title: "SSD 980 PRO 2TB (5B2QGXA7.1)".into(),
        model: "SSD 980 PRO 2TB".into(),
        provider: "Samsung".into(),
        date: "2025-01-01".into(),
        size: 2_097_152.0,
        version: "5B2QGXA7.1".into(),
        current_version: "5B2QGXA7".into(),
        notes: "This release fixes a wear-levelling problem.\n\u{2022} Lowers the idle temperature".into(),
        after: crate::addons::drivers::engine::AfterInstall::Restart,
        ..Default::default()
    }
}
