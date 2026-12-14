//! The process menu: its items, what each sends, what this system
//! offers, and the questions Efficiency mode and Realtime ask.

use super::*;

#[test]
fn resource_values_follows_view_with_values_and_percents() {
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let p = proc(7, "Code.exe", "spata", 0.0, 0);
    let app = Shown::headless(crate::settings::Settings::default(), tree_sample());
    let view = process_view_items(&app.settings);
    let out = crate::test_ui::run(&ctx, (400.0, 800.0), vec![], |ui| process_menu(ui, &p, &[&p], &no_view_state(&view), &mut Vec::new()));
    let texts = crate::test_ui::texts(&out);
    let at = |w: &str| texts.iter().position(|t| t == w).unwrap_or_else(|| panic!("{w} in {texts:?}"));
    assert_eq!(at("Follow process"), at("View") + 1, "{texts:?}");
    assert_eq!(at("Resource values"), at("Follow process") + 1, "{texts:?}");
    assert_eq!(at("Efficiency mode"), at("Resource values") + 1, "{texts:?}");
    assert_eq!(at("Set priority"), at("Efficiency mode") + 1, "{texts:?}");
    assert_eq!(RESOURCE_VALUES.map(|(_, label)| tr(label)), ["Values", "Percents"]);
}

#[test]
fn the_process_menu_holds_its_items_and_separators_in_order() {
    use crate::process_menu::{EndItem, MenuLine::*, MenuSlot::*};
    // Every item, the later tickets' included.
    assert_eq!(
        PROCESS_MENU,
        [
            Item(Inspect), Separator,
            Item(End(EndItem::Task)), Item(Restart), Item(End(EndItem::ForceQuit)), Item(End(EndItem::Tree)), Item(End(EndItem::ForceQuitTree)), Separator,
            Item(Suspend), Item(Resume), Separator,
            Item(View), Item(Follow), Separator,
            Item(ResourceValues), Separator,
            Item(EfficiencyMode), Item(SetPriority), Item(SetAffinity), Item(AnalyzeWaitChain), Item(FileActivity), Item(UacVirtualization), Separator,
            Item(CreateDump), Item(GoToServices), Item(BringToFront), Item(OpenFileLocation), Item(SearchOnline), Item(CopyName),
        ]
    );
    let app = Shown::headless(crate::settings::Settings::default(), tree_sample());
    let view = process_view_items(&app.settings);
    let mut p = proc(7, "Code.exe", "spata", 0.0, 0);
    p.exe = "C:/Code/Code.exe".into();
    let one = menu_entries(&p, &[&p], &no_view_state(&view));
    assert_eq!(
        labels(&one),
        [
            "Inspect", "",
            "End task", "Force quit", "End process tree", "Force quit process tree", "",
            "Suspend", "Resume", "",
            "View", "Follow process", "",
            "Resource values", "",
            "Efficiency mode", "Set priority", "Set affinity", "Analyze wait chain", "File activity", "UAC virtualization", "",
            "Create memory dump file", "Go to service(s)", "Bring to front", "Open file location", "Search online", "Copy process name",
        ]
    );
    assert_eq!(labels(submenu(&one, "View")), ["Process tree", "Expand all", "Collapse all", "", "Smooth CPU readings", "Show exited processes"]);
    assert_eq!(labels(submenu(&one, "Set priority")), ["Realtime", "High", "Above normal", "Normal", "Below normal", "Low"]);
    // Several rows: the plurals, without the single-row items.
    let q = proc(8, "node.exe", "spata", 0.0, 0);
    let many = menu_entries(&p, &[&p, &q], &no_view_state(&view));
    assert_eq!(
        labels(&many),
        [
            "End selected tasks", "Force quit selected tasks", "End selected process trees", "Force quit selected process trees", "",
            "Suspend selected tasks", "Resume selected tasks", "",
            "View", "",
            "Resource values", "",
            "Efficiency mode for selected tasks", "Set priority", "Set affinity", "Analyze wait chain", "UAC virtualization", "",
            "Go to service(s)", "Search online", "Copy process name",
        ]
    );
    // An exited process: the short menu.
    p.status = crate::process_view::EXITED.into();
    assert_eq!(labels(&menu_entries(&p, &[&p], &no_view_state(&view))), ["Inspect", "", "Open file location", "Search online", "Copy process name"]);
}

#[test]
fn without_the_windows_only_facilities_their_menu_items_are_hidden_and_the_rest_stays() {
    let app = Shown::headless(crate::settings::Settings::default(), tree_sample());
    let view = process_view_items(&app.settings);
    let mut p = proc(7, "Code.exe", "spata", 0.0, 0);
    p.exe = "C:/Code/Code.exe".into();
    let entries = menu_entries(&p, &[&p], &no_view_state(&view));
    let with = labels(&entries);
    assert!(WINDOWS_ONLY_ITEMS.iter().all(|i| with.contains(i)), "available: every item shows, as before");
    let state = MenuState { availability: without_windows_only_facilities(), ..no_view_state(&view) };
    let entries = menu_entries(&p, &[&p], &state);
    let without = labels(&entries);
    assert!(WINDOWS_ONLY_ITEMS.iter().all(|i| !without.contains(i)), "{without:?}");
    assert_eq!(
        without,
        [
            "Inspect", "", "End task", "Force quit", "End process tree", "Force quit process tree", "", "Suspend", "Resume", "", "View", "Follow process", "",
            "Resource values", "", "Set priority", "Set affinity", "File activity", "", "Go to service(s)", "Bring to front", "Open file location",
            "Search online", "Copy process name",
        ],
        "hidden, not greyed, and no separator doubles"
    );
    let q = proc(8, "node.exe", "spata", 0.0, 0);
    let entries = menu_entries(&p, &[&p, &q], &state);
    let many = labels(&entries);
    assert!(many.iter().all(|l| !l.starts_with("Efficiency mode") && *l != "UAC virtualization" && *l != "Analyze wait chain"), "{many:?}");
}

#[test]
fn without_the_windows_only_facilities_their_columns_are_hidden_and_the_others_stay() {
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    for c in WINDOWS_ONLY_COLUMNS {
        let col = PROC_COLUMNS.iter().find(|x| tr(x.title) == c).unwrap().col;
        set_column_shown(&mut app.settings.process_table, col, true);
    }
    let with = headings_drawn(&mut app);
    assert!(WINDOWS_ONLY_COLUMNS.iter().all(|c| with.iter().any(|t| t == c)), "available: shown, as before");
    app.availability = without_windows_only_facilities();
    let without = headings_drawn(&mut app);
    let expected: Vec<&String> = with.iter().filter(|t| !WINDOWS_ONLY_COLUMNS.contains(&t.as_str())).collect();
    assert_eq!(without.iter().collect::<Vec<_>>(), expected, "only the Windows-only columns go");
    let cols = columns_with(&[], without_windows_only_facilities());
    let choices = column_choices_in(&cols, &app.settings.process_table);
    assert!(choices.iter().all(|c| !WINDOWS_ONLY_COLUMNS.contains(&c.title)), "nor a line in the chooser");
    assert!(app.settings.process_table.column_order.iter().any(|k| k == "handles"), "the saved slot is kept");
}

/// The process readers' columns each system shows: every one on Windows
/// and Linux; on macOS no graphics usage nor handle count.
#[test]
fn on_this_system_the_process_readers_columns_are_shown_where_their_reader_exists() {
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    app.availability = Availability::this_system();
    for c in WINDOWS_ONLY_COLUMNS {
        let col = PROC_COLUMNS.iter().find(|x| tr(x.title) == c).unwrap().col;
        set_column_shown(&mut app.settings.process_table, col, true);
    }
    let headings = headings_drawn(&mut app);
    let shown: Vec<&str> = WINDOWS_ONLY_COLUMNS.into_iter().filter(|c| headings.iter().any(|h| h == c)).collect();
    let expected: &[&str] = if cfg!(target_os = "macos") {
        &["Architecture", "Publisher", "Description"]
    } else {
        &["GPU", "Handles", "Architecture", "Publisher", "Description"]
    };
    assert_eq!(shown, expected, "{headings:?}");
}

/// On a Mac: the facts macOS gives fill their columns, and the Windows-only
/// columns and menu items are hidden (every facility the system lacks is).
#[cfg(target_os = "macos")]
#[test]
fn on_macos_the_process_facts_fill_their_columns_and_the_windows_only_items_are_hidden() {
    let safari = ProcRow {
        threads: 23,
        priority: "Normal",
        arch: "ARM64",
        cmd: "/Applications/Safari.app/Contents/MacOS/Safari -psn".into(),
        exe: "/Applications/Safari.app/Contents/MacOS/Safari".into(),
        status: "Suspended".into(),
        ..proc(501, "Safari", "spata", 1.0, 300_000_000)
    };
    let snapshot = crate::sampler::Snapshot { procs: vec![safari.clone()], mem_total: 16_000_000_000, ..Default::default() };
    let mut app = Shown::headless(crate::settings::Settings::default(), snapshot);
    app.availability = Availability::this_system();
    for c in ALL_TITLES {
        if let Some(col) = PROC_COLUMNS.iter().find(|x| tr(x.title) == c) {
            set_column_shown(&mut app.settings.process_table, col.col, true);
        }
    }
    let headings = headings_drawn(&mut app);
    for shown in ["Status", "Threads", "Peak memory", "CPU time", "Page faults", "Priority", "Architecture", "Command"] {
        assert!(headings.iter().any(|h| h == shown), "{shown} missing from {headings:?}");
    }
    for hidden in ["GPU", "Handles"] {
        assert!(!headings.iter().any(|h| h == hidden), "{hidden} shown in {headings:?}");
    }
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (3000.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new()));
    let texts: Vec<String> = text_spots(&out).into_iter().map(|(t, _)| t).collect();
    for fact in ["23", "Normal", "ARM64", "Suspended", "/Applications/Safari.app/Contents/MacOS/Safari -psn"] {
        assert!(texts.iter().any(|t| t == fact), "{fact} not drawn: {texts:?}");
    }
    let view = process_view_items(&app.settings);
    let entries = menu_entries(&safari, &[&safari], &MenuState { availability: Availability::this_system(), ..no_view_state(&view) });
    let menu = labels(&entries);
    for gone in ["Efficiency mode", "Set affinity", "Analyze wait chain", "File activity", "UAC virtualization", "Create memory dump file"] {
        assert!(!menu.contains(&gone), "{gone} in {menu:?}");
    }
    for kept in ["Inspect", "Set priority", "Open file location", "Copy process name"] {
        assert!(menu.contains(&kept), "{kept} missing from {menu:?}");
    }
}

/// The process menu offers exactly the actions this system's process
/// actions, wait chain analysis and file activity tracing declare.
#[test]
fn the_process_menu_offers_exactly_the_actions_this_systems_code_declares() {
    let app = Shown::headless(crate::settings::Settings::default(), tree_sample());
    let view = process_view_items(&app.settings);
    let p = ProcRow { exe: "C:/Code/Code.exe".into(), ..proc(7, "Code.exe", "spata", 0.0, 0) };
    let entries = menu_entries(&p, &[&p], &MenuState { availability: Availability::this_system(), ..no_view_state(&view) });
    let menu = labels(&entries);
    let items = [
        ("Efficiency mode", SystemFacility::ProcessEfficiency, crate::process_actions::FACILITIES),
        ("Set affinity", SystemFacility::ProcessAffinity, crate::process_actions::FACILITIES),
        ("UAC virtualization", SystemFacility::ProcessUacVirtualization, crate::process_actions::FACILITIES),
        ("Create memory dump file", SystemFacility::ProcessDump, crate::process_actions::FACILITIES),
        ("Analyze wait chain", SystemFacility::ProcessWaitChain, crate::wait_chain::FACILITIES),
        ("File activity", SystemFacility::ProcessFileActivity, crate::file_activity::FACILITIES),
    ];
    for (label, facility, declared) in items {
        assert_eq!(menu.contains(&label), declared.contains(&facility), "{label} in {menu:?}");
    }
    // Signals and priorities are the process actions' own on every system.
    assert!(crate::process_actions::FACILITIES.contains(&SystemFacility::ProcessControl));
    for kept in ["End task", "Suspend", "Resume", "Set priority"] {
        assert!(menu.contains(&kept), "{kept} missing from {menu:?}");
    }
    // As each system's code is today: Windows has every action, Linux sets
    // affinity, macOS none of these.
    let expected: &[&str] = if cfg!(windows) {
        &["Efficiency mode", "Set affinity", "UAC virtualization", "Create memory dump file", "Analyze wait chain", "File activity"]
    } else if cfg!(target_os = "linux") {
        &["Set affinity"]
    } else {
        &[]
    };
    let offered: Vec<&str> = items.iter().map(|(l, _, _)| *l).filter(|l| menu.contains(l)).collect();
    assert_eq!(offered, expected);
}

/// On a Mac: a regular application and a process with an on-screen
/// window are Apps; a daemon without either is a Background process.
#[cfg(target_os = "macos")]
#[test]
fn on_macos_the_apps_and_background_groups_follow_the_running_applications_and_windows() {
    use crate::proc_info::{classify_mac_windows, WindowEntry};
    let mut procs = vec![
        ProcRow { exe: "/Applications/Safari.app/Contents/MacOS/Safari".into(), ..proc(501, "Safari", "spata", 1.0, 300_000_000) },
        proc(612, "Python", "spata", 0.5, 40_000_000),
        proc(90, "mds_stores", "root", 0.2, 80_000_000),
    ];
    let windows = classify_mac_windows(&[501].into(), &[WindowEntry { pid: 612, layer: 0, title: None }, WindowEntry { pid: 90, layer: 25, title: None }]);
    for row in &mut procs {
        row.app = windows.apps.contains(&row.pid);
    }
    let snapshot = crate::sampler::Snapshot { procs, mem_total: 16_000_000_000, ..Default::default() };
    let mut app = Shown::headless(crate::settings::Settings::default(), snapshot);
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let texts = crate::test_ui::texts(&crate::test_ui::run(&ctx, (1800.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new())));
    assert!(texts.iter().any(|t| t == "Apps (2)") && texts.iter().any(|t| t == "Background processes (1)"), "{texts:?}");
}

#[test]
fn analyze_wait_chain_analyses_the_right_clicked_process_with_one_or_several_rows() {
    let app = Shown::headless(crate::settings::Settings::default(), tree_sample());
    let view = process_view_items(&app.settings);
    let p = proc(7, "Code.exe", "spata", 0.0, 0);
    let q = proc(8, "node.exe", "spata", 0.0, 0);
    for rows in [vec![&p], vec![&p, &q]] {
        let entries = menu_entries(&p, &rows, &no_view_state(&view));
        let found = entries.iter().find_map(|e| match e {
            MenuEntry::Item { label, enabled, actions, .. } if label == "Analyze wait chain" => Some((*enabled, actions.clone())),
            _ => None,
        });
        assert_eq!(found, Some((true, vec![Action::AnalyzeWaitChain(7)])), "{} rows", rows.len());
    }
}

#[test]
fn file_activity_is_never_greyed_and_opens_the_window_of_the_row() {
    let app = Shown::headless(crate::settings::Settings::default(), tree_sample());
    let view = process_view_items(&app.settings);
    let p = proc(7, "Code.exe", "spata", 0.0, 0);
    let one = menu_entries(&p, &[&p], &no_view_state(&view));
    assert_eq!(menu_item(&one, "File activity"), (true, vec![Action::FileActivity(7)]), "the administrator check runs on the click");
    let q = proc(8, "node.exe", "spata", 0.0, 0);
    assert!(!labels(&menu_entries(&p, &[&p, &q], &no_view_state(&view))).contains(&"File activity"), "a one-process window");
}

#[test]
fn the_view_submenu_sends_the_process_view_items_and_greys_expand_all_with_the_tree_off() {
    let mut app = Shown::headless(crate::settings::Settings::default(), tree_sample());
    let p = proc(7, "Code.exe", "spata", 0.0, 0);
    for tree in [true, false] {
        app.settings.process_tree = tree;
        let view = process_view_items(&app.settings);
        let entries = menu_entries(&p, &[&p], &no_view_state(&view));
        let sub = submenu(&entries, "View");
        assert_eq!(menu_item(sub, "Process tree"), (true, vec![Action::ProcessView(ProcView::Tree)]));
        assert_eq!(menu_item(sub, "Expand all"), (tree, vec![Action::ProcessView(ProcView::ExpandAll)]));
        assert_eq!(menu_item(sub, "Collapse all"), (tree, vec![Action::ProcessView(ProcView::CollapseAll)]));
        assert_eq!(menu_item(sub, "Smooth CPU readings").1, [Action::ProcessView(ProcView::Smooth)]);
        assert_eq!(menu_item(sub, "Show exited processes").1, [Action::ProcessView(ProcView::ShowExited)]);
        let ticked = sub.iter().find_map(|e| match e {
            MenuEntry::Item { label, checked, .. } if label == "Process tree" => *checked,
            _ => None,
        });
        assert_eq!(ticked, Some(tree), "ticked as in the dropdown");
    }
}

#[test]
fn suspend_and_resume_send_their_actions_for_the_selected_rows() {
    let p = proc(7, "Code.exe", "spata", 0.0, 0);
    let mut q = proc(8, "node.exe", "spata", 0.0, 0);
    let one = menu_entries(&p, &[&p], &no_view_state(&[]));
    assert_eq!(menu_item(&one, "Suspend"), (true, vec![Action::Suspend(vec![7])]));
    assert_eq!(menu_item(&one, "Resume"), (false, vec![Action::Resume(vec![7])]), "greyed: nothing to resume");
    q.status = "Suspended".into();
    let both = menu_entries(&p, &[&p, &q], &no_view_state(&[]));
    assert_eq!(menu_item(&both, "Suspend selected tasks"), (true, vec![Action::Suspend(vec![7, 8])]));
    assert_eq!(menu_item(&both, "Resume selected tasks"), (true, vec![Action::Resume(vec![7, 8])]));
    assert_eq!(menu_item(&both, "Efficiency mode for selected tasks").1, [Action::Efficiency(vec![7, 8])]);
    let ticked = submenu(&one, "Set priority").iter().find_map(|e| match e {
        MenuEntry::Item { label, checked: Some(true), .. } => Some(label.clone()),
        _ => None,
    });
    assert_eq!(ticked.as_deref(), Some("Normal"));
    assert_eq!(menu_item(submenu(&both, "Set priority"), "Low").1, [Action::Priority(7, "Low"), Action::Priority(8, "Low")]);
}

#[test]
fn create_dump_uac_virtualization_and_bring_to_front_send_their_actions() {
    let mut p = proc(7, "Code.exe", "spata", 0.0, 0);
    p.app = true;
    let one = menu_entries(&p, &[&p], &no_view_state(&[]));
    assert_eq!(menu_item(&one, "Create memory dump file"), (true, vec![Action::Dump { pid: 7, name: "Code.exe".into() }]));
    assert_eq!(menu_item(&one, "UAC virtualization"), (true, vec![Action::UacVirtualization(vec![7])]));
    assert_eq!(menu_item(&one, "Bring to front"), (true, vec![Action::BringToFront(7)]));
    // UAC virtualization stays with several rows and acts on them all.
    let q = proc(8, "node.exe", "spata", 0.0, 0);
    let both = menu_entries(&p, &[&p, &q], &no_view_state(&[]));
    assert_eq!(menu_item(&both, "UAC virtualization"), (true, vec![Action::UacVirtualization(vec![7, 8])]));
}

#[test]
fn bring_to_front_is_greyed_for_a_process_without_a_window() {
    let p = proc(7, "svchost.exe", "SYSTEM", 0.0, 0);
    assert!(!p.app, "a process without a window");
    let one = menu_entries(&p, &[&p], &no_view_state(&[]));
    assert_eq!(menu_item(&one, "Bring to front"), (false, vec![Action::BringToFront(7)]));
    let none = menu_entries(&p, &[&p], &MenuState { windowed: Some(false), ..no_view_state(&[]) });
    assert!(!menu_item(&none, "Bring to front").0, "no window at all");
}

#[test]
fn bring_to_front_is_offered_for_a_process_with_a_window_that_is_not_an_app() {
    // A tool window or an untitled one: not listed under Apps, but
    // there is a window to bring up (US58 greys only "no window").
    let p = proc(7, "helper.exe", "spata", 0.0, 0);
    assert!(!p.app);
    let one = menu_entries(&p, &[&p], &MenuState { windowed: Some(true), ..no_view_state(&[]) });
    assert_eq!(menu_item(&one, "Bring to front"), (true, vec![Action::BringToFront(7)]));
}

#[test]
fn restart_is_offered_only_for_the_shells_explorer() {
    let shell = proc(4242, "explorer.exe", "spata", 0.0, 0);
    let other = proc(7, "explorer.exe", "spata", 0.0, 0);
    let state = MenuState { shell: Some(4242), ..no_view_state(&[]) };
    let one = menu_entries(&shell, &[&shell], &state);
    let names = labels(&one);
    let at = names.iter().position(|l| *l == "Restart").unwrap_or_else(|| panic!("Restart in {names:?}"));
    assert_eq!((names[at - 1], names[at + 1]), ("End task", "Force quit"), "between End task and Force quit");
    assert_eq!(menu_item(&one, "Restart"), (true, vec![Action::RestartExplorer(4242)]));
    assert!(!labels(&menu_entries(&other, &[&other], &state)).contains(&"Restart"), "not for another explorer.exe");
    assert!(!labels(&menu_entries(&shell, &[&shell, &other], &state)).contains(&"Restart"), "not with several rows");
    assert!(!labels(&menu_entries(&shell, &[&shell], &no_view_state(&[]))).contains(&"Restart"), "not without a shell window");
}

#[test]
fn follow_process_is_ticked_and_reads_stop_following_while_on() {
    let p = proc(7, "Code.exe", "spata", 0.0, 0);
    let checked = |entries: &[MenuEntry], name: &str| {
        entries.iter().find_map(|e| match e {
            MenuEntry::Item { label, checked, .. } if label == name => *checked,
            _ => None,
        })
    };
    let off = menu_entries(&p, &[&p], &no_view_state(&[]));
    assert_eq!(menu_item(&off, "Follow process"), (true, vec![Action::Follow(Some(7))]));
    assert_eq!(checked(&off, "Follow process"), Some(false));
    let on = menu_entries(&p, &[&p], &MenuState { following: Some(7), ..no_view_state(&[]) });
    assert_eq!(menu_item(&on, "Stop following"), (true, vec![Action::Follow(None)]));
    assert_eq!(checked(&on, "Stop following"), Some(true));
    // Following another process: this row offers to follow itself.
    let other = menu_entries(&p, &[&p], &MenuState { following: Some(8), ..no_view_state(&[]) });
    assert_eq!(menu_item(&other, "Follow process").1, [Action::Follow(Some(7))]);
}

#[test]
fn go_to_services_is_greyed_without_a_service_and_sends_the_host_and_service() {
    let host = proc(200, "svchost.exe", "SYSTEM", 0.0, 0);
    let info = |name: &str| crate::sampler::ServiceInfo { name: name.into(), ..Default::default() };
    let none = menu_entries(&host, &[&host], &no_view_state(&[]));
    assert_eq!(menu_item(&none, "Go to service(s)"), (false, vec![Action::GoToServices { pid: 200, service: None }]), "greyed: hosts no service");
    let map: std::collections::HashMap<u32, Vec<crate::sampler::ServiceInfo>> = [(200, vec![info("Winmgmt"), info("Schedule")])].into_iter().collect();
    let state = MenuState { services: Some(&map), ..no_view_state(&[]) };
    let hosting = menu_entries(&host, &[&host], &state);
    assert_eq!(menu_item(&hosting, "Go to service(s)"), (true, vec![Action::GoToServices { pid: 200, service: None }]));
    // A service row under its host goes to that service.
    let row = ProcRow { service: Some(info("Schedule")), ..host.clone() };
    assert_eq!(menu_item(&menu_entries(&row, &[&row], &state), "Go to service(s)"), (true, vec![Action::GoToServices { pid: 200, service: Some("Schedule".into()) }]));
}

#[test]
fn a_followed_row_stays_selected_and_in_view_after_the_order_changes() {
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let draw = |app: &mut Shown| crate::test_ui::texts(&crate::test_ui::run(&ctx, (1800.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new())));
    let mut followed = Shown::headless(crate::settings::Settings::default(), many_sample(9_000_000));
    followed.page.follow(Some(1000));
    assert!(draw(&mut followed).iter().any(|t| t == "p0.exe"), "on top by memory");
    assert_eq!(followed.page.selected, Selection::only(1000), "following selects the row");
    // The next snapshot puts it last (Memory, largest first).
    let mut plain = Shown::headless(crate::settings::Settings::default(), many_sample(1));
    assert!(!draw(&mut plain).iter().any(|t| t == "p0.exe"), "last is out of view unfollowed");
    followed.snap = many_sample(1);
    followed.page.selected = Selection::only(1001);
    draw(&mut followed);
    let texts = draw(&mut followed);
    assert_eq!(followed.page.selected, Selection::only(1000), "still selected");
    assert!(texts.iter().any(|t| t == "p0.exe"), "scrolled into view: {texts:?}");
    // Stop following: the selection is the user's again.
    followed.page.follow(None);
    followed.page.selected = Selection::only(1001);
    draw(&mut followed);
    assert_eq!(followed.page.selected, Selection::only(1001));
}

#[test]
fn efficiency_mode_asks_once_then_not_again_after_dont_ask_again() {
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let frame = |app: &mut Shown, actions: &mut Vec<Action>| crate::test_ui::run(&ctx, (1800.0, 900.0), vec![], |ui| app.page_processes(ui, actions));
    let mut actions = vec![Action::Efficiency(vec![12])];
    frame(&mut app, &mut actions);
    assert!(actions.is_empty(), "held for the question: {actions:?}");
    let ask = app.page.confirm_efficiency.clone().expect("Efficiency mode asks first");
    assert_eq!(ask, EfficiencyAsk { pids: vec![12], dont_ask: false });
    assert_eq!(tr(EFFICIENCY_QUESTION), "Efficiency mode lowers this process's priority and power consumption. Continue?");
    assert_eq!(ask.title(), "Efficiency mode");
    // Agreed with Don't ask again ticked.
    let mut sent = Vec::new();
    app.page.confirm_efficiency = None;
    ProcessesPage::answer_efficiency(&EfficiencyAsk { dont_ask: true, ..ask }, &mut sent);
    app.apply(&mut sent);
    assert_eq!(sent, [Action::Efficiency(vec![12])]);
    assert!(!app.settings.ask_efficiency, "Ask before applying Efficiency mode is off");
    // The next time it runs as it is.
    let mut actions = vec![Action::Efficiency(vec![13])];
    frame(&mut app, &mut actions);
    assert_eq!(actions, [Action::Efficiency(vec![13])]);
    assert_eq!(app.page.confirm_efficiency, None);
}

#[test]
fn realtime_priority_asks_before_it_is_applied() {
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    // Set priority ▸ Realtime on two selected rows, and High as it is.
    let mut actions = vec![Action::Priority(12, "Realtime"), Action::Priority(13, "Realtime"), Action::Priority(14, "High")];
    crate::test_ui::run(&ctx, (1800.0, 900.0), vec![], |ui| app.page_processes(ui, &mut actions));
    assert_eq!(actions, [Action::Priority(14, "High")], "Realtime held for the question");
    assert_eq!(app.page.confirm_realtime, Some(vec![12, 13]));
    assert_eq!(tr(REALTIME_QUESTION), "Realtime priority can make the system unresponsive. Continue?");
    // Agreed: Realtime is set on both.
    let mut sent = Vec::new();
    ProcessesPage::answer_realtime(&[12, 13], &mut sent);
    assert_eq!(sent, [Action::Priority(12, "Realtime"), Action::Priority(13, "Realtime")]);
}

#[test]
fn the_process_menu_reads_priority_affinity_and_window_through_the_seam() {
    use crate::process_actions::Affinity;
    let app = Shown::headless(crate::settings::Settings::default(), tree_sample());
    let seam = app.system.clone();
    let (p, q) = (proc(4_000_000_001, "a.exe", "spata", 0.0, 0), proc(4_000_000_002, "b.exe", "spata", 0.0, 0));
    let mask = Affinity::Mask { process: 0b01, system: 0b11 };
    seam.script_priority(p.pid, "High");
    seam.script_affinity(p.pid, mask);
    seam.script_window(p.pid);
    let blank = MenuState { priority: None, ..no_view_state(&[]) };
    let one = read_menu_state(&*seam, &p, &[&p], &blank);
    assert_eq!((one.priority, one.affinity, one.windowed), (Some("High"), Some(mask), Some(true)));
    let ticked = menu_entries(&p, &[&p], &one);
    let sub = ticked.iter().find_map(|e| match e { MenuEntry::Sub { label: "Set priority", items } => Some(items.clone()), _ => None }).expect("Set priority");
    assert!(sub.iter().any(|e| matches!(e, MenuEntry::Item { label, checked: Some(true), .. } if label == "High")), "High is ticked");
    // Several rows: no priority; the affinity is still the row's own.
    let many = read_menu_state(&*seam, &p, &[&p, &q], &blank);
    assert_eq!((many.priority, many.affinity, many.windowed), (None, Some(mask), None));
    // The shell's Explorer is read through the seam too.
    seam.script_shell(p.pid);
    assert_eq!(read_menu_state(&*seam, &p, &[&p], &blank).shell, Some(p.pid));
    let explorer = proc(4_000_000_003, "explorer.exe", "spata", 0.0, 0);
    seam.script_shell(explorer.pid);
    let state = read_menu_state(&*seam, &explorer, &[&explorer], &blank);
    assert_eq!(menu_item(&menu_entries(&explorer, &[&explorer], &state), "Restart"), (true, vec![Action::RestartExplorer(explorer.pid)]), "Restart follows the shell the seam reports");
    let other = menu_entries(&p, &[&p], &read_menu_state(&*seam, &p, &[&p], &blank));
    assert!(!labels(&other).contains(&"Restart"), "not for a process that is not the shell");
    // A process the adapter knows nothing about: nothing ticked, no window.
    let none = read_menu_state(&*seam, &q, &[&q], &blank);
    assert_eq!((none.priority, none.affinity, none.windowed), (None, None, Some(false)));
}

#[test]
fn set_affinity_lists_every_logical_cpu_ticked_from_the_mask() {
    use crate::process_actions::Affinity;
    // Four logical processors, the process on CPU 0 and CPU 2.
    let sub = affinity_menu(Some(Affinity::Mask { process: 0b0101, system: 0b1111 }), 1);
    assert_eq!(labels(&sub), ["All processors", "", "CPU 0", "CPU 1", "CPU 2", "CPU 3"]);
    let ticks: Vec<Option<bool>> = sub
        .iter()
        .filter_map(|e| match e {
            MenuEntry::Item { checked, .. } => Some(*checked),
            _ => None,
        })
        .collect();
    assert_eq!(ticks, [Some(false), Some(true), Some(false), Some(true), Some(false)]);
    assert_eq!(menu_item(&sub, "All processors"), (true, vec![Action::Affinity(vec![7], 0b1111)]));
    assert_eq!(menu_item(&sub, "CPU 1"), (true, vec![Action::Affinity(vec![7], 0b0111)]), "ticked on");
    assert_eq!(menu_item(&sub, "CPU 2"), (true, vec![Action::Affinity(vec![7], 0b0001)]), "ticked off");
    // Several rows: the new mask goes to every selected process.
    let sub = affinity_menu(Some(Affinity::Mask { process: 0b1111, system: 0b1111 }), 2);
    assert_eq!(menu_item(&sub, "CPU 3").1, [Action::Affinity(vec![7, 8], 0b0111)]);
    let full = sub.iter().find_map(|e| match e {
        MenuEntry::Item { label, checked, .. } if label == "All processors" => *checked,
        _ => None,
    });
    assert_eq!(full, Some(true), "ticked with every processor");
}

#[test]
fn clearing_the_last_cpu_is_refused_with_the_message() {
    let sub = affinity_menu(Some(crate::process_actions::Affinity::Mask { process: 0b0100, system: 0b1111 }), 1);
    assert_eq!(menu_item(&sub, "CPU 2"), (true, vec![Action::Say("At least one processor must remain selected.".into())]));
}

#[test]
fn set_affinity_is_greyed_for_several_processor_groups_and_for_a_process_it_cannot_open() {
    let sub = affinity_menu(Some(crate::process_actions::Affinity::ManyGroups), 1);
    assert_eq!(labels(&sub), ["Unavailable for this processor-group topology"]);
    assert_eq!(menu_item(&sub, "Unavailable for this processor-group topology"), (false, vec![]));
    let item = affinity_menu(None, 1);
    assert_eq!(menu_item(&item, "Set affinity"), (false, vec![]), "greyed when it cannot be read");
}
