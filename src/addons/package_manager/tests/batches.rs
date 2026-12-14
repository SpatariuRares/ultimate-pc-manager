//! Series of installs and their journal.

use super::*;

// ------------------------------------------------------------ series

/// Installs `names` in series with the replies `prepare` sets up, and
/// waits for the series to end.
fn series_of(tag: &str, names: &[&str], prepare: impl FnOnce(&RecordingRunner)) -> (AddonHost, Arc<RecordingRunner>, Arc<Mutex<State>>, Commands, std::path::PathBuf) {
    let logs = scratch(tag);
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    prepare(&runner);
    act(&mut host, &commands, Command::InstallAll(names.iter().map(|n| pkg(n)).collect()));
    until("the series ends", || series_done(&view));
    (host, runner, view, commands, logs)
}

#[test]
fn a_failure_in_the_middle_of_a_series_stops_none_of_the_packages_after_it() {
    let (_host, runner, view, _, logs) = series_of("middle", &["A", "B", "C"], |runner| {
        exits(runner, "A", 0);
        exits(runner, "B", 1603);
        exits(runner, "C", 0);
    });
    assert_eq!(installed_ids(&runner), ["Vendor.A", "Vendor.B", "Vendor.C"]);
    assert_eq!(statuses(&view), named(&[("A", Status::Ok), ("B", Status::Failed("exit code 1603".into())), ("C", Status::Ok)]));
    let batch = batch_of(&view).unwrap();
    assert_eq!(batch.summary(WINDOWS), ["Installed: A and C.", "Failed: B (exit code 1603)."]);
    assert!(batch.items.iter().all(|i| i.log.as_ref().is_some_and(|l| l.starts_with(&logs))), "each package has its log");
    assert_eq!(lock_state(&view).busy, None, "the series gave the busy text back");
}

#[test]
fn a_series_installs_the_packages_needing_administrator_rights_first() {
    let logs = scratch("admin");
    let mut pm = PackageManager::on(System::Windows);
    pm.logs = logs.clone();
    pm.needs_admin = |_, _, id| Some(id == "Vendor.C");
    let (view, commands) = (pm.view(), pm.commands());
    let (mut host, runner) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(pm))], &json!({ ID: { "enabled": true } }));
    for n in ["A", "B", "C"] {
        exits(&runner, n, 0);
    }
    act(&mut host, &commands, Command::InstallAll(vec![pkg("A"), pkg("B"), pkg("C")]));
    until("the series ends", || series_done(&view));
    assert_eq!(installed_ids(&runner), ["Vendor.C", "Vendor.A", "Vendor.B"]);
    assert_eq!(statuses(&view).iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["C", "A", "B"]);
}

#[test]
fn a_closed_uac_prompt_cancels_its_package_and_the_series_goes_on() {
    let (_host, runner, view, ..) = series_of("uac", &["A", "B", "C"], |runner| {
        exits(runner, "A", 0);
        exits(runner, "B", 1602);
        exits(runner, "C", 3010);
    });
    assert_eq!(installed_ids(&runner).len(), 3);
    assert_eq!(statuses(&view), named(&[("A", Status::Ok), ("B", Status::Cancelled), ("C", Status::OkRestart)]));
    assert_eq!(batch_of(&view).unwrap().summary(WINDOWS), ["Installed: A.", "Installed, restart Windows to finish: C.", "Cancelled: B."]);
}

#[test]
fn an_installed_package_is_skipped_without_running_winget() {
    let logs = scratch("skip");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    exits(&runner, "B", 0);
    act(&mut host, &commands, Command::InstallAll(vec![Found { installed: true, ..pkg("A") }, pkg("B")]));
    until("the series ends", || series_done(&view));
    assert_eq!(installed_ids(&runner), ["Vendor.B"]);
    assert_eq!(statuses(&view), named(&[("A", Status::Skipped("already installed".into())), ("B", Status::Ok)]));
}

#[test]
fn stop_during_a_held_install_lets_it_finish_and_starts_no_other() {
    let logs = scratch("stop");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    runner.hold();
    act(&mut host, &commands, Command::InstallAll(vec![pkg("A"), pkg("B"), pkg("C")]));
    until("installing A", || installed_ids(&runner).len() == 1);
    act(&mut host, &commands, Command::StopAfterCurrent);
    assert!(batch_of(&view).unwrap().stopping);
    assert_eq!(statuses(&view)[0].1, Status::Running);
    exits(&runner, "A", 0);
    runner.release();
    until("the series ends", || series_done(&view));
    assert_eq!(installed_ids(&runner), ["Vendor.A"]);
    let stopped = Status::NotStarted("the series was stopped".into());
    assert_eq!(statuses(&view), named(&[("A", Status::Ok), ("B", stopped.clone()), ("C", stopped)]));
    assert!(!host.is_stopping(ID) && host.is_enabled(ID));
}

#[test]
fn turned_off_during_a_held_install_it_finishes_that_one_then_turns_off() {
    let logs = scratch("seriesoff");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    runner.hold();
    act(&mut host, &commands, Command::InstallAll(vec![pkg("A"), pkg("B")]));
    until("installing A", || installed_ids(&runner).len() == 1);
    host.set_enabled(ID, false);
    assert!(host.is_stopping(ID), "it will turn off when the series ends");
    exits(&runner, "A", 0);
    runner.release();
    until("the series ends", || series_done(&view));
    assert_eq!(installed_ids(&runner), ["Vendor.A"]);
    assert_eq!(statuses(&view), named(&[("A", Status::Ok), ("B", Status::NotStarted("Package Manager was turned off".into()))]));
    until("off", || host.settle() == [ID]);
}

#[test]
fn retrying_installs_only_the_failed_packages_again() {
    let (mut host, runner, view, commands, _) = series_of("retry", &["A", "B", "C"], |runner| {
        exits(runner, "A", 0);
        exits(runner, "B", 1603);
        exits(runner, "C", 0);
    });
    exits(&runner, "B", 0);
    act(&mut host, &commands, Command::RetryFailed);
    until("the retry ends", || series_done(&view) && statuses(&view).len() == 1);
    assert_eq!(installed_ids(&runner), ["Vendor.A", "Vendor.B", "Vendor.C", "Vendor.B"]);
    assert_eq!(statuses(&view), named(&[("B", Status::Ok)]));
    assert_eq!(batch_of(&view).unwrap().summary(WINDOWS), ["B was installed."]);
}

#[test]
fn retry_is_accepted_as_soon_as_the_series_shows_it_is_done() {
    for n in 0..30 {
        let logs = scratch(&format!("retry-now{n}"));
        let (mut host, runner, view, commands) = host_with_logs(&logs);
        exits(&runner, "A", 1603);
        act(&mut host, &commands, Command::InstallAll(vec![pkg("A")]));
        // The page never shows the series done while it still holds the
        // busy text (Retry would be refused).
        loop {
            let st = lock_state(&view);
            if st.batch.as_ref().is_some_and(|b| b.done) {
                assert_eq!(st.busy, None, "run {n}: done while still busy");
                break;
            }
        }
        runner.hold();
        act(&mut host, &commands, Command::RetryFailed);
        assert!(lock_state(&view).busy.is_some(), "run {n}: the retry was refused");
        runner.release();
        until("the retry ends", || series_done(&view) && lock_state(&view).busy.is_none());
        let _ = std::fs::remove_dir_all(&logs);
    }
}

fn drivers_request() -> Request {
    Request { addon: "drivers", name: "Drivers", work: Work::Install, items: vec![("inf".into(), "x".into())] }
}

#[test]
fn closing_the_app_while_a_series_waits_for_the_queue_installs_nothing_and_keeps_the_journal_unfinished() {
    let logs = scratch("close-waiting");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    let held = host.context().install_queue().enter(drivers_request(), |_| {}).unwrap();
    act(&mut host, &commands, Command::InstallAll(vec![pkg("A"), pkg("B")]));
    until("waiting", || host.context().install_queue().waiting() == 2);
    assert_eq!(host.close_questions().len(), 1);
    host.close();
    until("the app can close while Drivers still holds the queue", || host.can_close());
    drop(held);
    assert!(installed_ids(&runner).is_empty(), "nothing installed");
    assert!(statuses(&view).iter().all(|(_, s)| matches!(s, Status::NotStarted(_))), "{:?}", statuses(&view));
    assert_eq!(journal(&logs)["finished"], json!(false));
    let _ = std::fs::remove_dir_all(&logs);
}

/// Turned off while its series waits: the queue freeing up afterwards
/// never starts an install. (The order is fixed: a release that comes
/// before the turn-off may legitimately start the install.)
#[test]
fn turned_off_as_the_queue_frees_up_its_series_never_installs() {
    let logs = scratch("off-race");
    let (mut host, runner, _view, commands) = host_with_logs(&logs);
    let queue = host.context().install_queue().clone();
    let held = queue.enter(drivers_request(), |_| {}).unwrap();
    act(&mut host, &commands, Command::InstallAll(vec![pkg("A")]));
    until("waiting", || queue.waiting() == 1);
    host.set_enabled(ID, false);
    drop(held);
    until("off", || {
        host.settle();
        !host.is_stopping(ID)
    });
    // Give a series that wrongly went on time to start its install.
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(installed_ids(&runner).is_empty(), "it installed after being turned off");
    let _ = std::fs::remove_dir_all(&logs);
}

#[test]
fn the_page_shows_who_holds_the_install_queue_and_how_many_items_wait() {
    let logs = scratch("queue-line");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    assert!(!page_text(|ui, pc| host.ui(ID, ui, pc)).contains("Install queue"), "nothing while the queue is free");
    let held = host.context().install_queue().enter(drivers_request(), |_| {}).unwrap();
    assert!(page_text(|ui, pc| host.ui(ID, ui, pc)).contains("Install queue: Drivers is installing 1 item."));
    act(&mut host, &commands, Command::InstallAll(vec![pkg("A"), pkg("B")]));
    until("waiting", || host.context().install_queue().waiting() == 2);
    assert!(page_text(|ui, pc| host.ui(ID, ui, pc)).contains("Install queue: Drivers is installing 1 item; 2 items wait."));
    exits(&runner, "A", 0);
    exits(&runner, "B", 0);
    drop(held);
    until("the series ends", || series_done(&view));
    assert!(!page_text(|ui, pc| host.ui(ID, ui, pc)).contains("Install queue"), "its own job is not shown as another's");
    let _ = std::fs::remove_dir_all(&logs);
}

#[test]
fn a_series_that_panics_ends_its_batch_so_the_app_can_close_and_retry() {
    let pm = PackageManager::on(System::Windows);
    let series = Series::new(&pm.state, &Generation::default(), |s: &mut State| &mut s.busy);
    assert!(series.start(Some("Installing 2 packages\u{2026}".into()), true, |run| {
        run.follow().batch = Some(Batch { items: vec![Item::new(pkg("A"), false), Item::new(pkg("B"), false)], ..Batch::default() });
        let _end = EndBatch(run);
        run.follow().batch.as_mut().unwrap().items[0].set(Status::Running);
        panic!("an item broke");
    }));
    until("the series ends", || series_done(&pm.state) && !series.running());
    assert_eq!(lock_state(&pm.state).busy, None);
    assert_eq!(
        statuses(&pm.state),
        named(&[("A", Status::Failed("Package Manager stopped unexpectedly".into())), ("B", Status::NotStarted("Package Manager stopped unexpectedly".into()))])
    );
    assert_eq!(pm.close_reason(), None, "closing the app is not held up");
    assert_eq!(batch::failed(&batch_of(&pm.state).unwrap().items).len(), 2, "both can be retried");
}

#[test]
fn the_log_folder_and_a_failed_package_log_open() {
    let (mut host, runner, view, commands, logs) = series_of("folder", &["A"], |runner| exits(runner, "A", 1603));
    // The series' own runs (its check after the install) may still be
    // recorded after it ends: look for the Open among the launches made
    // since the command, not only at the very end.
    let opened_since = |from: usize, path: &std::path::Path| {
        let (wanted, runner) = (Launch::Open(path.to_string_lossy().into_owned()), &runner);
        move || runner.launches().get(from..).is_some_and(|l| l.contains(&wanted))
    };
    let before = runner.launches().len();
    act(&mut host, &commands, Command::OpenLogs);
    until("the log folder opens", opened_since(before, &logs));
    let log = batch_of(&view).unwrap().items[0].log.clone().unwrap();
    let before = runner.launches().len();
    act(&mut host, &commands, Command::OpenItemLog(0));
    until("the failed package's log opens", opened_since(before, &log));
    let _ = std::fs::remove_dir_all(&logs);
}

#[test]
fn a_series_install_also_notes_the_agreements() {
    let (host, ..) = series_of("seriesnote", &["A"], |runner| exits(runner, "A", 0));
    assert_eq!(host.settings(ID), Some(json!({ "agreementsNoted": true })));
}

// ------------------------------------------------------- journal (#115)

#[test]
fn a_series_writes_its_journal_and_updates_it_at_each_change() {
    let logs = scratch("journal");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    runner.hold();
    act(&mut host, &commands, Command::InstallAll(vec![pkg("A"), pkg("B")]));
    until("installing A", || installed_ids(&runner).len() == 1);
    until("A noted running", || journal_statuses(&logs) == pairs(&[("Vendor.A", "running"), ("Vendor.B", "pending")]));
    let j = journal(&logs);
    assert_eq!(j["finished"], json!(false));
    assert!(j["run"].is_string() && j["started"].is_u64(), "{j}");
    assert_eq!(j["logs"], json!(logs.to_string_lossy()));
    exits(&runner, "A", 0);
    exits(&runner, "B", 1603);
    runner.release();
    until("the series ends", || series_done(&view));
    let j = journal(&logs);
    assert_eq!(journal_statuses(&logs), pairs(&[("Vendor.A", "ok"), ("Vendor.B", "failed")]));
    assert_eq!((j["entries"][0]["code"].clone(), j["entries"][1]["code"].clone()), (json!(0), json!(1603)));
    assert_eq!(j["entries"][1]["why"], json!("exit code 1603"));
    let log = batch_of(&view).unwrap().items[1].log.clone().unwrap();
    assert_eq!(j["entries"][1]["log"], json!(log.to_string_lossy()));
    assert_eq!(j["finished"], json!(true), "the series ran to its end");
}

#[test]
fn a_series_stopped_after_the_current_package_leaves_its_journal_unfinished() {
    let logs = scratch("journalstop");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    runner.hold();
    act(&mut host, &commands, Command::InstallAll(vec![pkg("A"), pkg("B")]));
    until("installing A", || installed_ids(&runner).len() == 1);
    act(&mut host, &commands, Command::StopAfterCurrent);
    exits(&runner, "A", 0);
    runner.release();
    until("the series ends", || series_done(&view));
    assert_eq!(journal_statuses(&logs), pairs(&[("Vendor.A", "ok"), ("Vendor.B", "not_started")]));
    assert_eq!(journal(&logs)["finished"], json!(false));
}

const INTERRUPTED: &str = r#"{ "run": "run-000000000000001-000000", "started": 1700000000, "finished": false, "logs": "C:\\logs", "entries": [
        { "name": "A", "catalog": "winget", "id": "Vendor.A", "version": "1.0", "status": "ok", "code": 0 },
        { "name": "B", "catalog": "winget", "id": "Vendor.B", "version": "1.0", "status": "running" },
        { "name": "C", "catalog": "winget", "id": "Vendor.C", "version": "1.0", "status": "not_started", "why": "the series was stopped" },
        { "name": "D", "catalog": "winget", "id": "Vendor.D", "version": "1.0", "status": "skipped", "why": "already installed" }
    ] }"#;

/// A host started with an interrupted journal from an earlier run.
fn host_after_an_interrupted_run(tag: &str) -> (AddonHost, Arc<RecordingRunner>, Arc<Mutex<State>>, Commands, std::path::PathBuf) {
    host_after_an_interrupted_run_on(tag, Availability::everything())
}

/// [`host_after_an_interrupted_run`] on a system with `availability`.
fn host_after_an_interrupted_run_on(tag: &str, availability: Availability) -> (AddonHost, Arc<RecordingRunner>, Arc<Mutex<State>>, Commands, std::path::PathBuf) {
    let logs = scratch(tag);
    std::fs::create_dir_all(logs.join("journal")).unwrap();
    std::fs::write(logs.join("journal").join("run-000000000000001-000000.json"), INTERRUPTED).unwrap();
    let (host, runner, view, commands) = host_with_logs_on(&logs, availability);
    (host, runner, view, commands, logs)
}

const OFFER: &str = "The last run was interrupted: 2 of 4 done.";

#[test]
fn continuing_an_interrupted_run_installs_only_the_missing_packages() {
    let (mut host, runner, view, commands, logs) = host_after_an_interrupted_run("resume");
    let text = page_text(|ui, pc| host.ui(ID, ui, pc));
    assert!(text.contains(OFFER) && text.contains("Continue") && text.contains("Ignore"), "{text}");
    exits(&runner, "B", 0);
    exits(&runner, "C", 0);
    act(&mut host, &commands, Command::ContinueInterrupted);
    until("the resumed series ends", || series_done(&view));
    assert_eq!(installed_ids(&runner), ["Vendor.B", "Vendor.C"]);
    assert!(!page_text(|ui, pc| host.ui(ID, ui, pc)).contains(OFFER), "offered once");
    let old: serde_json::Value = serde_json::from_slice(&std::fs::read(logs.join("journal").join("run-000000000000001-000000.json")).unwrap()).unwrap();
    assert_eq!(old["finished"], json!(true), "continued: not offered again");
    assert_eq!(journal_statuses(&logs), pairs(&[("Vendor.B", "ok"), ("Vendor.C", "ok")]), "the resumed series has its own journal");
}

#[test]
fn an_update_series_is_journalled_and_continued_as_updates() {
    let logs = scratch("resumeupdate");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    runner.hold();
    act(&mut host, &commands, Command::UpdateAll(vec![pkg("A"), pkg("B")]));
    until("updating A", || winget_runs(&runner, "upgrade").len() == 1);
    act(&mut host, &commands, Command::StopAfterCurrent);
    exits(&runner, "A", 0);
    runner.release();
    until("the series ends", || series_done(&view));
    assert_eq!(journal_statuses(&logs), pairs(&[("Vendor.A", "ok"), ("Vendor.B", "not_started")]));
    assert_eq!(journal(&logs)["finished"], json!(false));
    assert_eq!(journal(&logs)["updating"], json!(true));
    let (mut again, runner, view, commands) = host_with_logs(&logs);
    assert!(page_text(|ui, pc| again.ui(ID, ui, pc)).contains("The last run was interrupted: 1 of 2 done."));
    exits(&runner, "B", 0);
    act(&mut again, &commands, Command::ContinueInterrupted);
    until("the resumed series ends", || series_done(&view));
    assert!(winget_runs(&runner, "install").is_empty(), "continued as updates, not installs");
    assert_eq!(winget_runs(&runner, "upgrade").len(), 1);
    assert!(lock_state(&view).batch.as_ref().is_some_and(|b| b.kind == Kind::Update));
    assert_eq!(journal_statuses(&logs), pairs(&[("Vendor.B", "ok")]));
}

#[test]
fn an_interrupted_run_is_offered_at_start_in_the_status_bar_without_opening_the_page() {
    let (mut host, _runner, view, commands, _logs) = host_after_an_interrupted_run("startnotice");
    let text = status_bar_text(&mut host);
    assert!(text.contains(tr(INTERRUPTED_NOTICE)), "{text}");
    assert!(lock_state(&view).interrupted.is_some());
    act(&mut host, &commands, Command::IgnoreInterrupted);
    assert!(!status_bar_text(&mut host).contains(tr(INTERRUPTED_NOTICE)), "gone once answered");
}

#[test]
fn without_its_source_an_interrupted_run_is_neither_read_nor_offered() {
    let (mut host, runner, view, _commands, _logs) = host_after_an_interrupted_run_on("nosource", Availability::everything_without(&[words::SOURCE]));
    assert!(lock_state(&view).interrupted.is_none(), "the journal is not read");
    assert!(!status_bar_text(&mut host).contains(tr(INTERRUPTED_NOTICE)));
    assert!(runner.launches().is_empty());
}

#[test]
fn ignoring_an_interrupted_run_installs_nothing_and_closes_it() {
    let (mut host, runner, view, commands, logs) = host_after_an_interrupted_run("ignore");
    act(&mut host, &commands, Command::IgnoreInterrupted);
    assert!(!page_text(|ui, pc| host.ui(ID, ui, pc)).contains(OFFER));
    assert_eq!(lock_state(&view).batch, None);
    assert!(winget_runs(&runner, "install").is_empty());
    assert_eq!(journal(&logs)["finished"], json!(true));
    let (mut again, ..) = host_with_logs(&logs);
    assert!(!page_text(|ui, pc| again.ui(ID, ui, pc)).contains(OFFER), "not offered at the next start");
}

#[test]
fn closing_the_app_during_a_series_asks_first_then_finishes_the_current_package_only() {
    let logs = scratch("close");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    assert!(host.close_questions().is_empty(), "nothing runs: the app closes without asking");
    runner.hold();
    act(&mut host, &commands, Command::InstallAll(vec![pkg("A"), pkg("B")]));
    until("installing A", || installed_ids(&runner).len() == 1);
    let questions = host.close_questions();
    assert_eq!(questions.len(), 1, "{questions:?}");
    assert!(questions[0].contains("series of installs is running"), "{questions:?}");
    host.close();
    assert!(!host.can_close(), "the current package finishes first");
    exits(&runner, "A", 0);
    runner.release();
    until("the app can close", || host.can_close());
    assert_eq!(installed_ids(&runner), ["Vendor.A"]);
    assert_eq!(statuses(&view)[0].1, Status::Ok);
    assert!(matches!(statuses(&view)[1].1, Status::NotStarted(_)));
    assert_eq!(journal_statuses(&logs), pairs(&[("Vendor.A", "ok"), ("Vendor.B", "not_started")]));
    assert_eq!(journal(&logs)["finished"], json!(false), "offered at the next start");
    let mut section = json!({});
    host.write_section(&mut section);
    assert_eq!(section[ID]["enabled"], json!(true), "closing the app does not turn it off");
}

#[test]
fn closing_the_app_right_after_a_series_is_accepted_asks_first() {
    let logs = scratch("close-at-start");
    let gate = Arc::new(Mutex::new(()));
    let mut pm = PackageManager::on(System::Windows);
    pm.logs = logs.clone();
    pm.journals = logs.join("journal");
    pm.job_gate = Some(gate.clone());
    let commands = pm.commands();
    let (mut host, runner) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(pm))], &json!({ ID: { "enabled": true } }));
    runner.hold();
    // The series' job is started but has not run yet.
    let held = lock_state(&gate);
    act(&mut host, &commands, Command::InstallAll(vec![pkg("A"), pkg("B")]));
    let questions = host.close_questions();
    assert_eq!(questions.len(), 1, "a series accepted asks before the app closes: {questions:?}");
    assert!(questions[0].contains("series of installs is running (0 of 2 done)"), "{questions:?}");
    drop(held);
    until("installing A", || installed_ids(&runner).len() == 1);
    host.close();
    exits(&runner, "A", 0);
    runner.release();
    until("the app can close", || host.can_close());
}
