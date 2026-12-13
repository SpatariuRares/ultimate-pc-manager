//! The status strip, the band and the menu: phase words, time left,
//! skipped folders, progress and the LED strip.

use super::*;

#[test]
fn the_status_strip_gives_the_last_scans_time_or_not_scanned() {
    assert_eq!(View::default().strip_last(), "Not scanned");
    let d = DiskSpace::default();
    d.scan_with(host("R:\\"), None, |job| deliver(job, vec![file(host("R:\\a"), 10)]));
    let last = wait_idle(&d).strip_last();
    assert!(last.starts_with("Done today at "), "{last}");
    assert_eq!(last.len(), "Done today at 14:03".len(), "{last}");
}

#[test]
fn while_a_scan_runs_the_status_strip_does_not_say_not_scanned() {
    for phase in [Phase::Running, Phase::PausePending, Phase::Paused, Phase::Stopping] {
        let v = View { running: Some(host_owned("R:\\")), root: Some(host_owned("R:\\")), phase, ..View::default() };
        assert_eq!(v.strip_last(), "", "{phase:?}");
    }
    assert_eq!(View::default().strip_last(), "Not scanned", "before any scan it still says so");
}

#[test]
fn the_history_note_is_in_the_past_tense_once_the_scan_is_saved() {
    assert_eq!(crate::i18n::t(history::SAVED), "Saved to History");
    assert_eq!(View::default().history_note(), Some(crate::i18n::t(history::SAVED_NOTE)), "before any scan: what will happen");
    let running = View { running: Some(host_owned("R:\\")), phase: Phase::Running, ..View::default() };
    assert_eq!(running.history_note(), None, "while measuring the strip says the scan keeps running instead");
    let saving = View { root: Some(host_owned("R:\\")), phase: Phase::Finished, ..View::default() };
    assert_eq!(saving.history_note(), None, "finished, not saved yet: no promise in the future tense");
    let saved = View { saved: true, ..saving };
    assert_eq!(saved.history_note(), Some(crate::i18n::t(history::SAVED)));
    let stopped = View { root: Some(host_owned("R:\\")), phase: Phase::Stopped, ..View::default() };
    assert_eq!(stopped.history_note(), None);

    let store = TempStore::new("addon-saved-note");
    let d = with_history(&store);
    d.scan_with(host("R:\\"), None, r_scan);
    wait_saved(&d, 1);
    let v = d.view();
    assert!(v.saved, "the finished scan is in History");
    assert_eq!(v.history_note(), Some(crate::i18n::t(history::SAVED)));
    let id = d.history().entries[0].id.clone();
    d.scan_with(host("Q:\\"), None, |job| deliver(job, vec![file(host("Q:\\x"), 1)]));
    wait_idle(&d);
    d.open_saved(&id);
    wait_no_thread(&d);
    assert!(d.view().saved, "a scan opened from History is in History");
}

#[test]
fn a_stopped_scan_is_not_said_to_be_saved() {
    let store = TempStore::new("addon-stopped-note");
    let d = with_history(&store);
    let (stopped, wait_stopped) = channel();
    d.scan_with(host("R:\\"), None, move |job| {
        r_scan(job);
        while !job.cancelled() {
            std::thread::sleep(Duration::from_millis(1));
        }
        stopped.send(()).unwrap();
    });
    d.stop_scan();
    wait_stopped.recv().unwrap();
    let v = wait_phase(&d, Phase::Stopped);
    assert!(!v.saved);
    assert_eq!(v.history_note(), None);
}

#[test]
fn a_finished_scan_has_the_mint_dot_and_only_a_running_one_spins() {
    let t = crate::theme::Theme::of(crate::theme::Mode::Dark);
    use crate::widgets::parts::Mark;
    assert_eq!(page::status_mark(Phase::Finished, &t), Mark::Dot(t.green), "finished: mint, never amber");
    assert_ne!(t.green, t.amber);
    assert_eq!(page::status_mark(Phase::Running, &t), Mark::Busy, "the one spinner");
    for p in [Phase::PausePending, Phase::Paused, Phase::Stopping, Phase::Stopped] {
        assert_eq!(page::status_mark(p, &t), Mark::Dot(t.amber), "{p:?}");
    }
    assert_eq!(page::status_mark(Phase::Idle, &t), Mark::None);
    assert_eq!(page::strip_dot(Phase::Finished, &t), Some(t.green), "the strip's Finished has the same mint dot");
    assert_eq!(page::strip_dot(Phase::Running, &t), None, "no second spinner in the strip");
    assert_eq!(page::strip_dot(Phase::Idle, &t), None);
}

#[test]
fn the_status_strip_names_each_state() {
    let v = View::default();
    assert_eq!((v.phase.label(), v.strip_last().as_str()), ("Idle", "Not scanned"), "before any scan");

    let d = DiskSpace::default();
    let (go, kept_going) = two_step_scan(&d);
    d.pause_scan();
    go.send(()).unwrap();
    assert_eq!(wait_phase(&d, Phase::Paused).phase.label(), "Paused");
    d.resume_scan();
    assert!(kept_going.recv_timeout(Duration::from_secs(2)).unwrap());
    let v = wait_idle(&d);
    assert_eq!(v.phase.label(), "Finished");
    assert!(v.strip_last().starts_with("Done today at "), "{}", v.strip_last());

    let d = DiskSpace::default();
    let (go, kept_going) = two_step_scan(&d);
    d.stop_scan();
    go.send(()).unwrap();
    assert!(!kept_going.recv_timeout(Duration::from_secs(2)).unwrap());
    let v = wait_phase(&d, Phase::Stopped);
    assert_eq!(v.phase.label(), "Partial");
    let last = v.strip_last();
    assert!(last.starts_with("Partial today at "), "{last}");
    assert_eq!(last.len(), "Partial today at 14:03".len(), "{last}");
}

/// A fake scan of `root` (`expected` bytes in use) that has counted
/// `bytes` and waits for the returned sender.
fn drive_scan_at(d: &DiskSpace, root: &str, expected: Option<u64>, bytes: u64) -> std::sync::mpsc::Sender<()> {
    let (go, wait_go) = channel::<()>();
    let (delivered, wait_delivered) = channel();
    let at = Path::new(root).join("a").display().to_string();
    d.scan_with(root, expected, move |job| {
        deliver(job, vec![file(&at, bytes)]);
        delivered.send(()).unwrap();
        let _ = wait_go.recv();
    });
    wait_delivered.recv().unwrap();
    go
}

#[test]
fn a_drive_scan_half_way_after_n_seconds_has_about_n_seconds_left() {
    let d = DiskSpace::default();
    let go = drive_scan_at(&d, host("C:\\"), Some(1000), 500);
    d.advance_clock(Duration::from_secs(40));
    assert_eq!(d.view().left.as_deref(), Some("about 40 s left"));
    d.advance_clock(Duration::from_secs(140));
    assert_eq!(d.view().left.as_deref(), Some("about 3 min left"), "180 s in, half way");
    go.send(()).unwrap();
    assert_eq!(wait_idle(&d).left, None, "nothing is left once finished");
}

#[test]
fn no_time_left_in_the_first_seconds_nor_for_a_folder_without_a_size() {
    let d = DiskSpace::default();
    let go = drive_scan_at(&d, host("C:\\"), Some(1000), 500);
    d.advance_clock(Duration::from_secs(2));
    assert_eq!(d.view().left, None, "too early to tell");
    go.send(()).unwrap();
    wait_idle(&d);

    let d = DiskSpace::default();
    let go = drive_scan_at(&d, host("R:\\folder"), None, 500);
    d.advance_clock(Duration::from_secs(40));
    assert_eq!(d.view().left, None, "a folder has no expected size");
    go.send(()).unwrap();
}

#[test]
fn time_spent_paused_does_not_count_toward_the_time_left() {
    let d = DiskSpace::default();
    let go = drive_scan_at(&d, host("C:\\"), Some(1000), 500);
    d.advance_clock(Duration::from_secs(20));
    d.pause_scan();
    d.advance_clock(Duration::from_secs(600));
    assert_eq!(d.view().left, None, "nothing is estimated while paused");
    d.resume_scan();
    d.advance_clock(Duration::from_secs(20));
    assert_eq!(d.view().left.as_deref(), Some("about 40 s left"), "40 s running, half way: the 10 min paused do not count");
    // A second pause adds up with the first.
    d.pause_scan();
    d.advance_clock(Duration::from_secs(300));
    d.resume_scan();
    assert_eq!(d.view().left.as_deref(), Some("about 40 s left"));
    go.send(()).unwrap();
    wait_idle(&d);
}

#[test]
fn skipped_folders_give_an_example_and_say_when_only_the_system_can_read_them() {
    let scan = |events: Vec<Event>| {
        let d = DiskSpace::default();
        d.scan_with("R", None, move |job| deliver(job, events));
        wait_idle(&d).skipped_why
    };
    let p = |s: &str| PathBuf::from(s);
    let x = |s: &str| path_text(Path::new(s));
    assert_eq!(scan(vec![Event::Unreadable(p("R/gone"))]), Some(format!("For example {}.", x("R/gone"))));
    assert_eq!(
        scan(vec![Event::Unreadable(p("R/gone")), Event::Denied(p("R/locked"))]),
        Some(format!("For example {}. It is readable only by the system.", x("R/locked"))),
        "the example is one only the system can read"
    );
    assert_eq!(
        scan(vec![Event::Denied(p("R/a")), Event::Denied(p("R/b"))]),
        Some(format!("For example {}. They are readable only by the system.", x("R/a")))
    );
    assert_eq!(scan(vec![file("R/f", 5)]), None, "nothing skipped");
}

#[test]
fn the_disk_space_menu_offers_what_the_scan_allows_and_its_commands_act() {
    let store = TempStore::new("addon-menu");
    let tree = TempTree::new("addon-menu");
    tree.file("a/movie.mkv", 5_000);
    let folder = tree.0.display().to_string();
    let disks = vec![DiskRow { mount: host("C:\\").into(), total: 1000, free: 400, ..Default::default() }];
    let mut d = with_history(&store);

    d.target = Some(Target::Drive("F:\\".into()));
    let m = d.menu(&disks);
    assert_eq!((m.start.as_str(), m.can_start, m.running, m.can_clear), ("Start: measure F:\\", false, false, false), "F:\\ is unplugged");

    d.command(Command::Target(Target::Folder(folder.clone())), &disks);
    d.command(Command::Group(Group::FileType), &disks);
    d.command(Command::View(Drawing::Block), &disks);
    assert_eq!((d.group, d.drawing), (Group::FileType, Drawing::Block));
    let m = d.menu(&disks);
    assert_eq!((m.start, m.can_start), (format!("Start: measure {folder}"), true));

    d.command(Command::Start, &disks);
    wait_saved(&d, 1);
    let m = d.menu(&disks);
    assert_eq!((m.start, m.can_start, m.running, m.can_clear), (format!("Start: measure {folder} again"), true, false, true));

    d.command(Command::ClearHistory, &disks);
    assert!(d.clear_question().is_some(), "Clear History… asks first");
}

#[test]
fn during_a_scan_the_menu_pauses_resumes_and_stops_it() {
    let disks = Vec::new();
    let d = &mut DiskSpace::default();
    let (go, _kept_going) = two_step_scan(d);
    let m = d.menu(&disks);
    assert_eq!((m.can_start, m.running, m.pause), (false, true, "Pause"));
    d.command(Command::Pause, &disks);
    go.send(()).unwrap();
    wait_phase(d, Phase::Paused);
    assert_eq!(d.menu(&disks).pause, "Resume");
    d.command(Command::Resume, &disks);
    assert_eq!(d.view().phase, Phase::Running);
    d.command(Command::Stop, &disks);
    assert!(d.confirm.is_some(), "Stop asks first, as the toolbar's does");
}

fn locked_folders(job: &Job) {
    let mut events: Vec<Event> = (0..10).map(|i| Event::Unreadable(PathBuf::from(format!("R/locked/{i}")))).collect();
    events.push(file("R/open/f", 5));
    deliver(job, events);
}

#[test]
fn skipped_folders_give_a_note_with_up_to_eight_examples_until_dismissed() {
    let d = DiskSpace::default();
    d.scan_with("R", None, locked_folders);
    let v = wait_idle(&d);
    assert_eq!(v.unreadable, 10);
    assert_eq!(v.skipped, text::skipped(10, true));
    assert_eq!(v.skipped_examples.len(), 8);
    assert_eq!(v.skipped_examples[0], path_text(Path::new("R/locked/0")));

    d.dismiss_skipped();
    let v = d.view();
    assert_eq!((v.skipped, v.skipped_examples.len()), (None, 0), "Dismiss hides the note");
    assert_eq!(v.unreadable, 10, "the count stays");

    d.scan_with("R", None, locked_folders);
    assert!(wait_idle(&d).skipped.is_some(), "a new scan shows its own note");
}

#[test]
fn a_scan_without_skipped_folders_has_no_note() {
    let d = DiskSpace::default();
    d.scan_with("R", None, |job| deliver(job, vec![file("R/a/f", 5)]));
    let v = wait_idle(&d);
    assert_eq!((v.skipped, v.skipped_examples.len()), (None, 0));
}

#[test]
fn a_drive_scan_shows_its_progress_against_the_used_space() {
    let d = DiskSpace::default();
    let (go, wait_go) = channel::<()>();
    let (delivered, wait_delivered) = channel();
    d.scan_with(host("C:\\"), Some(1000), move |job| {
        deliver(job, vec![file(host("C:\\a\\x"), 600), file(host("C:\\b\\y"), 40)]);
        delivered.send(()).unwrap();
        let _ = wait_go.recv();
    });
    wait_delivered.recv().unwrap();
    let v = d.view();
    assert_eq!(v.running.as_deref(), Some(host("C:\\")));
    assert_eq!(v.progress, Some(0.64));
    assert_eq!(text::progress(v.progress, v.files, v.bytes), "64% \u{00b7} 2 files \u{00b7} 640 B so far");
    assert_eq!(v.finished, None, "no result line while running");
    go.send(()).unwrap();
    let v = wait_idle(&d);
    assert_eq!(v.progress, None);
    assert_eq!(v.where_it_goes.as_deref(), Some(format!("a holds 600 B, most of what the scan counted on {}.", host("C:\\")).as_str()));
}

#[test]
fn a_finished_drive_scan_says_how_much_of_the_space_in_use_it_did_not_count() {
    let d = DiskSpace::default();
    let (go, wait_go) = channel::<()>();
    d.scan_with(host("C:\\"), Some(1000), move |job| {
        deliver(job, vec![file(host("C:\\a\\x"), 600), file(host("C:\\b\\y"), 40)]);
        let _ = wait_go.recv();
    });
    assert_eq!(d.view().unmeasured, None, "not while running");
    go.send(()).unwrap();
    let v = wait_idle(&d);
    assert_eq!(v.unmeasured, text::unmeasured(1000, 640, host("C:\\")));
    assert!(v.unmeasured.is_some());
    // A folder: no space in use to compare with.
    let v = finished_scan(vec![file(host("R:\\a"), 10)]);
    assert_eq!(v.unmeasured, None);
}

#[test]
fn the_led_strip_shows_the_share_of_used_space_only_for_drives_and_all_disks() {
    let view = |root: &str, running: bool, progress: Option<f32>, phase: Phase| View {
        root: Some(root.into()),
        running: running.then(|| root.to_string()),
        progress,
        phase,
        ..Default::default()
    };
    assert_eq!(View::default().strip_fill(), 0.0, "nothing measured yet");
    // A drive or All disks: the share of the used space counted so far.
    assert_eq!(view("C:\\", true, Some(0.25), Phase::Running).strip_fill(), 0.25);
    assert_eq!(view(target::ALL_DISKS, true, Some(0.5), Phase::Running).strip_fill(), 0.5);
    assert_eq!(view("C:\\", false, None, Phase::Finished).strip_fill(), 1.0, "a finished drive scan is full");
    assert_eq!(view("C:\\", false, None, Phase::Stopped).strip_fill(), 0.0, "a stopped one is not");
    // A folder has no known total: the strip stays empty, running or done.
    assert_eq!(view(r"C:\Users\spata\src", true, None, Phase::Running).strip_fill(), 0.0);
    assert_eq!(view(r"C:\Users\spata\src", false, None, Phase::Finished).strip_fill(), 0.0);
}
