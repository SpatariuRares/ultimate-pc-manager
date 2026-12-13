//! The table, its headings and the load strip as drawn, the Process
//! View menu, exited and lit rows, and the tree's keys and groups.

use super::*;

#[test]
fn the_processes_band_counts_the_processes_and_names_the_busiest() {
    let band = ProcessesBand::of(&sample(), 4, "");
    assert_eq!((band.count, band.noun.as_str()), (4, "processes"));
    assert_eq!(band.shown, None);
    assert_eq!(band.most_cpu, Some(Busiest { pid: 16244, name: "Code.exe".into(), figure: "8.0% CPU".into() }), "the idle process is not a process");
    assert_eq!(band.most_memory, Some(Busiest { pid: 35308, name: "chrome.exe".into(), figure: format!("{} memory", fmt_bytes(6_000_000_000)) }));
    let filtered = ProcessesBand::of(&sample(), 1, "code");
    assert_eq!(filtered.shown.as_deref(), Some("1 shown for \u{201c}code\u{201d}"));
    assert_eq!(ProcessesBand::of(&sample()[..2], 1, "").noun, "process");
    assert_eq!(ProcessesBand::of(&[], 0, ""), ProcessesBand { count: 0, noun: "processes".into(), shown: None, most_cpu: None, most_memory: None });
}

#[test]
fn the_processes_page_draws_the_standard_columns_in_order() {
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (1800.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new()));
    let spots = text_spots(&out);
    let titles = [
        "Name", "PID", "Status", "User name", "CPU", "Memory", "Disk read", "Disk write", "Threads", "GPU", "Peak memory", "CPU time",
        "Page faults", "Handles", "Priority", "Architecture", "Command",
    ];
    let lefts: Vec<f32> = titles
        .iter()
        .map(|title| spots.iter().find(|(text, _)| is_heading(text, title)).unwrap_or_else(|| panic!("a {title} heading")).1.left())
        .collect();
    assert!(lefts.windows(2).all(|w| w[0] < w[1]), "left to right in the table's order: {lefts:?}");
    assert!(!spots.iter().any(|(text, _)| is_heading(text, "Disk")), "no combined Disk column");
}

#[test]
fn disk_read_and_disk_write_are_separate_sortable_columns() {
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let mut draw = |events| crate::test_ui::run(&ctx, (1800.0, 900.0), events, |ui| app.page_processes(ui, &mut Vec::new()));
    let order = |out: &egui::FullOutput| {
        let mut rows: Vec<(f32, String)> =
            text_spots(out).into_iter().filter(|(text, _)| text.starts_with("reads-") && text.ends_with(".exe")).map(|(text, r)| (r.top(), text)).collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        rows.into_iter().map(|(_, text)| text).collect::<Vec<_>>()
    };
    let mut click = |title: &str| {
        let at = text_spots(&draw(vec![])).into_iter().find(|(text, _)| is_heading(text, title)).expect("the heading").1.center();
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        draw(vec![egui::Event::PointerMoved(at), press(true)]);
        draw(vec![press(false)]);
        order(&draw(vec![]))
    };
    assert_eq!(click("Disk write"), ["reads-least.exe", "reads-some.exe", "reads-most.exe"], "most written first");
    assert_eq!(click("Disk read"), ["reads-most.exe", "reads-some.exe", "reads-least.exe"], "most read first");
    assert_eq!(click("Disk read"), ["reads-least.exe", "reads-some.exe", "reads-most.exe"], "a second click turns it round");
}

#[test]
fn process_facts_are_shown_in_the_documented_units() {
    let mut snap = disk_sample();
    snap.procs = vec![ProcRow {
        disk_read: 512.0,
        disk_write: 2048.0,
        threads: 37,
        handles: 1204,
        peak_mem: 300 * 1_048_576,
        page_faults: 98765,
        cpu_time: std::time::Duration::from_millis(321_010),
        priority: "Above normal",
        arch: "x64",
        ..proc(21, "busy.exe", "spata", 2.0, 1_000_000)
    }, ProcRow {
        cpu_time: std::time::Duration::from_secs(3),
        ..proc(22, "quiet.exe", "spata", 0.0, 1_000_000)
    }];
    let mut app = Shown::headless(crate::settings::Settings::default(), snap);
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (1800.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new()));
    let texts = crate::test_ui::texts(&out);
    for shown in ["512 B/s", "2 KB/s", "37", "1204", "300.0 MB", "98765", "5:21.01", "0:00:03", "Above normal", "x64"] {
        assert!(texts.iter().any(|t| t == shown), "{shown} in {texts:?}");
    }
}

#[test]
fn the_processes_header_shows_process_view_the_filter_hint_and_refresh() {
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    let texts = processes_texts(&mut app);
    for shown in ["Processes", "Process View", "Filter by name, user, or PID", "Refresh"] {
        assert!(texts.iter().any(|t| t == shown), "{shown} in {texts:?}");
    }
    assert!(!texts.iter().any(|t| t.contains("Run new task")), "Run new task lives under File: {texts:?}");
}

#[test]
fn a_filter_that_hides_every_row_asks_to_clear_the_search_box() {
    const CLEAR: &str = "Clear the search box to restore all process rows.";
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    app.page.search = "no-such-process".into();
    assert!(processes_texts(&mut app).iter().any(|t| t == CLEAR));
    app.page.search = "reads-most".into();
    let texts = processes_texts(&mut app);
    assert!(texts.iter().any(|t| t == "reads-most.exe"), "the filter keeps its match");
    assert!(!texts.iter().any(|t| t == CLEAR), "a row is shown: no message");
    app.page.search.clear();
    app.snap.procs.clear();
    assert!(!processes_texts(&mut app).iter().any(|t| t == CLEAR), "no filter, no rows: nothing to clear");
}

#[test]
fn the_load_strip_counts_the_processes_and_shows_each_part_in_its_colour() {
    for mode in [theme::Mode::Dark, theme::Mode::Light] {
        let t = Theme::of(mode);
        let mut app = Shown::headless(crate::settings::Settings::default(), loaded());
        let out = page_frame(&crate::test_ui::context(mode), &mut app, vec![], &mut Vec::new());
        let texts = crate::test_ui::texts(&out);
        for shown in ["Running now", "4", "processes", "Processor", "Memory", "Disk", "4.0 GB of 16.0 GB", "read 1.0 MB/s \u{b7} write 2.0 MB/s", "Busiest now"] {
            assert!(texts.iter().any(|x| x == shown), "{shown} in {texts:?}, {mode:?}");
        }
        assert_eq!(colours_of(&out, "43%"), [t.cpu_ink], "{mode:?}");
        assert_eq!(colours_of(&out, "25%"), [t.memory_ink], "{mode:?}");
        assert_eq!(colours_of(&out, "3.0 MB/s"), [t.disk_ink], "{mode:?}");
        assert!(!texts.iter().any(|x| x.ends_with("processes are running")), "the old band is gone: {texts:?}");
    }
}

#[test]
fn the_busiest_processes_are_links_that_go_to_them() {
    let mut app = Shown::headless(crate::settings::Settings::default(), loaded());
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let out = page_frame(&ctx, &mut app, vec![], &mut Vec::new());
    let texts = crate::test_ui::texts(&out);
    assert!(texts.iter().any(|x| x == "8.0% CPU"), "{texts:?}");
    assert!(texts.iter().any(|x| x == "5.6 GB memory"), "{texts:?}");
    assert!(texts.iter().any(|x| x == "5.6 GB"), "the table's memory in GB past 1 GB, as on Summary: {texts:?}");
    // The strip's "Code.exe" sits above the table's.
    let at = all_text_spots(&out).into_iter().filter(|(x, _)| x == "Code.exe").map(|(_, r)| r).min_by(|a, b| a.top().total_cmp(&b.top())).expect("Code.exe").center();
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    let mut actions = Vec::new();
    page_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(at), press(true)], &mut actions);
    page_frame(&ctx, &mut app, vec![press(false)], &mut actions);
    assert!(actions.contains(&Action::GoToProcess(16244)), "{actions:?}");
}

#[test]
fn a_process_shows_its_icon_before_its_name_and_one_without_keeps_the_room() {
    let mut snap = loaded();
    for p in snap.procs.iter_mut() {
        match p.pid {
            16244 => p.exe = "C:\\Code\\Code.exe".into(),
            8944 => p.exe = "C:\\Windows\\explorer.exe".into(),
            _ => {}
        }
    }
    let mut app = Shown::headless(crate::settings::Settings::default(), snap);
    app.page.icons = crate::process_icons::ProcessIcons::known(vec![
        ("C:\\Code\\Code.exe", Some(egui::ColorImage::filled([32, 32], egui::Color32::RED))),
        ("C:\\Windows\\explorer.exe", None),
    ]);
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    // The first frame asks for the textures, the second draws them.
    page_frame(&ctx, &mut app, vec![], &mut Vec::new());
    let out = page_frame(&ctx, &mut app, vec![], &mut Vec::new());
    let spots = text_spots(&out);
    let at = |name: &str| spots.iter().find(|(t, _)| t == name).map(|(_, r)| *r).unwrap_or_else(|| panic!("{name} drawn"));
    let icons: Vec<egui::Rect> = crate::test_ui::flat_shapes(&out)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Mesh(m) if m.texture_id != egui::TextureId::default() => Some(m.calc_bounds()),
            _ => None,
        })
        .collect();
    let (code, explorer) = (at("Code.exe"), at("explorer.exe"));
    // The images on a name's line, before it (the page's own glyphs
    // sit elsewhere).
    let before = |name: egui::Rect| icons.iter().filter(|r| (r.center().y - name.center().y).abs() < 4.0 && r.right() <= name.left() + 1.0).copied().collect::<Vec<_>>();
    let icon = match before(code)[..] {
        [icon] => icon,
        ref other => panic!("one icon before Code.exe: {other:?}"),
    };
    assert_eq!(icon.size(), vec2(16.0, 16.0));
    assert!(code.left() - icon.right() < 12.0, "just before the name: {icon:?} {code:?}");
    assert!(before(explorer).is_empty(), "explorer.exe has no icon");
    assert!((code.left() - explorer.left()).abs() < 0.5, "a name without an icon keeps the room: {code:?} {explorer:?}");
}

#[test]
fn the_table_takes_the_details_room_while_no_process_is_picked() {
    let many: Vec<ProcRow> = (1..=60).map(|i| proc(1000 + i, &format!("worker-{i:02}.exe"), "spata", 0.0, 1_000_000)).collect();
    let snap = crate::sampler::Snapshot { procs: many, mem_total: 16 * 1_073_741_824, ..Default::default() };
    let rows_drawn = |app: &mut Shown| {
        let ctx = crate::test_ui::context(theme::Mode::Dark);
        let out = page_frame(&ctx, app, vec![], &mut Vec::new());
        text_spots(&out).iter().filter(|(t, _)| t.starts_with("worker-")).count()
    };
    let mut app = Shown::headless(crate::settings::Settings::default(), snap);
    let free = rows_drawn(&mut app);
    app.page.selected = Selection::only(1001);
    let picked = rows_drawn(&mut app);
    assert!(free >= picked + 6, "about 240 px more of table, {free} rows against {picked} with a process picked");
}

#[test]
fn a_filter_says_how_many_rows_it_shows_in_the_strip() {
    let mut app = Shown::headless(crate::settings::Settings::default(), loaded());
    app.page.search = "code".into();
    let texts = processes_texts(&mut app);
    assert!(texts.iter().any(|x| x == "1 shown for \u{201c}code\u{201d}"), "{texts:?}");
}

#[test]
fn the_column_totals_take_their_part_colour() {
    for mode in [theme::Mode::Dark, theme::Mode::Light] {
        let t = Theme::of(mode);
        let mut app = Shown::headless(crate::settings::Settings::default(), loaded());
        let out = page_frame(&crate::test_ui::context(mode), &mut app, vec![], &mut Vec::new());
        assert_eq!(colours_of(&out, "43% CPU"), [t.cpu_ink], "{mode:?}");
        assert_eq!(colours_of(&out, "25% Memory"), [t.memory_ink], "{mode:?}");
        assert_eq!(colours_of(&out, "1.0 MB/s Disk read"), [t.disk_ink], "{mode:?}");
    }
}

#[test]
fn the_gpu_column_shows_each_processs_engine_percent() {
    let mut app = Shown::headless(crate::settings::Settings::default(), gpu_sample());
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (1800.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new()));
    let spots = text_spots(&out);
    let gpu = spots.iter().find(|(text, _)| is_heading(text, "GPU")).expect("a GPU heading").1;
    let in_gpu_column = |shown: &str| spots.iter().any(|(text, r)| text == shown && r.left() >= gpu.left() - 8.0 && r.left() < gpu.left() + 60.0);
    assert!(in_gpu_column("12.5%"), "the summed engines of gpu-some.exe");
    assert!(in_gpu_column("47.0%"));
    assert!(in_gpu_column("0.0%"), "a process without GPU engines shows 0.0%");
}

#[test]
fn sorting_by_gpu_puts_the_busiest_first_then_turns_round() {
    let mut app = Shown::headless(crate::settings::Settings::default(), gpu_sample());
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let mut draw = |events| crate::test_ui::run(&ctx, (1800.0, 900.0), events, |ui| app.page_processes(ui, &mut Vec::new()));
    let order = |out: &egui::FullOutput| {
        let mut rows: Vec<(f32, String)> =
            text_spots(out).into_iter().filter(|(text, _)| text.starts_with("gpu-") && text.ends_with(".exe")).map(|(text, r)| (r.top(), text)).collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        rows.into_iter().map(|(_, text)| text).collect::<Vec<_>>()
    };
    let mut click = |title: &str| {
        let at = text_spots(&draw(vec![])).into_iter().find(|(text, _)| is_heading(text, title)).expect("the heading").1.center();
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        draw(vec![egui::Event::PointerMoved(at), press(true)]);
        draw(vec![press(false)]);
        order(&draw(vec![]))
    };
    assert_eq!(click("GPU"), ["gpu-most.exe", "gpu-some.exe", "gpu-none.exe"], "busiest first");
    assert_eq!(click("GPU"), ["gpu-none.exe", "gpu-some.exe", "gpu-most.exe"], "a second click turns it round");
    assert_eq!(click("CPU"), ["gpu-none.exe", "gpu-most.exe", "gpu-some.exe"], "CPU still sorts by CPU");
}

#[test]
fn the_processes_table_scrolls_sideways_when_the_columns_do_not_fit() {
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let mut draw = |events| crate::test_ui::run(&ctx, (800.0, 900.0), events, |ui| app.page_processes(ui, &mut Vec::new()));
    let command = |out: &egui::FullOutput| text_spots(out).into_iter().find(|(text, _)| text == "Command").map(|(_, r)| r);
    assert_eq!(command(&draw(vec![])), None, "Command is off to the right");
    let over_table = egui::pos2(400.0, 400.0);
    let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(-2000.0, 0.0), modifiers: Default::default() };
    draw(vec![egui::Event::PointerMoved(over_table), wheel]);
    let mut seen = None;
    for _ in 0..30 {
        seen = command(&draw(vec![]));
    }
    let seen = seen.expect("scrolling sideways brings Command into view");
    assert!(seen.right() <= 800.0, "{seen:?}");
}

#[test]
fn expand_all_and_collapse_all_are_greyed_while_the_tree_is_off() {
    let mut app = Shown::headless(crate::settings::Settings::default(), tree_sample());
    for tree in [true, false] {
        app.settings.process_tree = tree;
        let items: Vec<(&str, Option<bool>, bool)> = process_view_items(&app.settings)
            .into_iter()
            .filter_map(|i| match i {
                parts::DropItem::Item { label, checked, enabled, .. } => Some((label, checked, enabled)),
                parts::DropItem::Separator => None,
            })
            .collect();
        assert_eq!(
            items,
            [
                ("Process tree", Some(tree), true),
                ("Smooth CPU readings", Some(false), true),
                ("Show exited processes", Some(true), true),
                ("Expand all", None, tree),
                ("Collapse all", None, tree)
            ]
        );
    }
}

#[test]
fn process_view_lists_show_exited_processes_ticked_as_saved() {
    let mut settings = crate::settings::Settings::default();
    settings.show_exited = false;
    let mut app = Shown::headless(settings, tree_sample());
    let ticked = |app: &Shown| {
        process_view_items(&app.settings).into_iter().find_map(|i| match i {
            parts::DropItem::Item { id: ProcView::ShowExited, label, checked, .. } => Some((label, checked)),
            _ => None,
        })
    };
    assert_eq!(ticked(&app), Some(("Show exited processes", Some(false))));
    app.settings.show_exited = true;
    assert_eq!(ticked(&app), Some(("Show exited processes", Some(true))));
}

#[test]
fn the_strip_leaves_out_memory_when_the_system_gives_no_total() {
    let mut app = Shown::headless(crate::settings::Settings::default(), crate::sampler::Snapshot::default());
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (1800.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new()));
    let texts = crate::test_ui::texts(&out);
    assert!(texts.iter().any(|t| t == "Processor"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Memory"), "no total, no Memory figure: {texts:?}");
}

#[test]
fn an_exited_process_reads_exited_on_a_neutral_tint_with_its_gpu_left_out() {
    let mut app = Shown::headless(crate::settings::Settings::default(), tree_sample());
    let t0 = std::time::Instant::now();
    app.page.view.track(&app.snap.procs, t0, true);
    app.snap.procs.retain(|p| p.pid != 200);
    app.page.view.track(&app.snap.procs, t0 + std::time::Duration::from_secs(1), true);
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (1800.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new()));
    let texts = crate::test_ui::texts(&out);
    assert!(texts.iter().any(|t| t == "svchost.exe") && texts.iter().any(|t| t == "Background processes (1)"), "kept in its group: {texts:?}");
    assert!(texts.iter().any(|t| t == "Exited"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Unavailable"), "a GPU figure the system does not give is left out: {texts:?}");
    for word in [concat!("Termin", "ated"), "Not responding", "Suspended"] {
        assert!(!texts.iter().any(|t| t == word), "{word} in {texts:?}");
    }
    let t = Theme::of(theme::Mode::Dark);
    let colours = crate::test_ui::colours(&out);
    assert!(colours.contains(&t.neutral_note), "the exited row is tinted");
    assert!(!colours.contains(&t.alert_note), "ending is not a problem: no red tint");
}

#[test]
fn a_row_whose_figures_changed_lights_its_cpu_cell_green() {
    let lit = parts::lit_fill(&Theme::of(theme::Mode::Dark));
    let out = page_after_a_change(crate::settings::Settings::default());
    assert!(crate::test_ui::colours(&out).contains(&lit), "Highlight Process Updates starts on");
}

#[test]
fn turning_highlight_process_updates_off_stops_the_lit_rows() {
    let lit = parts::lit_fill(&Theme::of(theme::Mode::Dark));
    let mut settings = crate::settings::Settings::default();
    settings.highlight_updates = false;
    let out = page_after_a_change(settings);
    assert!(!crate::test_ui::colours(&out).contains(&lit));
    assert!(crate::test_ui::texts(&out).iter().any(|t| t == "40.0%"), "the figure itself still shows");
}

#[test]
fn resource_values_percents_shows_memory_disk_and_peak_memory_as_shares() {
    let mut sample = tree_sample();
    sample.procs[2].peak_mem = 4_000_000_000;
    sample.procs[2].disk_read = 30.0;
    sample.disk_read_bps = 120.0;
    let draw = |percents| {
        let mut settings = crate::settings::Settings::default();
        settings.process_percents = percents;
        set_column_shown_in(&columns_with(&[], Availability::everything()), &mut settings.process_table, ProcCol::PeakMem, true);
        let mut app = Shown::headless(settings, sample.clone());
        let ctx = crate::test_ui::context(theme::Mode::Dark);
        crate::test_ui::texts(&crate::test_ui::run(&ctx, (2400.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new())))
    };
    let texts = draw(true);
    // svchost.exe: 100 MB of 16 GB, 4 GB peak, a quarter of the reads.
    for share in ["0.6%", "25.0%"] {
        assert!(texts.iter().any(|t| t == share), "{share} in {texts:?}");
    }
    assert!(!texts.iter().any(|t| t == "95.4 MB" || t == "100.0 MB"), "no values: {texts:?}");
    let texts = draw(false);
    assert!(!texts.iter().any(|t| t == "25.0%"), "Values: {texts:?}");
}

#[test]
fn right_and_left_open_and_close_the_selected_tree_row() {
    let mut app = Shown::headless(crate::settings::Settings::default(), tree_sample());
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    // Nothing selected yet: the details pane would show the handles.
    let texts = crate::test_ui::texts(&crate::test_ui::run(&ctx, (1800.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new())));
    assert!(texts.iter().any(|t| t == "Apps (2)") && texts.iter().any(|t| t == "Background processes (1)"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "steamwebhelper.exe"), "the child starts closed");
    assert!(!texts.iter().any(|t| t == "4321"), "a parent leaves Handles empty");
    app.page.selected = Selection::only(100);
    let mut draw = |events| crate::test_ui::texts(&crate::test_ui::run(&ctx, (1800.0, 900.0), events, |ui| app.page_processes(ui, &mut Vec::new())));
    draw(vec![key(egui::Key::ArrowRight)]);
    assert!(draw(vec![]).iter().any(|t| t == "steamwebhelper.exe"), "Right opens the row");
    draw(vec![key(egui::Key::ArrowLeft)]);
    assert!(!draw(vec![]).iter().any(|t| t == "steamwebhelper.exe"), "Left closes it");
}

#[test]
fn double_clicking_a_group_header_folds_and_unfolds_it() {
    let mut app = Shown::headless(crate::settings::Settings::default(), tree_sample());
    // What the page asked for: a header's double-click inspects nothing.
    let mut actions = Vec::new();
    // A fresh context for each double-click: egui's clicks share one
    // instant here, so a second pair would count as a triple click.
    let mut double_click = || {
        let ctx = crate::test_ui::context(theme::Mode::Dark);
        let mut draw = |events| crate::test_ui::run(&ctx, (1800.0, 900.0), events, |ui| app.page_processes(ui, &mut actions));
        let header = text_spots(&draw(vec![])).into_iter().find(|(t, _)| t == "Background processes (1)").expect("the header").1.center();
        let press = |pressed| egui::Event::PointerButton { pos: header, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        draw(vec![egui::Event::PointerMoved(header), press(true)]);
        draw(vec![press(false)]);
        draw(vec![press(true)]);
        draw(vec![press(false)]);
        // The table's rows, not the strip's busiest names.
        text_spots(&draw(vec![])).into_iter().map(|(t, _)| t).collect::<Vec<_>>()
    };
    let folded = double_click();
    assert!(!folded.iter().any(|t| t == "svchost.exe"), "{folded:?}");
    assert!(folded.iter().any(|t| t == "Background processes (1)"), "the header stays");
    assert!(double_click().iter().any(|t| t == "svchost.exe"), "a second double-click unfolds it");
    assert!(actions.is_empty(), "a group header's double-click opens no Inspector: {actions:?}");
}

#[test]
fn a_click_on_a_group_arrow_folds_and_unfolds_it() {
    let mut app = Shown::headless(crate::settings::Settings::default(), tree_sample());
    let mut actions = Vec::new();
    // A fresh context for each click, as for the double-click above.
    let mut click_arrow = || {
        let ctx = crate::test_ui::context(theme::Mode::Dark);
        let mut draw = |events| crate::test_ui::run(&ctx, (1800.0, 900.0), events, |ui| app.page_processes(ui, &mut actions));
        let title = text_spots(&draw(vec![])).into_iter().find(|(t, _)| t == "Background processes (1)").expect("the header").1;
        // The arrow sits left of the title, an item gap (8 px) away.
        let arrow = egui::pos2(title.left() - 8.0 - parts::CHEVRON_WIDTH / 2.0, title.center().y);
        let press = |pressed| egui::Event::PointerButton { pos: arrow, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        draw(vec![egui::Event::PointerMoved(arrow), press(true)]);
        draw(vec![press(false)]);
        // The table's rows, not the strip's busiest names.
        text_spots(&draw(vec![])).into_iter().map(|(t, _)| t).collect::<Vec<_>>()
    };
    let folded = click_arrow();
    assert!(!folded.iter().any(|t| t == "svchost.exe"), "one click on the arrow folds: {folded:?}");
    assert!(click_arrow().iter().any(|t| t == "svchost.exe"), "a second click unfolds it");
    assert!(actions.is_empty(), "{actions:?}");
}
