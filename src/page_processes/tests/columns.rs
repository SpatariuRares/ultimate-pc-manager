//! The column layout: hiding, showing, moving and resizing columns,
//! what survives a restart, the add-ons' columns and the CSV text.

use super::*;

#[test]
fn hiding_a_column_removes_it_and_showing_it_again_restores_its_old_slot() {
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    set_column_shown(&mut app.settings.process_table, ProcCol::Threads, false);
    let hidden = headings_drawn(&mut app);
    assert!(!hidden.iter().any(|t| t == "Threads"), "{hidden:?}");
    assert_eq!(hidden.len(), 16);
    // Columns move around it while it is hidden.
    move_column(&mut app.settings.process_table, ProcCol::Cmd, ProcCol::Name);
    set_column_shown(&mut app.settings.process_table, ProcCol::Threads, true);
    let shown = headings_drawn(&mut app);
    let at = shown.iter().position(|t| t == "Threads").expect("Threads is back");
    assert_eq!((shown[at - 1].as_str(), shown[at + 1].as_str()), ("Disk write", "GPU"), "{shown:?}");
    assert_eq!(shown[0], "Command", "the move is kept");
}

#[test]
fn the_chooser_lists_every_column_and_keeps_name_shown() {
    let mut table = crate::settings::ProcessTable::default();
    set_column_shown(&mut table, ProcCol::Status, false);
    set_column_shown(&mut table, ProcCol::Name, false);
    let choices = column_choices(&table);
    let titles: Vec<&str> = choices.iter().map(|c| c.title).collect();
    assert_eq!(titles[..17], ALL_TITLES, "in the table's own order");
    assert_eq!(titles[17..], ["Publisher", "Description"], "then the additions");
    let of = |col| choices.iter().find(|c| c.col == col).unwrap();
    assert!(!of(ProcCol::Status).shown);
    assert!(of(ProcCol::Name).shown && !of(ProcCol::Name).enabled, "Name cannot be hidden");
    assert_eq!(columns_label(&table), "Columns 16 of 19");
}

#[test]
fn the_column_layout_and_sort_survive_a_restart() {
    let mut settings = crate::settings::Settings::default();
    let t = &mut settings.process_table;
    move_column(t, ProcCol::Pid, ProcCol::Mem);
    set_column_shown(t, ProcCol::Handles, false);
    set_column_width(t, ProcCol::Cmd, 300.0);
    set_proc_sort(t, (ProcCol::Name, false));
    t.column_order.push("from_a_newer_version".into());
    let before = settings.process_table.clone();
    let restarted = crate::settings::Settings::from_json(&settings.to_json());
    assert_eq!(restarted.process_table, before);
    let saved: serde_json::Value = serde_json::from_str(&settings.to_json()).unwrap();
    assert_eq!(saved["process_table"]["sort_column"], "name");
    assert_eq!(saved["process_table"]["sort_direction"], "ascending");
    assert_eq!(saved["process_table"]["column_widths"]["command"], 300.0);

    let mut app = Shown::headless(restarted, disk_sample());
    let drawn = headings_drawn(&mut app);
    let mut expected: Vec<&str> = ALL_TITLES.iter().copied().filter(|t| *t != "Handles" && *t != "PID").collect();
    expected.insert(expected.iter().position(|t| *t == "Memory").unwrap() + 1, "PID");
    assert_eq!(drawn, expected);
    assert_eq!(proc_sort(&app.settings.process_table), (ProcCol::Name, false));
    let width = proc_layout(&app.settings.process_table).iter().find(|p| p.col == ProcCol::Cmd).unwrap().width;
    assert_eq!(width, 300.0);
}

#[test]
fn a_fresh_install_shows_all_columns_sorted_by_memory_largest_first() {
    for settings in [crate::settings::Settings::default(), crate::settings::Settings::from_json("{}")] {
        assert_eq!(proc_sort(&settings.process_table), (ProcCol::Mem, true));
        let layout = proc_layout(&settings.process_table);
        // Every standard column shows; the marked additions do not.
        assert!(layout.iter().all(|p| p.shown == !matches!(p.col, ProcCol::Publisher | ProcCol::Description)), "{layout:?}");
        let widths: Vec<f32> = layout.iter().map(|p| p.width).collect();
        assert_eq!(widths, PROC_COLUMNS.iter().map(|c| c.width).collect::<Vec<_>>(), "the default widths");
        let mut snap = disk_sample();
        snap.procs = vec![proc(1, "small.exe", "spata", 50.0, 1_000), proc(2, "big.exe", "spata", 1.0, 9_000), proc(3, "mid.exe", "spata", 9.0, 5_000)];
        let mut app = Shown::headless(settings, snap);
        assert_eq!(headings_drawn(&mut app), ALL_TITLES);
        let ctx = crate::test_ui::context(theme::Mode::Dark);
        let out = crate::test_ui::run(&ctx, (3000.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new()));
        let mut rows: Vec<(f32, String)> = text_spots(&out).into_iter().filter(|(t, _)| t.ends_with(".exe")).map(|(t, r)| (r.top(), t)).collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let names: Vec<&str> = rows.iter().map(|(_, t)| t.as_str()).filter(|t| ["small.exe", "big.exe", "mid.exe"].contains(t)).collect();
        assert_eq!(names, ["big.exe", "mid.exe", "small.exe"]);
    }
}

#[test]
fn a_column_hidden_by_default_shows_only_once_the_user_shows_it() {
    static TABLE: [ProcColumn; 3] = [
        column(ProcCol::Name, "name", "Name", 190.0),
        ProcColumn { col: ProcCol::Cmd, key: "command", title: "Command", width: 135.0, hidden: true },
        column(ProcCol::Pid, "pid", "PID", 50.0),
    ];
    let shown = |t: &crate::settings::ProcessTable| layout_of(&TABLE, t).iter().filter(|p| p.shown).map(|p| p.col).collect::<Vec<_>>();
    let mut t = crate::settings::ProcessTable::default();
    assert_eq!(shown(&t), [ProcCol::Name, ProcCol::Pid], "fresh");
    // A layout saved before the column existed: it arrives hidden, in its slot.
    t.column_order = vec!["pid".into(), "name".into()];
    assert_eq!(layout_of(&TABLE, &t).iter().map(|p| p.col).collect::<Vec<_>>(), [ProcCol::Pid, ProcCol::Name, ProcCol::Cmd]);
    assert_eq!(shown(&t), [ProcCol::Pid, ProcCol::Name]);
    set_column_shown_in(&TABLE, &mut t, ProcCol::Cmd, true);
    assert_eq!(shown(&t), [ProcCol::Pid, ProcCol::Name, ProcCol::Cmd]);
}

#[test]
fn dragging_a_header_moves_its_column_and_a_divider_saves_the_width() {
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let mut draw = |events| crate::test_ui::run(&ctx, (3000.0, 900.0), events, |ui| app.page_processes(ui, &mut Vec::new()));
    let spot = |out: &egui::FullOutput, title: &str| text_spots(out).into_iter().find(|(t, _)| is_heading(t, title)).unwrap().1;
    let out = draw(vec![]);
    let (from, onto) = (spot(&out, "Status").center(), spot(&out, "CPU").center());
    let press = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    draw(vec![egui::Event::PointerMoved(from), press(from, true)]);
    for step in 1..=10 {
        draw(vec![egui::Event::PointerMoved(from + (onto - from) * step as f32 / 10.0)]);
    }
    draw(vec![press(onto, false)]);
    draw(vec![]);
    let drawn = headings_drawn(&mut app);
    assert_eq!(&drawn[..5], ["Name", "PID", "User name", "CPU", "Status"], "{drawn:?}");

    // The Name column's divider sits halfway in the gap after its 190
    // points.
    let mut draw = |events| crate::test_ui::run(&ctx, (3000.0, 900.0), events, |ui| app.page_processes(ui, &mut Vec::new()));
    let out = draw(vec![]);
    let (name, pid) = (spot(&out, "Name"), spot(&out, "PID"));
    let divider = egui::pos2((name.left() + 190.0 + pid.left()) / 2.0, name.center().y);
    draw(vec![egui::Event::PointerMoved(divider), press(divider, true)]);
    for step in 1..=10 {
        draw(vec![egui::Event::PointerMoved(divider + vec2(6.0 * step as f32, 0.0))]);
    }
    draw(vec![press(divider + vec2(60.0, 0.0), false)]);
    draw(vec![]);
    let width = proc_layout(&app.settings.process_table).iter().find(|p| p.col == ProcCol::Name).unwrap().width;
    assert!((width - 250.0).abs() <= 2.0, "190 + 60: {width}");
}

#[test]
fn the_connections_column_counts_each_processs_connections_once_shown() {
    use crate::addons::connections::inventory::{assemble, Proto, Row, TcpState};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let listener = |pid, port: u16| Row { proto: Proto::Tcp, local: format!("0.0.0.0:{port}").parse().unwrap(), remote: None, state: Some(TcpState::Listening), pid };
    let rows = vec![listener(41, 135), listener(41, 445), listener(41, 5040), listener(42, 8080)];
    let reads = std::sync::Arc::new(AtomicUsize::new(0));
    let counter = reads.clone();
    let fake = crate::addons::connections::Connections::with_reader(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        assemble([Ok(rows.clone()), Ok(vec![]), Ok(vec![]), Ok(vec![])])
    });
    let mut snap = disk_sample();
    snap.procs = vec![proc(41, "many.exe", "spata", 1.0, 3_000), proc(42, "one.exe", "spata", 1.0, 2_000), proc(43, "none.exe", "spata", 1.0, 1_000)];
    let mut app = Shown::headless(crate::settings::Settings::default(), snap);
    app.addons = std::cell::RefCell::new(crate::addons::AddonHost::for_tests_with(vec![crate::addons::Entry::Addon(Box::new(fake))], &serde_json::json!({})).0);
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let draw = |app: &mut Shown| text_spots(&crate::test_ui::run(&ctx, (3200.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new())));
    // An addition: hidden until the user shows it, and nothing read meanwhile.
    let spots = draw(&mut app);
    assert!(!spots.iter().any(|(t, _)| t == "Connections"), "hidden by default");
    let cols = columns_with(&app.addons.borrow_mut().process_columns(), app.availability);
    let choices = column_choices_in(&cols, &app.settings.process_table);
    assert_eq!(choices.last().map(|c| (c.title, c.shown)), Some(("Connections", false)), "last in the chooser, unticked");
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert_eq!(reads.load(Ordering::SeqCst), 0);

    set_column_shown_in(&cols, &mut app.settings.process_table, ProcCol::Addon("connections"), true);
    let mut spots = Vec::new();
    crate::addons::until("the counts", || {
        spots = draw(&mut app);
        spots.iter().any(|(t, _)| t == "3")
    });
    let heading = spots.iter().find(|(t, _)| t == "Connections").expect("a Connections heading").1;
    let row_of = |name: &str| spots.iter().find(|(t, _)| t == name).unwrap().1.center().y;
    let in_column = |shown: &str, name: &str| {
        spots.iter().any(|(t, r)| t == shown && (r.center().y - row_of(name)).abs() < 4.0 && r.left() >= heading.left() - 8.0 && r.left() < heading.left() + 80.0)
    };
    assert!(in_column("3", "many.exe") && in_column("1", "one.exe") && in_column("0", "none.exe"), "{spots:?}");
}

// Windows only: signatures and version resources of an executable.
#[cfg(windows)]
#[test]
fn publisher_and_description_are_hidden_until_chosen_then_show_the_programs_signer_and_description() {
    // The test's own executable: build.rs gives it a description, and
    // nothing signs it.
    let me = std::env::current_exe().expect("own path").display().to_string();
    let mut snap = disk_sample();
    snap.procs = vec![ProcRow { exe: me, ..proc(77, "tests.exe", "spata", 1.0, 1_000) }];
    let mut app = Shown::headless(crate::settings::Settings::default(), snap);
    assert_eq!(headings_drawn(&mut app), ALL_TITLES, "hidden by default");
    let choices = column_choices(&app.settings.process_table);
    let of = |title| choices.iter().find(|c| c.title == title).map(|c| (c.shown, c.enabled));
    assert_eq!((of("Publisher"), of("Description")), (Some((false, true)), Some((false, true))), "unticked in the chooser");
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let draw = |app: &mut Shown| crate::test_ui::texts(&crate::test_ui::run(&ctx, (3600.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new())));
    assert!(!draw(&mut app).iter().any(|t| t == "Ultimate PC Manager"), "nothing read while hidden");

    set_column_shown(&mut app.settings.process_table, ProcCol::Publisher, true);
    set_column_shown(&mut app.settings.process_table, ProcCol::Description, true);
    let mut texts = Vec::new();
    crate::addons::until("the program file's details", || {
        texts = draw(&mut app);
        texts.iter().any(|t| t == "Ultimate PC Manager") && texts.iter().any(|t| t == "Not verified")
    });
    assert!(headings_drawn(&mut app).ends_with(&["Publisher".to_string(), "Description".to_string()]));
}

#[test]
fn with_connections_off_neither_its_column_nor_its_menu_item_shows() {
    let p = proc(42, "one.exe", "spata", 1.0, 2_000);
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    let links = |app: &mut Shown| {
        let extra = app.addons.borrow_mut().process_columns();
        let links: Vec<(&'static str, &'static str)> = extra.iter().map(|(id, c)| (*id, c.menu_item)).collect();
        process_links(&links, &p)
    };
    assert_eq!(links(&mut app), [("Go to connections", Action::ShowProcessIn { addon: "connections", pid: 42 })], "on: the item");
    // The user showed the column while it was on, then turned it off.
    let cols = columns_with(&app.addons.borrow_mut().process_columns(), app.availability);
    set_column_shown_in(&cols, &mut app.settings.process_table, ProcCol::Addon("connections"), true);
    app.addons.borrow_mut().set_enabled("connections", false);
    assert!(links(&mut app).is_empty(), "off: no item");
    let cols = columns_with(&app.addons.borrow_mut().process_columns(), app.availability);
    assert!(!column_choices_in(&cols, &app.settings.process_table).iter().any(|c| c.title == "Connections"), "nor a line in the chooser");
    let drawn = headings_drawn(&mut app);
    assert_eq!(drawn, ALL_TITLES, "nor a column");
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (3200.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new()));
    assert!(!crate::test_ui::texts(&out).iter().any(|t| t == "Connections"));
    assert!(app.settings.process_table.column_order.iter().any(|k| k == "connections"), "its saved slot is kept for when it is on again");
}

#[test]
fn the_csv_holds_the_shown_rows_in_the_visible_columns_in_their_order() {
    let mut saved = crate::settings::ProcessTable::default();
    for c in PROC_COLUMNS.iter().filter(|c| !matches!(c.col, ProcCol::Name | ProcCol::Pid | ProcCol::Cpu | ProcCol::User)) {
        set_column_shown(&mut saved, c.col, false);
    }
    set_column_shown(&mut saved, ProcCol::User, false);
    move_column(&mut saved, ProcCol::Pid, ProcCol::Name);
    let rows = vec![proc(9, "plain.exe", "SYSTEM", 0.0, 0), proc(7, "say \"hi\", world.exe", "spata", 12.5, 0)];
    let opts = ViewOptions { tree: false, sort: (ProcCol::Pid, false), ..Default::default() };
    let v = process_view::view(&rows, &opts, &Default::default());
    let csv = process_csv(v.processes(), &PROC_COLUMNS, &saved, &Totals::default(), false, &Figures::new(), &FileTexts::default());
    assert_eq!(csv, "PID,Name,CPU\n7,\"say \"\"hi\"\", world.exe\",12.5%\n9,plain.exe,0.0%\n");
}
