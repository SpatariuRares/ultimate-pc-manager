//! The add-on platform: a windowless host that owns the registry of every
//! page (core pages as fixed entries, add-ons as entries that can be turned
//! off) and their on/off state. The egui code only reads from here, and
//! reaches an add-on's page, Refresh, Summary tile and Settings section only
//! through the host, so an add-on that is off gets none of them. Each
//! migrated add-on lives in `addons/<id>.rs`.

pub use crate::system::System;
use crate::platform::{AddonContext, PageContext};
use crate::sampler::Snapshot;
use std::collections::HashMap;

/// Quick CPU, memory and disk speed tests.
pub mod benchmarks;
/// Open TCP connections and the processes that own them.
pub mod connections;
/// Space used on every drive and where it goes.
pub mod disk_space;
/// Installed drivers and their updates.
pub mod drivers;
/// A pretend add-on that puts the contract tests on a new add-on.
#[cfg(test)]
pub mod fake;
/// Records the performance samples to a CSV file.
pub mod flight_recorder;
/// Installed programs, their updates and uninstalling them.
pub mod installed_apps;
/// Sensor interests that last while a page is drawn, kept by the host.
pub mod leases;
/// Settings › Add-ons as data.
pub mod overview;
/// Installs, updates and removes programs from the winget catalogs.
pub mod package_manager;
/// Hardware sensors: CPU, GPU, NPU, disks, power and battery.
pub mod power_freq;
/// A report's sections and the one builder of its text (shared by the
/// add-ons that offer a section and the one that makes the report).
pub mod report;
/// A plain-text report of the system for support.
pub mod system_report;

mod dispatch;
mod entries;
mod interface;
mod lookup;
mod setup;
mod support;
mod switching;

pub use entries::{english_name, registry, shown_name, Core, Entry};
use entries::ADDONS;
pub use interface::{Addon, Asked, Capability, CloseWait, DiskReader, DiskReads, PathOwner, ProcessColumnProvider, ProcessSampleReader, Recording, ReportSection, SensorRecorder, UnsavedWork, RECORDING_OFF};
use lookup::{ask_directly, provider, providers, providers_until_off, report_parts, save_work_of, unsaved_work_of};
pub use support::{checked_tile_lines, is_default, is_true, read_settings, summary_tile, write_settings};
#[cfg(test)]
pub use support::{draw_page_with, sensor_threads, until, SAMPLE_HOOK_BUDGET};

/// Whether an add-on is free or will be sold (only declared for now).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tier {
    Free,
    /// Kept for a future paid add-on; no add-on uses it today.
    #[allow(dead_code)]
    Paid,
}

/// Tier lines of features that are not add-ons (Power & Freq's alerts and
/// pins), by feature id. An add-on's own tier is its row in [`ADDONS`].
/// Every feature is free for now (the project lives on donations).
pub const FEATURE_TIERS: &[(&str, Tier)] = &[
    // Power & Freq's threshold alerts (#194).
    ("power-freq.alerts", Tier::Free),
    // Power & Freq's pinned sensors (#193).
    ("power-freq.pins", Tier::Free),
];

/// The tier of the add-on or feature `id` (Free when it has no line): an
/// add-on's row in [`ADDONS`], else a line of [`FEATURE_TIERS`].
pub fn tier_of(id: &str) -> Tier {
    ADDONS
        .iter()
        .map(|(i, tier, ..)| (*i, *tier))
        .chain(FEATURE_TIERS.iter().copied())
        .find(|(i, _)| *i == id)
        .map_or(Tier::Free, |(_, t)| t)
}

impl Tier {
    /// The tier's shown word.
    pub fn label(self) -> &'static str {
        match self {
            Tier::Free => crate::i18n::t("addons.tier.free"),
            Tier::Paid => crate::i18n::t("addons.tier.paid"),
        }
    }
}

/// What an add-on needs from the PC.
#[derive(Clone, Copy, Debug)]
pub struct Requirements {
    /// The systems the add-on is designed for; it is listed only on these.
    /// All three by default.
    pub systems: &'static [System],
    /// Some actions ask for administrator rights.
    pub admin: bool,
    /// Contacts services on the internet.
    pub network: bool,
    /// External programs it launches (PowerShell, winget, ...).
    pub programs: &'static [&'static str],
    /// A warning shown under the requirements, if any.
    pub note: Option<&'static str>,
}

impl Default for Requirements {
    fn default() -> Self {
        Requirements { systems: &System::ALL, admin: false, network: false, programs: &[], note: None }
    }
}

/// The resource use an add-on declares: how heavy each one is and its
/// words, a catalog key translated where it is shown.
#[derive(Clone, Copy, Debug)]
pub struct Consumption {
    pub cpu: Declared,
    pub network: Declared,
    pub disk: Declared,
    /// When it does its work ("only while the page is open", ...), a key.
    pub when: &'static str,
}

/// One declared use: its intensity (the dot next to it) and its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Declared {
    pub intensity: overview::Intensity,
    /// A catalog key: "addons.use.low", "drivers.use.network", ...
    pub key: &'static str,
}

impl Declared {
    pub const NONE: Declared = Declared::new(overview::Intensity::None, "addons.use.none");
    pub const LOW: Declared = Declared::new(overview::Intensity::Low, "addons.use.low");
    pub const MEDIUM: Declared = Declared::new(overview::Intensity::Medium, "addons.use.medium");
    pub const HIGH_WHILE_RUNNING: Declared = Declared::new(overview::Intensity::High, "addons.use.highWhileRunning");

    pub const fn new(intensity: overview::Intensity, key: &'static str) -> Declared {
        Declared { intensity, key }
    }
}

/// One registry entry with its on/off state and saved settings.
struct Slot {
    entry: Entry,
    enabled: bool,
    /// Turned off during an uninterruptible operation: off in every way
    /// (no hook, capability or new work; its page stays drawn, without
    /// sensors, to follow the operation) but waiting for that operation to
    /// end. The work it still holds counts until then (see
    /// [`providers_until_off`]).
    stopping: bool,
    /// The add-on's own settings, opaque to the host (`Null` for core pages
    /// and add-ons that saved none).
    settings: serde_json::Value,
}

/// An add-on that offers a capability, as the lookup answers.
struct Provider<'s> {
    id: &'static str,
    /// The add-on's shown name.
    name: &'static str,
    capability: Capability<'s>,
}

/// The page every invalid request falls back to.
pub const SUMMARY: &str = Core::Summary.id();
/// The start page value meaning "reopen the last page".
pub const LAST_USED: &str = "Last used";
/// The `--page` value that opens Settings › Add-ons.
pub const ADDONS_PAGE: &str = "Add-ons";

/// What the command line did to the add-ons.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct CommandLine {
    /// The add-ons it reached (those that are on), in registry order.
    pub reached: Vec<&'static str>,
    /// The first add-on whose flags ask for its page (e.g. Drivers'
    /// `--drivers-scope`), opened when no `--page` is given.
    pub page: Option<&'static str>,
    /// What the add-ons that are on told about their flags (e.g. an invalid
    /// value), for the status line.
    pub errors: Vec<String>,
}

/// Where a page request leads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Landing {
    /// A page that can be shown, by id.
    Page(&'static str),
    /// Settings › Add-ons, with an add-on selected or none.
    AddonSettings(Option<&'static str>),
}

/// A column an add-on adds to the Processes table (an addition, hidden
/// until the user shows it), with the item it adds to a process's menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ProcessColumn {
    /// The column's title, e.g. the number of something per process.
    pub title: &'static str,
    /// The menu item that opens its page on a process ("Go to ...").
    pub menu_item: &'static str,
}

/// The question asked before turning off an add-on with unsaved work.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OffQuestion {
    pub id: &'static str,
    /// The add-on's shown name.
    pub name: &'static str,
    /// What would be lost (its [`UnsavedWork`]).
    pub question: &'static str,
}

/// The answer to an [`OffQuestion`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OffAnswer {
    /// Save the work, then turn off (stays on if it was not saved).
    Save,
    /// Turn off and lose the work.
    Discard,
    /// Stay on.
    Cancel,
}

/// The buttons of an [`OffQuestion`], in order (their catalog keys).
pub const OFF_ANSWERS: [(OffAnswer, &str); 3] = [(OffAnswer::Save, "shell.unsaved.save"), (OffAnswer::Discard, "shell.unsaved.discard"), (OffAnswer::Cancel, "shell.unsaved.cancel")];

/// Owns the registry, the on/off state and the context shared with the
/// add-ons. Works without a window.
pub struct AddonHost {
    slots: Vec<Slot>,
    context: AddonContext,
    /// The add-on asked to turn off while holding unsaved work, waiting
    /// for the answer to its [`OffQuestion`].
    asking: Option<&'static str>,
    /// The app was asked to close while add-ons held unsaved work: it
    /// waits for the answer to their [`AddonHost::close_save_question`].
    closing: bool,
    /// Add-on pages drawn in this frame and in the last one.
    shown: FrameSet,
    /// Add-ons whose Summary tile was drawn in this frame and the last one.
    tiles: FrameSet,
    /// Add-ons whose Processes column was drawn in this frame and the last one.
    columns: FrameSet,
}

/// The add-ons something was drawn for in this frame and in the last one.
#[derive(Default)]
struct FrameSet {
    now: Vec<&'static str>,
    last: Vec<&'static str>,
}

impl FrameSet {
    /// `id` was drawn in this frame.
    fn mark(&mut self, id: &'static str) {
        if !self.now.contains(&id) {
            self.now.push(id);
        }
    }

    /// Ends the frame: the ids drawn in the last frame but not in this one.
    fn end_frame(&mut self) -> Vec<&'static str> {
        let gone = self.last.iter().copied().filter(|id| !self.now.contains(id)).collect();
        self.last = std::mem::take(&mut self.now);
        gone
    }
}

#[cfg(test)]
mod tests;

/// The install queue shared by Installed Apps and Drivers (#111).
#[cfg(test)]
mod install_queue_tests;
