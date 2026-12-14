//! The Processes view's tests: grouping, the tree, sorting, filtering,
//! exited and lit rows, the selection and type-ahead.

use super::*;

fn row(pid: u32, parent: Option<u32>, name: &str, mem: u64) -> ProcRow {
    ProcRow { pid, parent, name: name.into(), user: "spata".into(), mem, ..Default::default() }
}

fn app(r: ProcRow) -> ProcRow {
    ProcRow { app: true, ..r }
}

/// The drawn lines as words: "# Apps (2)" for a header, then
/// indentation, chevron and name for each process.
fn words(v: &View) -> Vec<String> {
    v.lines
        .iter()
        .map(|l| match l {
            Line::Group(g) => format!("# {}", g.group.title(g.count)),
            Line::Process(p) => {
                let mark = match p.chevron {
                    Chevron::Leaf => "",
                    Chevron::Closed => "> ",
                    Chevron::Open => "v ",
                };
                format!("{}{mark}{}", "  ".repeat(p.depth), p.row.name)
            }
        })
        .collect()
}

/// Steam (an app) with two children, one with a child of its own, and
/// two background processes.
fn family() -> Vec<ProcRow> {
    vec![
        app(row(100, Some(1), "steam.exe", 300)),
        row(110, Some(100), "steamwebhelper.exe", 200),
        row(111, Some(110), "gpu-helper.exe", 50),
        row(120, Some(100), "steamservice.exe", 100),
        row(200, None, "svchost.exe", 400),
        row(300, Some(200), "dllhost.exe", 10),
    ]
}

fn open_all() -> ViewState {
    let mut s = ViewState::default();
    s.expand_all(&family());
    s
}

fn pids(s: &Selection) -> Vec<u32> {
    s.pids().collect()
}

#[test]
fn a_click_selects_one_row_ctrl_toggles_and_shift_ranges_over_the_shown_rows() {
    let v = view(&family(), &ViewOptions::default(), &open_all());
    let mut s = Selection::default();
    s.click(&v, 110, Pick::One);
    assert_eq!(pids(&s), [110]);
    assert_eq!(s.single(), Some(110));
    s.click(&v, 200, Pick::Toggle);
    s.click(&v, 300, Pick::Toggle);
    assert_eq!(pids(&s), [110, 200, 300], "Ctrl adds");
    s.click(&v, 200, Pick::Toggle);
    assert_eq!(pids(&s), [110, 300], "Ctrl on a selected row removes it");
    assert_eq!(s.single(), None);
    // Shift: from the last row clicked (svchost, 200) up to
    // steamservice, the Background header skipped.
    s.click(&v, 120, Pick::Range);
    assert_eq!(pids(&s), [120, 200]);
    // Shift again ranges from the same anchor.
    s.click(&v, 111, Pick::Range);
    assert_eq!(pids(&s), [111, 120, 200]);
    s.click(&v, 100, Pick::One);
    assert_eq!(pids(&s), [100], "a plain click starts over");
}

#[test]
fn shift_ranges_over_the_drawn_lines_only() {
    // steam closed: its children are not drawn and not selected.
    let v = view(&family(), &ViewOptions::default(), &ViewState::default());
    let mut s = Selection::only(100);
    s.click(&v, 200, Pick::Range);
    assert_eq!(pids(&s), [100, 200], "the closed rows' children are left out");
    let open = view(&family(), &ViewOptions::default(), &open_all());
    s.click(&open, 300, Pick::Range);
    assert_eq!(pids(&s), [100, 110, 111, 120, 200, 300]);
}

#[test]
fn type_ahead_jumps_to_the_first_drawn_name_and_starts_over_after_two_seconds() {
    let v = view(&family(), &ViewOptions::default(), &open_all());
    let mut t = TypeAhead::default();
    assert_eq!(t.key(&v, "s", 10.0), Some(100), "steam.exe, the first S");
    assert_eq!(t.key(&v, "T", 10.5), Some(100));
    assert_eq!(t.key(&v, "eamS", 11.0), Some(120), "steamservice.exe");
    assert_eq!(t.key(&v, "x", 11.5), None, "no name starts with steamsx");
    assert_eq!(t.key(&v, "d", 13.6), Some(300), "after 2 s a key starts a new name: dllhost.exe");
    assert_eq!(t.key(&v, "zz", 20.0), None);
}

#[test]
fn publisher_and_description_sort_by_their_text_with_nothing_read_first() {
    let rows: Vec<ProcRow> = ["a", "b", "c"]
        .iter()
        .enumerate()
        .map(|(i, n)| ProcRow { pid: i as u32 + 1, name: format!("{n}.exe"), exe: format!(r"C:\{n}.exe"), ..Default::default() })
        .collect();
    let mut files = FileTexts::default();
    files.publisher.insert(r"C:\a.exe".into(), "zeta Ltd".into());
    files.publisher.insert(r"C:\b.exe".into(), "Alpha Inc".into());
    files.description.insert(r"C:\a.exe".into(), "Alpha tool".into());
    files.description.insert(r"C:\c.exe".into(), "beta tool".into());
    let order = |col| {
        let opts = ViewOptions { tree: false, sort: (col, false), files: files.clone(), ..Default::default() };
        view(&rows, &opts, &ViewState::default()).processes().map(|l| l.row.name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(order(ProcCol::Publisher), ["c.exe", "b.exe", "a.exe"]);
    assert_eq!(order(ProcCol::Description), ["b.exe", "a.exe", "c.exe"]);
}

#[test]
fn the_tree_puts_children_under_their_parent_one_level_deeper() {
    let v = view(&family(), &ViewOptions::default(), &open_all());
    assert_eq!(
        words(&v),
        [
            "# Apps (4)",
            "v steam.exe",
            "  v steamwebhelper.exe",
            "    gpu-helper.exe",
            "  steamservice.exe",
            "# Background processes (2)",
            "v svchost.exe",
            "  dllhost.exe",
        ]
    );
}

#[test]
fn a_closed_parent_hides_its_children_behind_a_right_chevron() {
    let v = view(&family(), &ViewOptions::default(), &ViewState::default());
    assert_eq!(words(&v), ["# Apps (4)", "> steam.exe", "# Background processes (2)", "> svchost.exe"]);
    assert_eq!(v.shown, 6, "closed trees still count");
}

#[test]
fn a_parent_row_shows_its_trees_sums_and_leaves_the_per_process_fields_empty() {
    let mut rows = family();
    for (i, r) in rows.iter_mut().enumerate() {
        r.disk_read = 10.0 * (i + 1) as f64;
        r.disk_write = 1.0;
        r.threads = 2;
        r.cpu = 1.5;
        r.handles = 99;
    }
    rows[1].gpu = 12.5;
    rows[2].gpu = 3.0;
    let v = view(&rows, &ViewOptions::default(), &open_all());
    let steam = v.processes().find(|p| p.row.pid == 100).unwrap();
    assert_eq!(steam.row.mem, 650, "300 + 200 + 50 + 100");
    assert_eq!(steam.row.disk_read, 100.0, "10 + 20 + 30 + 40");
    assert_eq!(steam.row.disk_write, 4.0);
    assert_eq!(steam.row.threads, 8);
    assert_eq!(steam.row.gpu, 15.5);
    assert_eq!(steam.row.cpu, 1.5, "CPU stays the process's own");
    // GPU is capped at 100% (owner decision): a tree's sum cannot pass it.
    let mut busy = rows.clone();
    busy[0].gpu = 60.0;
    busy[1].gpu = 50.0;
    busy[2].gpu = 40.0;
    let v = view(&busy, &ViewOptions::default(), &open_all());
    assert_eq!(v.processes().find(|p| p.row.pid == 100).unwrap().row.gpu, 100.0, "60 + 50 + 40 capped at 100");
    assert_eq!(v.processes().find(|p| p.row.pid == 110).unwrap().row.gpu, 90.0, "a sum under the cap stays");
    for col in [ProcCol::User, ProcCol::PeakMem, ProcCol::CpuTime, ProcCol::PageFaults, ProcCol::Handles, ProcCol::Priority] {
        assert!(!steam.shows(col), "{col:?} is empty on a parent");
    }
    for col in [ProcCol::Name, ProcCol::Pid, ProcCol::Status, ProcCol::Cpu, ProcCol::Mem, ProcCol::DiskRead, ProcCol::DiskWrite, ProcCol::Threads, ProcCol::Gpu, ProcCol::Arch, ProcCol::Cmd] {
        assert!(steam.shows(col), "{col:?} shows on a parent");
    }
    let helper = v.processes().find(|p| p.row.pid == 111).unwrap();
    assert!(helper.shows(ProcCol::Handles), "a single process fills every column");
    assert_eq!(helper.row.mem, 50);
}

#[test]
fn rows_split_into_apps_and_background_processes_with_their_counts() {
    let rows = vec![app(row(1, None, "Code.exe", 5)), row(2, None, "svchost.exe", 9), app(row(3, None, "chrome.exe", 7)), row(4, None, "dwm.exe", 1)];
    let flat = ViewOptions { tree: false, ..Default::default() };
    let v = view(&rows, &flat, &ViewState::default());
    assert_eq!(words(&v), ["# Apps (2)", "chrome.exe", "Code.exe", "# Background processes (2)", "svchost.exe", "dwm.exe"]);
    let only_background = view(&rows[1..2], &flat, &ViewState::default());
    assert_eq!(words(&only_background), ["# Background processes (1)", "svchost.exe"], "an empty group has no header");
}

#[test]
fn a_tree_goes_to_the_group_of_its_top_process() {
    let v = view(&family(), &ViewOptions::default(), &open_all());
    let w = words(&v);
    let at = |name: &str| w.iter().position(|l| l.trim_start().trim_start_matches("v ") == name).unwrap();
    let background = w.iter().position(|l| l.starts_with("# Background")).unwrap();
    assert!(at("gpu-helper.exe") < background, "a window-less child of an app stays with the app: {w:?}");
    assert!(at("dllhost.exe") > background);
}

#[test]
fn an_app_under_a_background_parent_keeps_its_place_under_apps() {
    // Linux: every process descends from systemd, a background process;
    // the apps it starts must not disappear inside it.
    let rows = vec![
        row(1, None, "systemd", 10),
        row(40, Some(1), "systemd-journald", 20),
        app(row(500, Some(1), "chrome", 700)),
        app(row(510, Some(500), "chrome", 300)),
        row(520, Some(500), "chrome_crashpad", 5),
    ];
    let mut open = ViewState::default();
    open.expand_all(&rows);
    let v = view(&rows, &ViewOptions::default(), &open);
    assert_eq!(words(&v), ["# Apps (3)", "v chrome", "  chrome", "  chrome_crashpad", "# Background processes (2)", "v systemd", "  systemd-journald"]);
    let systemd = v.processes().find(|p| p.row.pid == 1).unwrap();
    assert_eq!(systemd.row.mem, 30, "the app's memory is no longer counted in systemd's total");
}

#[test]
fn turning_the_tree_off_gives_a_flat_list() {
    let flat = ViewOptions { tree: false, ..Default::default() };
    let v = view(&family(), &flat, &open_all());
    assert!(v.processes().all(|p| p.depth == 0 && p.chevron == Chevron::Leaf));
    assert_eq!(words(&v), ["# Apps (1)", "steam.exe", "# Background processes (5)", "svchost.exe", "steamwebhelper.exe", "steamservice.exe", "gpu-helper.exe", "dllhost.exe"]);
    let steam = v.processes().find(|p| p.row.pid == 100).unwrap();
    assert_eq!(steam.row.mem, 300, "no sums in a flat list");
}

#[test]
fn the_filter_matches_name_user_command_or_the_exact_pid() {
    let mut rows = vec![row(1, None, "Code.exe", 1), row(2, None, "svchost.exe", 1), row(23, None, "dwm.exe", 1), row(4, None, "cmd.exe", 1)];
    rows[1].user = "SYSTEM".into();
    rows[2].cmd = "C:\\Windows\\System\\dwm.exe --flag".into();
    rows[0].user = "".into();
    let names = |filter: &str| {
        let opts = ViewOptions { tree: false, filter: filter.into(), sort: (ProcCol::Pid, false), ..Default::default() };
        view(&rows, &opts, &ViewState::default()).processes().map(|p| p.row.name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(names("  CODE "), ["Code.exe"], "name, any case, trimmed");
    assert_eq!(names("system"), ["svchost.exe", "dwm.exe"], "user, or command");
    assert_eq!(names("--FLAG"), ["dwm.exe"], "command");
    assert_eq!(names("2"), ["svchost.exe"], "the PID matches whole, not a part of 23");
    assert_eq!(names(""), ["Code.exe", "svchost.exe", "cmd.exe", "dwm.exe"], "no filter: every row, by PID");
    let opts = ViewOptions { tree: false, filter: "exe".into(), ..Default::default() };
    assert_eq!(view(&rows, &opts, &ViewState::default()).shown, 4);
}

#[test]
fn a_filtered_out_parent_leaves_its_matching_child_at_the_top() {
    let opts = ViewOptions { filter: "gpu".into(), ..Default::default() };
    let v = view(&family(), &opts, &open_all());
    assert_eq!(words(&v), ["# Background processes (1)", "gpu-helper.exe"]);
    assert_eq!(v.shown, 1);
}

#[test]
fn equal_values_keep_a_stable_pid_order_in_both_directions() {
    let rows = vec![row(30, None, "c.exe", 5), row(10, None, "a.exe", 5), row(20, None, "b.exe", 9), row(40, None, "d.exe", 5)];
    let pids = |desc| {
        let opts = ViewOptions { tree: false, filter: String::new(), sort: (ProcCol::Mem, desc), ..Default::default() };
        view(&rows, &opts, &ViewState::default()).processes().map(|p| p.row.pid).collect::<Vec<_>>()
    };
    assert_eq!(pids(true), [20, 10, 30, 40], "largest first, ties by PID");
    assert_eq!(pids(false), [10, 30, 40, 20], "smallest first, ties by PID");
}

#[test]
fn tree_siblings_sort_by_what_their_rows_show() {
    // steamwebhelper's own 200 is below steamservice's 220, but its
    // tree (250) is above it: smallest first, steamservice comes first.
    let mut rows = family();
    rows[3].mem = 220;
    let opts = ViewOptions { sort: (ProcCol::Mem, false), ..Default::default() };
    let v = view(&rows, &opts, &open_all());
    let children: Vec<String> = words(&v).into_iter().filter(|w| w.starts_with("  ") && !w.starts_with("    ")).collect();
    assert_eq!(children, ["  steamservice.exe", "  v steamwebhelper.exe", "  dllhost.exe"]);
}

#[test]
fn a_younger_process_is_not_the_parent_of_an_older_one() {
    // PID 100 was reused: the old parent is gone and this one started later.
    let rows = vec![ProcRow { run_time: 5, ..row(100, None, "new.exe", 1) }, ProcRow { run_time: 500, ..row(7, Some(100), "orphan.exe", 1) }];
    let mut state = ViewState::default();
    state.expand_all(&rows);
    let v = view(&rows, &ViewOptions::default(), &state);
    assert!(v.processes().all(|p| p.depth == 0 && p.chevron == Chevron::Leaf), "{:?}", words(&v));
}

#[test]
fn a_folded_group_keeps_its_header_and_count_and_hides_its_rows() {
    let mut state = open_all();
    state.toggle_group(Group::Apps);
    let v = view(&family(), &ViewOptions::default(), &state);
    assert_eq!(words(&v), ["# Apps (4)", "# Background processes (2)", "v svchost.exe", "  dllhost.exe"]);
    assert!(matches!(&v.lines[0], Line::Group(GroupLine { folded: true, .. })));
    state.toggle_group(Group::Apps);
    assert_eq!(view(&family(), &ViewOptions::default(), &state).lines.len(), 8, "a second double-click unfolds it");
}

#[test]
fn right_opens_and_left_closes_the_selected_tree_row() {
    let mut state = ViewState::default();
    let opts = ViewOptions::default();
    let v = view(&family(), &opts, &state);
    state.open(&v, 100, true);
    let v = view(&family(), &opts, &state);
    assert_eq!(words(&v)[1..4], ["v steam.exe", "  > steamwebhelper.exe", "  steamservice.exe"]);
    state.open(&v, 120, true);
    assert!(!state.expanded.contains(&120), "a row without children has nothing to open");
    state.open(&v, 100, false);
    assert_eq!(words(&view(&family(), &opts, &state))[1], "> steam.exe");
}

#[test]
fn expand_all_opens_every_parent_and_collapse_all_closes_them() {
    let mut state = ViewState::default();
    state.expand_all(&family());
    assert_eq!(view(&family(), &ViewOptions::default(), &state).lines.len(), 8);
    state.collapse_all();
    assert_eq!(view(&family(), &ViewOptions::default(), &state).lines.len(), 4);
}

#[test]
fn revealing_a_process_opens_its_ancestors_and_its_group() {
    let mut state = ViewState::default();
    state.folded.insert(Group::Apps);
    state.reveal(&family(), 111);
    let v = view(&family(), &ViewOptions::default(), &state);
    assert!(v.line_of(111).is_some(), "{:?}", words(&v));
    assert!(!state.expanded.contains(&120) && !state.expanded.contains(&200), "nothing else opens");
}

#[test]
fn an_add_on_column_sorts_the_view_by_its_figures_none_lowest() {
    let rows = vec![row(10, None, "a.exe", 1), row(20, None, "b.exe", 1), row(30, None, "c.exe", 1)];
    let pids = |figures: Figures| {
        let opts = ViewOptions { tree: false, sort: (ProcCol::Addon("plug"), true), figures, ..Default::default() };
        view(&rows, &opts, &ViewState::default()).processes().map(|p| p.row.pid).collect::<Vec<_>>()
    };
    let by_pid = HashMap::from([(10, 2), (30, 7)]);
    assert_eq!(pids(Figures::from([("plug", by_pid)])), [30, 10, 20], "largest first; a process without a figure counts 0");
    assert_eq!(pids(Figures::new()), [10, 20, 30], "no reading yet: every figure equal, PID order");
}

/// The family with program files: svchost.exe and dllhost.exe are
/// Windows's, the Steam ones are not.
fn with_files() -> Vec<ProcRow> {
    family()
        .into_iter()
        .map(|r| {
            let dir = if r.name.starts_with("s") && r.name != "svchost.exe" || r.name.starts_with("gpu") { r"C:\Steam" } else { r"C:\Windows\System32" };
            ProcRow { exe: format!(r"{dir}\{}", r.name), ..r }
        })
        .collect()
}

/// A fake "is Microsoft" set: the program files of svchost.exe and dllhost.exe.
fn windows_files() -> Arc<HashSet<String>> {
    Arc::new([r"C:\Windows\System32\svchost.exe", r"C:\Windows\System32\dllhost.exe"].iter().map(|p| p.to_string()).collect())
}

fn names(v: &View) -> Vec<String> {
    v.processes().map(|p| p.row.name.clone()).collect()
}

#[test]
fn microsoft_signed_rows_are_hidden_only_while_the_option_is_on() {
    let flat = |hide_microsoft: bool| {
        let settings = { let mut s = Settings::default(); s.hide_microsoft = hide_microsoft; s };
        ViewOptions { tree: false, sort: (ProcCol::Pid, false), hide: Hide::new(&settings, 1, windows_files()), ..Default::default() }
    };
    let off = view(&with_files(), &flat(false), &ViewState::default());
    assert_eq!(names(&off), ["steam.exe", "steamwebhelper.exe", "gpu-helper.exe", "steamservice.exe", "svchost.exe", "dllhost.exe"]);
    let on = view(&with_files(), &flat(true), &ViewState::default());
    assert_eq!(names(&on), ["steam.exe", "steamwebhelper.exe", "gpu-helper.exe", "steamservice.exe"]);
    assert_eq!(on.shown, 4, "hidden rows are not counted");
    let rows = with_files();
    assert_eq!(flat(true).hide.why(&rows[4]), Some(Hidden::Microsoft));
    assert_eq!(flat(true).hide.why(&rows[0]), None);
}

#[test]
fn the_child_of_a_hidden_microsoft_row_stays_as_a_top_row() {
    let mut rows = with_files();
    rows[5].exe = r"C:\Tools\tool.exe".into();
    rows[5].name = "tool.exe".into();
    let settings = { let mut s = Settings::default(); s.hide_microsoft = true; s };
    let opts = ViewOptions { hide: Hide::new(&settings, 1, windows_files()), ..Default::default() };
    let v = view(&rows, &opts, &ViewState::default());
    assert_eq!(words(&v), ["# Apps (4)", "> steam.exe", "# Background processes (1)", "tool.exe"]);
}

#[test]
fn the_apps_own_row_is_hidden_by_default_and_shown_in_reports_when_asked() {
    let mut rows = family();
    rows.push(row(4242, None, "ultimate-pc-manager.exe", 90));
    let opts = |settings: &Settings| ViewOptions { tree: false, hide: Hide::new(settings, 4242, Arc::default()), ..Default::default() };
    let default = view(&rows, &opts(&Settings::default()), &ViewState::default());
    assert!(!names(&default).contains(&"ultimate-pc-manager.exe".to_string()), "hidden by default");
    assert_eq!(default.shown, 6);
    let shown = { let mut s = Settings::default(); s.show_self_in_reports = true; s };
    assert!(names(&view(&rows, &opts(&shown), &ViewState::default())).contains(&"ultimate-pc-manager.exe".to_string()));
}

/// Steam's family sampled at `t0`, then without gpu-helper.exe (it
/// exited) at `t0 + 1 s`, tracked with Show exited processes `keep`.
fn helper_exits(keep: bool) -> (ViewState, Vec<ProcRow>, Instant) {
    let t0 = Instant::now();
    let mut rows = family();
    rows[2].cpu = 4.0;
    rows[2].gpu = 9.0;
    let mut state = open_all();
    state.track(&rows, t0, keep);
    rows.remove(2);
    state.track(&rows, t0 + Duration::from_secs(1), keep);
    (state, rows, t0)
}

#[test]
fn an_exited_process_is_kept_tinted_in_its_group_then_dropped() {
    let (mut state, rows, t0) = helper_exits(true);
    let v = view(&rows, &ViewOptions::default(), &state);
    assert_eq!(words(&v)[..4], ["# Apps (4)", "v steam.exe", "  v steamwebhelper.exe", "    gpu-helper.exe"], "kept under its parent, inside Apps");
    let gone = v.processes().find(|p| p.row.pid == 111).unwrap();
    assert!(gone.exited, "drawn as exited");
    assert_eq!(gone.row.status, "Exited");
    assert_eq!((gone.row.cpu, gone.row.gpu), (0.0, 0.0), "an exited process uses nothing");
    assert!(v.processes().filter(|p| p.row.pid != 111).all(|p| !p.exited));
    state.track(&rows, t0 + Duration::from_secs(1) + EXITED_FOR / 2, true);
    assert!(view(&rows, &ViewOptions::default(), &state).line_of(111).is_some(), "still kept a moment later");
    state.track(&rows, t0 + Duration::from_secs(1) + EXITED_FOR, true);
    let v = view(&rows, &ViewOptions::default(), &state);
    assert_eq!(v.line_of(111), None, "dropped after {EXITED_FOR:?}");
    assert_eq!(words(&v)[0], "# Apps (3)");
}

#[test]
fn with_show_exited_processes_off_an_exited_process_goes_at_once() {
    let (state, rows, _) = helper_exits(false);
    assert_eq!(view(&rows, &ViewOptions::default(), &state).line_of(111), None);
    let (state, rows, _) = helper_exits(true);
    let off = ViewOptions { show_exited: false, ..Default::default() };
    assert_eq!(view(&rows, &off, &state).line_of(111), None, "turning the option off hides the kept rows too");
}

#[test]
fn a_reused_pid_is_the_new_live_process_not_the_exited_one() {
    let (mut state, mut rows, t0) = helper_exits(true);
    rows.push(row(111, None, "new.exe", 1));
    state.track(&rows, t0 + Duration::from_secs(2), true);
    let v = view(&rows, &ViewOptions::default(), &state);
    let lines: Vec<&ProcessLine> = v.processes().filter(|p| p.row.pid == 111).collect();
    assert_eq!(lines.len(), 1);
    assert_eq!((lines[0].row.name.as_str(), lines[0].exited), ("new.exe", false));
}

/// The line of `pid` in `rows` under `opts` and `state`.
fn line(rows: &[ProcRow], opts: &ViewOptions, state: &ViewState, pid: u32) -> ProcessLine {
    view(rows, opts, state).processes().find(|p| p.row.pid == pid).cloned().expect("drawn")
}

#[test]
fn smoothing_damps_a_spike() {
    let t0 = Instant::now();
    let mut rows = vec![row(1, None, "a.exe", 10)];
    let mut state = ViewState::default();
    state.track(&rows, t0, true);
    rows[0].cpu = 100.0;
    state.track(&rows, t0 + Duration::from_secs(1), true);
    let smooth = ViewOptions { smooth: true, ..Default::default() };
    // As the CPU cell shows it.
    let cpu = |opts: &ViewOptions, state: &ViewState| format!("{:.1}", line(&rows, opts, state, 1).row.cpu);
    assert_eq!(cpu(&smooth, &state), "30.0", "0% then a 100% spike reads 30%");
    assert_eq!(cpu(&ViewOptions::default(), &state), "100.0", "off: the last reading");
    let mut state2 = state.clone();
    let mut calm = rows.clone();
    calm[0].cpu = 0.0;
    state2.track(&calm, t0 + Duration::from_secs(2), true);
    assert_eq!(format!("{:.1}", line(&calm, &smooth, &state2, 1).row.cpu), "21.0", "and the spike fades");
}

#[test]
fn a_row_whose_cpu_or_memory_changed_is_lit_for_a_moment() {
    let t0 = Instant::now();
    let mut rows = vec![row(1, None, "a.exe", 10_000_000), row(2, None, "b.exe", 10_000_000), row(3, None, "c.exe", 10_000_000)];
    let mut state = ViewState::default();
    state.track(&rows, t0, true);
    rows[0].cpu = 5.0;
    rows[1].mem += 1_048_576;
    rows[2].mem += 100;
    let t1 = t0 + Duration::from_secs(1);
    state.track(&rows, t1, true);
    let at = |now| ViewOptions { now, ..Default::default() };
    let lit = |now, pid| line(&rows, &at(now), &state, pid).lit;
    assert!(lit(t1, 1), "its CPU changed");
    assert!(lit(t1, 2), "its Memory changed");
    assert!(!lit(t1, 3), "100 bytes is not a change the cell shows");
    assert!(lit(t1 + LIT_FOR / 2, 1), "still lit a moment later");
    assert!(!lit(t1 + LIT_FOR, 1), "dark after {LIT_FOR:?}");
}

#[test]
fn turning_highlights_off_stops_the_lit_rows() {
    let t0 = Instant::now();
    let mut rows = vec![row(1, None, "a.exe", 10)];
    let mut state = ViewState::default();
    state.track(&rows, t0, true);
    rows[0].cpu = 50.0;
    let t1 = t0 + Duration::from_secs(1);
    state.track(&rows, t1, true);
    let off = ViewOptions { highlight: false, now: t1, ..Default::default() };
    assert!(!line(&rows, &off, &state, 1).lit);
    assert!(line(&rows, &ViewOptions { highlight: true, ..off }, &state, 1).lit, "on, the same row is lit");
}

#[test]
fn percents_are_computed_against_the_totals() {
    let p = ProcRow { cpu: 12.5, gpu: 3.0, mem: 4_000_000_000, peak_mem: 8_000_000_000, disk_read: 25.0, disk_write: 0.0, threads: 9, ..Default::default() };
    let totals = Totals { mem: 16_000_000_000, disk_read: 100.0, disk_write: 0.0 };
    let got = |col| percent(col, &p, &totals);
    assert_eq!(got(ProcCol::Mem), Some(25.0));
    assert_eq!(got(ProcCol::PeakMem), Some(50.0));
    assert_eq!(got(ProcCol::DiskRead), Some(25.0), "a quarter of what the machine reads");
    assert_eq!(got(ProcCol::DiskWrite), Some(0.0), "an idle disk is 0%, not a division by zero");
    assert_eq!(got(ProcCol::Cpu), Some(12.5));
    assert_eq!(got(ProcCol::Gpu), Some(3.0));
    assert_eq!(got(ProcCol::Threads), None, "counts have no percent");
}

fn service(name: &str, display: &str) -> crate::sampler::ServiceInfo {
    crate::sampler::ServiceInfo { name: name.into(), display_name: display.into(), host: "svchost.exe (200)".into(), ..Default::default() }
}

/// The family with svchost (200) hosting Winmgmt and Schedule.
fn hosting() -> ViewOptions {
    let services = [(200, vec![service("Winmgmt", "Windows Management Instrumentation"), service("Schedule", "Task Scheduler")])];
    ViewOptions { services: Arc::new(services.into_iter().collect()), ..Default::default() }
}

#[test]
fn a_host_with_services_gets_them_as_children_one_level_down() {
    let closed = view(&family(), &hosting(), &ViewState::default());
    assert!(words(&closed).contains(&"> svchost.exe".to_string()), "a host with services opens like a parent: {:?}", words(&closed));
    let v = view(&family(), &hosting(), &open_all());
    assert_eq!(
        words(&v)[5..],
        [
            "# Background processes (2)",
            "v svchost.exe",
            "  Service: Schedule (Task Scheduler)",
            "  Service: Winmgmt (Windows Management Instrumentation)",
            "  dllhost.exe",
        ],
        "the services first, by name, then the child processes; the count holds processes only"
    );
    let s = v.processes().find(|l| l.row.service.is_some()).expect("a service line");
    assert_eq!((s.row.pid, s.depth, s.chevron), (200, 1, Chevron::Leaf), "it names its host's PID");
    assert_eq!(s.row.service.as_ref().map(|i| i.name.as_str()), Some("Schedule"), "it carries the service for the details pane");
    assert!(s.shows(ProcCol::User) && !s.shows(ProcCol::Mem) && !s.shows(ProcCol::Cpu), "a service has no figures of its own");
    // A flat list has no tree to put them in.
    let flat = view(&family(), &ViewOptions { tree: false, ..hosting() }, &open_all());
    assert!(flat.processes().all(|l| l.row.service.is_none()));
}

#[test]
fn a_service_row_is_selected_on_its_own_not_with_its_host() {
    let v = view(&family(), &hosting(), &open_all());
    let s = v.processes().find(|l| l.row.service.is_some()).expect("a service line").row.clone();
    let host = v.processes().find(|l| l.row.pid == 200 && l.row.service.is_none()).expect("the host").row.clone();
    let sel = Selection::service(&s);
    assert!(sel.has(&s) && !sel.has(&host), "the service, not its host");
    assert_eq!((sel.single(), sel.contains(200)), (None, false), "no process is selected");
    let mut sel = sel;
    sel.click(&v, 200, Pick::Toggle);
    assert_eq!(pids(&sel), [200], "a click on a process starts over");
    assert!(sel.has(&host) && !sel.has(&s));
}
