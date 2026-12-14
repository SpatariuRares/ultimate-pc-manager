use super::*;
use crate::theme::Mode;
use std::sync::atomic::Ordering as AtomicOrdering;

/// 2026-11-18 22:04:09 local, in milliseconds.
const T0: i64 = 1_795_039_449_000;

fn ev(ms: i64, op: Op, bytes: u64, path: Option<&str>) -> FileEvent {
    FileEvent { ms: T0 + ms, op, bytes, path: path.map(str::to_string) }
}

fn sample() -> Vec<FileEvent> {
    vec![
        ev(2_208, Op::Open, 0, Some(r"C:\Users\spata\nordvpn.log")),
        ev(2_214, Op::Read, 4096, Some(r"C:\Users\spata\nordvpn.log")),
        ev(2_530, Op::Write, 512, Some(r"C:\Temp\state.json")),
        ev(2_600, Op::Read, 100, None),
        ev(3_002, Op::Rename, 0, Some(r"C:\Temp\old.tmp")),
        // The same file in other letters: one row.
        ev(3_410, Op::Write, 1024, Some(r"c:\users\SPATA\nordvpn.log")),
        ev(3_500, Op::Delete, 0, Some(r"C:\Temp\gone.tmp")),
        ev(3_600, Op::Write, 7, None),
    ]
}

fn fed(events: Vec<FileEvent>) -> Activity {
    let mut a = Activity::default();
    for e in events {
        a.add(e);
    }
    a
}

#[test]
fn the_totals_add_up_each_files_reads_writes_and_operations_and_keep_its_last_time() {
    let a = fed(sample());
    let totals: Vec<(&str, u64, u64, u64, i64)> = a.totals("").iter().map(|t| (t.path.as_str(), t.read, t.written, t.operations, t.last_ms - T0)).collect();
    assert_eq!(
        totals,
        [
            (r"C:\Users\spata\nordvpn.log", 4096, 1024, 3, 3_410),
            (r"C:\Temp\state.json", 0, 512, 1, 2_530),
            (r"C:\Temp\old.tmp", 0, 0, 1, 3_002),
            (r"C:\Temp\gone.tmp", 0, 0, 1, 3_500),
        ],
        "first seen first; a path in other letters is the same file"
    );
    let ops: Vec<Op> = a.recent("").iter().map(|e| e.op).collect();
    assert_eq!(ops, [Op::Open, Op::Read, Op::Write, Op::Rename, Op::Write, Op::Delete], "oldest first; unnamed ones are only counted");
    assert_eq!(a.unnamed(), 2);
}

#[test]
fn lost_events_count_from_the_last_clear_and_clear_empties_both_lists() {
    let mut a = fed(sample());
    a.set_lost(3);
    assert_eq!(a.lost(), 3);
    a.clear();
    assert!(a.recent("").is_empty() && a.totals("").is_empty());
    assert_eq!((a.lost(), a.unnamed()), (0, 0));
    a.set_lost(5);
    assert_eq!(a.lost(), 2, "only what was lost since Clear");
}

#[test]
fn recent_activity_keeps_the_newest_operations_up_to_its_cap() {
    let mut a = Activity::default();
    for i in 0..RECENT_CAP as i64 + 10 {
        a.add(ev(i, Op::Read, 1, Some(r"C:\a.bin")));
    }
    let recent = a.recent("");
    assert_eq!(recent.len(), RECENT_CAP);
    assert_eq!(recent[0].ms - T0, 10, "the oldest went first");
    assert_eq!(a.totals("")[0].operations, RECENT_CAP as u64 + 10, "the totals keep counting");
}

#[test]
fn totals_per_file_list_at_most_their_cap_and_the_footer_counts_the_files_left_out() {
    let mut a = Activity::default();
    let file = |i: usize| format!(r"C:\f\{i}.bin");
    for i in 0..TOTALS_CAP + 3 {
        a.add(ev(i as i64, Op::Write, 1, Some(&file(i))));
    }
    // Files beyond the cap seen again count once.
    a.add(ev(0, Op::Read, 1, Some(&file(TOTALS_CAP + 1).to_uppercase())));
    // A listed file goes on counting.
    a.add(ev(0, Op::Read, 9, Some(&file(0))));
    let totals = a.totals("");
    assert_eq!(totals.len(), TOTALS_CAP);
    assert_eq!((totals[0].read, totals[0].operations), (9, 2));
    assert!(!totals.iter().any(|t| t.path == file(TOTALS_CAP)), "the first file past the cap is not listed");
    assert_eq!(a.unlisted(), 3);
    assert!(a.footer().contains(&"3 more files not listed".to_string()), "{:?}", a.footer());
    assert_eq!(a.recent("").len(), RECENT_CAP, "Recent activity still shows them");
    a.clear();
    assert_eq!(a.unlisted(), 0);
    assert!(!a.footer().iter().any(|t| t.contains("not listed")), "said only when some are left out");
}

#[test]
fn events_dropped_on_a_full_feed_add_to_the_lost_count() {
    let mut a = fed(sample());
    a.set_lost(3);
    a.set_dropped(4);
    assert_eq!(a.lost(), 7);
    assert!(a.footer().contains(&"7 events lost by the trace".to_string()), "{:?}", a.footer());
    a.clear();
    a.set_dropped(6);
    assert_eq!(a.lost(), 2, "only what was dropped since Clear");
}

#[test]
fn a_full_feed_drops_events_without_blocking_and_counts_them() {
    let (feed, rx, dropped) = Feed::new(2);
    for i in 0..5 {
        assert!(feed.event(ev(i, Op::Read, 1, Some(r"C:\a.bin"))), "the window is still there");
    }
    assert_eq!(dropped.load(AtomicOrdering::Relaxed), 3);
    assert_eq!(rx.try_iter().count(), 2, "the first two wait for the window");
    assert!(feed.event(ev(9, Op::Read, 1, None)), "room again");
    drop(rx);
    assert!(!feed.event(ev(10, Op::Read, 1, None)), "the window is gone");
}

#[test]
fn the_filter_keeps_the_operations_and_files_whose_path_or_operation_match() {
    let a = fed(sample());
    let paths = |f: &str| a.recent(f).iter().map(|e| e.path.clone().unwrap()).collect::<Vec<_>>();
    assert_eq!(paths("TEMP"), [r"C:\Temp\state.json", r"C:\Temp\old.tmp", r"C:\Temp\gone.tmp"]);
    assert_eq!(a.recent("rename").len(), 1, "by operation too");
    assert_eq!(a.totals("state").iter().map(|t| t.path.as_str()).collect::<Vec<_>>(), [r"C:\Temp\state.json"]);
    assert!(a.recent("nothing like it").is_empty());
}

#[test]
fn copy_gives_the_rows_shown_as_tab_separated_lines() {
    let a = fed(sample());
    assert_eq!(
        a.copy_text("state"),
        "Time\tOperation\tBytes\tPath\r\n22:04:11.530\tWrite\t512 B\tC:\\Temp\\state.json"
    );
}

#[test]
fn memory_stays_bounded_however_many_files_the_trace_sees() {
    let mut a = Activity::default();
    for i in 0..TOTALS_CAP + UNLISTED_CAP + 25_000 {
        a.add(ev(i as i64, Op::Write, 1, Some(&format!(r"C:\f\{i}.bin"))));
    }
    assert_eq!((a.totals.len(), a.index.len()), (50_000, 50_000), "Totals per file");
    assert_eq!(a.recent.len(), 5000, "Recent activity");
    assert!(a.unlisted.len() <= 50_000, "the files not listed are not all kept: {}", a.unlisted.len());
    assert!(a.footer().contains(&"at least 50,000 more files not listed".to_string()), "{:?}", a.footer());
}

#[test]
fn the_filtered_view_is_built_again_only_when_the_filter_or_the_data_changed() {
    let mut a = fed(sample());
    let mut v = View::default();
    let paths = |v: &View, a: &Activity| v.recent.iter().map(|&i| a.recent_at(i).path.clone().unwrap()).collect::<Vec<_>>();
    v.refresh(&a, "temp");
    v.refresh(&a, "temp");
    assert_eq!(v.builds, 1, "same filter, same data");
    assert_eq!(paths(&v, &a), [r"C:\Temp\state.json", r"C:\Temp\old.tmp", r"C:\Temp\gone.tmp"]);
    assert_eq!(v.totals.len(), 3);
    v.refresh(&a, "state");
    assert_eq!((v.builds, v.recent.len(), v.totals.len()), (2, 1, 1), "the filter changed");
    a.set_lost(4);
    a.set_dropped(1);
    v.refresh(&a, "state");
    assert_eq!(v.builds, 2, "the footer's counts do not change the rows");
    a.add(ev(4_000, Op::Read, 8, Some(r"C:\Temp\STATE.json")));
    v.refresh(&a, "state");
    assert_eq!((v.builds, v.recent.len(), v.totals.len()), (3, 2, 1), "an operation came in");
    a.clear();
    v.refresh(&a, "state");
    assert_eq!((v.builds, v.recent.len(), v.totals.len()), (4, 0, 0), "Clear");
}

#[test]
fn frames_without_new_activity_reuse_the_filtered_view() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let (mut w, feed) = FileActivity::with_feed(26920, &[nordvpn()]);
    for e in sample() {
        feed.send(TraceMsg::Event(e)).unwrap();
    }
    texts(&ctx, &mut w);
    let built = w.view.builds;
    let shown = texts(&ctx, &mut w);
    assert_eq!(w.view.builds, built, "nothing new, nothing built");
    assert!(shown.iter().any(|t| t == r"C:\Temp\state.json"), "{shown:?}");
    feed.send(TraceMsg::Event(ev(5_000, Op::Open, 0, Some(r"C:\new.txt")))).unwrap();
    let shown = texts(&ctx, &mut w);
    assert_eq!(w.view.builds, built + 1);
    assert!(shown.iter().any(|t| t == r"C:\new.txt"), "{shown:?}");
}

#[test]
fn times_read_as_the_local_clock() {
    assert_eq!(time_text(T0 + 2_208), "22:04:11.208");
    assert_eq!(clock_text(T0 + 2_208), "22:04:11");
}

fn nordvpn() -> ProcRow {
    ProcRow { pid: 26920, name: "NordVPN.exe".into(), status: "Running".into(), ..Default::default() }
}

/// The texts one frame of the window drew (a window is only sized on
/// its first frame, so a first one is drawn unseen), and the actions.
fn frame(ctx: &egui::Context, w: &mut FileActivity, events: Vec<egui::Event>) -> (Vec<(String, egui::Rect)>, Vec<Action>) {
    frame_as(ctx, w, events, Availability::everything())
}

/// The same on a system with only the facilities `availability` has.
fn frame_as(ctx: &egui::Context, w: &mut FileActivity, events: Vec<egui::Event>, availability: Availability) -> (Vec<(String, egui::Rect)>, Vec<Action>) {
    let procs = [nordvpn()];
    let mut width = 760.0;
    let mut actions = Vec::new();
    if ctx.memory(|m| m.area_rect(window_id(w.pid)).is_none()) {
        crate::test_ui::run(ctx, (1400.0, 1400.0), vec![], |ui| {
            w.show(ui.ctx(), &procs, availability, &mut width, &mut Vec::new());
        });
    }
    let out = crate::test_ui::run(ctx, (1400.0, 1400.0), events, |ui| {
        w.show(ui.ctx(), &procs, availability, &mut width, &mut actions);
    });
    let texts = crate::test_ui::flat_shapes(&out)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(g) => Some((g.galley.text().to_string(), g.visual_bounding_rect())),
            _ => None,
        })
        .collect();
    (texts, actions)
}

fn texts(ctx: &egui::Context, w: &mut FileActivity) -> Vec<String> {
    frame(ctx, w, vec![]).0.into_iter().map(|x| x.0).collect()
}

fn click(rect: egui::Rect) -> Vec<egui::Event> {
    let b = |pressed| egui::Event::PointerButton { pos: rect.center(), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    vec![egui::Event::PointerMoved(rect.center()), b(true), b(false)]
}

#[test]
fn without_administrator_rights_the_window_says_so_starts_no_trace_and_offers_a_restart() {
    // The test process is not elevated: this is the real check.
    if crate::platform::is_admin() {
        eprintln!("skipped: the tests run elevated");
        return;
    }
    let ctx = crate::test_ui::context(Mode::Dark);
    let mut w = FileActivity::open(26920, &[nordvpn()], crate::platform::is_admin());
    assert!(!w.tracing(), "no trace without the rights");
    let (spots, _) = frame(&ctx, &mut w, vec![]);
    let all: Vec<&str> = spots.iter().map(|s| s.0.as_str()).collect();
    assert!(all.contains(&tr(NEEDS_ADMIN)), "{all:?}");
    assert!(all.contains(&tr(NOTE)), "{all:?}");
    assert!(all.iter().any(|t| t.starts_with("File activity") && t.contains("NordVPN.exe (26920)")), "the title names the process: {all:?}");
    let button = spots.iter().find(|s| s.0.trim() == tr(RESTART)).unwrap_or_else(|| panic!("{} in {all:?}", tr(RESTART))).1;
    let (_, actions) = frame(&ctx, &mut w, click(button));
    assert_eq!(actions, [Action::RestartAsAdministrator]);
}

#[test]
fn a_system_that_cannot_restart_elevated_hides_the_restart_button_and_the_window_stays() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let words = |w: &mut FileActivity, availability| frame_as(&ctx, w, vec![], availability).0.into_iter().map(|s| s.0).collect::<Vec<_>>();
    let mut shown = FileActivity::open(26920, &[nordvpn()], false);
    let here = Availability::this_system();
    let on_this_system = words(&mut shown, here);
    assert_eq!(on_this_system.iter().any(|t| t.trim() == tr(RESTART)), here.is_available(SystemFacility::Elevation), "{on_this_system:?}");
    let hidden = words(&mut shown, Availability::everything_without(&[SystemFacility::Elevation]));
    assert!(!hidden.iter().any(|t| t.trim() == tr(RESTART)), "{hidden:?}");
    assert!(hidden.iter().any(|t| t == tr(NEEDS_ADMIN)), "the window still says why it cannot trace: {hidden:?}");
}

#[test]
fn a_traced_process_fills_recent_activity_totals_per_file_and_the_footer() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let (mut w, feed) = FileActivity::with_feed(26920, &[nordvpn()]);
    feed.send(TraceMsg::Started { since_ms: T0 }).unwrap();
    for e in sample() {
        feed.send(TraceMsg::Event(e)).unwrap();
    }
    feed.send(TraceMsg::Lost(3)).unwrap();
    let (spots, _) = frame(&ctx, &mut w, vec![]);
    let all: Vec<&str> = spots.iter().map(|s| s.0.as_str()).collect();
    let top = |s: &str| spots.iter().find(|(t, _)| t == s).unwrap_or_else(|| panic!("{s} in {all:?}")).1.top();
    for shown in ["Tracing since 22:04:09", "Clear", "Copy", "22:04:11.208", "4 KB", "Rename", "Delete", r"C:\Temp\state.json", "3 events lost by the trace", "2 on files the trace never saw named", tr(NOTE)] {
        top(shown);
    }
    let order = ["Recent activity", "Time", "Totals per file", "Written", "Last seen"];
    let tops: Vec<f32> = order.iter().map(|s| top(s)).collect();
    assert!(tops.windows(2).all(|p| p[0] <= p[1]), "{order:?} top to bottom: {tops:?}");
    for title in ["Operation", "Bytes", "Path", "Read", "Operations"] {
        top(title);
    }
    assert!(!all.contains(&tr(NEEDS_ADMIN)));
}

#[test]
fn every_status_line_is_shown_in_its_state() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let (mut w, feed) = FileActivity::with_feed(26920, &[nordvpn()]);
    let shown = texts(&ctx, &mut w);
    assert!(shown.iter().any(|t| t == tr(STARTING)), "{shown:?}");
    assert!(shown.iter().any(|t| t == tr(NONE_YET)), "{shown:?}");
    feed.send(TraceMsg::Started { since_ms: T0 }).unwrap();
    feed.send(TraceMsg::Event(ev(10, Op::Open, 0, Some(r"C:\a.txt")))).unwrap();
    w.filter = "zzz".into();
    let shown = texts(&ctx, &mut w);
    assert!(shown.iter().any(|t| t == tr(NONE_MATCH)), "{shown:?}");
    feed.send(TraceMsg::Stopped).unwrap();
    let shown = texts(&ctx, &mut w);
    assert!(shown.iter().any(|t| t == tr(STOPPED)), "{shown:?}");
    let (mut failed, feed) = FileActivity::with_feed(26920, &[nordvpn()]);
    feed.send(TraceMsg::Failed(5)).unwrap();
    let shown = texts(&ctx, &mut failed);
    assert!(shown.iter().any(|t| t == "The trace could not be started (error 5)."), "{shown:?}");
}

#[test]
fn clear_empties_the_lists() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let (mut w, feed) = FileActivity::with_feed(26920, &[nordvpn()]);
    feed.send(TraceMsg::Started { since_ms: T0 }).unwrap();
    feed.send(TraceMsg::Event(ev(10, Op::Open, 0, Some(r"C:\a.txt")))).unwrap();
    let (spots, _) = frame(&ctx, &mut w, vec![]);
    let clear = spots.iter().find(|s| s.0 == "Clear").expect("Clear").1;
    frame(&ctx, &mut w, click(clear));
    let shown = texts(&ctx, &mut w);
    assert!(shown.iter().any(|t| t == tr(NONE_YET)), "{shown:?}");
    assert!(!shown.iter().any(|t| t == r"C:\a.txt"));
}

#[test]
fn the_window_opens_at_the_saved_width() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let (mut w, _feed) = FileActivity::with_feed(26920, &[nordvpn()]);
    let procs = [nordvpn()];
    let mut width = 700.0;
    for _ in 0..2 {
        crate::test_ui::run(&ctx, (1400.0, 1400.0), vec![], |ui| {
            w.show(ui.ctx(), &procs, Availability::everything(), &mut width, &mut Vec::new());
        });
    }
    assert!((width - 700.0).abs() < 1.0, "{width}");
}

use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn a_session_is_stopped_once_whoever_asks_and_one_registered_after_a_stop_at_once() {
    static ENDED: AtomicUsize = AtomicUsize::new(0);
    fn end(handle: u64) {
        assert_eq!(handle, 42);
        ENDED.fetch_add(1, Ordering::SeqCst);
    }
    // The window's handle and the worker both stop it: one stop.
    let stopper = Arc::new(Stopper::new(end));
    assert!(stopper.register(42));
    let trace = Trace { stopper: stopper.clone() };
    drop(trace);
    stopper.stop();
    assert_eq!(ENDED.load(Ordering::SeqCst), 1);
    assert!(stopper.requested());
    // The window closed before the worker had its session: it is
    // stopped as soon as it is handed over.
    let early = Stopper::new(end);
    early.stop();
    assert!(!early.register(42));
    assert_eq!(ENDED.load(Ordering::SeqCst), 2);
}

#[test]
fn closing_a_window_drops_its_trace() {
    static ENDED: AtomicUsize = AtomicUsize::new(0);
    fn end(_: u64) {
        ENDED.fetch_add(1, Ordering::SeqCst);
    }
    let stopper = Arc::new(Stopper::new(end));
    assert!(stopper.register(7));
    let (mut w, _feed) = FileActivity::with_feed(26920, &[nordvpn()]);
    w.trace = Some(Trace { stopper });
    assert!(w.tracing());
    drop(w);
    assert_eq!(ENDED.load(Ordering::SeqCst), 1);
}

#[test]
fn the_trace_stops_when_the_process_is_gone() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let (mut w, feed) = FileActivity::with_feed(26920, &[nordvpn()]);
    feed.send(TraceMsg::Started { since_ms: T0 }).unwrap();
    let other = ProcRow { pid: 1, name: "other.exe".into(), ..Default::default() };
    crate::test_ui::run(&ctx, (1400.0, 1400.0), vec![], |ui| {
        w.show(ui.ctx(), std::slice::from_ref(&other), Availability::everything(), &mut 760.0, &mut Vec::new());
    });
    assert_eq!(w.status, Status::Stopped);
}

/// The real ETW path on the test's own process: the test process is
/// not elevated, so Windows refuses the trace (a session may be created
/// without rights, but the kernel provider is not enabled), and the
/// worker stops what it started: no session of this app is left.
#[cfg(windows)]
#[test]
fn without_administrator_rights_windows_refuses_the_trace_and_no_session_is_left() {
    if crate::platform::is_admin() {
        eprintln!("skipped: the tests run elevated");
        return;
    }
    let ours = || windows::sessions().into_iter().filter(|(_, owner)| *owner == std::process::id()).count();
    let before = ours();
    let (trace, rx, _) = Trace::start(std::process::id());
    let got = rx.recv_timeout(Duration::from_secs(10));
    drop(trace);
    assert!(matches!(got, Ok(TraceMsg::Failed(code)) if code != 0), "{got:?}");
    assert_eq!(ours(), before, "the refused trace's session was stopped");
}

#[cfg(windows)]
#[test]
fn event_fields_decode_into_paths_numbers_and_times() {
    let drives = vec![(r"\Device\HarddiskVolume3".to_string(), "C:".to_string())];
    assert_eq!(crate::proc_info::dos_paths::dos_path(r"\Device\HarddiskVolume3\Users\a.txt", &drives), r"C:\Users\a.txt");
    assert_eq!(crate::proc_info::dos_paths::dos_path(r"\Device\HarddiskVolume30\a.txt", &drives), r"\Device\HarddiskVolume30\a.txt", "another volume");
    assert_eq!(windows::number(&4096u32.to_le_bytes()), Some(4096));
    assert_eq!(windows::number(&0xffff_8000_0000_1234u64.to_le_bytes()), Some(0xffff_8000_0000_1234));
    let name: Vec<u8> = "a.txt\0junk".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(windows::text(&name), "a.txt");
    // 1970-01-01 as a FILETIME.
    assert_eq!(windows::filetime_ms(116_444_736_000_000_000), 0);
}
