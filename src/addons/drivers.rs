//! The Drivers add-on: the devices and their drivers, the kernel drivers,
//! the driver store, the filter drivers, the driver security settings and
//! signatures, driver updates and the changes made to drivers.
//!
//! The concern is shared; each supported system answers it through its
//! Drivers adapter ([`DriversAdapter`], in its `windows`, `macos` or
//! `linux` submodule, ADR-0001), handed the program runner it needs from
//! the add-on context:
//!
//! - Reads: devices, kernel drivers, security settings, driver store,
//!   filter drivers and signatures. Windows reads them all (configuration
//!   manager, service control manager, registry, `pnputil`, Filter
//!   Manager, WinVerifyTrust); macOS reads the devices (hardware profile),
//!   the kernel and system extensions, System Integrity Protection and
//!   Gatekeeper, and answers the driver store and filter drivers as
//!   unavailable; Linux reads the devices and the loaded kernel modules
//!   (`/sys`, `/proc`) and answers the other lists as unavailable for now.
//! - Action families ([`action::Offered`]): searching for and installing
//!   driver updates, installing a driver package, removing and backing up
//!   store packages, the device actions, scanning for hardware changes and
//!   unloading a driver. Windows offers them all (Windows Update, `pnputil`,
//!   `sc`, elevated through UAC, with an optional restore point); macOS
//!   offers none; Linux offers unloading a module (`modprobe -r` through
//!   pkexec, only where the owner's rule deems it safe); the page hides
//!   what is not offered.
//!
//! Each action answers a typed outcome ([`action`]); the shared engine
//! ([`engine`]) runs no program of its own. Reading the lists, searching
//! for updates, scanning for hardware and unloading a driver are dropped at
//! once when the add-on is turned off; a driver install (updates or a
//! package) that is running is not cut short: the add-on turns off when it
//! ends.

/// The typed outcomes of the Drivers adapter's actions.
pub mod action;
/// The add-on's command-line flags (`--drivers-scope`).
pub mod cli;
/// The shared engine: the page's state, filled through the adapter.
pub mod engine;
/// The tests' recording Drivers adapter fake.
#[cfg(test)]
pub mod fake;
/// The read-only list of loaded file-system minifilters.
pub mod filters;
/// The Drivers page.
pub mod page;
/// Devices with a problem code, in plain words.
pub mod problems;
/// Driver signatures: WinVerifyTrust, catalogs and WHQL.
pub mod signature;
/// The driver store: reading and classifying the packages.
pub mod store;
// The Drivers adapter: one module per system.
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;
// The Windows adapter's pure listing helpers: also built for tests, so
// every system runs their tests.
#[cfg(any(windows, test))]
mod windows_listing;
// The Windows adapter's actions: they run only through the program runner,
// so they are also built for tests and every system runs their tests.
#[cfg(any(windows, test))]
mod windows_actions;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;
pub use system::SystemAdapter;
// What the add-on says on this system: its line, its needs and the tab of
// the drivers that come with the system (the Security band's words are
// read by `engine::security_words`).
pub use system::{requirements, DESCRIPTION_KEY};
#[cfg(test)]
pub use system::DESCRIPTION;
// The system facilities its adapter implements on this system, declared
// next to the adapter's code (spec #202).
pub use system::{FACILITIES, REASONS};

use crate::addons::overview::Intensity;
use crate::addons::{checked_tile_lines, is_default, read_settings, summary_tile, write_settings, Addon, Consumption, Declared, Requirements};
use crate::i18n::{t as tr, tn};
use crate::platform::{Action, AddonContext, PageContext};

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use engine::{DeviceDriver, Hub, KernelDriver, KernelScope};
use page::{DriversPage, Scope, DEFAULT_OLD_YEARS};

/// Its id (also in its install-queue requests).
const ID: &str = "drivers";

/// The Drivers adapter: how this system reads its devices, kernel drivers,
/// security settings, driver store, filter drivers and signatures, and how
/// it performs each driver action. Each system's submodule answers every
/// read and action explicitly (ADR-0001), so one a system forgets is a
/// compile error there; tests use a fake (`fake`). Owned by the add-on,
/// not by the shared add-on context.
pub trait DriversAdapter: Send + Sync {
    /// The devices with a driver, or why they could not be read.
    fn devices(&self) -> Result<Vec<DeviceDriver>, String>;
    /// The kernel driver services, or why they could not be read.
    fn kernel(&self) -> Result<Vec<KernelDriver>, String>;
    /// The system's two driver security settings (memory integrity and the
    /// vulnerable-driver blocklist on Windows, System Integrity Protection
    /// and Gatekeeper on macOS), read-only and with normal rights. A system
    /// that cannot read them says so.
    fn security(&self) -> engine::SecurityReading;
    /// The driver packages the system keeps, read with normal rights, or
    /// why they could not be read (unavailable where there is no store).
    fn store(&self) -> Result<Vec<store::StorePackage>, String>;
    /// The loaded file-system filter drivers, read-only and with normal
    /// rights; a system may refuse without administrator rights.
    fn filters(&self) -> filters::FilterRead;
    /// The signature of the driver file at `path`, read with normal rights.
    /// Called on a background thread, one file at a time.
    fn signature(&self, path: &str) -> signature::Signature;

    /// The action families this system offers, and whether it reads the
    /// driver store and the filter drivers: the page shows exactly these.
    fn offers(&self) -> action::Offered;

    // The actions, one per family. Each answers a typed outcome (never a
    // script's output), "unsupported" where the system has no such action;
    // an elevated one says when its administrator prompt was dismissed and,
    // with `restore_point`, when the restore point could not be made (then
    // nothing was changed). Each runs on a background thread and waits.

    /// Searches for driver updates for this PC; a set `halt` (the add-on
    /// turned off) ends the search at once.
    fn search_updates(&self, halt: &AtomicBool) -> action::Search;
    /// Downloads and installs the driver updates with these ids.
    fn install_updates(&self, ids: &[String], restore_point: bool) -> action::Outcome<action::UpdatesInstalled>;
    /// Adds the driver package at `path` (a file, or a folder of them) and
    /// installs it on the devices it matches.
    fn install_package(&self, path: &str, restore_point: bool) -> action::Outcome<action::Told>;
    /// Removes the driver store packages `names`; `force` also uninstalls
    /// a package that is in use.
    fn remove_packages(&self, names: &[String], force: bool, restore_point: bool) -> action::Outcome<action::PackageRuns>;
    /// Copies the driver store packages `names` into `folder`, created
    /// first. A copy changes nothing, so it makes no restore point.
    fn export_packages(&self, names: &[String], folder: &str) -> action::Outcome<action::PackageRuns>;
    /// Disables, enables, restarts or rolls back the device `instance_id`.
    fn device_action(&self, action: engine::DeviceAction, instance_id: &str, restore_point: bool) -> action::Outcome<action::Told>;
    /// Asks the system to look for new or removed hardware.
    fn scan_hardware(&self) -> action::Outcome<action::Told>;
    /// Asks the kernel driver `service` to unload.
    fn unload(&self, service: &str) -> action::Outcome<action::Told>;
}

/// The add-on: its page while it is on, and while it waits to turn off.
#[derive(Default)]
pub struct Drivers {
    /// The adapter a test hands in; none means this system's adapter,
    /// built over the add-on context's runner when the add-on starts.
    adapter: Option<Arc<dyn DriversAdapter>>,
    /// The page and its background work, while the add-on is on. Turned
    /// off during a driver install, the page stays (its hub stopped) to
    /// follow that install until it ends.
    page: Option<DriversPage>,
    /// Its settings; the tab, kernel filter and "Show disconnected" are
    /// taken from the page while there is one.
    prefs: Prefs,
    /// The tab and kernel scope `--drivers-scope` opened the page on: not
    /// saved until the user picks another one.
    from_command_line: Option<(Scope, KernelScope)>,
    /// What an invalid `--drivers-scope` value is told as, until the host
    /// takes it for the status line.
    scope_error: Option<String>,
    /// The view changes a test asked for, put on the page before its next
    /// frame (a tab, a selected row).
    #[cfg(test)]
    steer: Option<Steer>,
}

/// A test's hand on the page's view: each change pushed here is put on the
/// page before its next frame, as if the user had clicked.
#[cfg(test)]
pub type Steer = Arc<std::sync::Mutex<Vec<Box<dyn FnOnce(&mut page::DriversUi) + Send>>>>;

/// Drivers' own settings, as saved: a default value is left out, and the
/// fields it does not know are kept as they were.
#[derive(serde::Deserialize, serde::Serialize, Clone)]
#[serde(default)]
struct Prefs {
    /// The tab: hardware, built-in or kernel drivers.
    #[serde(skip_serializing_if = "is_default")]
    scope: Scope,
    /// The kernel list's scope, by name (older versions saved its index).
    #[serde(rename = "kernelFilter", skip_serializing_if = "is_default")]
    kernel_filter: KernelScope,
    /// "Show disconnected".
    #[serde(rename = "showDisconnected", skip_serializing_if = "is_default")]
    show_disconnected: bool,
    /// "Check Windows Update when the page opens" (off by default).
    #[serde(rename = "checkOnOpen", skip_serializing_if = "is_default")]
    check_on_open: bool,
    /// Years after which a third-party driver gets "check the maker".
    #[serde(rename = "makerYears", skip_serializing_if = "is_default_years")]
    maker_years: i64,
    /// The Summary tile is on (off by default).
    #[serde(rename = "summaryTile", skip_serializing_if = "is_default")]
    summary_tile: bool,
    /// "Look up on VirusTotal" is offered on kernel modules (off by default).
    #[serde(rename = "virusTotal", skip_serializing_if = "is_default")]
    virustotal: bool,
    /// The user agreed to send a file's SHA-256 to VirusTotal (asked once).
    #[serde(rename = "virusTotalConsent", skip_serializing_if = "is_default")]
    virustotal_consent: bool,
    /// "Create a restore point first" in the confirm dialogs (on by default).
    #[serde(rename = "restorePoint", skip_serializing_if = "is_true")]
    restore_point: bool,
    /// The fields of newer versions, written back untouched.
    #[serde(flatten)]
    rest: serde_json::Map<String, serde_json::Value>,
}

fn is_true(on: &bool) -> bool {
    *on
}

fn is_default_years(years: &i64) -> bool {
    *years == DEFAULT_OLD_YEARS
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            scope: Scope::default(),
            kernel_filter: KernelScope::All,
            show_disconnected: false,
            check_on_open: false,
            maker_years: DEFAULT_OLD_YEARS,
            summary_tile: false,
            virustotal: false,
            virustotal_consent: false,
            restore_point: true,
            rest: serde_json::Map::new(),
        }
    }
}

impl Prefs {
    /// Puts the saved choices on the page.
    fn apply_to(&self, page: &mut DriversPage) {
        page.drv_ui.scope = self.scope;
        page.drv_ui.kernel_filter = self.kernel_filter;
        page.drv_ui.show_disconnected = self.show_disconnected;
        page.virustotal_consent = self.virustotal_consent;
        page.restore_point = self.restore_point;
        self.apply_options_to(page);
    }

    /// Puts the Settings options on the page: checking on open and the
    /// maker threshold (at least one year).
    fn apply_options_to(&self, page: &mut DriversPage) {
        page.check_on_open = self.check_on_open;
        page.old_years = self.maker_years.max(1);
        page.virustotal = self.virustotal;
    }
}

impl Drivers {
    /// The add-on reading its listing from `adapter`.
    #[cfg(test)]
    pub fn with_adapter(adapter: Arc<dyn DriversAdapter>) -> Self {
        Drivers { adapter: Some(adapter), ..Drivers::default() }
    }

    /// The add-on reading its listing from `adapter`, whose page takes the
    /// view changes pushed on `steer`.
    #[cfg(test)]
    pub fn steered(adapter: Arc<dyn DriversAdapter>, steer: Steer) -> Self {
        Drivers { steer: Some(steer), ..Drivers::with_adapter(adapter) }
    }

    /// The add-on with an adapter that finds no drivers, for tests about
    /// something else: it never reads the real PC, which can take seconds.
    #[cfg(test)]
    pub fn with_no_drivers() -> Self {
        Drivers::with_adapter(Arc::new(fake::FakeAdapter::default()))
    }

    /// The page while the add-on is on (or waits to turn off).
    #[cfg(test)]
    pub fn page(&mut self) -> Option<&mut DriversPage> {
        self.page.as_mut()
    }

    /// The Summary tile's lines: how many newer drivers Windows Update
    /// offers and when it was asked. Only when the tile is on and the user
    /// pressed Check in this session (an automatic check on open changes
    /// nothing here); the tile never starts a check.
    pub fn summary_lines(&self) -> Option<Vec<String>> {
        if !self.prefs.summary_tile {
            return None;
        }
        let check = self.page.as_ref()?.drv.lock().hand_check.clone()?;
        Some(checked_tile_lines(tn("drivers.summary.newer", check.newer as u64, &[]), &check.at))
    }

    /// What this system's adapter (or the one a test handed in) offers.
    fn offered(&self) -> action::Offered {
        match (&self.page, &self.adapter) {
            (Some(page), _) => page.drv.offers(),
            (None, Some(adapter)) => adapter.offers(),
            (None, None) => SystemAdapter::OFFERED,
        }
    }

    /// The tab and kernel scope shown now, while there is a page.
    fn view(&self) -> Option<(Scope, KernelScope)> {
        self.page.as_ref().map(|p| (p.drv_ui.scope, p.drv_ui.kernel_filter))
    }

    /// The settings with the page's current choices; the tab and scope the
    /// command line asked for are not saved while they are still shown.
    fn current(&self) -> Prefs {
        let mut prefs = self.prefs.clone();
        if let Some(page) = &self.page {
            if self.from_command_line.is_none() || self.from_command_line != self.view() {
                prefs.scope = page.drv_ui.scope;
                prefs.kernel_filter = page.drv_ui.kernel_filter;
            }
            prefs.show_disconnected = page.drv_ui.show_disconnected;
            // The consent is given on the page; the option is the user's in Settings.
            prefs.virustotal_consent = page.virustotal_consent;
            prefs.restore_point = page.restore_point;
        }
        prefs
    }
}

/// The title of its section in the system report.
const REPORT_TITLE: &str = "Drivers with problems";

/// What the report says when no device has a problem.
pub const NO_PROBLEM: &str = "No device has a problem.";

/// Said in the report while the devices are first read.
pub const REPORT_READING: &str = "Still reading the devices; the report updates when they are read.";

impl crate::addons::ReportSection for Drivers {
    /// One row per device with a problem: its name, then the code and what
    /// it means. The devices are read now when the page has not read them.
    fn report_section(&mut self) -> crate::addons::report::Section {
        use crate::addons::report::{Row, Section};
        let Some(page) = &self.page else {
            return Section::failed(REPORT_TITLE, "The add-on has not started.");
        };
        let (listing, read, error, devices) = {
            let st = page.drv.lock();
            (st.listing, !st.listed_at.is_empty(), st.devices_error.clone(), st.devices.clone())
        };
        if let Some(why) = error {
            return Section::failed(REPORT_TITLE, why);
        }
        if !read && !listing {
            page.drv.refresh();
        }
        if !read {
            return Section::failed(REPORT_TITLE, REPORT_READING);
        }
        let rows: Vec<Row> = devices.iter().filter(|d| problems::is_problem(d)).map(|d| Row::plain(d.name.clone(), problems::row_text(d))).collect();
        let about = match rows.len() {
            0 => String::new(),
            n => problems::band_text(n),
        };
        Section::new(REPORT_TITLE, rows).about(about).empty(NO_PROBLEM)
    }
}

impl Addon for Drivers {
    fn id(&self) -> &'static str {
        ID
    }
    /// This system's, from its submodule.
    fn description(&self) -> &'static str {
        tr(DESCRIPTION_KEY)
    }
    /// This system's, from its submodule.
    fn requirements(&self) -> Requirements {
        requirements()
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: Declared::MEDIUM, network: Declared::new(Intensity::Low, "drivers.use.network"), disk: Declared::new(Intensity::Low, "drivers.use.disk"), when: "addons.use.onOpenAndActions" }
    }

    /// Cheap: the list is read when the page first opens. A page left
    /// from waiting to turn off is replaced by a fresh one.
    /// The page opens on the tab, filter and "Show disconnected" last chosen.
    fn start(&mut self, context: &AddonContext) {
        self.prefs = self.current();
        self.from_command_line = None;
        let adapter = self.adapter.clone().unwrap_or_else(|| Arc::new(SystemAdapter::from_context(context)));
        let mut page = DriversPage::new(Hub::new(context.clone(), adapter), context.clone());
        self.prefs.apply_to(&mut page);
        self.page = Some(page);
    }

    /// Its settings ([`Prefs`]); `Null` while nothing was chosen nor saved.
    fn settings(&self) -> serde_json::Value {
        write_settings(&self.current())
    }

    fn load_settings(&mut self, settings: &serde_json::Value) {
        self.prefs = read_settings(settings);
        if let Some(page) = &mut self.page {
            self.prefs.apply_to(page);
        }
    }

    /// The update check when the page opens (in this system's words), the
    /// years after which a driver gets "check the maker", and the Summary
    /// tile.
    fn settings_section(&mut self, ui: &mut egui::Ui, _page: &mut PageContext) {
        use crate::widgets::parts::{group_heading, setting_number, setting_switch};
        group_heading(ui, tr("drivers.settings.updates"));
        let search = self.offered().search_updates;
        let mut changed = search && setting_switch(ui, tr(system::WORDS.updates.check_on_open), None, &mut self.prefs.check_on_open);
        changed |= setting_number(ui, tr("drivers.settings.makerYears"), None, &mut self.prefs.maker_years, 1..=20, tr("drivers.settings.years"));
        if let (true, Some(page)) = (changed, &mut self.page) {
            self.prefs.apply_options_to(page);
        }
        group_heading(ui, tr("drivers.settings.kernelModules"));
        let looked = setting_switch(
            ui,
            tr("drivers.settings.offerVirusTotal"),
            Some(tr("drivers.settings.offerVirusTotalHint")),
            &mut self.prefs.virustotal,
        );
        if let (true, Some(page)) = (looked, &mut self.page) {
            self.prefs.apply_options_to(page);
        }
        // The tile counts what an update search found: none without one.
        if search {
            group_heading(ui, tr("drivers.settings.summary"));
            setting_switch(ui, tr("drivers.settings.summaryTile"), Some(tr("drivers.settings.summaryTileHint")), &mut self.prefs.summary_tile);
        }
    }

    /// How many newer drivers Windows Update offers, once the user checked.
    fn summary(&mut self, ui: &mut egui::Ui, page: &mut PageContext) {
        if let Some(lines) = self.summary_lines() {
            summary_tile(ui, page, self.name(), lines);
        }
    }

    /// Stops the hub; the page goes at once unless a driver install still
    /// runs, which the page keeps following. The tab and filters chosen
    /// are kept.
    fn stop(&mut self) {
        self.prefs = self.current();
        if let Some(page) = &self.page {
            page.drv.stop();
            if !page.drv.running() {
                self.page = None;
            }
        }
    }

    fn uninterruptible(&self) -> bool {
        self.page.as_ref().is_some_and(|p| p.drv.running())
    }

    fn offers(&mut self, asked: crate::addons::Asked) -> Option<crate::addons::Capability<'_>> {
        match asked {
            crate::addons::Asked::ReportSection => Some(crate::addons::Capability::ReportSection(self)),
            _ => None,
        }
    }

    fn report_section_title(&self) -> Option<&'static str> {
        Some(REPORT_TITLE)
    }

    fn ui(&mut self, ui: &mut egui::Ui, ctx: &mut PageContext) {
        #[cfg(test)]
        if let (Some(page), Some(steer)) = (&mut self.page, &self.steer) {
            steer.lock().unwrap_or_else(|e| e.into_inner()).drain(..).for_each(|change| change(&mut page.drv_ui));
        }
        if let Some(page) = &mut self.page {
            page.ui(ui, &mut ctx.actions);
            ctx.actions.extend(page.said.drain(..).map(Action::Say));
        }
        // Once the user picks another tab or scope, it is theirs to save.
        if self.from_command_line.is_some() && self.from_command_line != self.view() {
            self.from_command_line = None;
        }
    }

    /// `--drivers-scope <scope>` opens the page (even without `--page`)
    /// on Kernel modules with that scope, without saving it; an invalid
    /// value opens the page on its saved scope and is told (see
    /// [`Addon::command_line_error`]).
    fn command_line(&mut self, args: &[String]) -> bool {
        self.scope_error = if self.page.is_some() { cli::scope_error(args) } else { None };
        // An invalid value still asks for the page, which opens on its saved scope.
        let invalid = self.scope_error.is_some();
        let (Some(page), Some(scope)) = (&mut self.page, cli::kernel_scope(args)) else { return invalid };
        page.drv_ui.scope = Scope::Kernel;
        page.drv_ui.kernel_filter = scope;
        self.from_command_line = self.view();
        true
    }

    fn command_line_error(&mut self) -> Option<String> {
        self.scope_error.take()
    }

    fn aliases(&self) -> &'static [&'static str] {
        &["kernel-modules", "modules"]
    }

    fn refresh(&mut self) {
        if let Some(page) = &self.page {
            page.drv.refresh();
        }
    }
}

#[cfg(test)]
mod tests;

/// Settings, requirements and the Summary tile (#71).
#[cfg(test)]
mod settings_tests;

#[cfg(test)]
mod command_line_tests;

/// The listing adapter, through the add-on host with a fake adapter (#103).
#[cfg(test)]
mod adapter_tests;
