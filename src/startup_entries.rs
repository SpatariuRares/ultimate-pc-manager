//! The programs that start with the system: the entries, and turning one
//! on or off.
//!
//! The module holds the shared entry type; the `windows`, `linux` and
//! `macos` submodules read and change them. Where several sources of
//! entries coexist (Linux, and macOS's Login Items and launchd job folders), each is
//! a [`StartupSource`] and the lists are shown together, every entry marked
//! with its source.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as system;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as system;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as system;

/// The system facilities the startup entries implement, declared by each system's code.
pub use system::FACILITIES;
/// The reasons it names for a missing system facility: none, on any system.
pub const REASONS: &[(crate::availability::SystemFacility, &str)] = &[];

// The launchd jobs (macOS; tested on every system). The Scheduled tab reads
// the same folders for the jobs that run on a calendar or an interval.
#[cfg(any(target_os = "macos", test))]
pub(crate) mod launch_jobs;
// The Login Items (macOS; tested on every system).
#[cfg(any(target_os = "macos", test))]
mod login_items;
mod sources;
#[cfg_attr(windows, allow(unused_imports))]
pub use sources::{gather, list_all, set_enabled_in, source_named, StartupSource};

pub use system::{set_startup_enabled, sources_note};
#[cfg(windows)]
pub use system::list_startup;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use system::list_startup_noticed;

/// The entries, with a notice for each source that could not be read (only
/// the system's several sources can fail apart).
#[cfg(windows)]
pub fn list_startup_noticed() -> (Vec<StartupEntry>, Vec<String>) {
    (list_startup(), Vec::new())
}

#[derive(Clone, Debug, Default)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct StartupEntry {
    pub name: String,
    pub command: String,
    pub location: String,
    pub enabled: bool,
    /// Where the enabled/disabled flag lives: (hive is HKCU, approved subkey).
    pub hkcu: bool,
    pub approved_key: String,
    /// The source that read this entry (empty on Windows, which has one
    /// reader), so a change goes back to it.
    pub source: String,
    /// The entry's name inside its source (a file name); empty on Windows.
    pub key: String,
    /// The file the entry lives in, when the user can be shown one.
    pub file: String,
}
