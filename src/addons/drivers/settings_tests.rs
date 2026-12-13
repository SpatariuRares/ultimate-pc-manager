//! The Drivers add-on's settings, requirements and Summary tile tests.

use super::page::Scope;
use super::*;
use crate::addons::until;
use crate::platform::Launch;

/// The add-on over a fake adapter, and the fake.
fn faked() -> (Drivers, Arc<fake::FakeAdapter>) {
    let fake = Arc::new(fake::FakeAdapter::default());
    (Drivers::with_adapter(fake.clone()), fake)
}

/// How many update searches the adapter was asked for.
fn searches(fake: &fake::FakeAdapter) -> usize {
    fake.actions.asked().iter().filter(|a| **a == fake::Asked::SearchUpdates).count()
}

/// The add-on over an adapter fake offering only `offered`.
fn offering(offered: action::Offered) -> Drivers {
    Drivers::with_adapter(Arc::new(fake::FakeAdapter::offering(offered)))
}

#[test]
fn without_the_update_search_opening_the_page_never_searches() {
    let (ctx, _) = AddonContext::recording();
    let fake = Arc::new(fake::FakeAdapter::offering(action::Offered { search_updates: false, ..action::Offered::ALL }));
    let mut addon = Drivers::with_adapter(fake.clone());
    addon.load_settings(&serde_json::json!({ "checkOnOpen": true }));
    addon.start(&ctx);
    addon.page().unwrap().opened();
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(searches(&fake), 0);
}

/// Every text the add-on's Settings section draws.
fn settings_texts(addon: &mut Drivers) -> String {
    fn texts(shape: &egui::Shape, out: &mut String) {
        match shape {
            egui::Shape::Text(t) => {
                out.push_str(t.galley.text());
                out.push('\n');
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
            _ => {}
        }
    }
    let (settings, sample) = (crate::settings::Settings::default(), crate::sampler::Snapshot::default());
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let output = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| addon.settings_section(ui, &mut PageContext::new(&settings, &sample)));
    });
    let mut text = String::new();
    output.shapes.iter().for_each(|s| texts(&s.shape, &mut text));
    text
}

#[test]
fn the_update_settings_show_only_when_the_update_search_is_offered() {
    let (on_open, tile) = (crate::i18n::t(system::WORDS.updates.check_on_open), "Show a tile on Summary");
    let (ctx, _) = AddonContext::recording();
    let mut offered = offering(action::Offered::ALL);
    let shown = settings_texts(&mut offered);
    assert!(shown.contains(on_open) && shown.contains(tile), "{shown}");
    offered.start(&ctx);
    let shown = settings_texts(&mut offered);
    assert!(shown.contains(on_open) && shown.contains(tile), "with the page too: {shown}");

    for mut addon in [offering(action::Offered { search_updates: false, ..action::Offered::ALL }), offering(action::Offered::NONE)] {
        let shown = settings_texts(&mut addon);
        assert!(!shown.contains(on_open) && !shown.contains(tile), "{shown}");
        assert!(shown.contains("Suggest checking the maker's site"), "the other settings stay: {shown}");
        addon.start(&ctx);
        let shown = settings_texts(&mut addon);
        assert!(!shown.contains(on_open) && !shown.contains(tile), "with the page too: {shown}");
    }
}

#[test]
fn the_side_panel_shows_the_programs_it_runs_on_this_system_before_turning_it_on() {
    let (host, _) = crate::addons::AddonHost::for_tests(&serde_json::json!({ "drivers": { "enabled": false } }));
    let d = crate::addons::overview::Overview::of(&host, Some("drivers")).detail.unwrap();
    let shown: Vec<String> = requirements().programs.iter().map(|p| format!("Runs {p}")).collect();
    assert!(d.requirements.ends_with(&shown), "shown before turning it on: {:?}", d.requirements);
}

#[test]
fn every_tab_and_kernel_scope_comes_back_after_turning_it_off_and_on() {
    use super::page::Scope::*;
    let (ctx, _) = AddonContext::recording();
    for (scope, name) in [(Hardware, "hardware"), (Builtin, "builtin"), (Problems, "problems"), (Kernel, "kernel"), (Store, "store"), (Filters, "filters")] {
        let mut addon = Drivers::default();
        addon.start(&ctx);
        addon.page().unwrap().drv_ui.scope = scope;
        addon.stop();
        let saved = addon.settings();
        assert_eq!(saved.get("scope").and_then(|s| s.as_str()).unwrap_or("hardware"), name, "saved by name");
        let mut next_run = Drivers::default();
        next_run.load_settings(&saved);
        next_run.start(&ctx);
        assert!(next_run.page().unwrap().drv_ui.scope == scope, "{name} comes back");
    }
    for scope in KernelScope::SHOWN {
        let mut addon = Drivers::default();
        addon.start(&ctx);
        let ui = &mut addon.page().unwrap().drv_ui;
        ui.scope = Kernel;
        ui.kernel_filter = scope;
        addon.stop();
        let saved = addon.settings();
        let mut next_run = Drivers::default();
        next_run.load_settings(&saved);
        next_run.start(&ctx);
        assert!(next_run.page().unwrap().drv_ui.kernel_filter == scope, "{} comes back: {saved}", scope.name());
    }
}

#[test]
fn every_new_option_is_saved_together_and_restored_once_on_again() {
    let (ctx, _) = AddonContext::recording();
    let mut addon = Drivers::default();
    addon.load_settings(&serde_json::json!({ "virusTotal": true }));
    addon.start(&ctx);
    let page = addon.page().unwrap();
    page.drv_ui.scope = Scope::Store;
    page.restore_point = false;
    page.virustotal_consent = true;
    addon.stop();
    let saved = addon.settings();
    assert_eq!(saved, serde_json::json!({ "scope": "store", "restorePoint": false, "virusTotal": true, "virusTotalConsent": true }));
    let mut next_run = Drivers::default();
    next_run.load_settings(&saved);
    next_run.start(&ctx);
    let page = next_run.page().unwrap();
    assert!(page.drv_ui.scope == Scope::Store && !page.restore_point && page.virustotal && page.virustotal_consent);
}

#[test]
fn the_tab_kernel_filter_and_show_disconnected_come_back_after_turning_it_off_and_on() {
    let (ctx, _) = AddonContext::recording();
    let mut addon = Drivers::default();
    addon.load_settings(&serde_json::Value::Null);
    addon.start(&ctx);
    assert_eq!(addon.settings(), serde_json::Value::Null, "nothing chosen, nothing saved");
    let ui = &mut addon.page().unwrap().drv_ui;
    ui.scope = Scope::Kernel;
    ui.kernel_filter = KernelScope::ThirdParty;
    ui.show_disconnected = true;
    addon.stop();
    let saved = addon.settings();
    assert_eq!(saved, serde_json::json!({ "scope": "kernel", "kernelFilter": "third-party", "showDisconnected": true }), "saved under its id while off");
    addon.start(&ctx);
    let ui = &addon.page().unwrap().drv_ui;
    assert!((ui.scope, ui.kernel_filter, ui.show_disconnected) == (Scope::Kernel, KernelScope::ThirdParty, true), "back once on again");

    let mut next_run = Drivers::default();
    next_run.load_settings(&serde_json::json!({ "scope": "builtin", "fromANewerVersion": 1 }));
    next_run.start(&ctx);
    assert!(next_run.page().unwrap().drv_ui.scope == Scope::Builtin, "read from the saved settings");
    assert_eq!(next_run.settings()["fromANewerVersion"], 1, "fields it does not know are kept");
}

#[test]
fn the_problems_scope_is_saved_and_comes_back() {
    let (ctx, _) = AddonContext::recording();
    let mut addon = Drivers::default();
    addon.load_settings(&serde_json::Value::Null);
    addon.start(&ctx);
    addon.page().unwrap().drv_ui.scope = Scope::Problems;
    addon.stop();
    assert_eq!(addon.settings()["scope"], "problems");
    let mut next_run = Drivers::default();
    next_run.load_settings(&addon.settings());
    next_run.start(&ctx);
    assert!(next_run.page().unwrap().drv_ui.scope == Scope::Problems);
}

#[test]
fn a_kernel_filter_saved_as_a_number_by_an_older_version_is_still_read() {
    let (ctx, _) = AddonContext::recording();
    let mut addon = Drivers::default();
    addon.load_settings(&serde_json::json!({ "scope": "kernel", "kernelFilter": 4 }));
    addon.start(&ctx);
    assert!(addon.page().unwrap().drv_ui.kernel_filter == KernelScope::FileSystem);
    assert_eq!(addon.settings()["kernelFilter"], "file-system", "saved again by name");
}

#[test]
fn checking_windows_update_when_the_page_opens_is_off_by_default() {
    let (ctx, _) = AddonContext::recording();
    let (mut addon, fake) = faked();
    addon.start(&ctx);
    addon.page().unwrap().opened();
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(searches(&fake), 0, "only the list is read");

    let (mut addon, fake) = faked();
    addon.load_settings(&serde_json::json!({ "checkOnOpen": true }));
    addon.start(&ctx);
    addon.page().unwrap().opened();
    addon.page().unwrap().opened();
    until("a search is asked", || searches(&fake) == 1);
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(searches(&fake), 1, "once, the first time the page opens");
    assert_eq!(addon.settings(), serde_json::json!({ "checkOnOpen": true }));
}

#[test]
fn the_maker_threshold_is_three_years_by_default_and_saved_when_changed() {
    let (ctx, _) = AddonContext::recording();
    let mut addon = Drivers::default();
    addon.start(&ctx);
    assert_eq!(addon.page().unwrap().old_years, 3);
    addon.load_settings(&serde_json::json!({ "makerYears": 5 }));
    assert_eq!(addon.page().unwrap().old_years, 5, "applied to the open page");
    assert_eq!(addon.settings(), serde_json::json!({ "makerYears": 5 }));
    addon.load_settings(&serde_json::json!({ "makerYears": 0 }));
    assert_eq!(addon.page().unwrap().old_years, 1, "at least one year");
}

#[test]
fn the_restore_point_option_is_on_by_default_and_remembered_when_turned_off() {
    let (ctx, _) = AddonContext::recording();
    let mut addon = Drivers::default();
    addon.start(&ctx);
    assert!(addon.page().unwrap().restore_point, "on by default");
    assert_eq!(addon.settings(), serde_json::Value::Null, "the default is not saved");
    addon.page().unwrap().restore_point = false;
    assert_eq!(addon.settings(), serde_json::json!({ "restorePoint": false }));
    addon.stop();
    addon.start(&ctx);
    assert!(!addon.page().unwrap().restore_point, "the choice comes back");
}

#[test]
fn the_summary_tile_shows_only_after_a_check_by_hand_and_only_when_turned_on() {
    let (ctx, runner) = AddonContext::recording();
    let mut addon = Drivers::default();
    assert_eq!(addon.summary_lines(), None, "off: no tile");
    addon.load_settings(&serde_json::json!({ "summaryTile": true }));
    addon.start(&ctx);
    assert_eq!(addon.summary_lines(), None, "no check yet, and none is started for the tile");
    assert!(runner.launches().is_empty());

    let h = addon.page().unwrap().drv.clone();
    let mut st = h.lock();
    st.updates = Some(vec![engine::DriverUpdate::default()].into());
    st.checked_at = "09:00".into();
    drop(st);
    assert_eq!(addon.summary_lines(), None, "a check made when the page opened does not count");
    h.lock().hand_check = Some(engine::HandCheck { newer: 2, at: "14:03".into() });
    assert_eq!(addon.summary_lines(), Some(vec!["2 newer drivers".to_string(), "Last checked at 14:03".to_string()]));
    h.lock().hand_check = Some(engine::HandCheck { newer: 1, at: "14:05".into() });
    assert_eq!(addon.summary_lines().unwrap()[0], "1 newer driver");

    addon.load_settings(&serde_json::Value::Null);
    assert_eq!(addon.summary_lines(), None, "the tile is off by default");
}

#[test]
fn the_summary_tile_counts_the_newer_drivers_a_search_by_hand_found() {
    let (ctx, _) = AddonContext::recording();
    let (mut addon, fake) = faked();
    addon.load_settings(&serde_json::json!({ "summaryTile": true }));
    addon.start(&ctx);
    let h = addon.page().unwrap().drv.clone();
    until("the list is read", || !h.lock().listing);
    let found = |id: &str| engine::DriverUpdate { id: id.into(), ..Default::default() };
    fake.actions.answer_search(action::Search::Found(vec![found("u1"), found("u2")]));
    h.check_updates_on_open();
    until("the search ends", || h.lock().updates.is_some() && h.lock().busy.is_none());
    assert_eq!(addon.summary_lines(), None, "a search the page started does not count");

    h.check_updates();
    until("the search by hand ends", || h.lock().hand_check.is_some());
    assert_eq!(addon.summary_lines().unwrap()[0], "2 newer drivers");

    fake.actions.answer_search(action::Search::Failed("offline".into()));
    h.check_updates();
    until("the failure is told", || h.lock().message.is_some());
    assert_eq!(addon.summary_lines().unwrap()[0], "2 newer drivers", "a failed search keeps the last count");

    fake.actions.answer_search(action::Search::Found(Vec::new()));
    h.check_updates();
    until("the empty search ends", || h.lock().hand_check.as_ref().is_some_and(|c| c.newer == 0));
    assert_eq!(addon.summary_lines().unwrap()[0], "0 newer drivers");
}

fn on(ctx: &AddonContext) -> Drivers {
    let mut addon = Drivers::with_no_drivers();
    addon.start(ctx);
    addon
}

fn hub(addon: &mut Drivers) -> Hub {
    addon.page().unwrap().drv.clone()
}

/// A file holding "abc" and its SHA-256.
const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn abc_file(name: &str) -> String {
    let path = std::env::temp_dir().join(format!("upcm-t34-{}-{name}", std::process::id()));
    std::fs::write(&path, b"abc").unwrap();
    path.to_string_lossy().to_string()
}

/// Hashes the file for `purpose` and lets the page act on the result.
fn hashed(addon: &mut Drivers, path: &str, purpose: engine::HashFor) -> Vec<Action> {
    let page = addon.page().unwrap();
    page.drv.hash_file(path.to_string(), purpose);
    until("the file is hashed", || page.drv.lock().hashed.is_some());
    let mut actions = Vec::new();
    page.settle_hash(&mut actions);
    actions
}

#[test]
fn virustotal_url_is_built_only_from_a_valid_hash() {
    assert_eq!(engine::virustotal_url(ABC).as_deref(), Some(&format!("https://www.virustotal.com/gui/file/{ABC}")[..]));
    assert_eq!(engine::virustotal_url(&ABC.to_uppercase()).as_deref(), Some(&format!("https://www.virustotal.com/gui/file/{ABC}")[..]));
    assert_eq!(engine::virustotal_url("abc"), None);
    assert_eq!(engine::virustotal_url(&format!("{}/x", &ABC[..60])), None);
}

#[test]
fn copy_sha256_copies_the_hash_of_the_file() {
    let (ctx, runner) = AddonContext::recording();
    let mut addon = on(&ctx);
    let actions = hashed(&mut addon, &abc_file("copy"), engine::HashFor::Copy);
    assert!(actions.contains(&Action::Copy(ABC.into())), "{actions:?}");
    assert!(runner.launches().is_empty(), "nothing is opened or sent");
}

#[test]
fn a_lookup_with_the_option_off_opens_nothing() {
    let (ctx, runner) = AddonContext::recording();
    let mut addon = on(&ctx);
    hashed(&mut addon, &abc_file("off"), engine::HashFor::VirusTotal);
    assert!(addon.page().unwrap().drv_ui.confirm_virustotal.is_none(), "no consent is asked either");
    assert!(runner.launches().is_empty());
}

#[test]
fn the_first_lookup_asks_and_opens_only_after_consent() {
    let (ctx, runner) = AddonContext::recording();
    let mut addon = on(&ctx);
    addon.load_settings(&serde_json::json!({ "virusTotal": true }));
    hashed(&mut addon, &abc_file("first"), engine::HashFor::VirusTotal);
    assert_eq!(addon.page().unwrap().drv_ui.confirm_virustotal.as_deref(), Some(ABC), "asked first");
    assert!(runner.launches().is_empty(), "nothing is opened before the user agrees");
}

#[test]
fn a_declined_consent_opens_nothing_and_is_not_remembered() {
    let (ctx, runner) = AddonContext::recording();
    let mut addon = on(&ctx);
    addon.load_settings(&serde_json::json!({ "virusTotal": true }));
    hashed(&mut addon, &abc_file("declined"), engine::HashFor::VirusTotal);
    addon.page().unwrap().drv_ui.confirm_virustotal = None; // Cancel
    assert!(runner.launches().is_empty());
    assert!(addon.settings().get("virusTotalConsent").is_none());
}

#[test]
fn after_consent_the_lookup_opens_the_page_of_the_hash_and_remembers_it() {
    let (ctx, runner) = AddonContext::recording();
    let mut addon = on(&ctx);
    addon.load_settings(&serde_json::json!({ "virusTotal": true }));
    hashed(&mut addon, &abc_file("agreed"), engine::HashFor::VirusTotal);
    let page = addon.page().unwrap();
    let sha = page.drv_ui.confirm_virustotal.take().unwrap();
    page.virustotal_consent = true; // Send SHA-256
    page.look_up_on_virustotal(sha);
    let url = format!("https://www.virustotal.com/gui/file/{ABC}");
    assert_eq!(runner.launches(), vec![Launch::Open(url.clone())]);
    assert_eq!(addon.settings()["virusTotalConsent"], true);

    // Asked once: the next lookup opens at once.
    hashed(&mut addon, &abc_file("again"), engine::HashFor::VirusTotal);
    assert_eq!(runner.launches(), vec![Launch::Open(url.clone()), Launch::Open(url)]);
}

#[test]
fn the_option_and_the_consent_are_saved_and_restored() {
    let mut addon = Drivers::with_no_drivers();
    assert_eq!(addon.settings(), serde_json::Value::Null, "off by default, nothing saved");
    addon.load_settings(&serde_json::json!({ "virusTotal": true, "virusTotalConsent": true }));
    let saved = addon.settings();
    assert_eq!((saved["virusTotal"].clone(), saved["virusTotalConsent"].clone()), (true.into(), true.into()));
    let (ctx, _) = AddonContext::recording();
    let mut again = Drivers::with_no_drivers();
    again.load_settings(&saved);
    again.start(&ctx);
    let page = again.page().unwrap();
    assert!(page.virustotal && page.virustotal_consent);
}

#[test]
fn hashing_after_the_add_on_was_turned_off_publishes_nothing() {
    let (ctx, _) = AddonContext::recording();
    let mut addon = on(&ctx);
    let h = hub(&mut addon);
    addon.stop();
    h.hash_file(abc_file("stopped"), engine::HashFor::Copy);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(h.lock().hashed.is_none());
}
