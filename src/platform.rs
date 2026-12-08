//! Services the platform shares with every add-on (egui only for colours).
//! This module only declares them, keeps every path they had before they
//! were split out, and picks the code for the running system. Each concept
//! lives in its own module:
//!
//! - [`page_actions`]: the shared actions a page asks for while it is
//!   drawn, which the app runs after drawing.
//! - [`page_context`]: what an add-on draws with, and the owner of a path
//!   (the row of another add-on that holds it).
//! - [`jobs`]: how an add-on runs work in the background and publishes its
//!   results.
//! - [`runner`]: the one place add-ons launch processes from, through
//!   neutral requests (run, start and wait, open, run as administrator); a
//!   program's output goes to a file and the run can be stopped.
//! - `recording_runner` (tests only): the executor that records each
//!   request, launches nothing and answers with the replies a test
//!   prepared.
//! - [`addon_context`]: what the platform gives every add-on to work
//!   through, real or recording.
//! - [`dialogs`]: the types of file the app offers and its file dialogs.
//! - [`csv`]: one field of an exported CSV file.
//! - [`clock`]: the app's local wall clock and the administrator check.
//! - `windows`, `linux` and `macos`: what the running system does for the
//!   modules above; only the running system's module is built.
//!
//! [`winget`] reads winget's output and exit codes for every add-on;
//! [`uninstaller`] removes installed programs (registry, MSI, MSIX);
//! [`series`] runs an add-on's jobs one at a time and its lists of items
//! one after another; [`install_queue`] lets one install, update or
//! uninstall job run at a time in the whole app.

#[cfg(windows)]
mod elevated;
/// The Windows adapter's PowerShell helper over the neutral run requests
/// (also built for tests, which check the program and arguments it asks for).
#[cfg(any(windows, test))]
pub mod powershell;
mod sha256;
#[cfg(any(windows, test))]
pub use sha256::sha256_hex;
pub use sha256::Sha256;
pub mod install_queue;
pub mod series;
/// Windows notifications (toasts) through the notification area.
pub mod toast;
pub mod uninstaller;
pub mod winget;

mod addon_context;
mod clock;
mod csv;
mod dialogs;
mod jobs;
mod page_actions;
mod page_context;
#[cfg(test)]
mod recording_runner;
mod runner;

pub use addon_context::AddonContext;
pub use clock::{clock_now, is_admin, iso_secs, iso_text, local_secs};
pub use csv::{csv_field, csv_text_field};
pub use dialogs::{chosen, not_shown, pick_csv, FileType, Picked, ANY_FILE, CSV_FILE, JSON_FILE, TEXT_FILE};
pub use jobs::{lock_state, Generation, Job, Waited};
// Only the Windows helpers (PowerShell, winget) and tests end a run as stopped.
#[cfg(any(windows, test))]
pub use jobs::STOPPED;
pub use page_actions::{Action, EXPLORER_NOT_ENDED, EXPLORER_NOT_RESTARTED, REVEAL_FAILED};
pub use page_context::{Owner, PageContext, ReportParts};
#[cfg(test)]
pub use recording_runner::{Dialog, RecordingRunner, When};
pub use runner::{open_elevated, restart_elevated, ProcessRunner, Ran, SystemRunner, ELEVATION_CANCELLED};
// Nothing outside page_context reads Owners; re-exported so its path stays.
#[allow(unused_imports)]
pub use page_context::Owners;
// Only tests read Launch.
#[cfg(test)]
pub use runner::Launch;
// What the per-system modules below take from the runner.
use runner::NewLines;
#[cfg(any(windows, test))]
use runner::unique_stamp;

// ------------------------------------------------ the running system

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
#[cfg(windows)]
mod windows;
/// What the macOS and Linux runners share.
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;

/// The system facilities the platform declares on this system (program
/// launch and elevation where it implements them), and the reasons it names.
pub use system::{FACILITIES, REASONS};
