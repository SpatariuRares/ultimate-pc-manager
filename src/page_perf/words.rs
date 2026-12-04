//! The Performance page's words that differ per system (ADR-0001): each
//! system states its own, selected when the app is built.

#[cfg(windows)]
pub use windows::*;

#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(windows)]
mod windows {
    /// The CPU panel's row of the handles the processes hold.
    pub const HANDLES: &str = "Handles:";
}

#[cfg(target_os = "linux")]
mod linux {
    /// The CPU panel's row of the handles the processes hold: on Linux, the
    /// file descriptors they have open.
    pub const HANDLES: &str = "File descriptors:";
}

#[cfg(target_os = "macos")]
mod macos {
    /// The CPU panel's row of the handles the processes hold. Never drawn on
    /// a Mac, which counts no handles (`SystemFacility::ProcessHandleCounts`).
    pub const HANDLES: &str = "Handles:";
}
