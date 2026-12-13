//! Going to pages: the registry's pages, the sidebar, Services, timers and
//! Startup apps, and the app's code naming no add-on.

use super::*;

#[test]
fn every_registry_id_opens_its_page() {
    let host = AddonHost::standard();
    for id in host.ids() {
        assert_eq!(Page::of(id).id(), id);
        assert_eq!(matches!(Page::of(id), Page::Addon(_)), !host.is_core(id), "{id}");
    }
}

#[test]
fn the_sidebar_lists_the_core_then_the_addons_that_are_on_under_a_heading() {
    let (host, _) = AddonHost::for_tests(&json!({ "drivers": { "enabled": false } }));
    let nav = nav_items(&host);
    let names: Vec<&str> = nav.iter().map(|n| n.name).collect();
    assert_eq!(
        names,
        [
            "Summary", "Performance", "Processes", "System Info", "App history", "Startup apps", "Users", "Services",
            "Power & Freq", "Flight Recorder", "Connections", "Installed Apps", "Disk Space", "Benchmarks", "Package Manager"
        ]
    );
    let headed: Vec<&str> = nav.iter().filter(|n| n.heading).map(|n| n.name).collect();
    assert_eq!(headed, ["Power & Freq"], "one Add-ons heading, before the first add-on");
    assert_eq!(nav[0].page, Page::Core(Core::Summary));
    assert_eq!(nav[8].page, Page::Addon("power-freq"));
}

#[test]
fn go_to_connections_opens_connections_only_while_it_is_on() {
    let ctx = egui::Context::default();
    let mut app = TaskApp::headless(Settings::default(), crate::sampler::Snapshot::default());
    app.page = Page::Core(Core::Processes);
    app.run_action(&ctx, Action::ShowProcessIn { addon: "connections", pid: 9000 });
    assert_eq!(app.page, Page::of("connections"));
    app.page = Page::Core(Core::Processes);
    app.addons.set_enabled("connections", false);
    app.run_action(&ctx, Action::ShowProcessIn { addon: "connections", pid: 9000 });
    assert_eq!(app.page, Page::Core(Core::Processes), "an add-on that is off opens nothing");
}

#[test]
fn go_to_services_opens_services_on_the_services_of_the_host() {
    let ctx = egui::Context::default();
    let info = |name: &str| crate::sampler::ServiceInfo { name: name.into(), ..Default::default() };
    let snap = crate::sampler::Snapshot { services: std::sync::Arc::new([(200, vec![info("Winmgmt"), info("Schedule")])].into_iter().collect()), ..Default::default() };
    let row = |name: &str, pid| crate::system_lists::ServiceRow { name: name.into(), pid, status: "Running".into(), ..Default::default() };
    let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
    fake.script_services(vec![row("Winmgmt", 200), row("Schedule", 200), row("Spooler", 300)]);
    let mut app = TaskApp::headless(Settings::default(), snap).on_system(fake);
    app.page = Page::Core(Core::Processes);
    app.run_action(&ctx, Action::GoToServices { pid: 200, service: None });
    assert_eq!(app.page, Page::Core(Core::Services));
    let shown = page_texts(&mut app);
    assert_eq!(shown.iter().filter(|w| *w == "Winmgmt").count(), 2, "its first service selected: in the list and its panel: {shown:?}");
    assert!(!shown.iter().any(|w| w == "Spooler"), "filtered to the services of its host: {shown:?}");
    app.run_action(&ctx, Action::GoToServices { pid: 200, service: Some("Schedule".into()) });
    let shown = page_texts(&mut app);
    assert_eq!(shown.iter().filter(|w| *w == "Schedule").count(), 2, "a service row's own service: {shown:?}");
    assert_eq!(shown.iter().filter(|w| *w == "Winmgmt").count(), 1, "no longer selected: {shown:?}");
}

#[test]
fn services_and_startup_keep_their_selection_while_another_page_is_shown() {
    let ctx = egui::Context::default();
    let row = |name: &str, pid| crate::system_lists::ServiceRow { name: name.into(), pid, status: "Running".into(), ..Default::default() };
    let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
    fake.script_services(vec![row("Winmgmt", 200), row("Spooler", 300)]);
    let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake);
    app.run_action(&ctx, Action::GoToServices { pid: 200, service: Some("Winmgmt".into()) });
    app.page = Page::Core(Core::Processes);
    page_texts(&mut app);
    app.page = Page::Core(Core::Services);
    let shown = page_texts(&mut app);
    assert_eq!(shown.iter().filter(|w| *w == "Winmgmt").count(), 2, "still selected: {shown:?}");
    assert!(!shown.iter().any(|w| w == "Spooler"), "still filtered: {shown:?}");
}

#[test]
fn go_to_services_reads_the_list_through_the_seam() {
    let row = |name: &str, pid| crate::system_lists::ServiceRow { name: name.into(), pid, status: "Running".into(), ..Default::default() };
    let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
    fake.script_services(vec![row("Winmgmt", 200), row("Spooler", 0)]);
    let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake.clone());
    app.run_action(&egui::Context::default(), Action::GoToServices { pid: 200, service: None });
    assert_eq!(app.page, Page::Core(Core::Services));
    assert_eq!(fake.service_reads(), 1);
    let shown = page_texts(&mut app);
    assert_eq!(fake.service_reads(), 1, "the page does not read it again");
    assert!(shown.iter().any(|w| w == "Winmgmt") && !shown.iter().any(|w| w == "Spooler"), "the host's services only: {shown:?}");
}

fn timer(name: &str, enabled: bool) -> crate::system_lists::ScheduledRow {
    let starts = name.replace(".timer", ".service");
    crate::system_lists::ScheduledRow { id: format!("timers|{name}"), name: name.into(), starts, enabled: Some(enabled), can_change: true, can_run: true, ..Default::default() }
}

/// An app on the Scheduled tab of Startup apps, over a fake holding `rows`.
fn scheduled_app(rows: Vec<crate::system_lists::ScheduledRow>) -> (TaskApp, std::sync::Arc<crate::system_lists::fake::FakeSystem>) {
    let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
    fake.script_scheduled(rows);
    let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake.clone());
    app.page = Page::Core(Core::Startup);
    click_page(&crate::test_ui::context(crate::theme::Mode::Dark), &mut app, "Scheduled");
    (app, fake)
}

#[test]
fn turning_a_timer_off_or_on_reports_and_the_row_shows_its_new_state() {
    let (mut app, fake) = scheduled_app(vec![timer("backup.timer", true)]);
    let ctx = egui::Context::default();
    let reads = fake.scheduled_reads();
    fake.script_scheduled(vec![timer("backup.timer", false)]);
    app.run_action(&ctx, Action::ScheduledEnable("timers|backup.timer".into(), false));
    assert_eq!(fake.scheduled_requests(), vec![("timers|backup.timer".to_string(), false)]);
    assert_eq!(said(&app).as_deref(), Some("backup.timer turned off"));
    assert_eq!(fake.scheduled_reads(), reads + 1, "the list is read again");
    assert!(page_texts(&mut app).iter().any(|w| w == "0 of 1 tasks are on"), "the reread state is shown");
    fake.script_scheduled(vec![timer("backup.timer", true)]);
    app.run_action(&ctx, Action::ScheduledEnable("timers|backup.timer".into(), true));
    assert_eq!(said(&app).as_deref(), Some("backup.timer turned on"));
    assert!(page_texts(&mut app).iter().any(|w| w == "1 of 1 tasks is on"));
}

#[test]
fn a_refused_timer_change_says_why_and_leaves_the_list_as_it_was() {
    let (mut app, fake) = scheduled_app(vec![timer("backup.timer", true)]);
    let why = "Failed to disable unit: Unit file backup.timer does not exist.";
    fake.fail_scheduled_change(why);
    fake.script_scheduled(vec![]);
    let reads = fake.scheduled_reads();
    app.run_action(&egui::Context::default(), Action::ScheduledEnable("timers|backup.timer".into(), false));
    assert_eq!(said(&app).as_deref(), Some(why));
    assert_eq!(fake.scheduled_reads(), reads, "the list is not read again");
    let shown = page_texts(&mut app);
    assert!(shown.iter().any(|w| w == "1 of 1 tasks is on") && shown.iter().any(|w| w == "backup.timer"), "{shown:?}");
}

#[test]
fn run_now_says_the_unit_started_or_why_it_did_not() {
    let (mut app, fake) = scheduled_app(vec![timer("backup.timer", true)]);
    let ctx = egui::Context::default();
    app.run_action(&ctx, Action::RunScheduled("timers|backup.timer".into()));
    assert_eq!(fake.scheduled_runs(), vec!["timers|backup.timer".to_string()]);
    assert_eq!(said(&app).as_deref(), Some("Started backup.service"));
    let why = "Job for backup.service failed because the control process exited with error code.";
    fake.fail_scheduled_run(why);
    app.run_action(&ctx, Action::RunScheduled("timers|backup.timer".into()));
    assert_eq!(said(&app).as_deref(), Some(why));
}

#[test]
fn run_now_of_a_task_that_names_nothing_it_starts_says_the_task_started() {
    let row = crate::system_lists::ScheduledRow { starts: String::new(), ..timer("backup.timer", true) };
    let (mut app, _fake) = scheduled_app(vec![row]);
    app.run_action(&egui::Context::default(), Action::RunScheduled("timers|backup.timer".into()));
    assert_eq!(said(&app).as_deref(), Some("Started backup.timer"));
}

#[test]
fn a_change_or_run_of_a_timer_that_left_the_list_runs_nothing() {
    let (mut app, fake) = scheduled_app(vec![timer("backup.timer", true)]);
    let ctx = egui::Context::default();
    app.run_action(&ctx, Action::ScheduledEnable("timers|gone.timer".into(), false));
    assert_eq!(said(&app).as_deref(), Some(crate::i18n::t(crate::scheduled_tasks::GONE)));
    app.run_action(&ctx, Action::RunScheduled("timers|gone.timer".into()));
    assert_eq!(said(&app).as_deref(), Some(crate::i18n::t(crate::scheduled_tasks::GONE)));
    assert!(fake.scheduled_requests().is_empty() && fake.scheduled_runs().is_empty());
}

#[test]
fn a_startup_toggle_reports_and_rereads() {
    let (mut app, fake) = startup_app(vec![entry("run|Steam", "Steam", true)]);
    let ctx = egui::Context::default();
    let reads = fake.startup_reads();
    fake.script_startup(vec![entry("run|Steam", "Steam", false)]);
    app.run_action(&ctx, Action::Startup("run|Steam".into(), false));
    assert_eq!(fake.startup_requests(), vec![("run|Steam".to_string(), false)]);
    assert_eq!(said(&app).as_deref(), Some("Steam disabled"));
    assert_eq!(fake.startup_reads(), reads + 1, "the list is read again");
    assert!(page_texts(&mut app).iter().any(|w| w == "0 of 1 startup apps are enabled"), "the reread state is kept");
    app.run_action(&ctx, Action::Startup("run|Steam".into(), true));
    assert_eq!(said(&app).as_deref(), Some("Steam enabled"));
}

#[test]
fn a_refused_startup_toggle_says_the_error_and_rereads() {
    let (mut app, fake) = startup_app(vec![entry("run|Steam", "Steam", true)]);
    fake.fail_startup_toggle("Access denied. Run the app as administrator to change this entry.");
    let reads = fake.startup_reads();
    app.run_action(&egui::Context::default(), Action::Startup("run|Steam".into(), false));
    assert_eq!(said(&app).as_deref(), Some("Access denied. Run the app as administrator to change this entry."));
    assert_eq!(fake.startup_reads(), reads + 1);
}

#[test]
fn a_startup_toggle_targets_the_chosen_entry_after_the_list_changed() {
    let (mut app, fake) = startup_app(vec![entry("run|Alpha", "Alpha", true), entry("run|Beta", "Beta", true)]);
    // Between the click and the action the list is read again and a new
    // entry sorts in front: Beta moves from index 1 to index 2.
    fake.script_startup(vec![entry("run|Aardvark", "Aardvark", true), entry("run|Alpha", "Alpha", true), entry("run|Beta", "Beta", true)]);
    app.refresh_now();
    app.run_action(&egui::Context::default(), Action::Startup("run|Beta".into(), false));
    assert_eq!(fake.startup_requests(), vec![("run|Beta".to_string(), false)]);
    assert_eq!(said(&app).as_deref(), Some("Beta disabled"));
}

#[test]
fn a_startup_toggle_of_an_entry_that_left_the_list_changes_nothing() {
    let (mut app, fake) = startup_app(vec![entry("run|Steam", "Steam", true)]);
    fake.script_startup(vec![]);
    app.refresh_now();
    let reads = fake.startup_reads();
    app.run_action(&egui::Context::default(), Action::Startup("run|Steam".into(), false));
    assert!(fake.startup_requests().is_empty(), "no entry is toggled");
    assert_eq!(said(&app).as_deref(), Some("That startup app is no longer in the list"));
    assert_eq!(fake.startup_reads(), reads + 1, "the list is read again");
}

#[test]
fn the_sidebar_reads_the_startup_list_through_the_seam() {
    let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
    fake.script_startup(vec![entry("run|Steam", "Steam", true)]);
    let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake.clone());
    app.refresh_now();
    assert_eq!(fake.startup_reads(), 0, "refresh on another page reads no startup list");
    app.page = Page::Core(Core::Startup);
    app.refresh_now();
    assert_eq!(fake.startup_reads(), 1);
    assert!(page_texts(&mut app).iter().any(|w| w == "1 of 1 startup apps is enabled"), "the list is the one read");
}

#[test]
fn a_service_control_reports_and_rereads_through_the_seam() {
    let ctx = egui::Context::default();
    for (what, said_text) in [("start", "Started Spooler"), ("stop", "Stopped Spooler"), ("restart", "Restarted Spooler")] {
        let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
        let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake.clone());
        app.run_action(&ctx, Action::Service("Spooler".into(), what));
        assert_eq!(fake.service_requests(), vec![("Spooler".to_string(), what.to_string())]);
        assert_eq!(said(&app).as_deref(), Some(said_text));
        assert_eq!(fake.service_reads(), 1, "{what} rereads the list");
    }
}

#[test]
fn a_service_control_carries_the_manager_and_scope_and_says_what_changed_at_boot() {
    let ctx = egui::Context::default();
    let key = crate::system_lists::ServiceKey { name: "sync.service".into(), source: "systemd".into(), scope: "User".into() };
    for (what, said_text) in [("enable", "sync.service will start at boot"), ("disable", "sync.service will not start at boot")] {
        let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
        let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake.clone());
        app.run_action(&ctx, Action::Service(key.clone(), what));
        assert_eq!(fake.service_targets(), vec![key.clone()], "the seam gets the whole key, not the name");
        assert_eq!(said(&app).as_deref(), Some(said_text));
        assert_eq!(fake.service_reads(), 1);
    }
}

#[test]
fn a_failed_service_control_says_the_error_and_still_rereads() {
    let reason = "Access denied for \"Spooler\". Run the app as administrator to change services.";
    let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
    fake.fail_service_control(reason);
    let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake.clone());
    app.run_action(&egui::Context::default(), Action::Service("Spooler".into(), "stop"));
    assert_eq!(fake.service_requests().len(), 1);
    assert_eq!(said(&app).as_deref(), Some(reason));
    assert_eq!(fake.service_reads(), 1);
}

/// The app's own code: app.rs and the files it is split into.
const APP_SOURCES: [(&str, &str); 6] = [
    ("app.rs", include_str!("../../app.rs")),
    ("app/actions.rs", include_str!("../actions.rs")),
    ("app/chrome.rs", include_str!("../chrome.rs")),
    ("app/dialogs.rs", include_str!("../dialogs.rs")),
    ("app/setup.rs", include_str!("../setup.rs")),
    ("app/state.rs", include_str!("../state.rs")),
];

#[test]
fn the_app_names_no_addon() {
    let sources = APP_SOURCES.into_iter().chain([
        ("page_settings.rs", include_str!("../../page_settings.rs")),
        ("platform.rs", include_str!("../../platform.rs")),
        ("widgets.rs", include_str!("../../widgets.rs")),
        ("settings.rs", include_str!("../../settings.rs")),
        ("process_view.rs", include_str!("../../process_view.rs")),
        ("inspector.rs", include_str!("../../inspector.rs")),
        ("wait_chain.rs", include_str!("../../wait_chain.rs")),
        ("file_activity.rs", include_str!("../../file_activity.rs")),
        ("list_pages.rs", include_str!("../../list_pages.rs")),
        ("page_perf.rs", include_str!("../../page_perf.rs")),
        ("summary_view.rs", include_str!("../../summary_view.rs")),
        ("summary_tiles.rs", include_str!("../../summary_tiles.rs")),
    ]);
    let host = AddonHost::standard();
    for (file, src) in sources {
        let code = crate::test_ui::non_test_code(src);
        for (addon, _) in host.addons() {
            for word in [addon.id(), addon.name()] {
                assert!(!code.contains(word), "{file} names the {} add-on ({word})", addon.name());
            }
        }
    }
}

#[test]
fn the_registry_is_the_only_list_of_core_ids_and_names() {
    let host = AddonHost::standard();
    for (file, src) in APP_SOURCES {
        let code = crate::test_ui::non_test_code(src);
        for (entry, _) in host.entries().filter(|(e, _)| host.is_core(e.id())) {
            assert!(!code.contains(&format!("\"{}\"", entry.id())), "{file} repeats the core id {}", entry.id());
            assert!(!code.contains(&format!("\"{}\"", entry.name())), "{file} repeats the core name {}", entry.name());
        }
    }
}

#[test]
fn a_new_addon_needs_only_its_module_and_a_registry_line() {
    let (host, _) = AddonHost::for_tests_with(test_registry(), &json!({}));
    let nav = nav_items(&host);
    let fake = nav.last().expect("in the sidebar");
    assert_eq!((fake.name, fake.page, fake.heading), ("Fake", Page::Addon("fake"), false));
    let page = match host.landing(Some("Fake"), "Last used", "summary") {
        Landing::Page(id) => Page::of(id),
        other => panic!("{other:?}"),
    };
    assert_eq!(page, Page::Addon("fake"), "--page opens it");
    assert_eq!(page_name(&host, page), "Fake", "its page title");
}
