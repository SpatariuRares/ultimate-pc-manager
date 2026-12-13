//! Stopping, pausing and resuming a scan, and the Stop question.

use super::*;

#[test]
fn stopping_a_scan_keeps_what_it_measured_so_far_without_a_result_line() {
    let d = DiskSpace::default();
    let (started, wait_started) = channel();
    d.scan_with(host("D:\\"), None, move |job| {
        deliver(job, vec![file(host("D:\\x\\a"), 10)]);
        started.send(()).unwrap();
        while !job.cancelled() {
            std::thread::sleep(Duration::from_millis(1));
        }
        deliver(job, vec![file(host("D:\\x\\b"), 999)]);
    });
    wait_started.recv().unwrap();
    d.stop_scan();
    std::thread::sleep(Duration::from_millis(20));
    let v = wait_phase(&d, Phase::Stopped);
    assert_eq!((v.running, v.files, v.bytes), (None, 1, 10));
    assert_eq!(v.root.as_deref(), Some(host("D:\\")));
    assert_eq!((v.finished, v.where_it_goes), (None, None));
}

#[test]
fn pause_holds_the_scanner_at_the_next_folder_and_resume_lets_it_finish() {
    let d = DiskSpace::default();
    let (go, kept_going) = two_step_scan(&d);
    assert_eq!(d.view().phase, Phase::Running);
    d.pause_scan();
    assert_eq!(d.view().phase, Phase::PausePending, "pending until the scanner reaches a folder");
    go.send(()).unwrap();
    let v = wait_phase(&d, Phase::Paused);
    assert_eq!((v.phase, v.files), (Phase::Paused, 1));
    assert!(v.running.is_some(), "a paused scan is still under way");
    assert!(kept_going.recv_timeout(Duration::from_millis(50)).is_err(), "held while paused");
    d.resume_scan();
    assert!(kept_going.recv_timeout(Duration::from_secs(2)).unwrap());
    let v = wait_idle(&d);
    assert_eq!((v.phase, v.files), (Phase::Finished, 2));
    assert!(v.finished.is_some());
}

#[test]
fn stopping_a_paused_scan_ends_it_without_a_result_line() {
    let d = DiskSpace::default();
    let (go, kept_going) = two_step_scan(&d);
    d.pause_scan();
    go.send(()).unwrap();
    wait_phase(&d, Phase::Paused);
    d.stop_scan();
    assert!(!kept_going.recv_timeout(Duration::from_secs(2)).unwrap(), "the scanner was told to stop");
    let v = wait_phase(&d, Phase::Stopped);
    assert_eq!((v.phase, v.files, v.running, v.finished), (Phase::Stopped, 1, None, None));
    assert!(!v.phase.saveable());
}

#[test]
fn stop_asks_first_and_keep_scanning_leaves_the_scan_alone() {
    let d = &mut DiskSpace::default();
    let (go, _kept_going) = two_step_scan(d);
    d.ask_stop(None);
    let ask = d.confirm.clone().expect("a question");
    assert_eq!(ask.title, format!("Stop scanning {}?", host("C:\\")));
    assert!(ask.text.starts_with("The scan is 10% through. "), "{}", ask.text);
    d.answer_stop(false, true);
    assert_eq!(d.confirm, None);
    assert_eq!(d.view().phase, Phase::Running);
    assert!(!d.suppress_stop_confirm, "Don't ask again only counts when stopping");
    d.ask_stop(None);
    d.answer_stop(true, false);
    assert_eq!(d.view().phase, Phase::Stopping);
    drop(go);
    assert_eq!(wait_phase(d, Phase::Stopped).files, 1, "what was measured stays on screen");
}

#[test]
fn dont_ask_again_is_remembered_in_its_setting_and_stops_at_once() {
    let d = &mut DiskSpace::default();
    let (go, _kept_going) = two_step_scan(d);
    d.ask_stop(None);
    d.answer_stop(true, true);
    assert_eq!(d.settings()["diskSpaceSuppressStopConfirm"], serde_json::json!(true));
    drop(go);
    wait_phase(d, Phase::Stopped);

    let d2 = &mut DiskSpace::default();
    d2.load_settings(&d.settings());
    let (go, _kept_going) = two_step_scan(d2);
    d2.ask_stop(None);
    assert_eq!(d2.confirm, None, "not asked again");
    assert_eq!(d2.view().phase, Phase::Stopping);
    drop(go);
}
