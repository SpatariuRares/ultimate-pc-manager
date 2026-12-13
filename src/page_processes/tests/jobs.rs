//! The table's toolbar and the page through its interface: samples,
//! questions, memory dumps and Explorer restarts.

use super::*;

#[test]
fn pause_and_resume_in_the_table_toolbar_set_the_apps_update_speed() {
    let paused = crate::settings::SPEEDS.iter().position(|s| s.1 == 0).expect("a Paused speed");
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    assert!(processes_texts(&mut app).iter().any(|t| t == "Update speed"), "the speed sits by Pause");
    assert_eq!(click_text(&mut app, "Pause"), [Action::UpdateSpeed(paused)]);
    app.settings.speed = paused;
    assert_eq!(click_text(&mut app, "Resume"), [Action::UpdateSpeed(crate::settings::Settings::default().speed)], "paused, the button resumes");
}

#[test]
fn export_to_csv_sends_the_shown_rows_and_columns() {
    let mut app = Shown::headless(crate::settings::Settings::default(), disk_sample());
    set_column_shown(&mut app.settings.process_table, ProcCol::Status, false);
    let actions = click_text(&mut app, "Export to CSV");
    let [Action::ExportCsv { file_name, text }] = actions.as_slice() else { panic!("one export: {actions:?}") };
    assert_eq!(*file_name, "processes.csv");
    let mut lines = text.lines();
    assert!(lines.next().is_some_and(|h| h.starts_with("Name,PID,User name,CPU,")), "Status is hidden: {text}");
    assert_eq!(lines.filter(|l| l.contains("reads-")).count(), 3, "every shown process: {text}");
}

#[test]
fn a_selected_service_row_shows_its_service_fields_and_ends_nothing() {
    let mut snap = disk_sample();
    let info = crate::sampler::ServiceInfo { name: "Winmgmt".into(), display_name: "Windows Management Instrumentation".into(), host: "reads-most.exe (12)".into(), ..Default::default() };
    snap.services = std::sync::Arc::new([(12, vec![info])].into_iter().collect());
    let mut app = Shown::headless(crate::settings::Settings::default(), snap);
    app.page.view.expanded.insert(12);
    click_text(&mut app, "Service: Winmgmt (Windows Management Instrumentation)");
    let texts = processes_texts(&mut app);
    assert!(texts.iter().any(|t| t == "Service name") && texts.iter().any(|t| t == "Winmgmt"), "{texts:?}");
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    processes_frame_into(&ctx, &mut app, vec![key(egui::Key::Delete)], &mut Vec::new());
    assert_eq!(app.page.confirm_end, None, "Delete on a service does not end its host");
}

// ---- The page through the interface: samples, windows, jobs ----

#[test]
fn a_process_that_ended_between_two_samples_is_kept_in_the_table_as_exited() {
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let mut shown = Shown::headless(Settings::default(), crate::sampler::Snapshot::default());
    shown.sample(crate::sampler::Snapshot { procs: vec![proc(21, "gone.exe", "spata", 0.0, 1), proc(22, "stays.exe", "spata", 0.0, 1)], ..Default::default() });
    shown.sample(crate::sampler::Snapshot { procs: vec![proc(22, "stays.exe", "spata", 0.0, 1)], ..Default::default() });
    let texts = crate::test_ui::texts(&crate::test_ui::run(&ctx, (1800.0, 900.0), vec![], |ui| shown.page_processes(ui, &mut Vec::new())));
    assert!(texts.iter().any(|t| t == "gone.exe"), "kept a moment, tinted: {texts:?}");
    assert!(texts.iter().any(|t| t == "Exited"), "{texts:?}");
}

#[test]
fn the_page_asks_before_ending_after_it_was_hidden_and_shown_again() {
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let mut shown = Shown::headless(Settings::default(), disk_sample());
    click_row(&ctx, &mut shown, "reads-most.exe", egui::Modifiers::NONE, 1.0);
    // Hidden: no frame of the page is drawn, samples keep arriving.
    shown.sample(disk_sample());
    shown.sample(disk_sample());
    processes_frame(&ctx, &mut shown, vec![key(egui::Key::Delete)], egui::Modifiers::NONE, 5.0);
    let (texts, _) = shown.windows_frame(&ctx);
    let (texts_next, _) = shown.windows_frame(&ctx);
    assert!(texts.iter().chain(&texts_next).any(|t| t == "End reads-most.exe?"), "the selection is kept: {texts:?}");
}

#[test]
fn a_dump_that_is_written_asks_to_show_it_and_one_that_fails_queues_its_message() {
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let mut shown = Shown::headless(Settings::default(), disk_sample());
    let path = std::path::PathBuf::from(r"C:\Temp\Code-4242.dmp");
    let (tx, rx) = std::sync::mpsc::channel();
    shown.page.watch_dump(rx);
    let (texts, actions) = shown.windows_frame(&ctx);
    assert!(!texts.iter().any(|t| t == tr(DUMP_QUESTION)) && actions.is_empty(), "nothing yet: {texts:?}");
    tx.send(Ok(path)).unwrap();
    shown.windows_frame(&ctx);
    let (texts, _) = shown.windows_frame(&ctx);
    assert!(texts.iter().any(|t| t == tr(DUMP_QUESTION)), "{texts:?}");
    let (tx, rx) = std::sync::mpsc::channel();
    shown.page.watch_dump(rx);
    tx.send(Err("Windows could not write the memory dump file.".into())).unwrap();
    let (_, actions) = shown.windows_frame(&ctx);
    assert_eq!(actions, [Action::Say("Windows could not write the memory dump file.".into())]);
}

#[test]
fn a_restart_of_explorer_that_ends_says_so_and_asks_for_a_refresh() {
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let mut shown = Shown::headless(Settings::default(), disk_sample());
    let (tx, rx) = std::sync::mpsc::channel();
    shown.page.watch_restart(rx);
    tx.send(Ok(())).unwrap();
    let (_, actions) = shown.windows_frame(&ctx);
    assert_eq!(actions, [Action::Say("Restarted Windows Explorer".into()), Action::Refresh]);
}

#[test]
fn the_refresh_button_of_the_header_queues_a_refresh() {
    let mut shown = Shown::headless(Settings::default(), disk_sample());
    let actions = click_text(&mut shown, "      Refresh");
    assert!(actions.contains(&Action::Refresh), "{actions:?}");
}
