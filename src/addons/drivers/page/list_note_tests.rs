//! Tests of the list notes, the menus, the device actions and the offers.

use super::*;
use super::tests::{gpu, page_and_fake, page_and_runner, page_with};
use crate::addons::drivers::fake::FakeAdapter;

mod device_actions;
mod offers;

/// The note for an empty list (`shown` 0) with these inputs.
fn note(listing: bool, error: Option<&str>, total: usize, searching: bool) -> Option<ListNote> {
    list_note(listing, error, total, 0, searching)
}

#[test]
fn rows_to_show_need_no_note() {
    assert_eq!(list_note(true, Some("x"), 3, 3, true), None);
}

#[test]
fn reading_with_nothing_yet_says_so_per_scope() {
    assert_eq!(note(true, None, 0, false), Some(ListNote::Reading));
    assert_eq!(
        ListNote::Reading.texts(Scope::Kernel),
        (crate::i18n::t(WORDS.kernel_reading).to_string(), None)
    );
    assert_eq!(ListNote::Reading.texts(Scope::Hardware), ("Reading the drivers\u{2026}".to_string(), None));
    assert_eq!(ListNote::Reading.texts(Scope::Builtin), ("Reading the drivers\u{2026}".to_string(), None));
}

#[test]
fn a_failed_read_shows_the_error_with_its_reason() {
    let n = note(false, Some("access is denied"), 0, false);
    assert_eq!(n, Some(ListNote::Failed("access is denied".into())));
    assert_eq!(n.unwrap().texts(Scope::Kernel), ("Drivers could not be enumerated".to_string(), Some("access is denied".to_string())));
}

#[test]
fn a_failed_read_wins_over_the_search() {
    assert_eq!(note(false, Some("gone"), 0, true), Some(ListNote::Failed("gone".into())));
}

#[test]
fn nothing_reported_is_not_an_empty_filter() {
    let n = note(false, None, 0, true);
    assert_eq!(n, Some(ListNote::NothingReported));
    assert_eq!(
        ListNote::NothingReported.texts(Scope::Kernel),
        ("No drivers were reported".to_string(), Some(crate::i18n::t(WORDS.nothing_reported).to_string()))
    );
}

#[test]
fn filter_states_differ_from_empty_states() {
    assert_eq!(note(false, None, 40, false), Some(ListNote::FilteredOut));
    assert_eq!(ListNote::FilteredOut.texts(Scope::Hardware), ("No drivers here.".to_string(), None));
    assert_eq!(ListNote::FilteredOut.texts(Scope::Kernel), ("No matching drivers.".to_string(), None));
    assert_eq!(note(false, None, 40, true), Some(ListNote::NoMatch));
    assert_eq!(ListNote::NoMatch.texts(Scope::Hardware), ("No driver or maker matches what you typed.".to_string(), None));
    assert_eq!(ListNote::NoMatch.texts(Scope::Kernel), (crate::i18n::t(KERNEL_NO_MATCH).to_string(), None));
}

#[test]
fn a_new_read_over_older_rows_shows_the_filter_state() {
    assert_eq!(note(true, None, 40, false), Some(ListNote::FilteredOut));
}

/// One persistent egui context: the tests click through several frames.
struct Screen {
    ctx: egui::Context,
    time: f64,
    actions: Vec<Action>,
}

impl Screen {
    fn new() -> Self {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        Screen { ctx, time: 0.0, actions: Vec::new() }
    }

    /// One frame with `events`; the texts drawn, with their positions.
    fn step(&mut self, page: &mut DriversPage, events: Vec<egui::Event>) -> Vec<(Pos2, String)> {
        fn texts(shape: &egui::Shape, out: &mut Vec<(Pos2, String)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.pos, t.galley.text().to_string())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                _ => {}
            }
        }
        self.time += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let mut mine = Vec::new();
        let output = self.ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| page.ui(ui, &mut mine));
        });
        self.actions.extend(mine);
        let mut out = Vec::new();
        output.shapes.iter().for_each(|s| texts(&s.shape, &mut out));
        out
    }

    fn settle(&mut self, page: &mut DriversPage) -> Vec<(Pos2, String)> {
        self.step(page, vec![]);
        self.step(page, vec![])
    }

    fn click(&mut self, page: &mut DriversPage, at: Pos2, button: egui::PointerButton) -> Vec<(Pos2, String)> {
        let m = egui::Modifiers::NONE;
        self.step(page, vec![egui::Event::PointerMoved(at)]);
        self.step(page, vec![egui::Event::PointerButton { pos: at, button, pressed: true, modifiers: m }]);
        self.step(page, vec![egui::Event::PointerButton { pos: at, button, pressed: false, modifiers: m }]);
        self.settle(page)
    }
}

fn at(texts: &[(Pos2, String)], what: &str) -> Pos2 {
    texts.iter().find(|(_, t)| t == what).unwrap_or_else(|| panic!("{what:?} is not drawn: {texts:?}")).0 + vec2(4.0, 4.0)
}

fn module(path: &str) -> KernelDriver {
    KernelDriver { service: "acme".into(), display: "Acme Kernel".into(), running: true, start_code: Some(3), path: path.into(), ..Default::default() }
}

/// The page on Kernel modules with a right click on the only row; the
/// menu items, top to bottom, with their heights.
fn opened_menu(screen: &mut Screen, page: &mut DriversPage) -> (Pos2, Vec<(f32, String)>) {
    page.drv_ui.scope = Scope::Kernel;
    screen.settle(page);
    let row = at(&screen.settle(page), "Acme Kernel");
    let after = screen.click(page, row, egui::PointerButton::Secondary);
    let mut items: Vec<(f32, String)> = after
        .into_iter()
        .filter(|(p, t)| p.y > row.y + 2.0 && p.x >= row.x && p.x < row.x + 300.0 && !t.is_empty())
        .map(|(p, t)| (p.y, t))
        .collect();
    items.sort_by(|a, b| a.0.total_cmp(&b.0));
    (row, items)
}

#[test]
fn the_kernel_menu_lists_common_actions_first_then_the_advanced_ones() {
    let (mut page, mut screen) = (page_with(vec![], vec![module(r"C:\x\acme.sys")]), Screen::new());
    let (_, items) = opened_menu(&mut screen, &mut page);
    let labels: Vec<&str> = items.iter().map(|(_, t)| t.as_str()).collect();
    assert_eq!(
        labels,
        ["Open file location", "Open Device Manager", "Copy details", "Advanced", "Copy service name", "Copy SHA-256", "Unload\u{2026}"],
        "Unload sits among the advanced actions, under their caption"
    );
    let gap = |a: usize, b: usize| items[b].0 - items[a].0;
    assert!(gap(1, 2) > gap(0, 1), "a separator sits between Open Device Manager and Copy details");
}

#[test]
fn the_menu_hides_unload_where_it_is_not_offered() {
    let boot = KernelDriver { start_code: Some(0), ..module(r"C:\x\acme.sys") };
    let (mut page, mut screen) = (page_with(vec![], vec![boot]), Screen::new());
    let (_, items) = opened_menu(&mut screen, &mut page);
    assert!(!items.iter().any(|(_, t)| t.starts_with("Unload")), "{items:?}");
    assert!(items.iter().any(|(_, t)| t == "Copy service name"));
}

#[test]
fn the_menu_entries_still_copy_and_open_device_manager() {
    let ((mut page, runner), mut screen) = (page_and_runner(vec![], vec![module(r"C:\x\acme.sys")]), Screen::new());
    let (row, items) = opened_menu(&mut screen, &mut page);
    let y = items.iter().find(|(_, t)| t == "Copy service name").unwrap().0;
    screen.click(&mut page, Pos2::new(row.x + 10.0, y + 4.0), egui::PointerButton::Primary);
    assert_eq!(screen.actions, vec![Action::Copy("acme".into())]);
    let (_, items) = opened_menu(&mut screen, &mut page);
    let y = items.iter().find(|(_, t)| t == "Open Device Manager").unwrap().0;
    screen.click(&mut page, Pos2::new(row.x + 10.0, y + 4.0), egui::PointerButton::Primary);
    assert_eq!(runner.launches(), vec![crate::platform::Launch::Open("devmgmt.msc".into())]);
}

#[test]
fn the_menu_offers_the_virustotal_lookup_only_when_the_option_is_on() {
    let (mut page, mut screen) = (page_with(vec![], vec![module(r"C:\x\acme.sys")]), Screen::new());
    let (_, items) = opened_menu(&mut screen, &mut page);
    assert!(!items.iter().any(|(_, t)| t.contains("VirusTotal")), "{items:?}");

    let (mut page, mut screen) = (page_with(vec![], vec![module(r"C:\x\acme.sys")]), Screen::new());
    page.virustotal = true;
    let (_, items) = opened_menu(&mut screen, &mut page);
    let labels: Vec<&str> = items.iter().map(|(_, t)| t.as_str()).collect();
    assert_eq!(labels[4..], ["Copy service name", "Copy SHA-256", "Look up on VirusTotal", "Unload\u{2026}"]);
}

#[test]
fn copy_sha256_from_the_menu_says_when_the_file_is_missing() {
    let (mut page, mut screen) = (page_with(vec![], vec![module(r"C:\no\such\acme.sys")]), Screen::new());
    let (row, items) = opened_menu(&mut screen, &mut page);
    let y = items.iter().find(|(_, t)| t == "Copy SHA-256").unwrap().0;
    screen.click(&mut page, Pos2::new(row.x + 10.0, y + 4.0), egui::PointerButton::Primary);
    assert_eq!(screen.actions, vec![Action::Say(r"The file C:\no\such\acme.sys was not found.".into())]);
}

#[test]
fn the_consent_dialog_asks_the_question_and_sends_nothing_before_the_answer() {
    let (mut page, runner) = page_and_runner(vec![], vec![module(r"C:\x\acme.sys")]);
    page.virustotal = true;
    page.drv_ui.confirm_virustotal = Some("a".repeat(64));
    let shown = Screen::new().settle(&mut page).into_iter().map(|(_, t)| t).collect::<Vec<_>>().join("\n");
    assert!(shown.contains("Send this file's SHA-256 to VirusTotal? The file itself is not uploaded."), "{shown}");
    assert!(shown.contains("Send SHA-256") && shown.contains("Cancel"), "{shown}");
    assert!(runner.launches().is_empty());
}

#[test]
fn unload_from_the_menu_asks_for_the_confirmation() {
    let (mut page, mut screen) = (page_with(vec![], vec![module(r"C:\x\acme.sys")]), Screen::new());
    let (row, items) = opened_menu(&mut screen, &mut page);
    let y = items.iter().find(|(_, t)| t.starts_with("Unload")).unwrap().0;
    screen.click(&mut page, Pos2::new(row.x + 10.0, y + 4.0), egui::PointerButton::Primary);
    assert_eq!(page.drv_ui.confirm_unload.as_deref(), Some("acme"));
}

#[test]
fn open_file_location_selects_the_file_or_says_why_not() {
    let there = |_: &std::path::Path| true;
    let gone = |_: &std::path::Path| false;
    assert_eq!(reveal(r"C:\x\acme.sys", there), Action::ShowInExplorer(std::path::PathBuf::from(r"C:\x\acme.sys")));
    assert_eq!(reveal("", there), Action::Say("The executable path is not available for this item.".into()));
    assert_eq!(reveal(r"C:\x\acme.sys", gone), Action::Say(r"The file C:\x\acme.sys was not found.".into()));
}

#[test]
fn open_file_location_in_the_menu_reveals_a_file_that_exists() {
    let here = std::env::current_exe().unwrap().to_string_lossy().to_string();
    let (mut page, mut screen) = (page_with(vec![], vec![module(&here)]), Screen::new());
    let (row, items) = opened_menu(&mut screen, &mut page);
    screen.click(&mut page, Pos2::new(row.x + 10.0, items[0].0 + 4.0), egui::PointerButton::Primary);
    assert_eq!(screen.actions, vec![Action::ShowInExplorer(std::path::PathBuf::from(here))]);
}

#[test]
fn open_file_location_in_the_menu_explains_a_missing_file() {
    let (mut page, mut screen) = (page_with(vec![], vec![module(r"C:\no\such\acme.sys")]), Screen::new());
    let (row, items) = opened_menu(&mut screen, &mut page);
    screen.click(&mut page, Pos2::new(row.x + 10.0, items[0].0 + 4.0), egui::PointerButton::Primary);
    assert_eq!(screen.actions, vec![Action::Say(r"The file C:\no\such\acme.sys was not found.".into())]);
}

/// Like [`at`], for a button whose words follow the shield's room.
fn at_button(texts: &[(Pos2, String)], what: &str) -> Pos2 {
    texts.iter().find(|(_, t)| t.trim() == what).unwrap_or_else(|| panic!("{what:?} is not drawn: {texts:?}")).0 + vec2(20.0, 4.0)
}

fn drawn(texts: &[(Pos2, String)], what: &str) -> bool {
    texts.iter().any(|(_, t)| t.trim() == what)
}

fn device(name: &str, class: &str) -> DeviceDriver {
    DeviceDriver { class: class.into(), instance_id: format!(r"ROOT\{name}\0000"), ..gpu(name) }
}

/// Right click on the only device row; every text drawn afterwards.
fn device_menu(screen: &mut Screen, page: &mut DriversPage, name: &str) -> Vec<(Pos2, String)> {
    let row = at(&screen.settle(page), name);
    screen.click(page, row, egui::PointerButton::Secondary)
}

/// What the device action the page asked the adapter for.
fn asked_device(action: drivers::DeviceAction, name: &str, restore_point: bool) -> crate::addons::drivers::fake::Asked {
    crate::addons::drivers::fake::Asked::DeviceAction { action, instance_id: format!(r"ROOT\{name}\0000"), restore_point }
}

fn broken(name: &str, code: u32) -> DeviceDriver {
    DeviceDriver { problem: code, ..device(name, "Net") }
}

fn says(texts: &[(Pos2, String)], part: &str) -> bool {
    texts.iter().any(|(_, t)| t.contains(part))
}

/// The page over an adapter fake offering only `offered`, with these lists.
fn page_offering(offered: Offered, devices: Vec<DeviceDriver>, kernel: Vec<KernelDriver>) -> DriversPage {
    let (ctx, _) = AddonContext::recording();
    let hub = Hub::new(ctx.clone(), Arc::new(FakeAdapter::offering(offered)));
    {
        let mut st = hub.lock();
        st.devices = devices.into();
        st.kernel = kernel.into();
    }
    let mut page = DriversPage::new(hub, ctx);
    page.drv_ui.started = true;
    page
}

/// What only a driver action family (or the system's own tools) offers.
fn action_only(text: &str) -> bool {
    ["Windows Update", "Check for updates", "Device Manager", "driver's folder", "INF", "hardware changes", "Back up", "Unload", "Disable device", "Restart device", "Roll back driver", "Remove"]
        .iter()
        .any(|w| text.contains(w))
}

/// The "More actions" menu, opened.
fn more_actions(screen: &mut Screen, page: &mut DriversPage) -> Vec<(Pos2, String)> {
    let more = at_button(&screen.settle(page), "More actions");
    screen.click(page, more, egui::PointerButton::Primary)
}
