//! Process actions through the system-actions seam: ending, priorities,
//! elevation, Run new task, Windows Explorer and memory dumps.

use super::*;

#[test]
fn ending_a_process_says_ended_with_its_name_and_refreshes() {
    use crate::system_actions::Request;
    let ctx = egui::Context::default();
    let mut app = app_with_three_processes();
    app.run_action(&ctx, end(A, false, false, "alpha.exe"));
    assert_eq!(said(&app).as_deref(), Some("Ended alpha.exe"));
    assert!(refreshed(&app));
    assert_eq!(app.recording().requests(), [Request::End { pid: A, force: false, tree: false }]);
}

#[test]
fn force_quit_and_end_tree_ask_the_system_for_exactly_that() {
    use crate::system_actions::Request;
    let ctx = egui::Context::default();
    let mut app = app_with_three_processes();
    app.run_action(&ctx, end(A, true, false, "alpha.exe"));
    app.run_action(&ctx, end(B, false, true, "beta.exe"));
    assert_eq!(
        app.recording().requests(),
        [Request::End { pid: A, force: true, tree: false }, Request::End { pid: B, force: false, tree: true }]
    );
}

#[test]
fn a_process_that_cannot_be_ended_says_why_and_does_not_refresh() {
    use crate::system_actions::Request;
    let ctx = egui::Context::default();
    let mut app = app_with_three_processes();
    app.recording().fail(Request::End { pid: A, force: false, tree: false }, "Access is denied.");
    app.run_action(&ctx, end(A, false, false, "alpha.exe"));
    assert_eq!(said(&app).as_deref(), Some("Access is denied."));
    assert!(!refreshed(&app));
}

#[test]
fn ending_many_processes_says_how_many_were_ended_and_refreshes() {
    use crate::system_actions::Request;
    let ctx = egui::Context::default();
    let mut app = app_with_three_processes();
    app.run_action(&ctx, Action::EndMany { pids: vec![A, B, C], force: true, tree: true });
    assert_eq!(said(&app).as_deref(), Some("Ended 3 processes"));
    assert!(refreshed(&app));
    let ended = |pid| Request::End { pid, force: true, tree: true };
    assert_eq!(app.recording().requests(), [ended(A), ended(B), ended(C)]);
}

#[test]
fn ending_many_tries_every_process_and_reports_the_first_failure() {
    use crate::system_actions::Request;
    let ctx = egui::Context::default();
    let mut app = app_with_three_processes();
    let ended = |pid| Request::End { pid, force: false, tree: false };
    app.recording().fail(ended(A), "Access is denied.");
    app.recording().fail(ended(B), "The process was not found.");
    app.run_action(&ctx, Action::EndMany { pids: vec![A, B, C], force: false, tree: false });
    assert_eq!(said(&app).as_deref(), Some("Access is denied."), "the first failure, in the order of the pids");
    assert!(refreshed(&app));
    assert_eq!(app.recording().requests(), [ended(A), ended(B), ended(C)], "a failure does not stop the rest");
}

/// What every "each process" action says: "<done> <name>" for one
/// process, "<done> N processes" for several, the first failure when any
/// failed (every process is tried); the table is refreshed each time.
fn each_process_action_reports(action: fn(Vec<u32>) -> Action, request: fn(u32) -> crate::system_actions::Request, done: &str) {
    let ctx = egui::Context::default();
    let mut app = app_with_three_processes();
    app.run_action(&ctx, action(vec![B]));
    assert_eq!(said(&app), Some(format!("{done} beta.exe")), "one process");
    assert!(refreshed(&app));
    app.sampler.take_refresh();
    app.run_action(&ctx, action(vec![A, B, C]));
    assert_eq!(said(&app), Some(format!("{done} 3 processes")), "several processes");
    assert!(refreshed(&app));
    app.recording().fail(request(A), "Access denied: first.");
    app.recording().fail(request(B), "Access denied: second.");
    let before = app.recording().requests().len();
    app.run_action(&ctx, action(vec![A, B, C]));
    assert_eq!(said(&app).as_deref(), Some("Access denied: first."), "the first failure");
    assert_eq!(app.recording().requests()[before..], [request(A), request(B), request(C)], "every process is tried");
}

#[test]
fn set_priority_says_it_and_asks_the_seam() {
    let ctx = egui::Context::default();
    let mut app = app_with_three_processes();
    app.run_action(&ctx, Action::Priority(B, "High"));
    assert_eq!(said(&app).as_deref(), Some("Priority set to High"));
    assert_eq!(app.recording().requests(), [crate::system_actions::Request::Priority(B, "High".into())]);
}

#[test]
fn set_priority_says_the_failure_and_does_not_refresh() {
    let ctx = egui::Context::default();
    let mut app = app_with_three_processes();
    app.recording().fail(crate::system_actions::Request::Priority(B, "Low".into()), "Access denied: this process can't be changed.");
    app.run_action(&ctx, Action::Priority(B, "Low"));
    assert_eq!(said(&app).as_deref(), Some("Access denied: this process can't be changed."));
    assert!(!refreshed(&app), "Priority does not refresh the table");
    assert_eq!(app.recording().requests(), [crate::system_actions::Request::Priority(B, "Low".into())]);
}

#[test]
fn suspend_reports_for_one_process_for_several_or_the_first_failure() {
    each_process_action_reports(Action::Suspend, crate::system_actions::Request::Suspend, "Suspended");
}

#[test]
fn resume_reports_for_one_process_for_several_or_the_first_failure() {
    each_process_action_reports(Action::Resume, crate::system_actions::Request::Resume, "Resumed");
}

#[test]
fn efficiency_mode_reports_for_one_process_for_several_or_the_first_failure() {
    each_process_action_reports(Action::Efficiency, crate::system_actions::Request::Efficiency, "Efficiency mode on for");
}

#[test]
fn set_affinity_reports_for_one_process_for_several_or_the_first_failure() {
    fn affinity(pids: Vec<u32>) -> Action {
        Action::Affinity(pids, 0b101)
    }
    fn request(pid: u32) -> crate::system_actions::Request {
        crate::system_actions::Request::Affinity(pid, 0b101)
    }
    each_process_action_reports(affinity, request, "Processor affinity set for");
}


// ---- Elevation, administrator check and the remaining actions ----

#[test]
fn restart_as_administrator_closes_the_app_when_the_elevated_copy_takes_over() {
    use crate::system_actions::Request;
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut app = app_with_three_processes();
    app.run_action(&ctx, Action::RestartAsAdministrator);
    assert_eq!(app.recording().requests(), [Request::RestartElevated(Core::Processes.id().into())], "asks to reopen on Processes");
    assert!(closes(&ctx), "the elevated copy takes over: this one closes");
    assert_eq!(said(&app), None, "nothing to say when it goes through");
}

#[test]
fn restart_as_administrator_that_is_cancelled_says_why_and_keeps_the_app_open() {
    use crate::system_actions::Request;
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut app = app_with_three_processes();
    app.recording().fail(Request::RestartElevated(Core::Processes.id().into()), "Administrator rights were not granted.");
    app.run_action(&ctx, Action::RestartAsAdministrator);
    assert_eq!(said(&app).as_deref(), Some("Administrator rights were not granted."));
    assert!(!closes(&ctx), "cancelled: the app stays open");
}

/// Whether the app asked its window to close since the last frame.
fn closes(ctx: &egui::Context) -> bool {
    let out = crate::test_ui::run(ctx, (400.0, 300.0), vec![], |_| {});
    out.viewport_output.values().any(|v| v.commands.iter().any(|c| matches!(c, egui::ViewportCommand::Close)))
}

#[test]
fn file_activity_follows_the_administrator_answer_of_the_seam() {
    let ctx = egui::Context::default();
    let mut app = app_with_three_processes();
    app.recording().set_admin(false);
    app.run_action(&ctx, Action::FileActivity(A));
    assert!(!app.pages.processes.file_activity[0].tracing(), "the seam says not administrator: no trace, whatever the test run is");
    app.close_file_activity();
}

#[test]
fn uac_virtualization_tries_every_process_and_reports_only_the_first_refusal() {
    use crate::system_actions::Request;
    let ctx = egui::Context::default();
    let mut app = app_with_three_processes();
    app.run_action(&ctx, Action::UacVirtualization(vec![A, B]));
    assert_eq!(said(&app), None, "nothing to say when all go through");
    assert_eq!(app.recording().requests(), [Request::UacVirtualization(A), Request::UacVirtualization(B)]);
    app.recording().fail(Request::UacVirtualization(A), "Access is denied.");
    app.recording().fail(Request::UacVirtualization(B), "Not supported.");
    app.run_action(&ctx, Action::UacVirtualization(vec![A, B, C]));
    assert_eq!(said(&app).as_deref(), Some("Access is denied."), "the first refusal only");
    assert_eq!(app.recording().requests()[2..], [Request::UacVirtualization(A)], "the search stops at the first refusal");
}

/// The actions that say nothing unless they fail: asks the seam for
/// exactly `request`, says nothing when it goes through and its error
/// when it does not.
fn error_only_action(action: Action, request: crate::system_actions::Request) {
    let ctx = egui::Context::default();
    let mut app = app_with_three_processes();
    app.run_action(&ctx, action.clone());
    assert_eq!(said(&app), None, "nothing to say when it goes through");
    assert_eq!(app.recording().requests(), [request.clone()]);
    app.recording().fail(request, "It failed: reason.");
    app.run_action(&ctx, action);
    assert_eq!(said(&app).as_deref(), Some("It failed: reason."));
}

#[test]
fn bring_to_front_says_only_its_error() {
    error_only_action(Action::BringToFront(A), crate::system_actions::Request::BringToFront(A));
}

#[test]
fn open_file_location_says_only_its_error() {
    error_only_action(Action::OpenLocation(r"C:\Tools\tool.exe".into()), crate::system_actions::Request::OpenFileLocation(r"C:\Tools\tool.exe".into()));
}

#[test]
fn open_power_options_says_only_its_error() {
    error_only_action(Action::OpenPowerOptions, crate::system_actions::Request::OpenPowerOptions);
}

#[test]
fn show_in_file_explorer_says_that_it_could_not_when_it_fails_and_nothing_otherwise() {
    use crate::system_actions::Request;
    let ctx = egui::Context::default();
    let mut app = app_with_three_processes();
    let path = std::path::PathBuf::from(r"C:\Tools\tool.dmp");
    app.run_action(&ctx, Action::ShowInExplorer(path.clone()));
    assert_eq!(said(&app), None);
    assert_eq!(app.recording().requests(), [Request::RevealInExplorer(path.clone())]);
    app.recording().fail(Request::RevealInExplorer(path.clone()), "any");
    app.run_action(&ctx, Action::ShowInExplorer(path));
    assert_eq!(said(&app).as_deref(), Some(tr(crate::platform::REVEAL_FAILED)));
}

#[test]
fn run_new_task_starts_the_trimmed_text_and_says_so_or_says_its_error() {
    use crate::system_actions::Request;
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut app = app_with_three_processes();
    app.run_dialog = Some("  notepad ".into());
    let enter = egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    // One frame to take focus, one with Enter.
    for events in [vec![], vec![enter]] {
        crate::test_ui::run(&ctx, (800.0, 600.0), events, |ui| app.dialogs(ui.ctx(), &mut Vec::new()));
    }
    assert_eq!(app.recording().requests(), [Request::RunNewTask("  notepad ".into())]);
    assert_eq!(said(&app).as_deref(), Some("Started \"notepad\""));
    app.recording().fail(Request::RunNewTask("nope".into()), "Windows cannot find 'nope'.");
    app.run_dialog = Some("nope".into());
    for events in [vec![], vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]] {
        crate::test_ui::run(&ctx, (800.0, 600.0), events, |ui| app.dialogs(ui.ctx(), &mut Vec::new()));
    }
    assert_eq!(said(&app).as_deref(), Some("Windows cannot find 'nope'."));
}

#[test]
fn run_new_task_as_administrator_asks_off_the_ui_thread_and_says_a_refusal() {
    use crate::system_actions::Request;
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut app = app_with_three_processes();
    app.recording().fail(Request::RunNewTaskAsAdmin("gparted".into()), "Administrator permission was refused.");
    app.run_dialog = Some("gparted".into());
    app.run_dialog_admin = true;
    let enter = || egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    for events in [vec![], vec![enter()]] {
        crate::test_ui::run(&ctx, (800.0, 600.0), events, |ui| app.dialogs(ui.ctx(), &mut Vec::new()));
    }
    assert_eq!(app.recording().requests().iter().filter(|r| matches!(r, Request::RunNewTask(_))).count(), 0, "not the plain start");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while said(&app).as_deref() != Some("Administrator permission was refused.") {
        assert!(std::time::Instant::now() < until, "said {:?}", said(&app));
        crate::test_ui::run(&ctx, (800.0, 600.0), vec![], |ui| app.dialogs(ui.ctx(), &mut Vec::new()));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(app.recording().requests(), [Request::RunNewTaskAsAdmin("gparted".into())]);
    assert_eq!(app.run_dialog.as_deref(), Some("gparted"), "the dialog comes back with the typed text");
}

#[test]
fn the_run_dialog_itself_shows_why_a_start_failed_and_stays_open() {
    use crate::system_actions::Request;
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut app = app_with_three_processes();
    let reason = "Running as administrator needs pkexec, which is not installed.";
    app.recording().fail(Request::RunNewTask("nope".into()), "Windows cannot find 'nope'.");
    app.run_dialog = Some("nope".into());
    let enter = || egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    let mut last = Vec::new();
    for events in [vec![], vec![enter()], vec![]] {
        last = crate::test_ui::texts(&crate::test_ui::run(&ctx, (800.0, 600.0), events, |ui| app.dialogs(ui.ctx(), &mut Vec::new())));
    }
    assert_eq!(app.run_dialog.as_deref(), Some("nope"), "the dialog stays open");
    assert!(last.iter().any(|t| t == "Windows cannot find 'nope'."), "the dialog says why: {last:?}");
    // The administrator path says it in the dialog too.
    app.recording().fail(Request::RunNewTaskAsAdmin("gparted".into()), reason);
    app.run_dialog = Some("gparted".into());
    app.run_dialog_admin = true;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    for events in [vec![], vec![enter()]] {
        crate::test_ui::run(&ctx, (800.0, 600.0), events, |ui| app.dialogs(ui.ctx(), &mut Vec::new()));
    }
    loop {
        assert!(std::time::Instant::now() < until, "no refusal shown");
        last = crate::test_ui::texts(&crate::test_ui::run(&ctx, (800.0, 600.0), vec![], |ui| app.dialogs(ui.ctx(), &mut Vec::new())));
        if last.iter().any(|t| t == reason) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(app.run_dialog.as_deref(), Some("gparted"));
}

#[cfg(windows)]
#[test]
fn a_headless_app_never_acts_on_a_real_process() {
    // A real process that would live for half a minute.
    let mut child = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
    let ctx = egui::Context::default();
    let mut app = app_with_three_processes();
    let pid = child.id();
    for action in [end(pid, true, true, "ping.exe"), Action::EndMany { pids: vec![pid], force: true, tree: true }, Action::Suspend(vec![pid])] {
        app.run_action(&ctx, action);
    }
    let alive = child.try_wait().unwrap().is_none();
    let _ = child.kill();
    let _ = child.wait();
    assert!(alive, "the headless app ended or acted on a real process");
    assert_eq!(app.recording().requests().len(), 3, "the requests were recorded instead");
}

/// An app with svchost.exe (Windows's, PID 900) and tool.exe (PID 901),
/// Hide Microsoft Services and Processes on or off.
fn with_windows_process(hide_microsoft: bool) -> TaskApp {
    use crate::sampler::ProcRow;
    const SVCHOST: &str = r"C:\Windows\System32\svchost.exe";
    let procs = vec![
        ProcRow { pid: 900, name: "svchost.exe".into(), exe: SVCHOST.into(), ..Default::default() },
        ProcRow { pid: 901, name: "tool.exe".into(), exe: r"C:\Tools\tool.exe".into(), ..Default::default() },
    ];
    let mut app = TaskApp::headless({ let mut s = Settings::default(); s.hide_microsoft = hide_microsoft; s }, Snapshot { procs, ..Default::default() });
    app.signatures = crate::signature::Signatures::known(&[SVCHOST]);
    app
}

#[test]
fn going_to_a_process_hide_microsoft_hides_asks_to_turn_it_off() {
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut app = with_windows_process(true);
    app.run_action(&ctx, Action::GoToProcess(900));
    assert_eq!(app.page, Page::Core(Core::Summary), "it does not open a table without the process");
    assert_eq!(app.pages.processes.ask_show_microsoft, Some(900));
    // A modal sizes itself on its first frame and shows on the next.
    let mut draw = || crate::test_ui::texts(&crate::test_ui::run(&ctx, (1200.0, 800.0), vec![], |ui| app.dialogs(ui.ctx(), &mut Vec::new())));
    draw();
    let texts = draw();
    assert!(texts.iter().any(|t| t == crate::i18n::t(SHOW_MICROSOFT_QUESTION)), "{texts:?}");
    assert_eq!(crate::i18n::t(SHOW_MICROSOFT_QUESTION), "Processes does not list this process while Hide Microsoft Services and Processes is on. Turn it off?");
    // "Turn it off": the option goes off and Processes shows the process.
    app.show_microsoft_and_go();
    assert!(!app.settings.hide_microsoft);
    assert_eq!((app.page, app.pages.processes.selected.single(), app.pages.processes.ask_show_microsoft), (Page::Core(Core::Processes), Some(900), None));
}

#[test]
fn going_to_a_process_that_is_listed_asks_nothing() {
    let ctx = egui::Context::default();
    let mut app = with_windows_process(true);
    app.run_action(&ctx, Action::GoToProcess(901));
    assert_eq!((app.page, app.pages.processes.selected.single(), app.pages.processes.ask_show_microsoft), (Page::Core(Core::Processes), Some(901), None), "not Microsoft's");
    let mut app = with_windows_process(false);
    app.run_action(&ctx, Action::GoToProcess(900));
    assert_eq!((app.page, app.pages.processes.selected.single(), app.pages.processes.ask_show_microsoft), (Page::Core(Core::Processes), Some(900), None), "the option is off");
}

/// One frame of the dialogs and what they queue, run as the app does:
/// the Processes page takes the finished background jobs here.
fn pump_jobs(app: &mut TaskApp) {
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut actions = Vec::new();
    crate::test_ui::run(&ctx, (800.0, 600.0), vec![], |ui| app.dialogs(ui.ctx(), &mut actions));
    for a in actions {
        app.run_action(&ctx, a);
    }
}

/// Frames until the status bar says something (or 10 s pass): the
/// finished background jobs are taken on each.
fn frames_until_said(app: &mut TaskApp) -> Option<String> {
    use std::time::{Duration, Instant};
    let until = Instant::now() + Duration::from_secs(10);
    while app.message.is_none() && app.pages.processes.dump_question.is_none() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
        pump_jobs(app);
    }
    said(app)
}

#[test]
fn restarting_explorer_runs_off_the_ui_thread_and_says_how_it_went_on_a_later_frame() {
    use crate::system_actions::Request;
    use std::time::{Duration, Instant};
    let ctx = egui::Context::default();
    let mut app = with_windows_process(false);
    app.message = None;
    app.recording().delay(Request::RestartExplorer(4242), Duration::from_millis(500));
    let started = Instant::now();
    app.run_action(&ctx, Action::RestartExplorer(4242));
    assert!(started.elapsed() < Duration::from_millis(250), "the UI thread does not wait: {:?}", started.elapsed());
    assert_eq!(app.message, None, "nothing to say yet");
    assert_eq!(frames_until_said(&mut app).as_deref(), Some("Restarted Windows Explorer"));
    assert_eq!(app.recording().requests(), [Request::RestartExplorer(4242)]);
}

#[test]
fn a_restart_of_explorer_that_could_not_end_or_restart_it_says_why() {
    use crate::system_actions::Request;
    let ctx = egui::Context::default();
    for said in [tr(crate::platform::EXPLORER_NOT_ENDED), tr(crate::platform::EXPLORER_NOT_RESTARTED)] {
        let mut app = with_windows_process(false);
        app.message = None;
        app.recording().fail(Request::RestartExplorer(4242), said);
        app.run_action(&ctx, Action::RestartExplorer(4242));
        assert_eq!(frames_until_said(&mut app).as_deref(), Some(said));
    }
}

#[test]
fn a_dump_is_written_off_the_ui_thread_then_asks_to_show_the_file() {
    use crate::system_actions::Request;
    use std::time::{Duration, Instant};
    let ctx = egui::Context::default();
    let mut app = with_windows_process(false);
    app.message = None;
    let dir = std::env::temp_dir();
    let asked = Request::Dump { pid: 4242, name: "Code.exe".into(), dir: dir.clone() };
    app.recording().delay(asked.clone(), Duration::from_millis(500));
    let started = Instant::now();
    app.run_action(&ctx, Action::Dump { pid: 4242, name: "Code.exe".into() });
    assert!(started.elapsed() < Duration::from_millis(250), "the UI thread does not wait: {:?}", started.elapsed());
    assert_eq!(app.pages.processes.dump_question, None, "not written yet");
    frames_until_said(&mut app);
    assert_eq!(app.pages.processes.dump_question, Some(dir.join("Code.exe-4242.dmp")));
    assert_eq!(app.message, None);
    assert_eq!(app.recording().requests(), [asked]);
}

#[test]
fn a_dump_that_fails_says_the_dump_failure_text_and_asks_nothing() {
    use crate::system_actions::Request;
    let ctx = egui::Context::default();
    let mut app = with_windows_process(false);
    app.message = None;
    let asked = Request::Dump { pid: 4242, name: "Code.exe".into(), dir: std::env::temp_dir() };
    app.recording().fail(asked.clone(), process_actions::dump_failed());
    app.run_action(&ctx, Action::Dump { pid: 4242, name: "Code.exe".into() });
    assert_eq!(frames_until_said(&mut app).as_deref(), Some(process_actions::dump_failed()));
    assert_eq!(app.pages.processes.dump_question, None);
    assert_eq!(app.recording().requests(), [asked]);
}

#[test]
fn a_written_dump_asks_to_show_it_in_file_explorer() {
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut app = with_windows_process(false);
    let path = std::path::PathBuf::from(r"C:\Temp\TaskManager-tool-901.dmp");
    app.pages.processes.dump_done(Ok(path.clone()), &mut Vec::new());
    assert_eq!(app.pages.processes.dump_question, Some(path.clone()));
    // A modal sizes itself on its first frame and shows on the next.
    let mut draw = || crate::test_ui::texts(&crate::test_ui::run(&ctx, (1200.0, 800.0), vec![], |ui| app.dialogs(ui.ctx(), &mut Vec::new())));
    draw();
    let texts = draw();
    assert!(texts.iter().any(|t| t == crate::i18n::t(DUMP_QUESTION)), "{texts:?}");
    assert_eq!(crate::i18n::t(DUMP_QUESTION), "Show it in File Explorer?");
    // Yes: File Explorer shows the file; No: nothing.
    let mut actions = Vec::new();
    app.pages.processes.answer_dump(true, &mut actions);
    assert_eq!((actions, app.pages.processes.dump_question.clone()), (vec![Action::ShowInExplorer(path.clone())], None));
    app.pages.processes.dump_done(Ok(path), &mut Vec::new());
    let mut actions = Vec::new();
    app.pages.processes.answer_dump(false, &mut actions);
    assert_eq!((actions, app.pages.processes.dump_question.clone()), (vec![], None));
    // A dump Windows refused: the status bar says why, nothing is asked.
    let mut said = Vec::new();
    app.pages.processes.dump_done(Err("Windows could not write the memory dump file.".into()), &mut said);
    for a in said {
        app.run_action(&ctx, a);
    }
    assert_eq!(app.message.as_ref().map(|(m, _)| m.as_str()), Some("Windows could not write the memory dump file."));
    assert_eq!(app.pages.processes.dump_question, None);
}
