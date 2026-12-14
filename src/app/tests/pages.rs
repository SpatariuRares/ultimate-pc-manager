//! The pages the app draws: the Processes table, scrolling, Settings, the core
//! pages, the AI clients switch and Performance.

use super::*;

#[test]
fn pausing_stops_new_snapshots_from_changing_the_table() {
    let one = |pid, name: &str| Snapshot { procs: vec![crate::sampler::ProcRow { pid, name: name.into(), ..Default::default() }], ..Default::default() };
    // Exited processes are not kept, so the table holds the last sample only.
    let mut settings = Settings::default();
    settings.show_exited = false;
    let (mut app, feed) = TaskApp::fed(settings, one(1, "before.exe"));
    app.settings.speed = SPEEDS.iter().position(|s| s.1 == 0).expect("a Paused speed");
    feed.send(one(2, "late.exe")).expect("sent");
    app.pull_samples();
    assert_eq!(table_names(&mut app), ["before.exe"], "paused, the table stays");
    feed.send(Snapshot { forced: true, ..one(3, "refreshed.exe") }).expect("sent");
    app.pull_samples();
    assert_eq!(table_names(&mut app), ["refreshed.exe"], "Refresh still reads while paused");
    app.settings.speed = Settings::default().speed;
    feed.send(one(4, "running.exe")).expect("sent");
    app.pull_samples();
    assert_eq!(table_names(&mut app), ["running.exe"], "running again, samples reach the table");
}

/// Where the text `label` is drawn, the first time.
fn text_top(out: &egui::FullOutput, label: &str) -> Option<f32> {
    crate::test_ui::flat_shapes(out).iter().find_map(|s| match s {
        egui::Shape::Text(g) if g.galley.text().trim() == label => Some(g.visual_bounding_rect().top()),
        _ => None,
    })
}

#[test]
fn a_page_taller_than_the_window_scrolls_as_a_whole_header_included() {
    for (core, title) in [(Core::Startup, "Startup apps"), (Core::Services, "Services"), (Core::AppHistory, "App history"), (Core::Users, "Users")] {
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        app.page = Page::Core(core);
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut draw = |events| crate::test_ui::run(&ctx, (1300.0, 260.0), events, |ui| app.draw_page(ui, &mut Vec::new()));
        let before = text_top(&draw(vec![]), title).unwrap_or_else(|| panic!("{title} drawn"));
        let over = egui::pos2(650.0, 130.0);
        let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -2000.0), modifiers: Default::default() };
        draw(vec![egui::Event::PointerMoved(over), wheel]);
        let mut after = Some(before);
        for _ in 0..30 {
            after = text_top(&draw(vec![]), title);
        }
        assert!(after.is_none_or(|y| y < before - 50.0), "{title}: the header scrolls away ({before} -> {after:?})");
    }
}

#[test]
fn settings_is_drawn_for_its_page() {
    let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
    app.page = Page::Core(Core::Settings);
    let words = page_texts(&mut app);
    for w in ["Settings", "Real-time update speed", "Add-ons"] {
        assert!(words.iter().any(|x| x == w), "{w:?} in {words:?}");
    }
}

#[test]
fn settings_changed_by_a_page_reach_the_sampler() {
    let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
    let paused = SPEEDS.len() - 1;
    let mut new = Settings::default();
    new.speed = paused;
    app.adopt_settings(new);
    assert_eq!(app.settings.speed, paused);
    assert_eq!(app.sampler.interval_ms(), 0, "Paused stops the sampler");
    let mut normal = Settings::default();
    normal.speed = 1;
    app.adopt_settings(normal);
    assert_eq!(app.sampler.interval_ms(), SPEEDS[1].1);
}

#[test]
fn system_info_opens_the_report_and_returns_to_the_machine_details() {
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
    app.page = Page::Core(Core::SystemInfo);
    click_page(&ctx, &mut app, "Generate report");
    let report = crate::test_ui::texts(&page_frame(&ctx, &mut app, vec![]));
    for label in ["What goes in", "Remove personal data", "Preview", "Save report…", "Copy"] {
        assert!(report.iter().any(|w| w == label), "missing {label}");
    }
    click_page(&ctx, &mut app, "Back to System Info");
    assert!(page_texts(&mut app).iter().any(|w| w == "Architecture"));
    app.addons.set_enabled("system-report", false);
    assert!(!page_texts(&mut app).iter().any(|w| w == "Generate report"));
}

#[test]
fn system_info_is_drawn_for_its_page_under_the_standard_header() {
    let snap = Snapshot { cpu_per_core: vec![0.0; 4], ..Default::default() };
    let mut app = TaskApp::headless(Settings::default(), snap);
    app.page = Page::Core(Core::SystemInfo);
    let texts = page_texts(&mut app);
    assert!(texts.iter().any(|t| t == "System Info"), "its title: {texts:?}");
    assert!(texts.iter().any(|t| t == "Architecture"), "its bands: {texts:?}");
    assert!(texts.iter().any(|t| t.trim() == "Refresh"), "the header's Refresh: {texts:?}");
}

#[test]
fn summary_is_drawn_for_its_page_under_the_standard_header_and_follows_each_new_sample() {
    let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
    app.page = Page::Core(Core::Summary);
    feed.send(Snapshot { seq: 1, cpu_total: 42.0, ..Default::default() }).expect("sent");
    app.pull_samples();
    let texts = page_texts(&mut app);
    assert!(texts.iter().any(|t| t == "Summary"), "its title: {texts:?}");
    assert!(texts.iter().any(|t| t == "42%"), "the new sample is on its cards: {texts:?}");
    assert!(texts.iter().any(|t| t.trim() == "Refresh"), "the header's Refresh: {texts:?}");
}

#[test]
fn users_is_drawn_for_its_page_from_the_latest_snapshot() {
    let mut app = app_with_three_processes();
    app.page = Page::Core(Core::Users);
    let texts = page_texts(&mut app);
    assert!(texts.iter().any(|t| t == "Users"), "its title: {texts:?}");
    assert!(texts.iter().any(|t| t == "Only System is running processes"), "its band: {texts:?}");
}

#[test]
fn refresh_on_a_moved_page_still_asks_the_sampler_for_a_sample() {
    for core in [Core::SystemInfo, Core::Users, Core::Performance, Core::Services, Core::Startup, Core::AppHistory] {
        let mut app = app_with_three_processes();
        app.page = Page::Core(core);
        app.refresh_now();
        assert!(refreshed(&app), "{core:?}");
    }
}

#[test]
fn f5_on_services_rereads_the_list() {
    let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
    let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake.clone());
    app.page = Page::Core(Core::Services);
    page_texts(&mut app);
    app.refresh_now();
    assert_eq!(fake.service_reads(), 2);
}

#[test]
fn f5_on_startup_rereads_the_list() {
    let (mut app, fake) = startup_app(vec![entry("a", "Steam", true)]);
    page_texts(&mut app);
    fake.script_startup(vec![entry("a", "Steam", true), entry("b", "Discord", true)]);
    app.refresh_now();
    assert_eq!(fake.startup_reads(), 2);
    let shown = page_texts(&mut app);
    assert!(shown.iter().any(|w| w == "2 of 2 startup apps are enabled"), "{shown:?}");
}

#[test]
fn app_history_counts_from_the_second_sample_and_not_while_paused() {
    let busy = |name: &str, forced| {
        let p = crate::sampler::ProcRow { name: name.into(), cpu: 100.0, disk_read: 50e6, ..Default::default() };
        Snapshot { procs: vec![p], cpu_per_core: vec![0.0; 2], forced, ..Default::default() }
    };
    let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
    app.page = Page::Core(Core::AppHistory);
    feed.send(busy("first.exe", false)).expect("sent");
    app.pull_samples();
    assert!(!page_texts(&mut app).iter().any(|w| w == "first.exe"), "the first sample counts nothing");
    std::thread::sleep(std::time::Duration::from_millis(60));
    feed.send(busy("first.exe", false)).expect("sent");
    app.pull_samples();
    assert!(page_texts(&mut app).iter().any(|w| w == "first.exe"), "the next one counts the time since it");
    app.settings.speed = SPEEDS.iter().position(|s| s.1 == 0).expect("a Paused speed");
    std::thread::sleep(std::time::Duration::from_millis(60));
    feed.send(busy("late.exe", false)).expect("sent");
    app.pull_samples();
    assert!(!page_texts(&mut app).iter().any(|w| w == "late.exe"), "paused, nothing is counted");
}

#[test]
fn the_latest_snapshot_is_read_on_another_thread_after_each_sample() {
    let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
    let latest = app.latest_snapshot();
    feed.send(Snapshot { seq: 7, ..Default::default() }).expect("sent");
    app.pull_samples();
    let seq = std::thread::spawn(move || latest.get().seq).join().expect("reader thread");
    assert_eq!(seq, 7);
}

#[test]
fn the_ai_clients_switch_answers_from_the_snapshot_the_pages_show_while_on() {
    use crate::mcp::endpoint::{connect, test_address, Switch};
    use std::io::{BufRead, Write};
    let address = test_address();
    let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
    app.mcp = Switch::new(Some(address.clone()));
    app.adopt_settings(app.settings.clone());
    assert!(connect(&address).is_err(), "off by default: nothing listens");
    let mut on = app.settings.clone();
    on.answer_ai_clients = true;
    app.adopt_settings(on);
    feed.send(Snapshot { seq: 1, mem_total: 8 << 30, mem_used: 2 << 30, ..Default::default() }).expect("sent");
    app.pull_samples();
    let mut link = connect(&address).expect("on: the app answers");
    writeln!(link.writer, r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"system_summary"}}}}"#).unwrap();
    link.writer.flush().unwrap();
    let mut line = String::new();
    std::io::BufReader::new(link.reader).read_line(&mut line).expect("a reply");
    let reply: serde_json::Value = serde_json::from_str(&line).expect("JSON");
    assert_eq!(reply["result"]["structuredContent"]["memory"]["total_bytes"], 8u64 << 30, "{reply}");
    let mut off = app.settings.clone();
    off.answer_ai_clients = false;
    app.adopt_settings(off);
    assert!(connect(&address).is_err(), "off again: nothing listens");
    crate::mcp::endpoint::forget_test_address(&address);
}

#[test]
fn the_ai_clients_app_history_is_the_one_the_app_history_page_shows() {
    use crate::mcp::endpoint::{connect, test_address, Switch};
    use std::io::{BufRead, Write};
    let busy = || {
        let p = crate::sampler::ProcRow { name: "first.exe".into(), cpu: 100.0, disk_read: 50e6, ..Default::default() };
        Snapshot { procs: vec![p], cpu_per_core: vec![0.0; 2], ..Default::default() }
    };
    let address = test_address();
    let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
    app.page = Page::Core(Core::AppHistory);
    app.mcp = Switch::new(Some(address.clone()));
    let mut on = app.settings.clone();
    on.answer_ai_clients = true;
    app.adopt_settings(on);
    feed.send(busy()).expect("sent");
    app.pull_samples();
    std::thread::sleep(std::time::Duration::from_millis(60));
    feed.send(busy()).expect("sent");
    app.pull_samples();
    let shown = page_texts(&mut app);
    let mut link = connect(&address).expect("on: the app answers");
    writeln!(link.writer, r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"app_history"}}}}"#).unwrap();
    link.writer.flush().unwrap();
    let mut line = String::new();
    std::io::BufReader::new(link.reader).read_line(&mut line).expect("a reply");
    let reply: serde_json::Value = serde_json::from_str(&line).expect("JSON");
    let program = &reply["result"]["structuredContent"]["programs"][0];
    assert_eq!(program["name"], "first.exe", "{reply}");
    for figure in ["cpu_time", "disk_traffic"] {
        let text = program[figure].as_str().expect("a figure");
        assert!(shown.iter().any(|w| w == text), "{figure} {text:?} is on the page: {shown:?}");
    }
    assert!(shown.iter().any(|w| w == reply["result"]["structuredContent"]["since"].as_str().unwrap()), "{shown:?}");
    crate::mcp::endpoint::forget_test_address(&address);
}

#[test]
fn closing_the_app_with_the_ai_clients_switch_on_ends_promptly_and_removes_the_endpoint() {
    use crate::mcp::endpoint::{connect, test_address, Switch};
    use std::io::{BufRead, Write};
    use std::sync::mpsc::channel;
    let address = test_address();
    let (listening, on_now) = channel();
    let (close, closing) = channel::<()>();
    let (closed, done) = channel();
    // The app lives on a thread of its own, so that a close that never
    // ends fails this test instead of holding it.
    let at = address.clone();
    std::thread::spawn(move || {
        let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
        app.mcp = Switch::new(Some(at));
        let mut on = app.settings.clone();
        on.answer_ai_clients = true;
        app.adopt_settings(on);
        feed.send(Snapshot::default()).expect("sent");
        app.pull_samples();
        let _ = listening.send(());
        let _ = closing.recv();
        drop(app);
        drop(feed);
        let _ = closed.send(());
    });
    on_now.recv_timeout(std::time::Duration::from_secs(10)).expect("the app starts");
    // A client that was answered and stays connected.
    let mut client = connect(&address).expect("on: the app answers");
    writeln!(client.writer, r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"system_summary"}}}}"#).unwrap();
    client.writer.flush().unwrap();
    let mut reader = std::io::BufReader::new(client.reader);
    let mut line = String::new();
    reader.read_line(&mut line).expect("a reply");
    close.send(()).unwrap();
    done.recv_timeout(std::time::Duration::from_secs(10)).expect("the app closes while the switch is on");
    line.clear();
    assert_eq!(reader.read_line(&mut line).ok(), Some(0), "the client's connection is closed: {line:?}");
    assert!(connect(&address).is_err(), "nothing answers once the app is closed");
    #[cfg(unix)]
    assert!(!address.exists(), "{address:?} removed");
    crate::mcp::endpoint::forget_test_address(&address);
}

#[test]
fn settings_shows_the_apps_own_command_line_and_the_endpoints_real_status() {
    use crate::mcp::endpoint::{command_line, connect, test_address, Switch};
    let address = test_address();
    let (mut app, _feed) = TaskApp::fed(Settings::default(), Snapshot::default());
    app.mcp = Switch::new(Some(address.clone()));
    app.page = Page::Core(Core::Settings);
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut words = |app: &mut TaskApp| crate::test_ui::texts(&crate::test_ui::run(&ctx, (1400.0, 2400.0), vec![], |ui| app.draw_page(ui, &mut Vec::new())));
    let exe = std::env::current_exe().expect("the test's own path");
    let shown = words(&mut app);
    assert!(shown.iter().any(|w| *w == command_line(&exe)), "{shown:?}");
    assert!(shown.iter().any(|w| w == "Not answering"), "{shown:?}");
    let mut on = app.settings.clone();
    on.answer_ai_clients = true;
    app.adopt_settings(on);
    let shown = words(&mut app);
    assert!(shown.iter().any(|w| w == "Waiting for an AI client"), "{shown:?}");
    let _client = connect(&address).expect("on");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut shown = words(&mut app);
    while !shown.iter().any(|w| w == "1 AI client connected") && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(10));
        shown = words(&mut app);
    }
    assert!(shown.iter().any(|w| w == "1 AI client connected"), "{shown:?}");
    let mut off = app.settings.clone();
    off.answer_ai_clients = false;
    app.adopt_settings(off);
    crate::mcp::endpoint::forget_test_address(&address);
}

#[test]
fn a_reader_holding_the_latest_snapshot_does_not_hold_up_the_next_sample() {
    let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
    let latest = app.latest_snapshot();
    feed.send(Snapshot { seq: 1, ..Default::default() }).expect("sent");
    app.pull_samples();
    let held = latest.get();
    feed.send(Snapshot { seq: 2, ..Default::default() }).expect("sent");
    app.pull_samples();
    assert_eq!((held.seq, latest.get().seq, app.snap.seq), (1, 2, 2), "the reader keeps its copy, the app moves on");
}

#[test]
fn paused_the_latest_snapshot_stays_what_the_pages_show() {
    let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
    let latest = app.latest_snapshot();
    feed.send(Snapshot { seq: 1, ..Default::default() }).expect("sent");
    app.pull_samples();
    app.settings.speed = SPEEDS.iter().position(|s| s.1 == 0).expect("a Paused speed");
    feed.send(Snapshot { seq: 2, ..Default::default() }).expect("sent");
    app.pull_samples();
    assert_eq!(latest.get().seq, 1, "a sample the pages skip is not the latest either");
    feed.send(Snapshot { seq: 3, forced: true, ..Default::default() }).expect("sent");
    app.pull_samples();
    assert_eq!(latest.get().seq, 3, "Refresh still counts while paused");
}

#[test]
fn the_app_history_totals_the_page_shows_are_read_on_another_thread() {
    let busy = || {
        let p = crate::sampler::ProcRow { name: "busy.exe".into(), cpu: 100.0, ..Default::default() };
        Snapshot { procs: vec![p], cpu_per_core: vec![0.0; 2], ..Default::default() }
    };
    let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
    let history = app.app_history();
    feed.send(busy()).expect("sent");
    app.pull_samples();
    std::thread::sleep(std::time::Duration::from_millis(60));
    feed.send(busy()).expect("sent");
    app.pull_samples();
    let read = std::thread::spawn(move || history.usage()).join().expect("reader thread");
    assert_eq!(read.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["busy.exe"]);
    assert!(read[0].cpu_seconds > 0.0, "{read:?}");
    app.page = Page::Core(Core::AppHistory);
    assert!(page_texts(&mut app).iter().any(|w| w == "busy.exe"), "the page shows the same totals");
}

#[test]
fn performance_is_drawn_for_its_page_with_its_own_header() {
    let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
    app.page = Page::Core(Core::Performance);
    let texts = page_texts(&mut app);
    assert!(texts.iter().any(|t| t == "Performance"), "its title: {texts:?}");
    assert!(texts.iter().any(|t| t == "Memory"), "its device list: {texts:?}");
    assert!(!texts.iter().any(|t| t.contains("Run new task")), "no standard header: {texts:?}");
}

#[test]
fn the_device_chosen_on_performance_is_saved_in_the_settings() {
    let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
    app.run_action(&egui::Context::default(), Action::PerfSetting(crate::page_perf::PerfSetting::Device("memory".into())));
    assert_eq!(app.settings.perf_device, "memory");
}

#[test]
fn the_refresh_button_of_performance_asks_the_sampler_for_a_sample() {
    let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
    app.run_action(&egui::Context::default(), Action::Refresh);
    assert!(refreshed(&app));
}

#[test]
fn pausing_freezes_the_performance_history_and_refresh_still_adds_a_point() {
    let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
    let points = |app: &TaskApp| app.ph.get("cpu").map_or(0, |h| h.len());
    feed.send(Snapshot::default()).expect("sent");
    app.pull_samples();
    let running = points(&app);
    assert!(running > 0, "a running sample adds a point");
    app.settings.speed = SPEEDS.iter().position(|s| s.1 == 0).expect("a Paused speed");
    feed.send(Snapshot::default()).expect("sent");
    app.pull_samples();
    assert_eq!(points(&app), running, "paused, the history stays");
    feed.send(Snapshot { forced: true, ..Default::default() }).expect("sent");
    app.pull_samples();
    assert_eq!(points(&app), running + 1, "Refresh still adds a point");
}

/// #146 headless: a Mac-shaped snapshot whose memory, CPU, disk and GPU
/// providers answered (the Mac has no performance-level or page-file
/// counter, both optional) draws the Summary band healthy.
#[test]
fn with_the_mac_providers_answering_the_band_is_not_unavailable() {
    use crate::perfdata::{counter, DiskLive, GpuLive, PerfLive};
    let perf = PerfLive {
        unanswered: [counter::PERF, counter::PAGEFILE].into_iter().collect(),
        disks: vec![DiskLive { number: 0, active: 12.0, read_bps: 2e6, write_bps: 1e6, ..Default::default() }],
        gpus: vec![GpuLive { util: 18.0, shared: 1 << 30, ..Default::default() }],
        kernel_total: 4.0,
        kernel_per_core: vec![5.0, 3.0],
        ..Default::default()
    };
    let snap = Snapshot { seq: 2, perf, cpu_total: 20.0, cpu_per_core: vec![30.0, 10.0], mem_total: 16 << 30, mem_used: 8 << 30, ..Default::default() };
    let mut app = TaskApp::headless(Settings::default(), snap);
    app.page = Page::Core(Core::Summary);
    let texts = page_texts(&mut app);
    assert!(!texts.iter().any(|t| t.contains("Native providers unavailable")), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("Native providers healthy")), "{texts:?}");
}
