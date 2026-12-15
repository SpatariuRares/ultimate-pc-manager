//! The app's tests: the parts each frame asks of the sampler, the status line,
//! the shortcuts and samples reaching the pages; the topics below have their
//! own files.

use super::*;
use crate::addons::AddonHost;
use crate::page_processes::{DUMP_QUESTION, SHOW_MICROSOFT_QUESTION};

use crate::addons::fake::test_registry;
use serde_json::json;

mod closing;
mod frames;
mod language;
mod navigation;
mod pages;
mod seam_actions;

#[test]
fn facts_and_services_are_wanted_while_processes_or_an_inspector_is_shown_and_the_window_is_not_hidden() {
    let processes = Page::Core(Core::Processes);
    let summary = Page::Core(Core::Summary);
    let both = Wanted { facts: true, services: true, disks: false };
    let shown = SampleReaders::default();
    let inspector = SampleReaders { inspector_open: true, ..SampleReaders::default() };
    let hidden = |r: &SampleReaders| SampleReaders { hidden: true, ..r.clone() };
    assert_eq!(wanted_parts(processes, &shown), both, "Processes");
    assert_eq!(wanted_parts(summary, &inspector), both, "an inspector over Summary");
    assert_eq!(wanted_parts(processes, &inspector), both, "both");
    assert_eq!(wanted_parts(summary, &shown), Wanted::NONE, "a page that shows no process facts");
    assert_eq!(wanted_parts(Page::Core(Core::Users), &shown), Wanted::NONE, "Users");
    assert_eq!(wanted_parts(processes, &hidden(&shown)), Wanted::NONE, "Processes, hidden");
    assert_eq!(wanted_parts(summary, &hidden(&inspector)), Wanted::NONE, "an inspector, hidden");
}

#[test]
fn the_drives_are_wanted_while_a_page_shows_them_mcp_is_on_or_an_add_on_reads_them_in_the_background() {
    use crate::addons::DiskReads;
    let disks = |page: Page, hidden: bool, mcp_on: bool, disk_reads: &DiskReads| wanted_parts(page, &SampleReaders { hidden, mcp_on, disk_reads: disk_reads.clone(), ..SampleReaders::default() }).disks;
    let summary = Page::Core(Core::Summary);
    let reader = DiskReads { pages: vec!["a-reader"], ..DiskReads::default() };
    let pending = DiskReads { background: true, ..reader.clone() };
    let tile = DiskReads { summary: true, ..reader.clone() };
    assert!(disks(Page::Core(Core::SystemInfo), false, false, &DiskReads::default()), "System Info lists the drives");
    assert!(disks(Page::Addon("a-reader"), false, false, &reader), "the page of an add-on that reads them");
    assert!(disks(summary, false, false, &tile), "a Summary tile that shows them");
    assert!(disks(summary, true, false, &pending), "an add-on that reads them in the background, also while hidden");
    assert!(disks(summary, true, true, &reader), "MCP, also while hidden");
    assert!(!disks(summary, false, false, &reader), "Summary without such a tile");
    assert!(!disks(Page::Core(Core::Processes), false, false, &tile), "a page that shows no drives");
    assert!(!disks(Page::Addon("another"), false, false, &reader), "another add-on's page");
    assert!(!disks(Page::Core(Core::SystemInfo), true, false, &tile), "System Info, hidden");
    assert!(!disks(Page::Addon("a-reader"), true, false, &tile), "the reader's page, hidden");
}

/// One frame of `app`'s page in a Settings-sized window; the actions
/// it queued are run as the app runs them.
fn page_frame(ctx: &egui::Context, app: &mut TaskApp, events: Vec<egui::Event>) -> egui::FullOutput {
    let mut actions = Vec::new();
    let out = crate::test_ui::run(ctx, (1400.0, 1600.0), events, |ui| app.draw_page(ui, &mut actions));
    for a in actions {
        app.run_action(ctx, a);
    }
    out
}

/// Clicks the text `word` on `app`'s page, as a user does.
fn click_page(ctx: &egui::Context, app: &mut TaskApp, word: &str) {
    let at = crate::core_page::testing::place(&page_frame(ctx, app, vec![]), word);
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    page_frame(ctx, app, vec![egui::Event::PointerMoved(at), press(true)]);
    page_frame(ctx, app, vec![press(false)]);
}

#[test]
fn on_an_italian_system_with_no_saved_choice_the_app_starts_in_italian() {
    crate::i18n::fake_system_locale(Some("it-IT"));
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
    app.page = Page::Core(Core::Settings);
    let words = crate::test_ui::texts(&page_frame(&ctx, &mut app, vec![]));
    crate::i18n::fake_system_locale(None);
    crate::i18n::apply_choice("");
    assert!(words.iter().any(|w| w == "Impostazioni"), "{words:?}");
    assert!(words.iter().any(|w| w == "Velocità di aggiornamento in tempo reale"), "{words:?}");
    assert!(!words.iter().any(|w| w == "Settings"), "{words:?}");
}

#[test]
fn picking_a_language_on_settings_changes_its_labels_at_once_and_saves_the_choice() {
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
    app.page = Page::Core(Core::Settings);
    click_page(&ctx, &mut app, "Appearance");
    click_page(&ctx, &mut app, "System (English)");
    click_page(&ctx, &mut app, "Italiano");
    assert_eq!(app.settings.language, "it", "the choice is kept with the other settings");
    let words = crate::test_ui::texts(&page_frame(&ctx, &mut app, vec![]));
    assert!(words.iter().any(|w| w == "Lingua dell'app") && words.iter().any(|w| w == "Aspetto"), "{words:?}");
    assert!(!words.iter().any(|w| w == "Appearance"), "{words:?}");
    // A restart reads the saved choice.
    let mut again = TaskApp::headless(Settings::from_json(&app.settings.to_json()), Snapshot::default());
    again.page = Page::Core(Core::Settings);
    let words = crate::test_ui::texts(&page_frame(&ctx, &mut again, vec![]));
    crate::i18n::apply_choice("");
    assert!(words.iter().any(|w| w == "Impostazioni"), "{words:?}");
}

#[test]
fn an_idle_frame_is_redrawn_at_the_update_speed_not_four_times_a_second() {
    let idle = |ms| next_repaint(ms, false);
    assert_eq!(idle(1_000), Duration::from_millis(1_000));
    assert_eq!(idle(2_000), Duration::from_millis(2_000));
    assert_eq!(idle(100), Duration::from_millis(100));
    assert_eq!(idle(0), Duration::from_millis(500), "paused keeps a slow fallback");
}

#[test]
fn a_held_pointer_or_a_pending_elevated_task_is_redrawn_promptly_without_spinning() {
    for ms in [0, 100, 1_000, 5_000] {
        let wait = next_repaint(ms, true);
        assert!(wait > Duration::ZERO, "not every frame at {ms} ms: {wait:?}");
        assert!(wait <= Duration::from_millis(100), "promptly at {ms} ms: {wait:?}");
    }
}

#[test]
fn the_status_line_reads_like_the_design_a_anatomy() {
    let words = |paused, providers| status_parts(paused, providers, 389, "100.90.15.31", 15).join(" · ");
    assert_eq!(words(false, ProviderState::Healthy), "Native providers healthy · 389 processes · IP 100.90.15.31 · Generation 15");
    assert_eq!(words(true, ProviderState::Healthy), "Updates paused · 389 processes · IP 100.90.15.31 · Generation 15");
    assert_eq!(words(false, ProviderState::Waiting), "Starting\u{2026} · 389 processes · IP 100.90.15.31 · Generation 15");
}

#[test]
fn the_status_line_says_when_the_counters_are_degraded_or_unavailable() {
    let state = |providers| status_parts(false, providers, 389, "100.90.15.31", 15)[0].clone();
    assert_eq!(state(ProviderState::Degraded), "Native providers degraded");
    assert_eq!(state(ProviderState::Unavailable), "Native providers unavailable");
    assert_eq!(state(ProviderState::Healthy), "Native providers healthy");
}

/// One frame with `key` pressed (with `modifiers`), run through the
/// app's keyboard shortcuts.
fn press(app: &mut TaskApp, key: egui::Key, modifiers: egui::Modifiers) {
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let down = egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
    crate::test_ui::run(&ctx, (400.0, 300.0), vec![down], |ui| app.shortcuts(ui.ctx()));
}

#[test]
fn ctrl_n_opens_run_new_task() {
    let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
    press(&mut app, egui::Key::N, egui::Modifiers::NONE);
    assert_eq!(app.run_dialog, None, "N alone opens nothing");
    press(&mut app, egui::Key::N, egui::Modifiers::CTRL | egui::Modifiers::COMMAND);
    assert_eq!(app.run_dialog.as_deref(), Some(""), "Ctrl+N opens an empty Run new task");
}

#[test]
fn hidden_the_process_list_slows_to_the_minimized_rate_and_restoring_refreshes_it_at_once() {
    let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
    app.follow_sample_readers(false);
    assert_eq!(app.sampler.process_interval_ms(), 0, "visible: at the update speed");
    app.follow_sample_readers(true);
    assert_eq!(app.sampler.process_interval_ms(), crate::sampler::MINIMIZED_PROCESS_MS, "hidden: every 5 s");
    assert!(!app.sampler.take_refresh(), "slowing down takes no sample");
    app.follow_sample_readers(false);
    assert_eq!(app.sampler.process_interval_ms(), 0);
    assert!(app.sampler.take_refresh(), "restored: the list is refreshed at once");
}

#[test]
fn changing_the_minimized_rate_reaches_the_sampler_at_once() {
    let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
    app.follow_sample_readers(true);
    let mut every_minute = Settings::default();
    every_minute.minimized_process_list = 3;
    app.adopt_settings(every_minute);
    app.follow_sample_readers(true);
    assert_eq!(app.sampler.process_interval_ms(), 60_000, "every 60 s");
    let mut at_the_update_speed = Settings::default();
    at_the_update_speed.minimized_process_list = 0;
    app.adopt_settings(at_the_update_speed);
    app.follow_sample_readers(true);
    assert_eq!(app.sampler.process_interval_ms(), 0, "at the update speed, hidden too");
    assert!(app.sampler.take_refresh(), "a faster rate refreshes the list at once");
    let mut mcp_on = Settings::default();
    (mcp_on.minimized_process_list, mcp_on.answer_ai_clients) = (3, true);
    app.settings = mcp_on;
    app.follow_sample_readers(true);
    assert_eq!(app.sampler.process_interval_ms(), 0, "MCP on keeps the full rate, whatever the setting says");
}

#[test]
fn with_mcp_on_or_an_addon_reading_every_process_sample_the_process_list_keeps_the_update_speed() {
    use crate::addons::fake::{reader_registry, READER};
    let (addons, _) = AddonHost::for_tests_with(reader_registry(), &json!({}));
    let mut app = TaskApp::headless_with(Settings::default(), addons);
    app.follow_sample_readers(true);
    let ms = crate::sampler::MINIMIZED_PROCESS_MS;
    assert_eq!(app.sampler.process_interval_ms(), ms, "nothing reads it in the background");
    // The switch alone, without opening the endpoint.
    app.settings.answer_ai_clients = true;
    app.follow_sample_readers(true);
    assert_eq!(app.sampler.process_interval_ms(), 0, "MCP on, hidden: at the update speed");
    app.settings.answer_ai_clients = false;
    app.addons.set_settings(READER, json!({ "processes": true }));
    app.follow_sample_readers(true);
    assert_eq!(app.sampler.process_interval_ms(), 0, "an add-on that reads every process sample");
    app.addons.set_enabled(READER, false);
    app.follow_sample_readers(true);
    assert_eq!(app.sampler.process_interval_ms(), ms, "not once it is off");
}

#[test]
fn f5_still_asks_for_a_new_snapshot() {
    let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
    press(&mut app, egui::Key::F5, egui::Modifiers::NONE);
    assert!(app.sampler.refresh_requested());
    assert_eq!(app.run_dialog, None);
}

#[test]
fn f5_held_down_refreshes_once_per_press() {
    let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let f5 = || egui::Event::Key { key: egui::Key::F5, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    crate::test_ui::run(&ctx, (400.0, 300.0), vec![f5()], |ui| app.shortcuts(ui.ctx()));
    assert!(app.sampler.take_refresh(), "the press refreshes");
    // Held down: the key repeats without a release in between.
    crate::test_ui::run(&ctx, (400.0, 300.0), vec![f5(), f5()], |ui| app.shortcuts(ui.ctx()));
    assert!(!app.sampler.refresh_requested(), "key repeats refresh nothing more");
    let up = egui::Event::Key { key: egui::Key::F5, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE };
    crate::test_ui::run(&ctx, (400.0, 300.0), vec![up, f5()], |ui| app.shortcuts(ui.ctx()));
    assert!(app.sampler.refresh_requested(), "the next press refreshes again");
}

#[test]
fn ctrl_n_keeps_the_text_of_an_open_run_new_task() {
    let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
    app.run_dialog = Some("notep".into());
    press(&mut app, egui::Key::N, egui::Modifiers::CTRL | egui::Modifiers::COMMAND);
    assert_eq!(app.run_dialog.as_deref(), Some("notep"));
}

#[test]
fn column_changes_on_the_processes_page_are_saved_once_the_mouse_is_up() {
    let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
    assert!(!app.process_table_unsaved(false), "nothing changed");
    crate::page_processes::set_column_shown(&mut app.settings.process_table, ProcCol::Pid, false);
    assert!(!app.process_table_unsaved(true), "not while a divider is dragged");
    assert!(app.process_table_unsaved(false));
    assert!(!app.process_table_unsaved(false), "saved once");
}

/// An add-on that notes the sequence number of each sample it gets.
struct Tap(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl crate::addons::Addon for Tap {
    fn id(&self) -> &'static str {
        "tap"
    }
    fn name(&self) -> &'static str {
        "Tap"
    }
    fn description(&self) -> &'static str {
        "Notes the samples."
    }
    fn requirements(&self) -> crate::addons::Requirements {
        Default::default()
    }
    fn consumption(&self) -> crate::addons::Consumption {
        crate::addons::Consumption { cpu: crate::addons::Declared::NONE, network: crate::addons::Declared::NONE, disk: crate::addons::Declared::NONE, when: "Never" }
    }
    fn tier(&self) -> crate::addons::Tier {
        crate::addons::Tier::Free
    }
    fn ui(&mut self, _: &mut egui::Ui, _: &mut PageContext) {}
    fn on_sample(&mut self, s: &Snapshot) {
        self.0.lock().unwrap().push(s.seq.to_string());
    }
}

#[test]
fn a_new_sample_reaches_the_addons_and_then_the_processes_page() {
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let row = |name: &str, pid| crate::sampler::ProcRow { pid, name: name.into(), ..Default::default() };
    let (mut app, tx) = TaskApp::fed(Settings::default(), Snapshot::default());
    app.addons = AddonHost::for_tests_with(vec![crate::addons::Entry::Addon(Box::new(Tap(log.clone())))], &json!({ "tap": { "enabled": true } })).0;
    tx.send(Snapshot { seq: 1, procs: vec![row("ended.exe", 31), row("stays.exe", 32)], ..Default::default() }).unwrap();
    app.pull_samples();
    tx.send(Snapshot { seq: 2, procs: vec![row("stays.exe", 32)], ..Default::default() }).unwrap();
    app.pull_samples();
    assert_eq!(*log.lock().unwrap(), ["1", "2"], "each sample reaches the add-on");
    assert_eq!(app.snap.seq, 2);
    // The page was given sample 2 after sample 1: it noticed the end.
    let names = table_names(&mut app);
    assert!(names.contains(&"ended.exe".to_string()) && names.contains(&"stays.exe".to_string()), "{names:?}");
}

const A: u32 = 4_000_000_001;
const B: u32 = 4_000_000_002;
const C: u32 = 4_000_000_003;

/// A headless app listing alpha.exe, beta.exe and gamma.exe (made-up
/// PIDs no real process has), nothing said and no refresh asked yet.
fn app_with_three_processes() -> TaskApp {
    use crate::sampler::ProcRow;
    let row = |pid, name: &str| ProcRow { pid, name: name.into(), ..Default::default() };
    let procs = vec![row(A, "alpha.exe"), row(B, "beta.exe"), row(C, "gamma.exe")];
    let app = TaskApp::headless(Settings::default(), Snapshot { procs, ..Default::default() });
    app.sampler.take_refresh();
    app
}

fn said(app: &TaskApp) -> Option<String> {
    app.message.as_ref().map(|(m, _)| m.clone())
}

fn refreshed(app: &TaskApp) -> bool {
    app.sampler.refresh_requested()
}

fn end(pid: u32, force: bool, tree: bool, name: &str) -> Action {
    Action::End { pid, force, tree, name: name.into() }
}

/// The texts the page shown draws, through the app's dispatch.
pub(super) fn page_texts(app: &mut TaskApp) -> Vec<String> {
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    crate::test_ui::texts(&crate::test_ui::run(&ctx, (1400.0, 900.0), vec![], |ui| app.draw_page(ui, &mut Vec::new())))
}

/// The process names the Processes table draws.
fn table_names(app: &mut TaskApp) -> Vec<String> {
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    app.page = Page::Core(Core::Processes);
    let out = crate::test_ui::run(&ctx, (1800.0, 900.0), vec![], |ui| app.draw_page(ui, &mut Vec::new()));
    crate::test_ui::texts(&out).into_iter().filter(|t| t.ends_with(".exe")).collect()
}

fn entry(id: &str, name: &str, enabled: bool) -> crate::system_lists::StartupRow {
    crate::system_lists::StartupRow { id: id.into(), name: name.into(), enabled, ..Default::default() }
}

/// An app on the Startup apps page, over a fake holding `rows`.
fn startup_app(rows: Vec<crate::system_lists::StartupRow>) -> (TaskApp, std::sync::Arc<crate::system_lists::fake::FakeSystem>) {
    let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
    fake.script_startup(rows);
    let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake.clone());
    app.page = Page::Core(Core::Startup);
    app.refresh_now();
    (app, fake)
}
