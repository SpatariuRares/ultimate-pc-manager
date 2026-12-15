//! Whether the app's window can be seen. While it cannot (minimized or
//! hidden), a frame only takes the samples and draws nothing.
//!
//! egui keeps the window's minimized flag up to date on Windows and Linux.
//! On macOS egui-winit reads it only when the window is created (asking
//! winit's `is_maximized` at runtime deadlocks, emilk/egui#3494), so the
//! flag stays `false` after the user minimizes the window. There the app
//! asks the window itself; see [`native_hidden`].
//!
//! It also keeps the quit intent: whether a close request means quitting
//! the app or follows the close-button setting (see [`quit`]).

/// Whether the window is minimized or hidden. `egui_minimized` is egui's
/// flag for the window; `native_hidden` is what the system reports itself,
/// where the app asks it (macOS). The system's answer wins; without one,
/// egui's flag decides.
pub fn hidden(egui_minimized: Option<bool>, native_hidden: Option<bool>) -> bool {
    native_hidden.unwrap_or(egui_minimized == Some(true))
}

/// What macOS says of the window behind `frame`: hidden when it is
/// minimized (`isMiniaturized`) or not visible at all (its occlusion state
/// lacks `Visible`: the app is hidden, the window is on another Space or
/// fully covered). `None` off the main thread or without an AppKit window
/// (tests).
///
/// Both are plain property reads of the `NSWindow`, made on the main thread
/// from inside `update`. They change nothing and send no callback, unlike
/// winit's `is_maximized`, which briefly changes the window's style mask
/// (`is_zoomed`) and so re-enters the event loop: the egui#3494 deadlock.
/// Restoring the window sends winit's `Occluded(false)`, which egui-winit
/// answers with a repaint, so the window draws at once.
#[cfg(target_os = "macos")]
pub fn native_hidden(frame: &eframe::Frame) -> Option<bool> {
    use objc2_app_kit::{NSView, NSWindowOcclusionState};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    objc2::MainThreadMarker::new()?;
    let RawWindowHandle::AppKit(handle) = frame.window_handle().ok()?.as_raw() else {
        return None;
    };
    // SAFETY: eframe hands the handle of its live window's NSView, valid for
    // as long as the frame; this runs on the main thread (checked above).
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    let window = view.window()?;
    Some(window.isMiniaturized() || !window.occlusionState().contains(NSWindowOcclusionState::Visible))
}

/// Windows and Linux: egui's minimized flag is kept up to date there.
#[cfg(not(target_os = "macos"))]
pub fn native_hidden(_frame: &eframe::Frame) -> Option<bool> {
    None
}

/// Where the quit intent is kept, in the context's memory.
fn quit_id() -> egui::Id {
    egui::Id::new("quit-requested")
}

/// The app quits (File › Exit, a restart as administrator): the close
/// request this sends runs the quit path (questions about unsaved work,
/// waiting for operations) whatever the close-button setting says. The
/// window's own close requests (X, Alt+F4) cannot be told apart by the
/// window system, so they follow the setting.
pub fn quit(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(quit_id(), true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
}

/// Asks the window to close as X does: the request follows the
/// close-button setting.
pub fn close_window(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
}

/// The system's close-window shortcut the app handles itself: macOS's
/// Cmd+W, since winit's app menu has no Close Window item. `None` where the
/// window system handles its own (Alt+F4 and the desktops' shortcuts).
#[cfg(target_os = "macos")]
pub const CLOSE_WINDOW_SHORTCUT: Option<egui::KeyboardShortcut> = Some(egui::KeyboardShortcut::new(egui::Modifiers::MAC_CMD, egui::Key::W));
#[cfg(not(target_os = "macos"))]
pub const CLOSE_WINDOW_SHORTCUT: Option<egui::KeyboardShortcut> = None;

/// Where the app keeps whether quitting now would ask something first.
fn must_ask_id() -> egui::Id {
    egui::Id::new("quit-must-ask")
}

/// Where a quit asked by the system waits for the next frame.
fn system_quit_id() -> egui::Id {
    egui::Id::new("system-quit")
}

/// The app says, every frame, whether quitting now would ask something
/// first (unsaved work, an operation that must not be interrupted), and
/// takes the quit the system asked since the last frame ([`system_quit`]):
/// it runs the quit path as File › Exit does, the window brought back so
/// the question can be seen.
pub fn follow_system_quit(ctx: &egui::Context, must_ask: bool) {
    install_quit_hook(ctx);
    let asked = ctx.data_mut(|d| {
        d.insert_temp(must_ask_id(), must_ask);
        d.remove_temp::<bool>(system_quit_id()).unwrap_or(false)
    });
    if asked {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        quit(ctx);
    }
}

/// The system asks the app to quit (macOS's Cmd+Q, the Dock's Quit, a log
/// out). True when the app answers itself: it has something to ask first,
/// so the system's quit is cancelled and the next frame runs the app's quit
/// path. False: nothing to ask, the system quits the app as it always did.
pub fn system_quit(ctx: &egui::Context) -> bool {
    let must_ask = ctx.data(|d| d.get_temp(must_ask_id())).unwrap_or(false);
    if must_ask {
        ctx.data_mut(|d| d.insert_temp(system_quit_id(), true));
        ctx.request_repaint();
    }
    must_ask
}

/// macOS: winit ends the app on Cmd+Q and the Dock's Quit (`terminate:`)
/// without a close request, so the app's questions would be skipped. Its
/// application delegate has no `applicationShouldTerminate:`; this adds one
/// to the delegate's class, once, which asks [`system_quit`]. A delegate
/// class that already has one is left as it is. Main thread only.
#[cfg(target_os = "macos")]
fn install_quit_hook(ctx: &egui::Context) {
    use objc2::runtime::{AnyObject, Imp, Sel};
    use objc2::{ffi, sel};
    use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
    use std::sync::OnceLock;

    static CONTEXT: OnceLock<egui::Context> = OnceLock::new();

    extern "C-unwind" fn should_terminate(_this: *mut AnyObject, _cmd: Sel, _sender: *mut AnyObject) -> NSApplicationTerminateReply {
        let asks = CONTEXT.get().is_some_and(system_quit);
        if asks {
            NSApplicationTerminateReply::TerminateCancel
        } else {
            NSApplicationTerminateReply::TerminateNow
        }
    }

    let Some(mtm) = objc2::MainThreadMarker::new() else { return };
    if CONTEXT.get().is_some() {
        return;
    }
    let _ = CONTEXT.set(ctx.clone());
    let app = NSApplication::sharedApplication(mtm);
    let Some(delegate) = app.delegate() else { return };
    // SAFETY: the method matches `applicationShouldTerminate:`
    // (`NSApplicationTerminateReply (NSApplication *)`, encoded `Q@:@`
    // where NSUInteger is 64 bits, as on every Mac the app runs on); it is
    // added, never replaced, to the class of the live delegate.
    let added = unsafe {
        let class = ffi::object_getClass((&*delegate as *const _ as *const AnyObject).cast()) as *mut _;
        let imp: Imp = std::mem::transmute(should_terminate as extern "C-unwind" fn(_, _, _) -> _);
        ffi::class_addMethod(class, sel!(applicationShouldTerminate:), imp, c"Q@:@".as_ptr()).as_bool()
    };
    if added {
        // AppKit may cache what its delegate answers: set it again.
        app.setDelegate(None);
        app.setDelegate(Some(&delegate));
    }
}

/// Windows and Linux: the window system's quit is a close request.
#[cfg(not(target_os = "macos"))]
fn install_quit_hook(_ctx: &egui::Context) {}

/// Whether [`quit`] was asked and the quit is still on its way.
pub fn quit_requested(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(quit_id())).unwrap_or(false)
}

/// The quit was cancelled (the user kept the app open): the next close
/// request follows the close-button setting again.
pub fn forget_quit(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<bool>(quit_id()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_system_answer_egui_minimized_flag_decides() {
        assert!(hidden(Some(true), None), "egui says minimized");
        assert!(!hidden(Some(false), None), "egui says shown");
        assert!(!hidden(None, None), "egui does not know: shown");
    }

    #[test]
    fn the_system_answer_wins_over_egui_flag() {
        assert!(hidden(Some(false), Some(true)), "minimized, egui's flag never updated (macOS)");
        assert!(!hidden(Some(true), Some(false)), "restored, egui's flag still set");
        assert!(hidden(None, Some(true)), "hidden, egui does not know");
    }
}
