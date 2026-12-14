//! The Drivers page, design A ("update center", see the Drivers page
//! redesign canvas): a status band that answers "are my drivers up to
//! date?" with one main action, then the drivers people actually update
//! (third-party hardware drivers), grouped by kind with duplicates folded,
//! and a side panel for the selected driver. The drivers built into the
//! system and the kernel modules are one click away.
//!
//! The page is the same on every system: it shows exactly the tabs,
//! actions, settings and columns the system's Drivers adapter offers
//! ([`Offered`]), and its words that depend on the system come from that
//! system's module ([`PageWords`]).

use std::collections::HashMap;
use std::sync::Arc;

use egui::{vec2, Align, Align2, Color32, CornerRadius, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui};

use super::action::Offered;
use super::filters::{self, FilterDriver, FilterRead};
use super::engine::{self as drivers, AfterInstall, DeviceDriver, DriverUpdate, HashFor, Hub, KernelDriver, KernelFigures, KernelScope};
use super::engine::{virustotal_url, BUSY_TEXT};
use super::problems;
use super::signature::{signature_text, Signature, SignatureBook};
use super::store::{self, Flags, Selection, StoreFigures, StoreList, StorePackage};
use crate::i18n::{english, t as tr, tf, tn};
use crate::platform::{csv_field, csv_text_field, Action, AddonContext};
use crate::theme;
use crate::widgets::parts::{self, BandArea, Mark, StatusBand};
use crate::widgets::{confirm_window, long_date, parse_date, separator, short_time, split_version, tick, ConfirmWindow};
use crate::page_perf::{display, fit};

mod shared;
use shared::*;
mod derived;
use derived::*;
mod state;
mod frame;
mod devices;
use devices::*;
mod kernel;
use kernel::*;
mod store_tab;
use store_tab::*;
mod dialogs;
mod export;
pub use export::*;

/// What the Drivers page says that depends on the system: each system's
/// adapter module states its own (`WORDS`), and the running system's is
/// compiled in (ADR-0001, spec #168). Words of an action family the
/// system does not offer are never drawn there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageWords {
    /// The tab of the drivers that come with the system.
    pub builtin_tab: &'static str,
    /// Plural keys (for `tn`): the band's headline once updates are found,
    /// the install dialog's line, and what the page says while they install.
    pub ready_headline: &'static str,
    pub install_confirm: &'static str,
    pub installing: &'static str,
    /// The subtitles of the kernel tiles counting every driver and the
    /// third-party ones.
    pub kernel_drivers_tile: &'static str,
    pub kernel_third_party_tile: &'static str,
    /// What the kernel list says while it is first read.
    pub kernel_reading: &'static str,
    /// The detail line of a driver list the system reported empty.
    pub nothing_reported: &'static str,
    /// The detail line of an empty driver store.
    pub store_nothing_reported: &'static str,
    /// The side panel's note on a package that ships with the system.
    pub store_inbox_note: &'static str,
    /// The reminder under the driver store's figures.
    pub store_strip_note: &'static str,
    /// What a driver of the system's own, carrying the system's
    /// placeholder date (2006 or before), says in place of that date; None
    /// where the system has no such date and the date is shown.
    pub shipped_with_system: Option<&'static str>,
    /// The label of a device's driver in its details ("Service" where the
    /// system names drivers by their service).
    pub driver_row: &'static str,
    /// What that row says for a device with no driver bound; None where
    /// the row is left out then.
    pub no_driver: Option<&'static str>,
    /// The update column of the list and of the export.
    pub update_column: &'static str,
    /// The restart a driver change still needs.
    pub restart_to_finish: &'static str,
    /// Under a button that changes the system: who asks for the rights.
    pub admin_prompt: &'static str,
    /// The unload dialog's first line; `{service}` is the service.
    pub unload_asked: &'static str,
    /// What the update search says; drawn only where it is offered.
    pub updates: UpdateWords,
}

/// What the Drivers page and its settings say about the update search, on
/// one system. Their placeholders are named and filled with `tf`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpdateWords {
    /// The setting that searches when the page opens.
    pub check_on_open: &'static str,
    /// The side panel while no driver is selected.
    pub select_hint: &'static str,
    /// The band's headline when nothing newer is offered.
    pub all_up_to_date: &'static str,
    /// The band's line before the first check.
    pub check_explained: &'static str,
    /// Under "Check for updates".
    pub searches: &'static str,
    /// The one newer driver: {provider}, {date}, {size} (the download).
    pub download_from: &'static str,
    /// An older offer left out: {name} (the device), {version}, {comparison} (why).
    pub also_offers: &'static str,
    /// A row's line: {version}, the older one offered.
    pub older_offer: &'static str,
    /// The side panel before the first check.
    pub not_compared: &'static str,
    /// The side panel when a newer driver is offered.
    pub newer_available: &'static str,
    /// The side panel when the offer is older: {version}.
    pub older_than_this: &'static str,
    /// The side panel when nothing is offered.
    pub nothing_newer: &'static str,
    /// The comparison's offered column.
    pub offered_column: &'static str,
    /// Graphics drivers: {maker}.
    pub maker_first: &'static str,
    /// An old driver: {date}.
    pub maker_may: &'static str,
    /// The older-install dialog: {model}, {version}.
    pub older_confirm: &'static str,
    /// The band's headline before the first check.
    pub not_checked: &'static str,
    /// The install dialog's title.
    pub install_title: &'static str,
    /// The install dialog's warning, if any (firmware must not be cut off).
    pub install_warning: Option<&'static str>,
    /// The copied details: {title}, {version}, {comparison} (newer or not).
    pub details_line: &'static str,
}

/// The page's words on the system the app runs on.
const WORDS: &PageWords = &super::system::WORDS;

#[derive(Clone, Copy, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Third-party drivers: the ones people update.
    #[default]
    Hardware,
    /// Drivers that ship with the system.
    Builtin,
    /// Devices with a Configuration Manager problem code.
    Problems,
    /// Kernel driver services.
    Kernel,
    /// The driver packages Windows keeps.
    Store,
    /// The loaded file-system minifilters (read-only).
    Filters,
}


/// A device action the user asked for and has not yet confirmed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceConfirm {
    pub action: drivers::DeviceAction,
    pub instance_id: String,
    pub name: String,
    /// The stronger warning, for a protected class; the confirm button stays
    /// off until `understood` is ticked.
    pub warning: Option<String>,
    pub understood: bool,
}

impl Scope {
    /// The tab is shown with what the adapter `offered`: the driver store
    /// and the filter drivers only where it reads them.
    pub fn shown(self, offered: Offered) -> bool {
        match self {
            Scope::Store => offered.reads_store,
            Scope::Filters => offered.reads_filters,
            _ => true,
        }
    }
}

impl DeviceConfirm {
    pub fn new(action: drivers::DeviceAction, d: &DeviceDriver) -> Self {
        DeviceConfirm { action, instance_id: d.instance_id.clone(), name: d.name.clone(), warning: drivers::strong_warning(action, &d.class), understood: false }
    }

    /// May the action run: no warning, or the user ticked it.
    #[cfg(test)]
    pub fn confirmable(&self) -> bool {
        self.warning.is_none() || self.understood
    }
}

/// What the page remembers between frames.
#[derive(Default)]
pub struct DriversUi {
    pub scope: Scope,
    /// The kernel module list's scope.
    pub kernel_filter: KernelScope,
    pub search: String,
    pub show_disconnected: bool,
    pub selected_device: Option<String>,
    pub selected_kernel: Option<String>,
    /// The published name ("oem42.inf") of the selected store package.
    pub selected_store: Option<String>,
    /// The packages ticked on the Driver store tab.
    pub ticked: Selection,
    /// A removal waiting for its confirmation.
    pub confirm_remove: Option<RemoveAsk>,
    /// A backup waiting for its folder and confirmation.
    pub confirm_backup: Option<BackupAsk>,
    /// The folder the last backup was made in (the dated subfolder goes inside).
    pub backup_folder: String,
    pub confirm_unload: Option<String>,
    /// The SHA-256 of a file waiting for the first-use consent to be sent
    /// to VirusTotal.
    pub confirm_virustotal: Option<String>,
    /// An offered driver that is not newer, waiting for "Install anyway".
    pub confirm_older: Option<DriverUpdate>,
    /// An install waiting for its confirm dialog (with the restore point option).
    pub confirm_job: Option<drivers::Redo>,
    /// A device action waiting for its confirm dialog.
    pub confirm_device: Option<DeviceConfirm>,
    /// Bring the selected row into view on the next frame.
    pub scroll_to_selected: bool,
    pub started: bool,
}


/// What a removal waiting for its confirmation removes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoveKind {
    /// The ticked packages, or the one selected.
    Selected,
    /// "Remove old packages".
    Old,
    /// "Remove even if in use": one package, forced.
    Forced,
}

/// A removal waiting for its confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoveAsk {
    pub kind: RemoveKind,
    /// The published names it would remove.
    pub names: Vec<String>,
    /// "I understand, continue anyway" (the forced removal only).
    pub understood: bool,
}

/// A backup waiting for its folder: the names, or every third-party package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupAsk {
    pub names: Option<Vec<String>>,
    pub folder: String,
}

/// Third-party drivers this many years old or more get "check the maker",
/// unless the user chose another threshold.
pub const DEFAULT_OLD_YEARS: i64 = 3;

/// The details row naming the device's driver (`words`): left out for a
/// device without one, unless the system names that case.
pub(super) fn driver_row(d: &DeviceDriver, words: &PageWords) -> Option<(&'static str, String)> {
    match (d.service.is_empty(), words.no_driver) {
        (false, _) => Some((tr(words.driver_row), d.service.clone())),
        (true, Some(none)) => Some((tr(words.driver_row), tr(none).to_string())),
        (true, None) => None,
    }
}

/// What a device row says on its second line, first match wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sub {
    /// Windows Update offers an older driver than the installed one.
    OlderOffer,
    /// A third-party driver old enough for "check the maker".
    CheckMaker,
    /// Identical entries folded into this row.
    Folded,
    NotConnected,
    Problem,
}

/// One device row: the first of a run of identical entries.
struct DeviceRow {
    /// Index into the devices snapshot.
    dev: usize,
    /// Identical entries folded into this row.
    count: usize,
    /// Index of the update Windows Update offers for it.
    update: Option<usize>,
    /// Years old, when "check the maker" applies.
    check: Option<i64>,
    sub: Option<Sub>,
}

/// One line of the device list: a kind's heading or a driver.
enum Item {
    Kind { name: &'static str, count: usize },
    Device(DeviceRow),
}

/// What the derived data depends on besides the lists.
#[derive(Clone, PartialEq)]
struct Inputs {
    search: String,
    show_disconnected: bool,
    scope: Scope,
    kernel_filter: KernelScope,
    old_years: i64,
    today: (i64, u32, u32),
}

/// Everything the page works out from the lists and the filter: scope
/// counts, the device list's kinds and folded rows, the kernel rows and
/// their figures. It is built once and reused every frame until the data
/// or a filter changes (see [`DriversPage::derived`]); the one place to
/// add a count, a scope or a column's precomputed value.
pub struct Derived {
    devices: Arc<[DeviceDriver]>,
    kernel: Arc<[KernelDriver]>,
    updates: Option<Arc<[DriverUpdate]>>,
    /// The signature results these counts were worked out from.
    signatures: Arc<SignatureBook>,
    inputs: Inputs,
    /// Third-party drivers after folding, for the scope button.
    hardware_count: usize,
    /// Windows built-in drivers after folding, for the scope button.
    builtin_count: usize,
    /// Devices with a problem after folding, for the scope button and the band.
    problem_count: usize,
    /// Devices matching the scope and the search, before folding.
    matching: usize,
    /// The device list, kind by kind (empty on the kernel scope).
    items: Vec<Item>,
    /// Where each item starts, without the gaps between items.
    tops: Vec<f32>,
    /// Indexes into `kernel` left after the scope and the search.
    kernel_rows: Vec<usize>,
    /// Each kernel scope with its count.
    kernel_counts: Vec<(KernelScope, usize)>,
    figures: KernelFigures,
}

/// The page and its background work, while the add-on is on.
pub struct DriversPage {
    pub drv: Hub,
    pub drv_ui: DriversUi,
    context: AddonContext,
    /// Status-bar messages for the app to show after the frame.
    pub said: Vec<String>,
    /// The update check when the page opens (`UpdateWords::check_on_open`).
    pub check_on_open: bool,
    /// "Create a restore point first": on by default, remembered.
    pub restore_point: bool,
    /// Third-party drivers this many years old get "check the maker".
    pub old_years: i64,
    /// "Look up on VirusTotal" is offered (off by default).
    pub virustotal: bool,
    /// The user agreed to send a file's SHA-256 to VirusTotal.
    pub virustotal_consent: bool,
    /// The data worked out from the lists and the filter, reused until
    /// either changes.
    derived: Option<Arc<Derived>>,
    /// How many times `derived` was built (a test reads it).
    derived_builds: usize,
    /// The Driver store tab's rows and figures, reused until the read or
    /// the filter text changes.
    store_list: Option<Arc<StoreList>>,
    /// How many times `store_list` was built (a test reads it).
    store_builds: usize,
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod kernel_detail_tests;

#[cfg(test)]
mod list_note_tests;

/// "With Windows" (where the system dates its own drivers so) and "check
/// the maker" (#71).
#[cfg(test)]
mod age_tests;

/// The Driver store tab (#26).
#[cfg(test)]
mod store_tests;
