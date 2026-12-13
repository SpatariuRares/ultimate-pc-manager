//! The window's frame in the active language: the sidebar, menus, status line
//! and Run new task.

use super::*;

/// One frame of the whole window at the default size: the menu bar,
/// the sidebar, the status line and the page, with accessible names on.
fn shell_frame(ctx: &egui::Context, app: &mut TaskApp, events: Vec<egui::Event>) -> egui::FullOutput {
    ctx.enable_accesskit();
    let screen = egui::Rect::from_min_size(Pos2::ZERO, vec2(1335.0, 812.0));
    let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
    let mut actions = Vec::new();
    let out = ctx.run(input, |ctx| {
        app.menu_bar(ctx, &mut actions);
        app.nav_panel(ctx);
        app.status_bar(ctx, &mut actions);
        egui::CentralPanel::default().show(ctx, |ui| app.draw_page(ui, &mut actions));
        app.dialogs(ctx, &mut actions);
    });
    for a in actions {
        app.run_action(ctx, a);
    }
    out
}

/// The accessible names of a frame's widgets.
fn spoken(out: &egui::FullOutput) -> Vec<String> {
    out.platform_output.accesskit_update.iter().flat_map(|u| u.nodes.iter()).filter_map(|(_, n)| n.label().map(str::to_string)).collect()
}

/// Clicks the text `word` of the whole window.
fn click_shell(ctx: &egui::Context, app: &mut TaskApp, word: &str) -> egui::FullOutput {
    let at = crate::core_page::testing::place(&shell_frame(ctx, app, vec![]), word);
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    shell_frame(ctx, app, vec![egui::Event::PointerMoved(at), press(true)]);
    shell_frame(ctx, app, vec![press(false)])
}

#[test]
fn the_sidebar_menus_and_status_line_speak_the_active_language() {
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut italian = Settings::default();
    italian.language = "it".into();
    let mut app = TaskApp::headless(italian, Snapshot::default());
    let out = shell_frame(&ctx, &mut app, vec![]);
    let words = crate::test_ui::texts(&out);
    let names = spoken(&out);
    crate::i18n::apply_choice("");
    for it in ["Riepilogo", "Prestazioni", "Processi", "Servizi", "Impostazioni", "Visualizza", "Guida"] {
        assert!(words.iter().any(|w| w == it), "{it} is drawn: {words:?}");
    }
    assert!(words.iter().any(|w| w.starts_with("Avvio in corso")), "the status line: {words:?}");
    for en in ["Performance", "Services", "View", "Help"] {
        assert!(!words.iter().any(|w| w == en), "{en} is not drawn: {words:?}");
    }
    for it in ["Riepilogo", "Impostazioni", "Aggiorna"] {
        assert!(names.iter().any(|n| n == it), "{it} is the accessible name of what shows it: {names:?}");
    }
    assert!(!names.iter().any(|n| n.trim() == "Refresh" || n == "Settings"), "{names:?}");
}

#[test]
fn long_italian_names_stay_inside_the_sidebar_at_the_default_size() {
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut italian = Settings::default();
    italian.language = "it".into();
    let mut app = TaskApp::headless(italian, Snapshot::default());
    let out = shell_frame(&ctx, &mut app, vec![]);
    crate::i18n::apply_choice("");
    let right_edge = |word: &str| {
        crate::test_ui::flat_shapes(&out)
            .iter()
            .find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text() == word => Some(t.pos.x + t.galley.rect.right()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{word} is drawn"))
    };
    for word in ["Impostazioni", "Componenti aggiuntivi", "Info di sistema", "Cronologia app"] {
        assert!(right_edge(word) <= 210.0 - 14.0, "{word} ends at {}", right_edge(word));
    }
}

#[test]
fn the_update_speed_menu_names_each_speed_not_its_key() {
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
    click_shell(&ctx, &mut app, "View");
    let at = crate::core_page::testing::place(&shell_frame(&ctx, &mut app, vec![]), "Update speed");
    shell_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(at)]);
    let words = crate::test_ui::texts(&shell_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(at)]));
    assert!(words.iter().any(|w| w.ends_with("Normal — 1/sec")), "{words:?}");
    assert!(!words.iter().any(|w| w.contains(concat!("settings.general", ".speeds"))),"{words:?}");
}

#[test]
fn the_run_new_task_dialog_speaks_the_active_language() {
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut italian = Settings::default();
    italian.language = "it".into();
    let mut app = TaskApp::headless(italian, Snapshot::default());
    app.run_dialog = Some(String::new());
    shell_frame(&ctx, &mut app, vec![]); // a window is sized on its first frame
    let words = crate::test_ui::texts(&shell_frame(&ctx, &mut app, vec![]));
    crate::i18n::apply_choice("");
    assert!(words.iter().any(|w| w == "Esegui nuova attività"), "{words:?}");
    assert!(words.iter().any(|w| w == "Annulla"), "{words:?}");
    assert!(!words.iter().any(|w| w == "Cancel" || w == "Run new task"), "{words:?}");
}

#[test]
fn the_status_line_and_its_notifications_speak_the_active_language() {
    let ctx = egui::Context::default();
    let mut app = app_with_three_processes();
    crate::i18n::apply_choice("it");
    let parts = status_parts(true, ProviderState::Healthy, 1, "10.0.0.1", 3).join(" · ");
    app.run_action(&ctx, Action::Suspend(vec![B]));
    let one = said(&app);
    app.run_action(&ctx, Action::Suspend(vec![A, B, C]));
    let many = said(&app);
    app.run_action(&ctx, Action::Copy("x".into()));
    let copied = said(&app);
    crate::i18n::apply_choice("");
    assert_eq!(parts, "Aggiornamenti in pausa · 1 processo · IP 10.0.0.1 · Generazione 3");
    assert_eq!(one.as_deref(), Some("Sospeso beta.exe"));
    assert_eq!(many.as_deref(), Some("Sospesi 3 processi"));
    assert_eq!(copied.as_deref(), Some("Copiato \"x\""));
}

#[test]
fn one_process_is_counted_in_the_singular() {
    assert_eq!(status_parts(false, ProviderState::Healthy, 1, "ip", 2)[1], "1 process");
    let ctx = egui::Context::default();
    let mut app = app_with_three_processes();
    app.run_action(&ctx, Action::EndMany { pids: vec![A], force: false, tree: false });
    assert_eq!(said(&app).as_deref(), Some("Ended 1 process"));
}
