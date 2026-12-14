//! Frames and repaints: when the app asks for the next frame, a minimized
//! window, and samples and settings changes reaching the pages.

use super::*;

/// Runs one whole frame of `app` (its `eframe::App::update`) with the
/// window `minimized` or not, as eframe would.
fn whole_frame(app: &mut TaskApp, ctx: &egui::Context, minimized: bool) -> egui::FullOutput {
    let mut raw = egui::RawInput::default();
    raw.viewports.entry(egui::ViewportId::ROOT).or_default().minimized = Some(minimized);
    let mut frame = eframe::Frame::_new_kittest();
    ctx.run(raw, |ctx| eframe::App::update(app, ctx, &mut frame))
}

/// The delay before the frame after `out` (`Duration::MAX` is none asked).
fn repaint_delay(out: &egui::FullOutput) -> Duration {
    out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay)
}

#[test]
fn the_frame_that_takes_a_sample_asks_for_no_extra_frame_at_once() {
    let (mut app, tx) = TaskApp::fed(Settings::default(), Snapshot::default());
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    whole_frame(&mut app, &ctx, false);
    whole_frame(&mut app, &ctx, false);
    tx.send(Snapshot { seq: 1, ..Default::default() }).unwrap();
    // As the sampler does after sending it.
    repaint_on_sample(ctx.clone())();
    let out = whole_frame(&mut app, &ctx, false);
    assert_eq!(app.snap.seq, 1, "the sample is drawn by the frame the sampler brought");
    assert!(about_the_idle_wait(repaint_delay(&out), 1_000), "then the idle wait, not a second drawing: {:?}", repaint_delay(&out));
}

/// `delay` is the wait of `interval_ms` a frame asked (egui takes the
/// frame time off it).
fn about_the_idle_wait(delay: Duration, interval_ms: u64) -> bool {
    let interval = Duration::from_millis(interval_ms);
    delay <= interval && delay > interval - Duration::from_millis(50)
}

#[test]
fn a_status_message_goes_away_when_it_expires_even_at_the_slow_speed() {
    let slow = SPEEDS.iter().position(|s| s.1 == 2_000).unwrap();
    let mut settings = Settings::default();
    settings.speed = slow;
    let (mut app, _tx) = TaskApp::fed(settings, Snapshot::default());
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    whole_frame(&mut app, &ctx, false);
    whole_frame(&mut app, &ctx, false);
    app.message = Some(("Copied".into(), Instant::now() - Duration::from_millis(5_500)));
    let out = whole_frame(&mut app, &ctx, false);
    let wait = repaint_delay(&out);
    assert!(wait <= Duration::from_millis(500), "a frame when the message expires, not at the next sample: {wait:?}");
    std::thread::sleep(wait + Duration::from_millis(50));
    let gone = whole_frame(&mut app, &ctx, false);
    assert!(about_the_idle_wait(repaint_delay(&gone), 2_000), "once gone, the idle wait again: {:?}", repaint_delay(&gone));
}

#[test]
fn a_minimized_window_requests_no_repaints_while_sampling_continues() {
    let (mut app, tx) = TaskApp::fed(Settings::default(), Snapshot::default());
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    // The window opens shown, then is minimized: egui follows the last
    // shown frame's repaint request with one more frame, then none.
    whole_frame(&mut app, &ctx, false);
    whole_frame(&mut app, &ctx, true);
    for seq in 1..=3 {
        tx.send(Snapshot { seq, ..Default::default() }).unwrap();
        let out = whole_frame(&mut app, &ctx, true);
        assert_eq!(app.snap.seq, seq, "sample {seq} is taken while minimized");
        assert_eq!(repaint_delay(&out), Duration::MAX, "no repaint asked after sample {seq}");
        assert!(out.shapes.is_empty(), "nothing is drawn while minimized");
    }
    let idle = whole_frame(&mut app, &ctx, true);
    assert_eq!(repaint_delay(&idle), Duration::MAX, "an idle minimized frame asks for none either");
}

#[test]
fn a_screenshot_run_draws_even_while_the_window_is_hidden() {
    let (mut app, _tx) = TaskApp::fed(Settings::default(), Snapshot::default());
    app.screenshot = Some(String::from("unused.png"));
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    whole_frame(&mut app, &ctx, true);
    let out = whole_frame(&mut app, &ctx, true);
    assert!(!out.shapes.is_empty(), "the picture is the drawn frame");
}

#[test]
fn samples_taken_while_minimized_reach_the_addons_and_the_histories_and_show_on_restore() {
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (mut app, tx) = TaskApp::fed(Settings::default(), Snapshot::default());
    app.addons = AddonHost::for_tests_with(vec![crate::addons::Entry::Addon(Box::new(Tap(log.clone())))], &json!({ "tap": { "enabled": true } })).0;
    app.page = Page::Core(Core::Performance);
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    whole_frame(&mut app, &ctx, false);
    for seq in 1..=3 {
        tx.send(Snapshot { seq, cpu_total: 10.0 * seq as f32, ..Default::default() }).unwrap();
        whole_frame(&mut app, &ctx, true);
    }
    assert_eq!(*log.lock().unwrap(), ["1", "2", "3"], "each sample reaches the add-on's on_sample while minimized");
    assert_eq!(app.cpu_hist.iter().copied().collect::<Vec<_>>(), [10.0, 20.0, 30.0], "and the CPU history");
    let restored = whole_frame(&mut app, &ctx, false);
    assert!(!restored.shapes.is_empty(), "restoring draws the window at once");
    assert_eq!(app.cpu_hist.len(), 3, "with the history recorded while minimized");
    assert_eq!(app.snap.seq, 3, "and the latest figures");
    assert!(repaint_delay(&restored) < Duration::MAX, "shown again, frames follow the update speed");
}

#[test]
fn a_sample_is_handled_in_the_order_the_spec_names() {
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (mut app, tx) = TaskApp::fed(Settings::default(), Snapshot::default());
    app.addons = AddonHost::for_tests_with(vec![crate::addons::Entry::Addon(Box::new(Tap(log.clone())))], &json!({ "tap": { "enabled": true } })).0;
    app.pages.trace = Some(log.clone());
    tx.send(Snapshot { seq: 1, ..Default::default() }).unwrap();
    app.pull_samples();
    assert_eq!(
        *log.lock().unwrap(),
        ["1", "pages Performance", "pages AppHistory", "pages ProcessTracking", "pages Summary", "pages Last"],
        "the add-ons first, then the pages in the order of their slots"
    );
    assert_eq!(app.cpu_hist.len(), 1, "the short histories are filled between the Performance and App history slots");
}

#[test]
fn a_settings_change_applies_only_what_its_page_changed() {
    use crate::page_perf::PerfSetting;
    use crate::page_processes::ProcessesChange;
    let ctx = egui::Context::default();
    let start = Settings::default();
    let mut colours = start.clone();
    colours.cpu_color = [1, 2, 3];
    let queue = || {
        vec![
            Action::ChangeSettings(crate::settings::SettingsChange::new(&start, colours.clone())),
            Action::PerfSetting(PerfSetting::Logical(false)),
            Action::Processes(ProcessesChange::InspectorWidth(321.0)),
            Action::ResourceValues { percents: true },
        ]
    };
    for reversed in [false, true] {
        let mut actions = queue();
        if reversed {
            actions.reverse();
        }
        let mut app = TaskApp::headless(start.clone(), Snapshot::default());
        for a in actions {
            app.run_action(&ctx, a);
        }
        let s = &app.settings;
        assert_eq!(s.cpu_color, [1, 2, 3], "the page's own change (reversed: {reversed})");
        assert!(!s.perf_logical, "Performance's change (reversed: {reversed})");
        assert_eq!(s.process_table.inspector_width, 321.0, "Processes' change (reversed: {reversed})");
        assert!(s.process_percents, "Resource values (reversed: {reversed})");
    }
}

#[test]
fn a_settings_change_keeps_the_add_on_choices_made_in_the_same_frame() {
    let ctx = egui::Context::default();
    let start = Settings::default();
    let mut colours = start.clone();
    colours.cpu_color = [1, 2, 3];
    let mut app = TaskApp::headless(start.clone(), Snapshot::default());
    app.settings.addons = json!({ "tap": { "enabled": false } });
    app.run_action(&ctx, Action::ChangeSettings(crate::settings::SettingsChange::new(&start, colours)));
    assert_eq!(app.settings.cpu_color, [1, 2, 3]);
    assert_eq!(app.settings.addons, json!({ "tap": { "enabled": false } }));
}

#[test]
fn processes_keeps_its_selection_and_search_while_another_page_is_shown() {
    let (mut app, _tx) = TaskApp::fed(Settings::default(), Snapshot { procs: vec![crate::sampler::ProcRow { pid: A, name: "alpha.exe".into(), ..Default::default() }, crate::sampler::ProcRow { pid: B, name: "beta.exe".into(), ..Default::default() }], ..Default::default() });
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let frame = |app: &mut TaskApp| crate::test_ui::texts(&crate::test_ui::run(&ctx, (1400.0, 900.0), vec![], |ui| app.draw_page(ui, &mut Vec::new())));
    app.page = Page::Core(Core::Processes);
    app.pages.processes.go_to(B);
    app.pages.processes.search = "bet".into();
    frame(&mut app);
    app.page = Page::Core(Core::Settings);
    frame(&mut app);
    frame(&mut app);
    app.page = Page::Core(Core::Processes);
    let shown = frame(&mut app);
    assert_eq!(app.pages.processes.selected.single(), Some(B), "the selection survives the other page");
    assert_eq!(app.pages.processes.search, "bet", "so does the search");
    assert!(shown.iter().any(|t| t == "beta.exe") && !shown.iter().any(|t| t == "alpha.exe"), "and the page shows them again: {shown:?}");
}

#[test]
fn each_frame_tells_the_sampler_the_parts_the_shown_page_and_inspectors_read() {
    let me = crate::sampler::ProcRow { pid: std::process::id(), name: "tests.exe".into(), ..Default::default() };
    let mut app = TaskApp::headless(Settings::default(), Snapshot { procs: vec![me], ..Default::default() });
    app.page = Page::Core(Core::Summary);
    app.follow_sample_readers(false);
    assert_eq!(app.sampler.wanted(), Wanted::NONE, "Summary");
    app.page = Page::Core(Core::Processes);
    app.follow_sample_readers(false);
    let processes = Wanted { facts: true, services: true, ..Wanted::NONE };
    assert_eq!(app.sampler.wanted(), processes, "Processes");
    app.follow_sample_readers(true);
    assert_eq!(app.sampler.wanted(), Wanted::NONE, "Processes, window hidden");
    app.page = Page::Core(Core::Summary);
    app.run_action(&egui::Context::default(), Action::Inspect(std::process::id()));
    app.follow_sample_readers(false);
    assert_eq!(app.sampler.wanted(), processes, "an inspector over Summary");
}

#[test]
fn each_frame_wants_the_drives_while_mcp_is_on_or_an_add_on_reads_them() {
    use crate::addons::fake::{reader_registry, READER};
    let (addons, _) = AddonHost::for_tests_with(reader_registry(), &json!({}));
    let mut app = TaskApp::headless_with(Settings::default(), addons);
    app.page = Page::Core(Core::Summary);
    app.follow_sample_readers(true);
    assert!(!app.sampler.wanted().disks, "nothing reads them");
    app.settings.answer_ai_clients = true;
    app.follow_sample_readers(true);
    assert!(app.sampler.wanted().disks, "MCP is on");
    app.settings.answer_ai_clients = false;
    app.addons.set_settings(READER, json!({ "background": true }));
    app.follow_sample_readers(true);
    assert!(app.sampler.wanted().disks, "an add-on reads them in the background, also while hidden");
    app.addons.set_settings(READER, json!({}));
    app.follow_sample_readers(true);
    assert!(!app.sampler.wanted().disks, "nothing reads them while hidden");
    app.follow_sample_readers(false);
    assert!(!app.sampler.wanted().disks, "Summary without a tile that shows them");
    app.addons.set_settings(READER, json!({ "summary": true }));
    app.follow_sample_readers(false);
    assert!(app.sampler.wanted().disks, "a Summary tile that shows them");
    app.addons.set_settings(READER, json!({}));
    app.page = Page::Addon(READER);
    app.follow_sample_readers(false);
    assert!(app.sampler.wanted().disks, "the reader's page");
    app.addons.set_enabled(READER, false);
    app.follow_sample_readers(false);
    assert!(!app.sampler.wanted().disks, "not once it is off");
}

#[test]
fn inspect_opens_one_inspector_window_per_process() {
    let me = crate::sampler::ProcRow { pid: std::process::id(), name: "tests.exe".into(), ..Default::default() };
    let mut app = TaskApp::headless(Settings::default(), Snapshot { procs: vec![me], ..Default::default() });
    let ctx = egui::Context::default();
    app.run_action(&ctx, Action::Inspect(std::process::id()));
    app.run_action(&ctx, Action::Inspect(std::process::id()));
    assert_eq!(app.pages.processes.inspectors.iter().map(|i| i.pid).collect::<Vec<_>>(), [std::process::id()], "inspecting it again opens no second window");
}

#[test]
fn analyze_wait_chain_opens_one_window_per_process() {
    let me = crate::sampler::ProcRow { pid: std::process::id(), name: "tests.exe".into(), ..Default::default() };
    let mut app = TaskApp::headless(Settings::default(), Snapshot { procs: vec![me], ..Default::default() });
    let ctx = egui::Context::default();
    app.run_action(&ctx, Action::AnalyzeWaitChain(std::process::id()));
    app.run_action(&ctx, Action::AnalyzeWaitChain(std::process::id()));
    assert_eq!(app.pages.processes.wait_chains.iter().map(|w| w.pid).collect::<Vec<_>>(), [std::process::id()], "analysing it again opens no second window");
}

#[test]
fn file_activity_opens_one_window_per_process_and_starts_no_trace_without_administrator_rights() {
    let me = crate::sampler::ProcRow { pid: std::process::id(), name: "tests.exe".into(), ..Default::default() };
    let mut app = TaskApp::headless(Settings::default(), Snapshot { procs: vec![me], ..Default::default() });
    let ctx = egui::Context::default();
    app.recording().set_admin(false);
    app.run_action(&ctx, Action::FileActivity(std::process::id()));
    app.run_action(&ctx, Action::FileActivity(std::process::id()));
    assert_eq!(app.pages.processes.file_activity.iter().map(|w| w.pid).collect::<Vec<_>>(), [std::process::id()], "asking again opens no second window");
    assert!(!app.pages.processes.file_activity[0].tracing(), "the admin check runs on click; the seam says not elevated, no trace");
    // Closing the app stops every trace with its window.
    app.close_file_activity();
    assert!(app.pages.processes.file_activity.is_empty());
}

#[test]
fn the_pages_are_drawn_with_the_add_on_contexts_value() {
    use crate::availability::{Availability, SystemFacility};
    let without = Availability::everything_without(&[SystemFacility::ProcessControl]);
    let (host, _) = AddonHost::for_tests_having(crate::addons::registry(), &serde_json::json!({}), without);
    let (_, rx) = std::sync::mpsc::channel();
    let app = TaskApp::recording_build(Settings::default(), Sampler::detached(rx), host);
    assert_eq!(app.availability, without, "one value for the pages and the add-ons");
}
