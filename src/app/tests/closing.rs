//! Closing the window: the close-button setting (quit or minimize), File ›
//! Exit, and the unsaved-work question asked before quitting.

use super::*;
use crate::settings::CloseButton;

/// Unsaved work, as a Flight Recorder recording holds it.
struct Notebook;

impl crate::addons::Addon for Notebook {
    fn id(&self) -> &'static str {
        "notebook"
    }
    fn name(&self) -> &'static str {
        "Notebook"
    }
    fn description(&self) -> &'static str {
        "Keeps notes."
    }
    fn requirements(&self) -> crate::addons::Requirements {
        Default::default()
    }
    fn consumption(&self) -> crate::addons::Consumption {
        crate::addons::Consumption {
            cpu: crate::addons::Declared::NONE,
            network: crate::addons::Declared::NONE,
            disk: crate::addons::Declared::NONE,
            when: "Never",
        }
    }
    fn tier(&self) -> crate::addons::Tier {
        crate::addons::Tier::Free
    }
    fn ui(&mut self, _: &mut egui::Ui, _: &mut PageContext) {}
    fn offers(&mut self, asked: crate::addons::Asked) -> Option<crate::addons::Capability<'_>> {
        match asked {
            crate::addons::Asked::UnsavedWork => Some(crate::addons::Capability::UnsavedWork(self)),
            _ => None,
        }
    }
}

impl crate::addons::UnsavedWork for Notebook {
    fn unsaved_work(&self) -> Option<&'static str> {
        Some("The notes are not saved.")
    }
    fn save_work(&mut self) -> bool {
        false
    }
}

/// An app with the close button set to `close_button`, holding unsaved
/// work when `unsaved`.
fn app_with(close_button: CloseButton, unsaved: bool) -> TaskApp {
    let mut settings = Settings::default();
    settings.close_button = close_button;
    let mut app = TaskApp::headless(settings, Snapshot::default());
    if unsaved {
        let entries = vec![crate::addons::Entry::Addon(Box::new(Notebook))];
        app.addons =
            AddonHost::for_tests_with(entries, &json!({ "notebook": { "enabled": true } })).0;
    }
    app
}

/// One whole frame of `app`, with the window asking to close when `close`.
fn frame(app: &mut TaskApp, ctx: &egui::Context, close: bool) -> egui::FullOutput {
    frame_with(app, ctx, close, vec![])
}

/// One whole frame of `app` with `events`, the window asking to close when
/// `close`, in a 1200 x 800 window.
fn frame_with(
    app: &mut TaskApp,
    ctx: &egui::Context,
    close: bool,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
    let mut raw = egui::RawInput {
        screen_rect: Some(screen),
        events,
        ..Default::default()
    };
    let viewport = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
    viewport.minimized = Some(false);
    if close {
        viewport.events.push(egui::ViewportEvent::Close);
    }
    let mut frame = eframe::Frame::_new_kittest();
    ctx.run(raw, |ctx| eframe::App::update(app, ctx, &mut frame))
}

fn commands(out: &egui::FullOutput) -> Vec<egui::ViewportCommand> {
    out.viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.commands.clone())
        .unwrap_or_default()
}

fn cancels(out: &egui::FullOutput) -> bool {
    commands(out).contains(&egui::ViewportCommand::CancelClose)
}

fn minimizes(out: &egui::FullOutput) -> bool {
    commands(out).contains(&egui::ViewportCommand::Minimized(true))
}

/// The next frame of `app`, when it shows the unsaved-work question (a
/// modal is drawn from the frame after the one that opens it).
fn question(app: &mut TaskApp, ctx: &egui::Context) -> Option<egui::FullOutput> {
    let out = frame(app, ctx, false);
    crate::test_ui::texts(&out)
        .iter()
        .any(|t| t == "The notes are not saved.")
        .then_some(out)
}

/// Clicks the text `word` drawn in `out`, a frame to press and one to
/// release; the output of the release.
fn click(
    app: &mut TaskApp,
    ctx: &egui::Context,
    out: &egui::FullOutput,
    word: &str,
) -> egui::FullOutput {
    let at = crate::core_page::testing::place(out, word);
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    frame_with(
        app,
        ctx,
        false,
        vec![egui::Event::PointerMoved(at), press(true)],
    );
    frame_with(app, ctx, false, vec![press(false)])
}

/// File › Exit, clicked as a user does; the output of the frame of the
/// click.
fn file_exit(app: &mut TaskApp, ctx: &egui::Context) -> egui::FullOutput {
    let shown = frame(app, ctx, false);
    click(app, ctx, &shown, "File");
    let menu = frame(app, ctx, false);
    click(app, ctx, &menu, "Exit")
}

fn context() -> egui::Context {
    crate::test_ui::context(crate::theme::Mode::Dark)
}

#[test]
fn the_close_button_quits_by_default() {
    assert_eq!(Settings::default().close_button, CloseButton::Quit);
    let ctx = context();
    let mut app = app_with(CloseButton::Quit, false);
    let out = frame(&mut app, &ctx, true);
    assert!(
        !cancels(&out),
        "nothing holds the close back: the app quits"
    );
    assert!(!minimizes(&out));
}

#[test]
fn with_the_default_setting_closing_with_unsaved_work_asks_the_same_question_as_before() {
    let ctx = context();
    let mut app = app_with(Settings::default().close_button, true);
    let out = frame(&mut app, &ctx, true);
    assert!(cancels(&out), "the close is held back");
    assert!(!minimizes(&out));
    assert!(
        question(&mut app, &ctx).is_some(),
        "the unsaved-work question is asked"
    );
}

#[test]
fn with_minimize_the_close_button_minimizes_and_asks_nothing() {
    let ctx = context();
    let mut app = app_with(CloseButton::Minimize, true);
    let out = frame(&mut app, &ctx, true);
    assert!(cancels(&out), "the app keeps running");
    assert!(minimizes(&out), "the window is minimized");
    assert!(question(&mut app, &ctx).is_none(), "no question is asked");
}

#[test]
fn with_minimize_file_exit_quits_through_the_existing_close_path() {
    let ctx = context();
    let mut app = app_with(CloseButton::Minimize, true);
    let clicked = file_exit(&mut app, &ctx);
    assert!(
        commands(&clicked).contains(&egui::ViewportCommand::Close),
        "File › Exit asks to close"
    );
    // The close request it sent comes back as the window's.
    let out = frame(&mut app, &ctx, true);
    assert!(!minimizes(&out), "File › Exit never minimizes");
    assert!(cancels(&out), "held back for the unsaved work");
    assert!(
        question(&mut app, &ctx).is_some(),
        "the unsaved-work question is asked first"
    );

    let ctx = context();
    let mut app = app_with(CloseButton::Minimize, false);
    file_exit(&mut app, &ctx);
    let out = frame(&mut app, &ctx, true);
    assert!(
        !cancels(&out) && !minimizes(&out),
        "nothing to ask: the app quits"
    );
}

#[test]
fn after_cancelling_file_exit_the_close_button_minimizes_again() {
    let ctx = context();
    let mut app = app_with(CloseButton::Minimize, true);
    file_exit(&mut app, &ctx);
    frame(&mut app, &ctx, true);
    let asked = question(&mut app, &ctx).expect("File › Exit asks about the unsaved work");
    click(&mut app, &ctx, &asked, "Cancel");
    assert!(
        question(&mut app, &ctx).is_none(),
        "cancelled: the question is gone"
    );
    let out = frame(&mut app, &ctx, true);
    assert!(minimizes(&out), "X follows the setting again");
    assert!(question(&mut app, &ctx).is_none());
}

/// macOS has no Close Window item in the app menu winit builds: Cmd+W
/// asks the window to close, as X does, and follows the same setting.
#[cfg(target_os = "macos")]
#[test]
fn on_macos_cmd_w_closes_the_window_as_x_does() {
    let ctx = context();
    let mut app = app_with(CloseButton::Minimize, false);
    frame(&mut app, &ctx, false);
    let cmd_w = egui::Event::Key {
        key: egui::Key::W,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::MAC_CMD | egui::Modifiers::COMMAND,
    };
    let out = frame_with(&mut app, &ctx, false, vec![cmd_w]);
    assert!(
        commands(&out).contains(&egui::ViewportCommand::Close),
        "Cmd+W asks to close"
    );
    let out = frame(&mut app, &ctx, true);
    assert!(minimizes(&out), "and that request follows the setting");
}

#[test]
fn after_a_failed_save_in_the_close_question_the_close_button_minimizes_again() {
    let ctx = context();
    let mut app = app_with(CloseButton::Minimize, true);
    file_exit(&mut app, &ctx);
    frame(&mut app, &ctx, true);
    let asked = question(&mut app, &ctx).expect("File › Exit asks about the unsaved work");
    // The notebook cannot save: the app stays open.
    click(&mut app, &ctx, &asked, "Save");
    assert!(
        question(&mut app, &ctx).is_none(),
        "the question is gone, the app stays open"
    );
    let out = frame(&mut app, &ctx, true);
    assert!(minimizes(&out), "X follows the setting again");
    assert!(question(&mut app, &ctx).is_none());
}

/// The system quits the app (macOS's Cmd+Q, the Dock's Quit): with work
/// to ask about, the app answers itself and runs the quit path, whatever
/// the close-button setting says.
#[test]
fn a_system_quit_with_unsaved_work_asks_the_unsaved_work_question() {
    let ctx = context();
    let mut app = app_with(CloseButton::Minimize, true);
    frame(&mut app, &ctx, false);
    assert!(
        crate::window_state::system_quit(&ctx),
        "the app asks first: the system's quit is cancelled"
    );
    let out = frame(&mut app, &ctx, false);
    assert!(
        commands(&out).contains(&egui::ViewportCommand::Close),
        "the app asks to close"
    );
    assert!(
        commands(&out).contains(&egui::ViewportCommand::Minimized(false)),
        "a minimized window comes back to show the question"
    );
    let out = frame(&mut app, &ctx, true);
    assert!(!minimizes(&out), "a system quit never minimizes");
    assert!(cancels(&out), "held back for the unsaved work");
    assert!(
        question(&mut app, &ctx).is_some(),
        "the unsaved-work question is asked"
    );
}

#[test]
fn a_system_quit_with_nothing_to_ask_lets_the_system_quit() {
    let ctx = context();
    let mut app = app_with(CloseButton::Minimize, false);
    frame(&mut app, &ctx, false);
    assert!(
        !crate::window_state::system_quit(&ctx),
        "nothing to ask: the system quits the app as before"
    );
    let out = frame(&mut app, &ctx, false);
    assert!(!commands(&out).contains(&egui::ViewportCommand::Close));
}
