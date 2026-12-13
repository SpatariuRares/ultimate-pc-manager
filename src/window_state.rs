//! Whether the app's window can be seen. While it cannot (minimized or
//! hidden), a frame only takes the samples and draws nothing.
//!
//! egui keeps the window's minimized flag up to date on Windows and Linux.
//! On macOS egui-winit reads it only when the window is created (asking
//! winit's `is_maximized` at runtime deadlocks, emilk/egui#3494), so the
//! flag stays `false` after the user minimizes the window. There the app
//! asks the window itself; see [`native_hidden`].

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
