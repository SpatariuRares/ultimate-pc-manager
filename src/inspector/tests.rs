//! Tests for `crate::inspector`.

use super::*;
use crate::theme::Mode;

/// NordVPN.exe as the approved prototype shows it, its parent gone.
fn nordvpn() -> ProcRow {
    ProcRow {
        pid: 26920,
        name: "NordVPN.exe".into(),
        parent: Some(9916),
        user: "spata".into(),
        status: "Running".into(),
        exe: r"C:\Program Files\NordVPN\NordVPN.exe".into(),
        session: 1,
        arch: "x64",
        threads: 72,
        cpu_time: Duration::from_millis(321_010),
        kernel_time: Duration::from_millis(62_400),
        user_time: Duration::from_millis(258_610),
        working_set: 620_550_144,
        peak_mem: 652_420_301,
        commit: 349_175_808,
        page_faults: 414_119,
        handles: 1642,
        io_read: 1_288_490_189,
        io_write: 327_155_712,
        priority: "Normal",
        base_priority: 8,
        ..Default::default()
    }
}

fn read_ok() -> Details {
    Details {
        command_line: Ok(r#""C:\Program Files\NordVPN\NordVPN.exe" --auto-start"#.into()),
        environment: Ok(vec![("OS".into(), "Windows_NT".into()), ("TEMP".into(), r"C:\Temp".into())]),
        resources: Ok(vec![
            Resource { kind: ResourceKind::File, name: r"C:\Program Files\NordVPN\nordvpn.log".into() },
            Resource { kind: ResourceKind::Key, name: r"HKLM\SOFTWARE\NordVPN".into() },
            Resource { kind: ResourceKind::Socket, name: r"\Device\Afd".into() },
        ]),
        private_memory: Some(349_175_808),
        working_folder: None,
        windows: None,
    }
}

/// Where each text was drawn by one frame of the window (a window is
/// only sized on its first frame, so a first one is drawn unseen).
fn frame(ctx: &egui::Context, inspector: &mut Inspector, width: &mut f32, events: Vec<egui::Event>) -> Vec<(String, egui::Rect)> {
    frame_as(ctx, inspector, width, events, Availability::everything())
}

/// The same on a system with only the facilities `availability` has.
fn frame_as(ctx: &egui::Context, inspector: &mut Inspector, width: &mut f32, events: Vec<egui::Event>, availability: Availability) -> Vec<(String, egui::Rect)> {
    let procs = [nordvpn()];
    if ctx.memory(|m| m.area_rect(window_id(inspector.pid)).is_none()) {
        crate::test_ui::run(ctx, (1400.0, 1400.0), vec![], |ui| {
            inspector.show(ui.ctx(), &procs, availability, width, &mut Vec::new());
        });
    }
    let out = crate::test_ui::run(ctx, (1400.0, 1400.0), events, |ui| {
        inspector.show(ui.ctx(), &procs, availability, width, &mut Vec::new());
    });
    crate::test_ui::flat_shapes(&out)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(g) => Some((g.galley.text().to_string(), g.visual_bounding_rect())),
            _ => None,
        })
        .collect()
}

#[test]
fn unavailable_open_resources_show_as_unavailable_not_as_a_list() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let mut inspector = Inspector::with_details(26920, &[nordvpn()], read_ok());
    let without = Availability::everything_without(&[SystemFacility::OpenHandles]);
    let texts: Vec<String> = frame_as(&ctx, &mut inspector, &mut 620.0, vec![], without).into_iter().map(|x| x.0).collect();
    assert!(texts.iter().any(|t| t == "Open resources"), "the section stays: {texts:?}");
    assert!(texts.iter().any(|t| t == "Not available on this system."), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Open file" || t.contains("0 files")), "no list, not even an empty one: {texts:?}");
}

#[test]
fn the_inspector_lists_its_23_properties_then_the_command_line_environment_and_resources() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let mut inspector = Inspector::with_details(26920, &[nordvpn()], read_ok());
    let spots = frame(&ctx, &mut inspector, &mut 620.0, vec![]);
    let top = |s: &str| spots.iter().find(|(t, _)| t == s).unwrap_or_else(|| panic!("{s} in {:?}", spots.iter().map(|x| &x.0).collect::<Vec<_>>())).1.top();
    let labels = [
        "Process", "Parent", "Session", "User", "Status", "Architecture", "Image path", "Threads", "CPU time", "Kernel time", "User time", "Working set",
        "Peak working set", "Private memory", "Commit size", "Page faults", "Handles", "Disk read", "Disk write", "I/O read", "I/O write", "Priority",
        "Base priority",
    ];
    assert_eq!(labels.len(), 23);
    let tops: Vec<f32> = labels.iter().map(|l| top(l)).collect();
    assert!(tops.windows(2).all(|w| w[0] < w[1]), "top to bottom in the listed order: {tops:?}");
    for value in ["NordVPN.exe (26920)", "9916 (exited)", "0 B/sec", "Running", "Normal"] {
        top(value);
    }
    let parts = ["Property", "Command line", "Environment", "Open resources"];
    let part_tops: Vec<f32> = parts.iter().map(|p| top(p)).collect();
    assert!(part_tops.windows(2).all(|w| w[0] < w[1]), "{parts:?} in order");
    for shown in [r#""C:\Program Files\NordVPN\NordVPN.exe" --auto-start"#, "Variable", "Windows_NT", "Copy", "Open file", "Registry key", "Socket", r"HKLM\SOFTWARE\NordVPN"] {
        top(shown);
    }
    assert!(spots.iter().any(|(t, _)| t.starts_with("Process Inspector") && t.contains("NordVPN.exe (26920)")), "the title names the process");
}

fn texts_with_windows(windows: Option<ProcessWindows>) -> Vec<String> {
    let ctx = crate::test_ui::context(Mode::Dark);
    let mut inspector = Inspector::with_details(26920, &[nordvpn()], Details { windows, ..read_ok() });
    frame(&ctx, &mut inspector, &mut 620.0, vec![]).into_iter().map(|x| x.0).collect()
}

#[test]
fn the_windows_of_a_process_are_listed_by_title_where_the_system_lists_them() {
    let texts = texts_with_windows(Some(ProcessWindows { titles: vec![Some("Downloads".into()), None], titles_hidden: false }));
    assert!(texts.iter().any(|t| t == "Windows"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Downloads") && texts.iter().any(|t| t == tr(UNTITLED)), "{texts:?}");
    assert!(!texts.iter().any(|t| t == tr(TITLES_NEED_SCREEN_RECORDING)));
    let none = texts_with_windows(None);
    assert!(!none.iter().any(|t| t == "Windows"), "no part where the system does not list windows: {none:?}");
}

#[test]
fn hidden_window_titles_are_counted_and_name_the_permission_that_shows_them() {
    let texts = texts_with_windows(Some(ProcessWindows { titles: vec![None, None], titles_hidden: true }));
    assert!(texts.iter().any(|t| t == "2 windows"), "{texts:?}");
    assert!(texts.iter().any(|t| t == tr(TITLES_NEED_SCREEN_RECORDING)), "{texts:?}");
    assert!(!texts.iter().any(|t| t == tr(UNTITLED)), "no made-up titles: {texts:?}");
    let empty = texts_with_windows(Some(ProcessWindows { titles: vec![], titles_hidden: true }));
    assert!(empty.iter().any(|t| t == tr(NO_WINDOWS)) && !empty.iter().any(|t| t == tr(TITLES_NEED_SCREEN_RECORDING)), "{empty:?}");
}

#[test]
fn parts_that_cannot_be_read_say_access_denied_or_unavailable() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let details = Details { command_line: Err(Missing::Denied), environment: Err(Missing::Denied), resources: Err(Missing::Unavailable), private_memory: None, working_folder: None, windows: None };
    let mut inspector = Inspector::with_details(26920, &[ProcRow { user: String::new(), ..nordvpn() }], details);
    let texts: Vec<String> = frame(&ctx, &mut inspector, &mut 620.0, vec![]).into_iter().map(|x| x.0).collect();
    let count = |s: &str| texts.iter().filter(|t| *t == s).count();
    assert!(count(tr(DENIED)) >= 2, "the command line and the environment: {texts:?}");
    assert!(count(tr(UNAVAILABLE)) >= 2, "the open resources and private memory: {texts:?}");
}

#[test]
fn an_inspector_of_a_process_that_has_gone_says_it_exited() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let mut gone = Inspector::open(4_000_000_001, &[nordvpn()]);
    let texts: Vec<String> = frame(&ctx, &mut gone, &mut 620.0, vec![]).into_iter().map(|x| x.0).collect();
    assert!(texts.iter().any(|t| t == tr(EXITED)), "{texts:?}");
    let ended = Details { command_line: Err(Missing::Exited), environment: Err(Missing::Exited), resources: Err(Missing::Exited), private_memory: None, working_folder: None, windows: None };
    let mut read_too_late = Inspector::with_details(26920, &[nordvpn()], ended);
    let texts: Vec<String> = frame(&ctx, &mut read_too_late, &mut 620.0, vec![]).into_iter().map(|x| x.0).collect();
    assert!(texts.iter().any(|t| t == tr(EXITED)), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Private memory"), "no properties under the message");
}

#[test]
fn refresh_while_a_read_is_under_way_starts_no_second_read() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::RwLock;
    static READS: AtomicUsize = AtomicUsize::new(0);
    static GATE: RwLock<()> = RwLock::new(());
    fn read(_pid: u32) -> Details {
        READS.fetch_add(1, Ordering::SeqCst);
        drop(GATE.read());
        read_ok()
    }
    let procs = [nordvpn()];
    let mut inspector = Inspector::with_details(26920, &procs, read_ok());
    let shut = GATE.write().unwrap();
    inspector.refresh_with(&procs, read);
    inspector.refresh_with(&procs, read);
    drop(shut);
    let done = inspector.reading.as_ref().expect("a read under way").recv_timeout(Duration::from_secs(5));
    assert_eq!(done, Ok(read_ok()));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(READS.load(Ordering::SeqCst), 1, "one read for two clicks");
    // Once that read is in, Refresh reads again.
    inspector.reading = None;
    inspector.refresh_with(&procs, read);
    let again = inspector.reading.as_ref().expect("a second read").recv_timeout(Duration::from_secs(5));
    assert_eq!(again, Ok(read_ok()));
    assert_eq!(READS.load(Ordering::SeqCst), 2);
}

#[test]
fn a_read_whose_worker_dies_says_unavailable_instead_of_loading_for_ever() {
    fn dies(_pid: u32) -> Details {
        panic!("the worker dies (test)")
    }
    let procs = [nordvpn()];
    let mut inspector = Inspector::with_details(26920, &procs, read_ok());
    inspector.refresh_with(&procs, dies);
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while inspector.reading.is_some() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
        inspector.poll();
    }
    assert!(inspector.reading.is_none(), "the read is over");
    let d = inspector.details.as_ref().expect("details, not Loading");
    assert_eq!(d.command_line, Err(Missing::Unavailable));
    assert_eq!(d.resources, Err(Missing::Unavailable));
}

/// A Linux process as the Inspector reads it from /proc.
fn read_linux() -> Details {
    Details {
        command_line: Ok("/usr/lib/firefox/firefox --new-window https://example.org".into()),
        environment: Ok(vec![("HOME".into(), "/home/user".into()), ("WAYLAND_DISPLAY".into(), "wayland-0".into())]),
        resources: Ok(vec![
            Resource { kind: ResourceKind::File, name: "/home/user/notes.txt".into() },
            Resource { kind: ResourceKind::Socket, name: "TCP 127.0.0.1:8080 listening".into() },
        ]),
        private_memory: None,
        working_folder: Some("/home/user/project".into()),
        windows: None,
    }
}

#[test]
fn the_working_folder_is_shown_when_the_system_tells_it_and_not_when_it_does_not() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let mut with = Inspector::with_details(26920, &[nordvpn()], read_linux());
    let texts: Vec<String> = frame(&ctx, &mut with, &mut 620.0, vec![]).into_iter().map(|x| x.0).collect();
    assert!(texts.iter().any(|t| t == "Working folder") && texts.iter().any(|t| t == "/home/user/project"), "{texts:?}");
    let mut without = Inspector::with_details(26920, &[nordvpn()], read_ok());
    let texts: Vec<String> = frame(&ctx, &mut without, &mut 620.0, vec![]).into_iter().map(|x| x.0).collect();
    assert!(!texts.iter().any(|t| t == "Working folder"), "Windows shows none: {texts:?}");
}

/// The open resources are listed on every system; only Windows lists the
/// registry keys a process holds.
#[test]
fn on_this_system_the_open_resources_are_listed_and_registry_keys_only_on_windows() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let mut inspector = Inspector::with_details(26920, &[nordvpn()], read_ok());
    let texts: Vec<String> = frame_as(&ctx, &mut inspector, &mut 620.0, vec![], Availability::this_system()).into_iter().map(|x| x.0).collect();
    assert!(texts.iter().any(|t| t == "Open file") && !texts.iter().any(|t| t == "Not available on this system."), "{texts:?}");
    assert_eq!(texts.iter().any(|t| t == "Registry key"), cfg!(windows), "{texts:?}");
}

#[test]
fn registry_keys_are_hidden_where_the_system_has_none_and_the_summary_does_not_count_them() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let mut inspector = Inspector::with_details(26920, &[nordvpn()], read_ok());
    let without = Availability::everything_without(&[SystemFacility::ProcessRegistryKeys]);
    let texts: Vec<String> = frame_as(&ctx, &mut inspector, &mut 620.0, vec![], without).into_iter().map(|x| x.0).collect();
    assert!(texts.iter().any(|t| t == "Open file") && texts.iter().any(|t| t == "Socket"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Registry key" || t.contains("HKLM") || t.contains("keys")), "{texts:?}");
    assert!(texts.iter().any(|t| t == "1 files, 1 pipes/sockets"), "{texts:?}");
}

#[test]
fn a_linux_process_shows_its_command_line_environment_files_and_sockets() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let mut inspector = Inspector::with_details(26920, &[nordvpn()], read_linux());
    let texts: Vec<String> = frame(&ctx, &mut inspector, &mut 620.0, vec![]).into_iter().map(|x| x.0).collect();
    for shown in ["/usr/lib/firefox/firefox --new-window https://example.org", "WAYLAND_DISPLAY", "wayland-0", "/home/user/notes.txt", "TCP 127.0.0.1:8080 listening", "Copy"] {
        assert!(texts.iter().any(|t| t == shown), "{shown} in {texts:?}");
    }
    inspector.filter = "wayland".into();
    let shown = inspector.shown_environment();
    assert_eq!(shown, [("WAYLAND_DISPLAY".to_string(), "wayland-0".to_string())], "the filter works on a Linux environment");
}

#[test]
fn the_filter_keeps_the_variables_that_match() {
    let mut inspector = Inspector::with_details(26920, &[nordvpn()], read_ok());
    inspector.filter = "temp".into();
    assert_eq!(inspector.shown_environment(), [("TEMP".to_string(), r"C:\Temp".to_string())]);
}

#[test]
fn the_inspector_opens_at_the_saved_width_and_a_resize_is_kept() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let mut inspector = Inspector::with_details(26920, &[nordvpn()], read_ok());
    let mut width = 700.0;
    frame(&ctx, &mut inspector, &mut width, vec![]);
    frame(&ctx, &mut inspector, &mut width, vec![]);
    assert!((width - 700.0).abs() < 1.0, "opens at the saved width: {width}");
    let rect = ctx.memory(|m| m.area_rect(window_id(26920))).expect("the window's area");
    let edge = egui::pos2(rect.right() - 1.0, rect.center().y);
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    let to = edge + vec2(120.0, 0.0);
    frame(&ctx, &mut inspector, &mut width, vec![egui::Event::PointerMoved(edge)]);
    frame(&ctx, &mut inspector, &mut width, vec![button(edge, true)]);
    frame(&ctx, &mut inspector, &mut width, vec![egui::Event::PointerMoved(edge + vec2(60.0, 0.0))]);
    frame(&ctx, &mut inspector, &mut width, vec![egui::Event::PointerMoved(to)]);
    frame(&ctx, &mut inspector, &mut width, vec![button(to, false)]);
    frame(&ctx, &mut inspector, &mut width, vec![]);
    assert!(width > 780.0, "the dragged width is written back: {width}");
}
