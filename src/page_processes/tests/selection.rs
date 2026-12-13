//! The details pane, selecting rows, type-ahead and the questions asked
//! before ending a process.

use super::*;

#[test]
fn end_task_in_the_detail_panel_asks_before_ending() {
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let t = Theme::of(theme::Mode::Dark);
    let p = proc(16244, "Code.exe", "spata", 8.0, 4_300_000_000);
    // The panel gets no action queue: End task can only ask.
    let draw = |events, asked: &mut bool| crate::test_ui::run(&ctx, (1200.0, 260.0), events, |ui| *asked |= process_details(ui, &t, &[&p], &[], Availability::everything()));
    let mut asked = false;
    let out = draw(vec![], &mut asked);
    let button = crate::test_ui::flat_shapes(&out)
        .iter()
        .find_map(|s| match s {
            egui::Shape::Text(g) if g.galley.text() == "End task" => Some(g.visual_bounding_rect().center()),
            _ => None,
        })
        .expect("an End task button");
    let press = |pressed| egui::Event::PointerButton { pos: button, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    draw(vec![egui::Event::PointerMoved(button), press(true)], &mut asked);
    draw(vec![press(false)], &mut asked);
    assert!(asked, "the click asks for confirmation");
}

#[test]
fn the_details_pane_draws_its_22_fields_for_a_selected_process() {
    let mut snap = crate::sampler::Snapshot { procs: vec![nordvpn()], mem_total: 16_000_000_000, ..Default::default() };
    snap.procs.push(proc(4, "System", "SYSTEM", 0.0, 0));
    let mut app = Shown::headless(crate::settings::Settings::default(), snap);
    app.page.selected = Selection::only(26920);
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (1800.0, 1000.0), vec![], |ui| app.page_processes(ui, &mut Vec::new()));
    let texts = crate::test_ui::texts(&out);
    let has = |s: &str| texts.iter().any(|t| t == s);
    for label in [
        "PID", "Parent", "Session", "Architecture", "Image path", "CPU time", "Kernel time", "User time", "Working set", "Peak working set", "Commit size",
        "Page faults", "Handles", "I/O read", "I/O write", "I/O other", "I/O read ops", "I/O write ops", "GPU", "Priority", "Base priority", "Group",
    ] {
        assert!(has(label), "{label} in {texts:?}");
    }
    for group in ["IDENTITY", "PROCESSOR", "MEMORY", "I/O"] {
        assert!(has(group), "{group} heading in {texts:?}");
    }
    for value in ["9916 (exited)", "1:02.40", "4:18.61", "591.8 MB", "622.2 MB", "333.0 MB", "1.2 GB", "312.0 MB", "48.0 MB", "91204", "23877"] {
        assert!(has(value), "{value} in {texts:?}");
    }
    assert!(!has(tr(PICK_A_PROCESS)), "a selected process shows its details");
}

#[test]
fn the_details_pane_names_a_running_parent_without_exited() {
    let parent = proc(9916, "explorer.exe", "spata", 0.0, 0);
    let texts = details(&[&nordvpn()], &[parent, nordvpn()]);
    assert!(texts.iter().any(|t| t == "9916"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "9916 (exited)"));
}

#[test]
fn the_details_pane_asks_to_pick_one_process_for_none_or_several() {
    let (a, b) = (nordvpn(), proc(4, "System", "SYSTEM", 0.0, 0));
    for (chosen, says) in [(vec![], tr(PICK_A_PROCESS).to_string()), (vec![&a, &b], "2 processes selected. Pick one to see its details.".to_string())] {
        let texts = details(&chosen, &[a.clone(), b.clone()]);
        assert!(texts.contains(&says), "{} selected: {texts:?}", chosen.len());
        assert!(!texts.iter().any(|t| t == "Kernel time"), "no fields with {} selected", chosen.len());
    }
    assert_eq!(tr(PICK_A_PROCESS), "Pick a process to see what it is, what it uses and what started it.");
    // The page with nothing selected says the same.
    let mut app = Shown::headless(crate::settings::Settings::default(), crate::sampler::Snapshot { procs: vec![a], ..Default::default() });
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (1800.0, 1000.0), vec![], |ui| app.page_processes(ui, &mut Vec::new()));
    assert!(crate::test_ui::texts(&out).iter().any(|t| t == tr(PICK_A_PROCESS)));
}

#[test]
fn a_service_row_adds_the_service_fields() {
    let service = ProcRow {
        service: Some(crate::sampler::ServiceInfo {
            name: "Winmgmt".into(),
            display_name: "Windows Management Instrumentation".into(),
            description: "Provides a common interface and object model.".into(),
            host: "svchost.exe (2148)".into(),
            group: "netsvcs".into(),
            registration: "Shared process".into(),
        }),
        ..nordvpn()
    };
    let texts = details(&[&service], &[]);
    let has = |s: &str| texts.iter().any(|t| t == s);
    for shown in ["SERVICE", "Service name", "Display name", "Description", "Host process", "Registration", "Winmgmt", "svchost.exe (2148)", "netsvcs", "Shared process"] {
        assert!(has(shown), "{shown} in {texts:?}");
    }
    assert_eq!(texts.iter().filter(|t| *t == "Group").count(), 2, "the process's Group and the service's Group");
    let plain = details(&[&nordvpn()], &[]);
    assert!(!plain.iter().any(|t| t == "Service name"), "a process row has no service fields");
}

#[test]
fn end_task_keeps_its_confirmation_wording() {
    let p = proc(7, "Code.exe", "spata", 0.0, 0);
    let task = EndAsk::task(&[&p], Availability::everything()).expect("one row selected");
    assert_eq!(task.title(), "End task");
    assert_eq!(task.question(), "End Code.exe?");
    assert_eq!(task.note(), "Unsaved data in this process may be lost.");
    assert_eq!(task.action(), Action::End { pid: 7, force: false, tree: false, name: "Code.exe".into() });
    assert_eq!(EndAsk::task(&[], Availability::everything()), None, "nothing selected, nothing to ask");
    // The menu's End task for one row still runs as it is.
    assert_eq!(menu_end("End task").1, None);
}

#[test]
fn three_selected_rows_take_the_plural_labels_and_ask_end_3_selected_processes() {
    let mut snap = disk_sample();
    snap.procs.push(proc(14, "writes-most.exe", "spata", 1.0, 1_000_000));
    let mut app = Shown::headless(crate::settings::Settings::default(), snap);
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let ctrl = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
    click_row(&ctx, &mut app, "reads-most.exe", egui::Modifiers::NONE, 1.0);
    click_row(&ctx, &mut app, "reads-least.exe", ctrl, 3.0);
    click_row(&ctx, &mut app, "writes-most.exe", ctrl, 5.0);
    assert_eq!(sorted_pids(&app), [11, 12, 14], "Ctrl adds rows");
    let rows = rows_of(&app.snap.procs, &app.page.selected);
    let entries = end_entries(&rows);
    let labels: Vec<&str> = entries.iter().map(|(l, _)| *l).collect();
    assert_eq!(labels, ["End selected tasks", "Force quit selected tasks", "End selected process trees", "Force quit selected process trees"]);
    let ask = EndAsk::before(&entries[0].1).expect("ending several asks first");
    assert_eq!(ask.question(), "End 3 selected processes?");
    assert_eq!(ask.note(), "Unsaved data in these processes may be lost.");
    assert_eq!(ask.title(), "End selected tasks");
    assert_eq!(ask.action(), Action::EndMany { pids: vec![11, 12, 14], force: false, tree: false });
    assert_eq!(EndAsk::before(&entries[1].1).map(|a| a.question()).as_deref(), Some("Force quit the selected task(s)?"));
    assert_eq!(EndAsk::before(&entries[3].1), None, "Force quit process tree runs as it is");
    // Ctrl on a selected row takes it out; Shift ranges from it.
    click_row(&ctx, &mut app, "writes-most.exe", ctrl, 7.0);
    assert_eq!(sorted_pids(&app), [11, 12]);
    click_row(&ctx, &mut app, "reads-most.exe", egui::Modifiers::NONE, 9.0);
    click_row(&ctx, &mut app, "writes-most.exe", egui::Modifiers::SHIFT, 11.0);
    // Every row drawn between the two, both included.
    let out = processes_frame(&ctx, &mut app, vec![], egui::Modifiers::NONE, 12.0);
    let spots = text_spots(&out);
    let y = |name: &str| spots.iter().find(|(t, _)| t == name).expect("drawn").1.center().y;
    let (a, b) = (y("reads-most.exe").min(y("writes-most.exe")), y("reads-most.exe").max(y("writes-most.exe")));
    let mut between: Vec<u32> = app.snap.procs.iter().filter(|p| (a..=b).contains(&y(&p.name))).map(|p| p.pid).collect();
    between.sort();
    assert!(between.len() >= 2);
    assert_eq!(sorted_pids(&app), between, "Shift selects every drawn row between");
}

#[test]
fn delete_asks_before_ending_the_selected_task() {
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    processes_frame(&ctx, &mut app, vec![key(egui::Key::Delete)], egui::Modifiers::NONE, 1.0);
    assert_eq!(app.page.confirm_end, None, "nothing selected, nothing asked");
    app.page.selected = Selection::only(12);
    processes_frame(&ctx, &mut app, vec![key(egui::Key::Delete)], egui::Modifiers::NONE, 2.0);
    let ask = app.page.confirm_end.clone().expect("Delete asks first");
    assert_eq!((ask.question(), ask.note()), ("End reads-most.exe?".to_string(), "Unsaved data in this process may be lost."));
    assert_eq!(ask.action(), Action::End { pid: 12, force: false, tree: false, name: "reads-most.exe".into() });
}

#[test]
fn without_process_control_ending_suspending_and_priorities_are_hidden() {
    let off = Availability::everything_without(&[SystemFacility::ProcessControl]);
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    app.availability = off;
    let p = ProcRow { exe: "C:/Code/Code.exe".into(), ..proc(7, "Code.exe", "spata", 0.0, 0) };
    let menu: Vec<String> = {
        let view = process_view_items(&app.settings);
        let entries = menu_entries(&p, &[&p], &MenuState { availability: off, ..no_view_state(&view) });
        labels(&entries).into_iter().map(String::from).collect()
    };
    let menu: Vec<&str> = menu.iter().map(String::as_str).collect();
    for gone in ["End task", "End process tree", "Suspend", "Resume", "Set priority"] {
        assert!(!menu.contains(&gone), "{gone} in {menu:?}");
    }
    for kept in ["Inspect", "Open file location", "Copy process name"] {
        assert!(menu.contains(&kept), "{kept} missing from {menu:?}");
    }
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    app.page.selected = Selection::only(12);
    processes_frame(&ctx, &mut app, vec![key(egui::Key::Delete)], egui::Modifiers::NONE, 1.0);
    assert_eq!(app.page.confirm_end, None, "Delete ends nothing");
    let t = Theme::of(theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (1200.0, 260.0), vec![], |ui| {
        process_details(ui, &t, &[&p], &[], off);
    });
    let texts = crate::test_ui::texts(&out);
    assert!(!texts.iter().any(|t| t == "End task"), "no End task button: {texts:?}");
    assert!(texts.iter().any(|t| t == "Code.exe"), "the panel stays: {texts:?}");
}

#[test]
fn type_ahead_selects_the_row_whose_name_starts_with_the_letters_typed() {
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let text = |s: &str| egui::Event::Text(s.into());
    processes_frame(&ctx, &mut app, vec![text("r")], egui::Modifiers::NONE, 1.0);
    processes_frame(&ctx, &mut app, vec![text("eads-s")], egui::Modifiers::NONE, 1.5);
    assert_eq!(app.page.selected, Selection::only(13), "reads-some.exe");
    // Two seconds later the letters start a new name.
    processes_frame(&ctx, &mut app, vec![text("reads-m")], egui::Modifiers::NONE, 4.0);
    assert_eq!(app.page.selected, Selection::only(12), "reads-most.exe");
}

#[test]
fn confirming_end_process_tree_sends_a_graceful_tree_end() {
    let (_, ask) = menu_end("End process tree");
    let ask = ask.expect("End process tree asks first");
    assert_eq!(ask.question(), "End the selected process tree(s)?");
    assert_eq!(ask.action(), Action::End { pid: 7, force: false, tree: true, name: "Code.exe".into() });
}

#[test]
fn force_quit_process_tree_sends_a_forced_tree_end() {
    let labels: Vec<&str> = END_ITEMS.iter().map(|(_, l)| tr(l)).collect();
    assert_eq!(labels, ["End task", "Force quit", "End process tree", "Force quit process tree"]);
    let (sent, ask) = menu_end("Force quit process tree");
    assert_eq!(sent, Action::End { pid: 7, force: true, tree: true, name: "Code.exe".into() });
    assert_eq!(ask, None, "it is sent as it is");
}

#[test]
fn force_quit_asks_before_it_sends_a_forced_end() {
    let (_, ask) = menu_end("Force quit");
    let ask = ask.expect("Force quit asks first");
    assert_eq!(ask.question(), "Force quit the selected task(s)?");
    assert_eq!(ask.note(), "", "the Force quit question has no note");
    assert_eq!(ask.action(), Action::End { pid: 7, force: true, tree: false, name: "Code.exe".into() });
}

#[test]
fn inspect_is_the_bold_first_item_of_the_process_menu() {
    // The menu drawn in a plain panel: no context menu needed.
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let p = proc(7, "Code.exe", "spata", 0.0, 0);
    let mut actions = Vec::new();
    let draw = |events, actions: &mut Vec<Action>| crate::test_ui::run(&ctx, (400.0, 600.0), events, |ui| process_menu(ui, &p, &[&p], &no_view_state(&[]), actions));
    let out = draw(vec![], &mut actions);
    let texts: Vec<(String, egui::FontFamily, egui::Rect)> = crate::test_ui::flat_shapes(&out)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(g) => Some((g.galley.text().to_string(), g.galley.job.sections[0].format.font_id.family.clone(), g.visual_bounding_rect())),
            _ => None,
        })
        .collect();
    let (first, family, at) = texts.first().cloned().expect("menu items");
    assert_eq!(first, "Inspect");
    assert_eq!(family, theme::semibold(), "drawn bold, as the default item");
    assert_eq!(texts[1].0, "End task", "the end items follow");
    let press = |pressed| egui::Event::PointerButton { pos: at.center(), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    draw(vec![egui::Event::PointerMoved(at.center()), press(true)], &mut actions);
    draw(vec![press(false)], &mut actions);
    assert_eq!(actions, [Action::Inspect(7)]);
}

#[test]
fn a_double_click_on_a_process_row_inspects_it_and_a_click_only_selects_it() {
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let mut actions = Vec::new();
    let draw = |events, actions: &mut Vec<Action>, app: &mut Shown| crate::test_ui::run(&ctx, (1800.0, 900.0), events, |ui| app.page_processes(ui, actions));
    let out = draw(vec![], &mut actions, &mut app);
    let at = text_spots(&out).into_iter().find(|(t, _)| t == "reads-most.exe").expect("the row").1.center();
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    draw(vec![egui::Event::PointerMoved(at), press(true)], &mut actions, &mut app);
    draw(vec![press(false)], &mut actions, &mut app);
    assert_eq!(app.page.selected, Selection::only(12), "a click selects the row");
    assert!(actions.is_empty(), "a click inspects nothing: {actions:?}");
    draw(vec![press(true)], &mut actions, &mut app);
    draw(vec![press(false)], &mut actions, &mut app);
    assert_eq!(actions, [Action::Inspect(12)], "the second click of a double-click inspects the row");
}
