//! macOS: which processes are Apps, and the windows of a process.
//!
//! A process is an App when it owns a regular-policy application (one with
//! a Dock icon, from NSWorkspace's running applications) or an on-screen
//! window of the normal layer (from the Core Graphics window list). The
//! window list gives titles only once the user has granted this app Screen
//! Recording; without it a window is still counted, its title is never
//! guessed.
//!
//! The rules ([`classify`], [`windows_of_in`]) are pure and tested on
//! hand-built lists; the reads ([`read_windows`], [`regular_apps`]) are
//! tested on the real Mac (the `real_mac_` tests).

use std::collections::HashSet;

use crate::proc_info::{ProcessWindows, Windows};

/// One window of the Core Graphics window list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowEntry {
    /// The process that owns it.
    pub pid: u32,
    /// Its window layer: 0 for the normal windows of an app; menus, the
    /// Dock and the menu bar sit on other layers.
    pub layer: i64,
    /// Its title, when the system gave one (only with Screen Recording).
    pub title: Option<String>,
}

/// The Apps and the processes with a window: a process is an App when it
/// is in `regular` (a regular-policy application) or owns a normal-layer
/// window of `windows` (all on screen). There is no hung-window check on
/// macOS. Bring to front activates the owning application, so every App
/// counts as windowed.
pub fn classify(regular: &HashSet<u32>, windows: &[WindowEntry]) -> Windows {
    let mut apps: HashSet<u32> = regular.clone();
    apps.extend(windows.iter().filter(|w| w.layer == 0).map(|w| w.pid));
    Windows { windowed: apps.clone(), apps, ..Windows::default() }
}

/// The normal-layer windows of `pid` in `windows`, with their titles only
/// when `titles_allowed` (Screen Recording granted).
pub fn windows_of_in(pid: u32, windows: &[WindowEntry], titles_allowed: bool) -> ProcessWindows {
    let titles = windows
        .iter()
        .filter(|w| w.pid == pid && w.layer == 0)
        .map(|w| if titles_allowed { w.title.clone().filter(|t| !t.is_empty()) } else { None })
        .collect();
    ProcessWindows { titles, titles_hidden: !titles_allowed }
}

/// The Apps and windowed processes of the running system.
pub fn windows() -> Windows {
    classify(&regular_apps(), &read_windows())
}

/// The windows of `pid` on screen now.
pub fn windows_of(pid: u32) -> ProcessWindows {
    windows_of_in(pid, &read_windows(), screen_recording_granted())
}

// --- The reads -------------------------------------------------------------

use objc2_app_kit::{NSApplicationActivationOptions, NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};
use std::ffi::c_void;

type CfRef = *const c_void;

const ON_SCREEN_ONLY: u32 = 1 << 0;
const EXCLUDE_DESKTOP_ELEMENTS: u32 = 1 << 4;
const NULL_WINDOW: u32 = 0;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CfRef;
    fn CGPreflightScreenCaptureAccess() -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: CfRef);
    fn CFArrayGetCount(array: CfRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CfRef, index: isize) -> CfRef;
}

/// Whether this app may read window titles (Screen Recording granted);
/// asks nothing of the user.
pub fn screen_recording_granted() -> bool {
    // SAFETY: a plain query without arguments.
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// The on-screen windows, front to back (none when the list is refused).
pub fn read_windows() -> Vec<WindowEntry> {
    use crate::platform::macos::iokit::{number, text, Value};
    // SAFETY: the call returns an owned array or null; it is released below.
    let list = unsafe { CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP_ELEMENTS, NULL_WINDOW) };
    if list.is_null() {
        return Vec::new();
    }
    let count = unsafe { CFArrayGetCount(list) }.max(0);
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        // SAFETY: `i` is within the array; the value is borrowed from it.
        let Value::Dict(d) = (unsafe { crate::platform::macos::iokit::convert(CFArrayGetValueAtIndex(list, i)) }) else { continue };
        let Some(pid) = number(&d, "kCGWindowOwnerPID").and_then(|p| u32::try_from(p).ok()) else { continue };
        out.push(WindowEntry { pid, layer: number(&d, "kCGWindowLayer").unwrap_or(0), title: text(&d, "kCGWindowName").map(str::to_string) });
    }
    // SAFETY: `list` came from a Copy call and is released once.
    unsafe { CFRelease(list) };
    out
}

/// The PIDs of the running regular-policy applications (those with a Dock
/// icon).
pub fn regular_apps() -> HashSet<u32> {
    let apps = NSWorkspace::sharedWorkspace().runningApplications();
    apps.iter()
        .filter(|a| a.activationPolicy() == NSApplicationActivationPolicy::Regular)
        .filter_map(|a| u32::try_from(a.processIdentifier()).ok())
        .collect()
}

/// Activates the application `pid` runs, with all its windows; false when
/// `pid` runs no application or macOS refuses.
pub fn bring_to_front(pid: u32) -> bool {
    let Ok(pid) = i32::try_from(pid) else { return false };
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .is_some_and(|app| app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(pid: u32, layer: i64, title: Option<&str>) -> WindowEntry {
        WindowEntry { pid, layer, title: title.map(str::to_string) }
    }

    #[test]
    fn a_regular_application_or_an_on_screen_window_makes_an_app() {
        let regular = HashSet::from([501]);
        let windows = [window(612, 0, Some("Untitled")), window(88, 25, None), window(88, 24, None)];
        let w = classify(&regular, &windows);
        assert_eq!(w.apps, HashSet::from([501, 612]), "Safari (regular) and the windowed helper; the Dock's layers are not");
        assert!(w.hung.is_empty(), "no hung-window check on macOS");
        assert!(w.windowed.contains(&501), "Bring to front activates an App even without a window");
    }

    #[test]
    fn titles_are_listed_only_with_screen_recording() {
        let windows = [window(501, 0, Some("Apple")), window(501, 0, None), window(501, 3, Some("menu")), window(7, 0, Some("other"))];
        let granted = windows_of_in(501, &windows, true);
        assert_eq!(granted, ProcessWindows { titles: vec![Some("Apple".into()), None], titles_hidden: false });
        let denied = windows_of_in(501, &windows, false);
        assert_eq!(denied, ProcessWindows { titles: vec![None, None], titles_hidden: true }, "counted, never guessed");
    }

    #[test]
    fn real_mac_the_window_list_and_the_running_applications_are_read() {
        // A test process has no window of its own; the reads must just answer.
        let _ = read_windows();
        let _ = screen_recording_granted();
        let me = std::process::id();
        assert!(!regular_apps().contains(&me), "the test binary is not a Dock application");
        assert!(!bring_to_front(me), "the tests run no application to activate");
    }
}
