//! Services the platform shares with every add-on (egui only for colours):
//! the executor of external programs (PowerShell, winget, installers), the
//! administrator check, file dialogs and CSV fields.
//!
//! The executor is the only place add-ons launch processes from; its
//! generic [`AddonContext::run`] writes a program's output to a file and
//! can be stopped. Tests use [`AddonContext::recording`], whose executor
//! records each request and launches nothing; replies prepared with
//! [`RecordingRunner::prepare`] let a test give winget and run requests an
//! exit code and output.
//!
//! [`winget`] reads winget's output and exit codes for every add-on;
//! [`uninstaller`] removes installed programs (registry, MSI, MSIX);
//! [`series`] runs an add-on's jobs one at a time and its lists of items
//! one after another; [`install_queue`] lets one install, update or
//! uninstall job run at a time in the whole app.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

#[cfg(windows)]
mod elevated;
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

use crate::addons::leases::{Lease, Leases, Sensors};
use crate::availability::Availability;
use crate::sampler::Snapshot;
use crate::sensors::SensorService;
use crate::settings::Settings;

// ------------------------------------------------ page actions

mod page_actions;
pub use page_actions::{Action, EXPLORER_NOT_ENDED, EXPLORER_NOT_RESTARTED, REVEAL_FAILED};

// ------------------------------------------------ page context and owners

/// The row of another add-on that owns a path (e.g. the installed app
/// whose folder holds a file), for a link to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Owner {
    /// The add-on's id (for [`Action::ShowIn`]).
    pub addon: &'static str,
    /// The add-on's shown name (for the link's words).
    pub page: &'static str,
    /// The row's name ("Steam").
    pub label: String,
}

/// Asks the add-ons that are on who owns a path.
pub type Owners<'a> = &'a std::cell::RefCell<dyn FnMut(&std::path::Path) -> Option<Owner> + 'a>;

/// What an add-on gets while it draws (its page, Summary tile or settings
/// section): the latest performance sample, the global settings (theme,
/// units, speed) and the queue of shared [`Action`]s.
pub struct PageContext<'a> {
    pub settings: &'a Settings,
    pub sample: &'a Snapshot,
    /// Run by the app after the frame is drawn.
    pub actions: Vec<Action>,
    /// The other add-ons that are on, asked by [`PageContext::owner_of`]
    /// (set by the host while it draws an add-on's page).
    pub owners: Option<Owners<'a>>,
    /// Where the host keeps the sensor interest of the surface being drawn
    /// (set by the host; see [`PageContext::sensors`]).
    pub lease: Option<Lease>,
    /// What the add-on that records sensors can do now, asked of the host
    /// before an add-on's page is drawn (Off when none is on).
    pub recording: crate::addons::Recording,
}

impl<'a> PageContext<'a> {
    /// A context with these settings and sample and no action queued.
    pub fn new(settings: &'a Settings, sample: &'a Snapshot) -> Self {
        PageContext { settings, sample, actions: Vec::new(), owners: None, lease: None, recording: Default::default() }
    }

    /// The row of another add-on that is on which owns `path` (None when
    /// no add-on that is on claims it).
    pub fn owner_of(&self, path: &std::path::Path) -> Option<Owner> {
        self.owners.and_then(|ask| (ask.borrow_mut())(path))
    }

    /// The shared sensor service, for what is drawn now: the latest frame,
    /// history, statistics and "read now". Asking is what keeps the service
    /// running: the host keeps the interest while this is asked in every
    /// frame and drops it at the end of the first frame it is not. Store
    /// nothing: ask again at every draw. None outside a host.
    pub fn sensors(&self) -> Option<Sensors> {
        self.lease.as_ref().map(Lease::ask)
    }

    /// The colour of secondary text in the current theme.
    pub fn sub_text(&self) -> egui::Color32 {
        crate::widgets::sub_text(&crate::theme::Theme::of(crate::theme::Mode::from_dark(self.settings.dark)))
    }
}

// ------------------------------------------------ jobs

mod jobs;
pub use jobs::{lock_state, Generation, Job, Waited, STOPPED};

// ------------------------------------------------ program runner

mod runner;
pub use runner::{open_elevated, restart_elevated, ProcessRunner, Ran, SystemRunner, ELEVATION_CANCELLED};
// Only tests (Launch) or nothing yet (WINGET_MISSING) read these outside the
// runner; re-exported so their paths stay.
#[allow(unused_imports)]
pub use runner::{Launch, WINGET_MISSING};
#[cfg(any(windows, target_os = "macos"))]
use runner::NewLines;
#[cfg(any(windows, all(test, target_os = "macos")))]
use runner::unique_stamp;
#[cfg(windows)]
use runner::winget_via_run;

// ------------------------------------------------ recording runner (tests only)

#[cfg(test)]
mod recording_runner;
#[cfg(test)]
pub use recording_runner::{RecordingRunner, When};

// ------------------------------------------------ add-on context

mod addon_context;
pub use addon_context::AddonContext;
// ------------------------------------------------ file dialogs

/// Windows' Save dialog for a CSV file, offering `default_name` (None when
/// cancelled). Pages without an [`AddonContext`] use it through
/// [`Action::ExportCsv`].
pub fn pick_csv(default_name: &str) -> Option<String> {
    system::file_dialog(true, &file_filter(&[CSV_FILE]), CSV_FILE.extension, default_name, "")
}

/// A type of file the file dialogs offer, by its extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileType {
    /// What the dialog calls it ("CSV").
    pub name: &'static str,
    /// Its extension without the dot ("csv"; "*" for any file).
    pub extension: &'static str,
}

/// CSV files (exports).
pub const CSV_FILE: FileType = FileType { name: "CSV", extension: "csv" };
/// JSON files.
pub const JSON_FILE: FileType = FileType { name: "JSON", extension: "json" };
/// Any file.
pub const ANY_FILE: FileType = FileType { name: "All files", extension: "*" };

/// The Win32 filter listing `kinds` ("CSV (*.csv)\0*.csv\0\0").
pub fn file_filter(kinds: &[FileType]) -> String {
    let mut filter: String = kinds.iter().map(|k| format!("{} (*.{1})\0*.{1}\0", k.name, k.extension)).collect();
    filter.push('\0');
    filter
}

#[cfg(test)]
mod file_dialog_tests {
    use super::*;

    #[test]
    fn the_file_dialog_filter_lists_each_type_by_extension() {
        assert_eq!(file_filter(&[CSV_FILE]), "CSV (*.csv)\0*.csv\0\0");
        assert_eq!(file_filter(&[JSON_FILE, ANY_FILE]), "JSON (*.json)\0*.json\0All files (*.*)\0*.*\0\0");
    }
}

// ------------------------------------------------ CSV helpers

mod csv;
pub use csv::{csv_field, csv_text_field};

// ------------------------------------------------ clock and administrator check

mod clock;
pub use clock::{clock_now, is_admin, iso_secs, iso_text, local_secs};

// ------------------------------------------------ the running system

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;

/// The system facilities the platform declares on this system (program
/// launch, elevation, PowerShell, winget), and the reasons it names.
pub use system::{FACILITIES, REASONS};
