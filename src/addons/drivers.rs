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
pub use system::{requirements, BUILTIN_TAB, DESCRIPTION_KEY};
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
mod tests {
    use super::*;
    use crate::addons::until;
    use crate::platform::Launch;

    fn on(ctx: &AddonContext) -> Drivers {
        let mut addon = Drivers::default();
        addon.start(ctx);
        addon
    }

    fn hub(addon: &mut Drivers) -> Hub {
        addon.page().unwrap().drv.clone()
    }

    #[test]
    fn turning_off_during_a_windows_update_install_keeps_its_page_to_follow_it_and_shows_nothing_of_it_later() {
        use action::{Outcome, Ran, UpdatesInstalled};
        let (ctx, runner) = AddonContext::recording();
        let fake = Arc::new(fake::FakeAdapter::default());
        let done = UpdatesInstalled { installed: vec!["update-1".into()], message: "Installed 1 driver update.".into(), error: false };
        fake.actions.answer_install_updates(Outcome::Ran(Ran { restore_note: None, restart: false, value: done }));
        let mut addon = Drivers::with_adapter(fake.clone());
        addon.start(&ctx);
        fake.actions.hold();
        hub(&mut addon).install(vec!["update-1".into()]);
        fake.actions.wait_for(1);
        assert!(addon.uninterruptible(), "a driver install is running");

        addon.stop();
        assert!(addon.uninterruptible(), "turning off does not cut the install short");
        let old = hub(&mut addon);
        assert!(old.lock().busy.as_deref().is_some_and(|b| b.starts_with("Installing")), "its page shows the running install");
        fake.actions.release();
        until("the install ends", || !addon.uninterruptible());
        let st = old.lock();
        assert!(st.busy.is_none(), "the install ended");
        assert_eq!(st.message, Some(("Installed 1 driver update.".to_string(), false)), "the page shows how the install ended");
        drop(st);
        assert_eq!(fake.actions.asked(), [fake::Asked::InstallUpdates { ids: vec!["update-1".into()], restore_point: false }], "nothing else is asked");
        assert!(runner.launches().is_empty(), "and nothing is launched");

        addon.start(&ctx);
        let st = hub(&mut addon).lock().message.clone();
        assert!(st.is_none(), "nothing of the old install is shown once on again");
    }

    #[test]
    fn turning_off_during_a_package_install_or_a_device_action_waits_for_it_and_starts_nothing_more() {
        use engine::DeviceAction;
        type Job = Box<dyn Fn(&Hub)>;
        let jobs: Vec<(&str, Job)> = vec![
            ("package install", Box::new(|h| h.install_inf(r"C:\pkg\driver.inf".into()))),
            ("disable", Box::new(|h| h.device_action_with(DeviceAction::Disable, "PCI\\X".into(), false))),
            ("restart with a restore point", Box::new(|h| h.device_action_with(DeviceAction::Restart, "PCI\\X".into(), true))),
            ("rollback", Box::new(|h| h.device_action_with(DeviceAction::Rollback, "PCI\\X".into(), true))),
        ];
        for (name, start) in jobs {
            let (ctx, runner) = AddonContext::recording();
            let fake = Arc::new(fake::FakeAdapter::default());
            let mut addon = Drivers::with_adapter(fake.clone());
            addon.start(&ctx);
            fake.actions.hold();
            let h = hub(&mut addon);
            start(&h);
            fake.actions.wait_for(1);
            addon.stop();
            assert!(addon.uninterruptible(), "{name}: turning off does not cut the action short");
            h.scan();
            fake.actions.release();
            until("the action ends", || !addon.uninterruptible());
            assert_eq!(fake.actions.asked().len(), 1, "{name}: nothing else is asked once off");
            assert!(runner.launches().is_empty(), "{name}: the engine runs no program of its own");
        }
    }

    #[test]
    fn turning_off_during_a_store_removal_or_backup_waits_for_it_and_asks_nothing_more() {
        use action::{Outcome, Ran};
        type Job = Box<dyn Fn(&Hub)>;
        let jobs: Vec<(&str, Job)> = vec![
            ("removal", Box::new(|h| h.remove_packages(vec!["oem1.inf".into()], false))),
            ("removal with a restore point", Box::new(|h| h.remove_packages(vec!["oem1.inf".into()], true))),
            ("forced removal", Box::new(|h| h.remove_forced("oem1.inf".into(), false))),
            ("backup", Box::new(|h| h.back_up(None, r"D:\B\Drivers".into()))),
        ];
        for (name, start) in jobs {
            let (ctx, runner) = AddonContext::recording();
            let fake = Arc::new(fake::FakeAdapter::default());
            let runs = Ok(vec![store::PackageRun { name: "oem1.inf".into(), result: Ok(()) }]);
            fake.actions.answer_remove_packages(Outcome::Ran(Ran { restore_note: None, restart: false, value: runs.clone() }));
            fake.actions.answer_export_packages(Outcome::Ran(Ran { restore_note: None, restart: false, value: runs }));
            let mut addon = Drivers::with_adapter(fake.clone());
            addon.start(&ctx);
            let h = hub(&mut addon);
            until("the first read ends", || {
                let st = h.lock();
                !st.listing && !st.store_reading
            });
            let package = |name: &str| store::StorePackage { published: name.into(), original: "a.inf".into(), provider: "Acme".into(), third_party: true, ..Default::default() };
            h.lock().store = vec![package("oem1.inf"), package("oem2.inf")].into();
            fake.actions.hold();
            start(&h);
            fake.actions.wait_for(1);
            addon.stop();
            assert!(addon.uninterruptible(), "{name}: turning off does not cut the job short");
            h.remove_packages(vec!["oem2.inf".into()], false);
            h.back_up(None, r"D:\B\Drivers".into());
            fake.actions.release();
            until("the job ends", || !addon.uninterruptible());
            assert!(h.lock().busy.is_none(), "{name}: the job ended");
            assert_eq!(fake.actions.asked().len(), 1, "{name}: nothing else is asked once off: {:?}", fake.actions.asked());
            assert!(runner.launches().is_empty(), "{name}: and nothing is launched");
        }
    }

    #[test]
    fn turning_off_ends_a_slow_update_search_without_waiting_for_it() {
        let (ctx, runner) = AddonContext::recording();
        let fake = Arc::new(fake::FakeAdapter::default());
        let mut addon = Drivers::with_adapter(fake.clone());
        addon.start(&ctx);
        fake.actions.answer_search(action::Search::Found(vec![engine::DriverUpdate { id: "late".into(), ..Default::default() }]));
        fake.actions.hold_search();
        let old = hub(&mut addon);
        old.check_updates();
        until("the search is asked", || fake.actions.asked() == [fake::Asked::SearchUpdates]);
        assert!(!addon.uninterruptible(), "a search can be dropped");

        addon.stop();
        assert!(!addon.uninterruptible());
        assert!(addon.page().is_none(), "with nothing to wait for, the page goes at once");
        until("the search is ended without being let go", || fake.actions.searches_halted() == 1);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(old.lock().updates.is_none() && old.lock().message.is_none(), "its result is dropped");

        fake.actions.release_search();
        addon.start(&ctx);
        let fresh = hub(&mut addon);
        std::thread::sleep(std::time::Duration::from_millis(50));
        let st = fresh.lock();
        assert!(st.updates.is_none() && st.message.is_none() && st.busy.is_none(), "nothing old once on again");
        assert_eq!(fake.actions.asked(), [fake::Asked::SearchUpdates], "nothing else is asked");
        assert!(runner.launches().is_empty(), "the engine runs no program of its own");
    }

    #[test]
    fn scanning_and_unloading_are_dropped_at_once() {
        type Job = fn(&Hub);
        let jobs: [(&str, Job); 2] = [("scan", |h| h.scan()), ("unload", |h| h.unload("beep".into()))];
        for (name, start) in jobs {
            let (ctx, _) = AddonContext::recording();
            let fake = Arc::new(fake::FakeAdapter::default());
            let mut addon = Drivers::with_adapter(fake.clone());
            addon.start(&ctx);
            let h = hub(&mut addon);
            fake.actions.answer_scan_hardware(action::Outcome::Failed("late".into()));
            fake.actions.answer_unload(action::Outcome::Failed("late".into()));
            fake.actions.hold();
            start(&h);
            fake.actions.wait_for(1);
            addon.stop();
            assert!(!addon.uninterruptible(), "{name}: it does not hold the add-on on");
            assert!(addon.page().is_none(), "{name}: with nothing to wait for, the page goes at once");
            fake.actions.release();
            std::thread::sleep(std::time::Duration::from_millis(100));
            assert!(h.lock().message.is_none(), "{name}: the late outcome is dropped");
        }
    }

    #[test]
    fn turned_off_it_asks_for_no_program() {
        let off = serde_json::json!({ "drivers": { "enabled": false, "settings": { "checkOnOpen": true, "summaryTile": true } } });
        let (mut host, runner) = crate::addons::AddonHost::for_tests(&off);
        assert!(!host.refresh("drivers"), "no page to refresh");
        assert!(runner.launches().is_empty(), "no PowerShell, pnputil nor sc while off");

        // A page's buttons still pressed after turning it off launch nothing.
        let (ctx, runner) = AddonContext::recording();
        let fake = Arc::new(fake::FakeAdapter::default());
        let mut addon = Drivers::with_adapter(fake.clone());
        addon.start(&ctx);
        let h = hub(&mut addon);
        addon.stop();
        h.check_updates();
        h.install(vec!["update-1".into()]);
        h.install_inf(r"C:\pkg\driver.inf".into());
        h.scan();
        h.unload("svc".into());
        h.refresh();
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(runner.launches(), Vec::<Launch>::new(), "Check, install, INF install, scan and unload launch nothing");
        assert_eq!(fake.actions.asked(), [], "and ask the adapter for nothing");
        assert!(!h.lock().listing && h.lock().busy.is_none() && !addon.uninterruptible());
    }

    #[test]
    fn the_platform_keeps_no_drivers_code() {
        let sources = [
            ("app.rs", include_str!("../app.rs")),
            ("main.rs", include_str!("../main.rs")),
            ("page_colors.rs", include_str!("../page_colors.rs")),
            ("page_settings.rs", include_str!("../page_settings.rs")),
            ("platform.rs", include_str!("../platform.rs")),
        ];
        for (file, src) in sources {
            for word in [concat!("drivers", "::"), concat!("page_", "drivers"), concat!("drv", "_ui"), concat!("self.", "drv")] {
                assert!(!src.contains(word), "{file} still has Drivers code ({word})");
            }
        }
    }

    /// The shipped code of a source file: before its tests, without comments.
    fn shipped_code(src: &str) -> String {
        // A Windows checkout may have CRLF line endings.
        let src = src.replace("\r\n", "\n");
        let shipped = src.split(concat!("#[cfg(test)]\n", "mod tests")).next().unwrap_or(&src);
        shipped.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn the_shared_engine_runs_no_script_and_says_no_windows_word() {
        let engine = shipped_code(include_str!("drivers/engine.rs"));
        let words = [
            concat!("Power", "Shell"),
            concat!("power", "shell("),
            concat!("pnp", "util"),
            concat!("Win", "dows"),
            concat!("Micro", "soft"),
            concat!("U", "AC"),
            concat!("param([", "string]"),
            concat!("$", "Out"),
            concat!("ELEVATION_", "CANCELLED"),
        ];
        for word in words {
            assert!(!engine.contains(word), "the shared engine still has {word:?}");
        }
    }

    #[test]
    fn the_add_on_asks_the_availability_module_about_neither_powershell_nor_the_device_setup_api() {
        let sources = [
            ("drivers.rs", shipped_code(include_str!("drivers.rs"))),
            ("engine.rs", shipped_code(include_str!("drivers/engine.rs"))),
            ("page.rs", shipped_code(include_str!("drivers/page.rs"))),
            ("store.rs", shipped_code(include_str!("drivers/store.rs"))),
            ("action.rs", shipped_code(include_str!("drivers/action.rs"))),
        ];
        for (file, src) in &sources {
            for word in [concat!("SystemFacility::", "PowerShell"), concat!("SystemFacility::", "DeviceSetupApi"), concat!("avail", "ability::")] {
                assert!(!src.contains(word), "{file} asks the availability module ({word})");
            }
        }
    }

    #[test]
    fn the_store_and_filters_tabs_are_shown_exactly_where_the_adapter_declares_them() {
        use crate::availability::SystemFacility;
        let offered = SystemAdapter::OFFERED;
        assert_eq!(Scope::Store.shown(offered), FACILITIES.contains(&SystemFacility::DriverStore));
        assert_eq!(Scope::Filters.shown(offered), FACILITIES.contains(&SystemFacility::FilterDrivers));
    }

    #[test]
    fn opening_device_manager_goes_through_the_context() {
        let (ctx, runner) = AddonContext::recording();
        let mut addon = on(&ctx);
        let page = addon.page().unwrap();
        page.open_device_manager();
        assert_eq!(runner.launches(), vec![Launch::Open("devmgmt.msc".into())]);
        assert_eq!(page.said.len(), 1, "the failure is told in the status bar");
    }
}

/// Settings, requirements and the Summary tile (#71).
#[cfg(test)]
mod settings_tests {
    use super::page::Scope;
    use super::*;
    use crate::addons::until;
    use crate::platform::Launch;

    /// The add-on over a fake adapter, and the fake.
    fn faked() -> (Drivers, Arc<fake::FakeAdapter>) {
        let fake = Arc::new(fake::FakeAdapter::default());
        (Drivers::with_adapter(fake.clone()), fake)
    }

    /// How many update searches the adapter was asked for.
    fn searches(fake: &fake::FakeAdapter) -> usize {
        fake.actions.asked().iter().filter(|a| **a == fake::Asked::SearchUpdates).count()
    }

    /// The add-on over an adapter fake offering only `offered`.
    fn offering(offered: action::Offered) -> Drivers {
        Drivers::with_adapter(Arc::new(fake::FakeAdapter::offering(offered)))
    }

    #[test]
    fn without_the_update_search_opening_the_page_never_searches() {
        let (ctx, _) = AddonContext::recording();
        let fake = Arc::new(fake::FakeAdapter::offering(action::Offered { search_updates: false, ..action::Offered::ALL }));
        let mut addon = Drivers::with_adapter(fake.clone());
        addon.load_settings(&serde_json::json!({ "checkOnOpen": true }));
        addon.start(&ctx);
        addon.page().unwrap().opened();
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(searches(&fake), 0);
    }

    /// Every text the add-on's Settings section draws.
    fn settings_texts(addon: &mut Drivers) -> String {
        fn texts(shape: &egui::Shape, out: &mut String) {
            match shape {
                egui::Shape::Text(t) => {
                    out.push_str(t.galley.text());
                    out.push('\n');
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                _ => {}
            }
        }
        let (settings, sample) = (crate::settings::Settings::default(), crate::sampler::Snapshot::default());
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| addon.settings_section(ui, &mut PageContext::new(&settings, &sample)));
        });
        let mut text = String::new();
        output.shapes.iter().for_each(|s| texts(&s.shape, &mut text));
        text
    }

    #[test]
    fn the_update_settings_show_only_when_the_update_search_is_offered() {
        let (on_open, tile) = (crate::i18n::t(system::WORDS.updates.check_on_open), "Show a tile on Summary");
        let (ctx, _) = AddonContext::recording();
        let mut offered = offering(action::Offered::ALL);
        let shown = settings_texts(&mut offered);
        assert!(shown.contains(on_open) && shown.contains(tile), "{shown}");
        offered.start(&ctx);
        let shown = settings_texts(&mut offered);
        assert!(shown.contains(on_open) && shown.contains(tile), "with the page too: {shown}");

        for mut addon in [offering(action::Offered { search_updates: false, ..action::Offered::ALL }), offering(action::Offered::NONE)] {
            let shown = settings_texts(&mut addon);
            assert!(!shown.contains(on_open) && !shown.contains(tile), "{shown}");
            assert!(shown.contains("Suggest checking the maker's site"), "the other settings stay: {shown}");
            addon.start(&ctx);
            let shown = settings_texts(&mut addon);
            assert!(!shown.contains(on_open) && !shown.contains(tile), "with the page too: {shown}");
        }
    }

    #[test]
    fn the_side_panel_shows_the_programs_it_runs_on_this_system_before_turning_it_on() {
        let (host, _) = crate::addons::AddonHost::for_tests(&serde_json::json!({ "drivers": { "enabled": false } }));
        let d = crate::addons::overview::Overview::of(&host, Some("drivers")).detail.unwrap();
        let shown: Vec<String> = requirements().programs.iter().map(|p| format!("Runs {p}")).collect();
        assert!(d.requirements.ends_with(&shown), "shown before turning it on: {:?}", d.requirements);
    }

    #[test]
    fn every_tab_and_kernel_scope_comes_back_after_turning_it_off_and_on() {
        use super::page::Scope::*;
        let (ctx, _) = AddonContext::recording();
        for (scope, name) in [(Hardware, "hardware"), (Builtin, "builtin"), (Problems, "problems"), (Kernel, "kernel"), (Store, "store"), (Filters, "filters")] {
            let mut addon = Drivers::default();
            addon.start(&ctx);
            addon.page().unwrap().drv_ui.scope = scope;
            addon.stop();
            let saved = addon.settings();
            assert_eq!(saved.get("scope").and_then(|s| s.as_str()).unwrap_or("hardware"), name, "saved by name");
            let mut next_run = Drivers::default();
            next_run.load_settings(&saved);
            next_run.start(&ctx);
            assert!(next_run.page().unwrap().drv_ui.scope == scope, "{name} comes back");
        }
        for scope in KernelScope::SHOWN {
            let mut addon = Drivers::default();
            addon.start(&ctx);
            let ui = &mut addon.page().unwrap().drv_ui;
            ui.scope = Kernel;
            ui.kernel_filter = scope;
            addon.stop();
            let saved = addon.settings();
            let mut next_run = Drivers::default();
            next_run.load_settings(&saved);
            next_run.start(&ctx);
            assert!(next_run.page().unwrap().drv_ui.kernel_filter == scope, "{} comes back: {saved}", scope.name());
        }
    }

    #[test]
    fn every_new_option_is_saved_together_and_restored_once_on_again() {
        let (ctx, _) = AddonContext::recording();
        let mut addon = Drivers::default();
        addon.load_settings(&serde_json::json!({ "virusTotal": true }));
        addon.start(&ctx);
        let page = addon.page().unwrap();
        page.drv_ui.scope = Scope::Store;
        page.restore_point = false;
        page.virustotal_consent = true;
        addon.stop();
        let saved = addon.settings();
        assert_eq!(saved, serde_json::json!({ "scope": "store", "restorePoint": false, "virusTotal": true, "virusTotalConsent": true }));
        let mut next_run = Drivers::default();
        next_run.load_settings(&saved);
        next_run.start(&ctx);
        let page = next_run.page().unwrap();
        assert!(page.drv_ui.scope == Scope::Store && !page.restore_point && page.virustotal && page.virustotal_consent);
    }

    #[test]
    fn the_tab_kernel_filter_and_show_disconnected_come_back_after_turning_it_off_and_on() {
        let (ctx, _) = AddonContext::recording();
        let mut addon = Drivers::default();
        addon.load_settings(&serde_json::Value::Null);
        addon.start(&ctx);
        assert_eq!(addon.settings(), serde_json::Value::Null, "nothing chosen, nothing saved");
        let ui = &mut addon.page().unwrap().drv_ui;
        ui.scope = Scope::Kernel;
        ui.kernel_filter = KernelScope::ThirdParty;
        ui.show_disconnected = true;
        addon.stop();
        let saved = addon.settings();
        assert_eq!(saved, serde_json::json!({ "scope": "kernel", "kernelFilter": "third-party", "showDisconnected": true }), "saved under its id while off");
        addon.start(&ctx);
        let ui = &addon.page().unwrap().drv_ui;
        assert!((ui.scope, ui.kernel_filter, ui.show_disconnected) == (Scope::Kernel, KernelScope::ThirdParty, true), "back once on again");

        let mut next_run = Drivers::default();
        next_run.load_settings(&serde_json::json!({ "scope": "builtin", "fromANewerVersion": 1 }));
        next_run.start(&ctx);
        assert!(next_run.page().unwrap().drv_ui.scope == Scope::Builtin, "read from the saved settings");
        assert_eq!(next_run.settings()["fromANewerVersion"], 1, "fields it does not know are kept");
    }

    #[test]
    fn the_problems_scope_is_saved_and_comes_back() {
        let (ctx, _) = AddonContext::recording();
        let mut addon = Drivers::default();
        addon.load_settings(&serde_json::Value::Null);
        addon.start(&ctx);
        addon.page().unwrap().drv_ui.scope = Scope::Problems;
        addon.stop();
        assert_eq!(addon.settings()["scope"], "problems");
        let mut next_run = Drivers::default();
        next_run.load_settings(&addon.settings());
        next_run.start(&ctx);
        assert!(next_run.page().unwrap().drv_ui.scope == Scope::Problems);
    }

    #[test]
    fn a_kernel_filter_saved_as_a_number_by_an_older_version_is_still_read() {
        let (ctx, _) = AddonContext::recording();
        let mut addon = Drivers::default();
        addon.load_settings(&serde_json::json!({ "scope": "kernel", "kernelFilter": 4 }));
        addon.start(&ctx);
        assert!(addon.page().unwrap().drv_ui.kernel_filter == KernelScope::FileSystem);
        assert_eq!(addon.settings()["kernelFilter"], "file-system", "saved again by name");
    }

    #[test]
    fn checking_windows_update_when_the_page_opens_is_off_by_default() {
        let (ctx, _) = AddonContext::recording();
        let (mut addon, fake) = faked();
        addon.start(&ctx);
        addon.page().unwrap().opened();
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(searches(&fake), 0, "only the list is read");

        let (mut addon, fake) = faked();
        addon.load_settings(&serde_json::json!({ "checkOnOpen": true }));
        addon.start(&ctx);
        addon.page().unwrap().opened();
        addon.page().unwrap().opened();
        until("a search is asked", || searches(&fake) == 1);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(searches(&fake), 1, "once, the first time the page opens");
        assert_eq!(addon.settings(), serde_json::json!({ "checkOnOpen": true }));
    }

    #[test]
    fn the_maker_threshold_is_three_years_by_default_and_saved_when_changed() {
        let (ctx, _) = AddonContext::recording();
        let mut addon = Drivers::default();
        addon.start(&ctx);
        assert_eq!(addon.page().unwrap().old_years, 3);
        addon.load_settings(&serde_json::json!({ "makerYears": 5 }));
        assert_eq!(addon.page().unwrap().old_years, 5, "applied to the open page");
        assert_eq!(addon.settings(), serde_json::json!({ "makerYears": 5 }));
        addon.load_settings(&serde_json::json!({ "makerYears": 0 }));
        assert_eq!(addon.page().unwrap().old_years, 1, "at least one year");
    }

    #[test]
    fn the_restore_point_option_is_on_by_default_and_remembered_when_turned_off() {
        let (ctx, _) = AddonContext::recording();
        let mut addon = Drivers::default();
        addon.start(&ctx);
        assert!(addon.page().unwrap().restore_point, "on by default");
        assert_eq!(addon.settings(), serde_json::Value::Null, "the default is not saved");
        addon.page().unwrap().restore_point = false;
        assert_eq!(addon.settings(), serde_json::json!({ "restorePoint": false }));
        addon.stop();
        addon.start(&ctx);
        assert!(!addon.page().unwrap().restore_point, "the choice comes back");
    }

    #[test]
    fn the_summary_tile_shows_only_after_a_check_by_hand_and_only_when_turned_on() {
        let (ctx, runner) = AddonContext::recording();
        let mut addon = Drivers::default();
        assert_eq!(addon.summary_lines(), None, "off: no tile");
        addon.load_settings(&serde_json::json!({ "summaryTile": true }));
        addon.start(&ctx);
        assert_eq!(addon.summary_lines(), None, "no check yet, and none is started for the tile");
        assert!(runner.launches().is_empty());

        let h = addon.page().unwrap().drv.clone();
        let mut st = h.lock();
        st.updates = Some(vec![engine::DriverUpdate::default()].into());
        st.checked_at = "09:00".into();
        drop(st);
        assert_eq!(addon.summary_lines(), None, "a check made when the page opened does not count");
        h.lock().hand_check = Some(engine::HandCheck { newer: 2, at: "14:03".into() });
        assert_eq!(addon.summary_lines(), Some(vec!["2 newer drivers".to_string(), "Last checked at 14:03".to_string()]));
        h.lock().hand_check = Some(engine::HandCheck { newer: 1, at: "14:05".into() });
        assert_eq!(addon.summary_lines().unwrap()[0], "1 newer driver");

        addon.load_settings(&serde_json::Value::Null);
        assert_eq!(addon.summary_lines(), None, "the tile is off by default");
    }

    #[test]
    fn the_summary_tile_counts_the_newer_drivers_a_search_by_hand_found() {
        let (ctx, _) = AddonContext::recording();
        let (mut addon, fake) = faked();
        addon.load_settings(&serde_json::json!({ "summaryTile": true }));
        addon.start(&ctx);
        let h = addon.page().unwrap().drv.clone();
        until("the list is read", || !h.lock().listing);
        let found = |id: &str| engine::DriverUpdate { id: id.into(), ..Default::default() };
        fake.actions.answer_search(action::Search::Found(vec![found("u1"), found("u2")]));
        h.check_updates_on_open();
        until("the search ends", || h.lock().updates.is_some() && h.lock().busy.is_none());
        assert_eq!(addon.summary_lines(), None, "a search the page started does not count");

        h.check_updates();
        until("the search by hand ends", || h.lock().hand_check.is_some());
        assert_eq!(addon.summary_lines().unwrap()[0], "2 newer drivers");

        fake.actions.answer_search(action::Search::Failed("offline".into()));
        h.check_updates();
        until("the failure is told", || h.lock().message.is_some());
        assert_eq!(addon.summary_lines().unwrap()[0], "2 newer drivers", "a failed search keeps the last count");

        fake.actions.answer_search(action::Search::Found(Vec::new()));
        h.check_updates();
        until("the empty search ends", || h.lock().hand_check.as_ref().is_some_and(|c| c.newer == 0));
        assert_eq!(addon.summary_lines().unwrap()[0], "0 newer drivers");
    }

    fn on(ctx: &AddonContext) -> Drivers {
        let mut addon = Drivers::with_no_drivers();
        addon.start(ctx);
        addon
    }

    fn hub(addon: &mut Drivers) -> Hub {
        addon.page().unwrap().drv.clone()
    }

    /// A file holding "abc" and its SHA-256.
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn abc_file(name: &str) -> String {
        let path = std::env::temp_dir().join(format!("upcm-t34-{}-{name}", std::process::id()));
        std::fs::write(&path, b"abc").unwrap();
        path.to_string_lossy().to_string()
    }

    /// Hashes the file for `purpose` and lets the page act on the result.
    fn hashed(addon: &mut Drivers, path: &str, purpose: engine::HashFor) -> Vec<Action> {
        let page = addon.page().unwrap();
        page.drv.hash_file(path.to_string(), purpose);
        until("the file is hashed", || page.drv.lock().hashed.is_some());
        let mut actions = Vec::new();
        page.settle_hash(&mut actions);
        actions
    }

    #[test]
    fn virustotal_url_is_built_only_from_a_valid_hash() {
        assert_eq!(engine::virustotal_url(ABC).as_deref(), Some(&format!("https://www.virustotal.com/gui/file/{ABC}")[..]));
        assert_eq!(engine::virustotal_url(&ABC.to_uppercase()).as_deref(), Some(&format!("https://www.virustotal.com/gui/file/{ABC}")[..]));
        assert_eq!(engine::virustotal_url("abc"), None);
        assert_eq!(engine::virustotal_url(&format!("{}/x", &ABC[..60])), None);
    }

    #[test]
    fn copy_sha256_copies_the_hash_of_the_file() {
        let (ctx, runner) = AddonContext::recording();
        let mut addon = on(&ctx);
        let actions = hashed(&mut addon, &abc_file("copy"), engine::HashFor::Copy);
        assert!(actions.contains(&Action::Copy(ABC.into())), "{actions:?}");
        assert!(runner.launches().is_empty(), "nothing is opened or sent");
    }

    #[test]
    fn a_lookup_with_the_option_off_opens_nothing() {
        let (ctx, runner) = AddonContext::recording();
        let mut addon = on(&ctx);
        hashed(&mut addon, &abc_file("off"), engine::HashFor::VirusTotal);
        assert!(addon.page().unwrap().drv_ui.confirm_virustotal.is_none(), "no consent is asked either");
        assert!(runner.launches().is_empty());
    }

    #[test]
    fn the_first_lookup_asks_and_opens_only_after_consent() {
        let (ctx, runner) = AddonContext::recording();
        let mut addon = on(&ctx);
        addon.load_settings(&serde_json::json!({ "virusTotal": true }));
        hashed(&mut addon, &abc_file("first"), engine::HashFor::VirusTotal);
        assert_eq!(addon.page().unwrap().drv_ui.confirm_virustotal.as_deref(), Some(ABC), "asked first");
        assert!(runner.launches().is_empty(), "nothing is opened before the user agrees");
    }

    #[test]
    fn a_declined_consent_opens_nothing_and_is_not_remembered() {
        let (ctx, runner) = AddonContext::recording();
        let mut addon = on(&ctx);
        addon.load_settings(&serde_json::json!({ "virusTotal": true }));
        hashed(&mut addon, &abc_file("declined"), engine::HashFor::VirusTotal);
        addon.page().unwrap().drv_ui.confirm_virustotal = None; // Cancel
        assert!(runner.launches().is_empty());
        assert!(addon.settings().get("virusTotalConsent").is_none());
    }

    #[test]
    fn after_consent_the_lookup_opens_the_page_of_the_hash_and_remembers_it() {
        let (ctx, runner) = AddonContext::recording();
        let mut addon = on(&ctx);
        addon.load_settings(&serde_json::json!({ "virusTotal": true }));
        hashed(&mut addon, &abc_file("agreed"), engine::HashFor::VirusTotal);
        let page = addon.page().unwrap();
        let sha = page.drv_ui.confirm_virustotal.take().unwrap();
        page.virustotal_consent = true; // Send SHA-256
        page.look_up_on_virustotal(sha);
        let url = format!("https://www.virustotal.com/gui/file/{ABC}");
        assert_eq!(runner.launches(), vec![Launch::Open(url.clone())]);
        assert_eq!(addon.settings()["virusTotalConsent"], true);

        // Asked once: the next lookup opens at once.
        hashed(&mut addon, &abc_file("again"), engine::HashFor::VirusTotal);
        assert_eq!(runner.launches(), vec![Launch::Open(url.clone()), Launch::Open(url)]);
    }

    #[test]
    fn the_option_and_the_consent_are_saved_and_restored() {
        let mut addon = Drivers::with_no_drivers();
        assert_eq!(addon.settings(), serde_json::Value::Null, "off by default, nothing saved");
        addon.load_settings(&serde_json::json!({ "virusTotal": true, "virusTotalConsent": true }));
        let saved = addon.settings();
        assert_eq!((saved["virusTotal"].clone(), saved["virusTotalConsent"].clone()), (true.into(), true.into()));
        let (ctx, _) = AddonContext::recording();
        let mut again = Drivers::with_no_drivers();
        again.load_settings(&saved);
        again.start(&ctx);
        let page = again.page().unwrap();
        assert!(page.virustotal && page.virustotal_consent);
    }

    #[test]
    fn hashing_after_the_add_on_was_turned_off_publishes_nothing() {
        let (ctx, _) = AddonContext::recording();
        let mut addon = on(&ctx);
        let h = hub(&mut addon);
        addon.stop();
        h.hash_file(abc_file("stopped"), engine::HashFor::Copy);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(h.lock().hashed.is_none());
    }
}

#[cfg(test)]
mod command_line_tests {
    use super::*;
    use page::Scope;

    fn args(a: &[&str]) -> Vec<String> {
        std::iter::once("app.exe").chain(a.iter().copied()).map(String::from).collect()
    }

    fn opened_with(a: &[&str]) -> (Scope, KernelScope) {
        let (ctx, _) = AddonContext::recording();
        let mut addon = Drivers::default();
        addon.start(&ctx);
        addon.command_line(&args(a));
        let ui = &addon.page().unwrap().drv_ui;
        (ui.scope, ui.kernel_filter)
    }

    #[test]
    fn a_drivers_scope_opens_kernel_modules_on_that_scope() {
        for scope in KernelScope::ALL {
            assert!(opened_with(&["--page", "Drivers", "--drivers-scope", scope.name()]) == (Scope::Kernel, scope), "{scope:?}");
        }
    }

    #[test]
    fn an_invalid_or_missing_drivers_scope_opens_the_page_as_usual() {
        assert!(opened_with(&["--drivers-scope", "everything"]) == (Scope::Hardware, KernelScope::All));
        assert!(opened_with(&["--page", "Drivers"]) == (Scope::Hardware, KernelScope::All));
    }

    #[test]
    fn a_drivers_scope_alone_opens_the_drivers_page() {
        let (mut host, runner) = crate::addons::AddonHost::for_tests(&serde_json::json!({ "drivers": { "enabled": true } }));
        assert_eq!(host.command_line(&args(&["--drivers-scope", "loaded"])).page, Some("drivers"));
        assert_eq!(host.command_line(&args(&[])).page, None);
        assert!(runner.launches().is_empty(), "nothing is launched for it");
    }

    #[test]
    fn a_drivers_scope_is_not_saved_until_the_user_picks_another_one() {
        let (ctx, _) = AddonContext::recording();
        let mut addon = Drivers::default();
        addon.load_settings(&serde_json::json!({ "scope": "builtin" }));
        addon.start(&ctx);
        assert!(addon.command_line(&args(&["--drivers-scope", "loaded"])), "asks for its page");
        assert_eq!(addon.settings(), serde_json::json!({ "scope": "builtin" }), "the saved tab stays");
        addon.stop();
        assert_eq!(addon.settings(), serde_json::json!({ "scope": "builtin" }), "also once off");

        addon.start(&ctx);
        addon.command_line(&args(&["--drivers-scope", "loaded"]));
        addon.page().unwrap().drv_ui.kernel_filter = KernelScope::ThirdParty;
        assert_eq!(addon.settings(), serde_json::json!({ "scope": "kernel", "kernelFilter": "third-party" }), "the user's own pick is saved");
    }

    #[test]
    fn every_name_of_the_page_opens_it_in_any_case() {
        let (host, _) = crate::addons::AddonHost::for_tests(&serde_json::json!({ "drivers": { "enabled": true } }));
        for name in ["drivers", "kernel-modules", "modules", "Drivers", "DRIVERS", "Kernel-Modules", "MODULES", "Modules"] {
            assert_eq!(host.landing(Some(name), "Summary", "Summary"), crate::addons::Landing::Page("drivers"), "{name}");
        }
        assert_eq!(host.landing(Some("kernel"), "Summary", "Summary"), crate::addons::Landing::Page(crate::addons::SUMMARY), "other names still fall back");
    }

    #[test]
    fn an_invalid_drivers_scope_is_told_and_leaves_the_saved_scope() {
        let (mut host, _) = crate::addons::AddonHost::for_tests(&serde_json::json!({ "drivers": { "enabled": true, "scope": "builtin" } }));
        let saved = host.settings("drivers");
        assert!(saved.is_some());
        let line = host.command_line(&args(&["--page", "modules", "--drivers-scope", "everything"]));
        assert_eq!(line.errors, vec!["everything (valid scopes: all, loaded, not-loaded, third-party, file-system)".to_string()]);
        assert_eq!(line.page, Some("drivers"), "an invalid value still opens the page");
        assert_eq!(host.settings("drivers"), saved, "the saved scope stays");

        let alone = host.command_line(&args(&["--drivers-scope", "everything"]));
        assert_eq!(alone.page, Some("drivers"), "alone it opens the page on its saved scope");
        assert_eq!(alone.errors.len(), 1);
        assert_eq!(host.settings("drivers"), saved, "the saved scope stays");

        for ok in [&["--drivers-scope", "loaded"][..], &["--drivers-scope=third-party"], &["--page", "Drivers"], &[]] {
            assert!(host.command_line(&args(ok)).errors.is_empty(), "{ok:?}");
        }
    }

    #[test]
    fn a_drivers_scope_while_off_is_ignored() {
        let mut addon = Drivers::default();
        assert!(!addon.command_line(&args(&["--drivers-scope", "loaded"])));
        assert!(addon.page().is_none());
    }
}

/// The listing adapter, through the add-on host with a fake adapter (#103).
#[cfg(test)]
mod adapter_tests {
    use super::*;
    use crate::addons::{until, AddonHost, Entry};
    use crate::sampler::Snapshot;
    use crate::settings::Settings;
    use serde_json::json;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    /// What a read answers, in order (the last answer repeats).
    type Script<T> = Mutex<VecDeque<Result<Vec<T>, String>>>;

    /// An adapter that answers from scripts and counts its calls.
    struct Fake {
        devices: Script<DeviceDriver>,
        kernel: Script<KernelDriver>,
        devices_asked: AtomicUsize,
        kernel_asked: AtomicUsize,
        actions: fake::FakeActions,
    }

    fn next<T: Clone>(script: &Script<T>) -> Result<Vec<T>, String> {
        let mut script = script.lock().unwrap();
        if script.len() > 1 {
            script.pop_front().unwrap()
        } else {
            script.front().cloned().unwrap_or_else(|| Ok(Vec::new()))
        }
    }

    impl Fake {
        fn answering(devices: Vec<Result<Vec<DeviceDriver>, String>>, kernel: Vec<Result<Vec<KernelDriver>, String>>) -> Arc<Fake> {
            Arc::new(Fake {
                devices: Mutex::new(devices.into()),
                kernel: Mutex::new(kernel.into()),
                devices_asked: AtomicUsize::new(0),
                kernel_asked: AtomicUsize::new(0),
                actions: fake::FakeActions::default(),
            })
        }
        /// An adapter whose kernel list is empty.
        fn devices(devices: Vec<Result<Vec<DeviceDriver>, String>>) -> Arc<Fake> {
            Fake::answering(devices, vec![Ok(Vec::new())])
        }
        fn devices_asked(&self) -> usize {
            self.devices_asked.load(Ordering::SeqCst)
        }
        fn kernel_asked(&self) -> usize {
            self.kernel_asked.load(Ordering::SeqCst)
        }
    }

    impl DriversAdapter for Fake {
        fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
            self.devices_asked.fetch_add(1, Ordering::SeqCst);
            next(&self.devices)
        }
        fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
            self.kernel_asked.fetch_add(1, Ordering::SeqCst);
            next(&self.kernel)
        }
        fn security(&self) -> crate::addons::drivers::engine::SecurityReading {
            crate::addons::drivers::engine::SecurityReading::unreadable("this adapter does not read the security settings")
        }
        fn store(&self) -> Result<Vec<crate::addons::drivers::store::StorePackage>, String> {
            Err("this adapter does not read the driver store".into())
        }
        fn filters(&self) -> crate::addons::drivers::filters::FilterRead {
            crate::addons::drivers::filters::FilterRead::Failed("this adapter does not list filters".into())
        }
        fn signature(&self, _path: &str) -> crate::addons::drivers::signature::Signature {
            crate::addons::drivers::signature::Signature::CouldNotCheck("this adapter does not check signatures".into())
        }
        crate::addons::drivers::fake::fake_actions!(actions);
    }

    fn device(name: &str) -> DeviceDriver {
        DeviceDriver { instance_id: name.into(), name: name.into(), class: "Display".into(), provider: "Acme".into(), present: true, third_party: true, ..Default::default() }
    }

    fn host_with(adapter: &Arc<Fake>, section: serde_json::Value) -> (AddonHost, Arc<crate::platform::RecordingRunner>) {
        let adapter: Arc<dyn DriversAdapter> = adapter.clone();
        let entries = vec![Entry::Addon(Box::new(Drivers::with_adapter(adapter)))];
        AddonHost::for_tests_with(entries, &json!({ "drivers": section }))
    }

    fn on(adapter: &Arc<Fake>) -> AddonHost {
        host_with(adapter, json!({ "enabled": true })).0
    }

    /// Every text of one frame of the page, as the user sees it.
    fn shown(host: &mut AddonHost) -> String {
        fn texts(shape: &egui::Shape, out: &mut String) {
            match shape {
                egui::Shape::Text(t) => {
                    out.push_str(t.galley.text());
                    out.push('\n');
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                _ => {}
            }
        }
        let (settings, sample) = (Settings::default(), Snapshot::default());
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut text = String::new();
        // Two passes: the first one only sizes what the page lays out.
        for _ in 0..2 {
            text.clear();
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    host.ui("drivers", ui, &mut PageContext::new(&settings, &sample));
                });
            });
            output.shapes.iter().for_each(|s| texts(&s.shape, &mut text));
        }
        text
    }

    #[test]
    fn opening_the_page_reads_devices_and_kernel_drivers_once() {
        let adapter = Fake::devices(vec![Ok(vec![device("Alpha GPU")])]);
        let mut host = on(&adapter);
        until("the row is shown", || shown(&mut host).contains("Alpha GPU"));
        shown(&mut host);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!((adapter.devices_asked(), adapter.kernel_asked()), (1, 1), "drawing the page again reads nothing more");
    }

    #[test]
    fn the_tabs_follow_the_adapters_third_party_answer_not_the_makers_name() {
        // Apple's own on a Mac, Microsoft's dock a third-party one there.
        let rows = || vec![DeviceDriver { provider: "Apple".into(), third_party: false, ..device("Own Bus") }, DeviceDriver { provider: "Microsoft Corporation".into(), ..device("Surface Dock") }];
        let (mut hardware, _) = host_with(&Fake::devices(vec![Ok(rows())]), json!({ "enabled": true, "settings": { "scope": "hardware" } }));
        until("the third-party row is shown", || shown(&mut hardware).contains("Surface Dock"));
        assert!(!shown(&mut hardware).contains("Own Bus"), "the system's own device is not third party");
        let (mut builtin, _) = host_with(&Fake::devices(vec![Ok(rows())]), json!({ "enabled": true, "settings": { "scope": "builtin" } }));
        until("the built-in row is shown with its maker", || shown(&mut builtin).contains("Own Bus"));
        assert!(shown(&mut builtin).contains("Apple"), "its maker is shown");
        assert!(!shown(&mut builtin).contains("Surface Dock"));
    }

    #[test]
    fn a_failed_device_read_shows_its_reason() {
        let adapter = Fake::devices(vec![Err("the listing broke".into())]);
        let mut host = on(&adapter);
        until("the failure is shown", || shown(&mut host).contains("the listing broke"));
        assert!(shown(&mut host).contains("Drivers could not be enumerated"));
    }

    #[test]
    fn a_failed_device_read_drops_the_old_rows() {
        let adapter = Fake::devices(vec![Ok(vec![device("Alpha GPU")]), Err("the listing broke".into())]);
        let mut host = on(&adapter);
        until("the first read is shown", || shown(&mut host).contains("Alpha GPU"));
        assert!(host.refresh("drivers"));
        until("the failure is shown", || shown(&mut host).contains("the listing broke"));
        assert!(!shown(&mut host).contains("Alpha GPU"), "the old rows are gone");
    }

    #[test]
    fn a_successful_read_clears_the_error() {
        let adapter = Fake::devices(vec![Err("the listing broke".into()), Ok(vec![device("Beta NIC")])]);
        let mut host = on(&adapter);
        until("the failure is shown", || shown(&mut host).contains("the listing broke"));
        assert!(host.refresh("drivers"));
        until("the new rows are shown", || shown(&mut host).contains("Beta NIC"));
        let page = shown(&mut host);
        assert!(!page.contains("the listing broke") && !page.contains("could not be enumerated"), "the error is cleared: {page}");
    }

    #[test]
    fn a_failed_kernel_read_shows_its_reason_on_the_kernel_tab() {
        let adapter = Fake::answering(vec![Ok(vec![device("Alpha GPU")])], vec![Err("the service manager refused".into())]);
        let (mut host, _) = host_with(&adapter, json!({ "enabled": true, "settings": { "scope": "kernel" } }));
        until("the failure is shown", || shown(&mut host).contains("the service manager refused"));
        assert!(shown(&mut host).contains("Drivers could not be enumerated"));
        assert_eq!(adapter.kernel_asked(), 1);
    }

    #[test]
    fn an_adapter_that_answers_unavailable_shows_as_unavailable_and_never_as_an_empty_list() {
        // The add-on asks no availability facility: the adapter answers why.
        let unavailable = "Not available on this system.".to_string();
        let adapter = Fake::answering(vec![Err(unavailable.clone())], vec![Err(unavailable)]);
        let mut host = on(&adapter);
        until("the unavailable state is shown", || shown(&mut host).contains("Not available on this system."));
        let page = shown(&mut host);
        assert!(!page.contains("No drivers were reported"), "not an empty list: {page}");
        assert_eq!((adapter.devices_asked(), adapter.kernel_asked()), (1, 1), "the adapter is asked, and it answers");
    }

    #[test]
    fn turned_off_refresh_asks_the_adapter_nothing() {
        let adapter = Fake::devices(vec![Ok(vec![device("Alpha GPU")])]);
        let (mut host, _) = host_with(&adapter, json!({ "enabled": false }));
        assert!(!host.refresh("drivers"), "no page to refresh");
        assert_eq!(shown(&mut host), "", "nothing is drawn");
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!((adapter.devices_asked(), adapter.kernel_asked()), (0, 0));
    }

    #[test]
    fn the_report_section_reads_the_devices_and_lists_only_the_ones_with_a_problem() {
        use crate::addons::ReportSection;
        let broken = DeviceDriver { problem: 28, ..device("Broken NIC") };
        let adapter: Arc<dyn DriversAdapter> = Fake::devices(vec![Ok(vec![broken, device("Alpha GPU")])]);
        let mut d = Drivers::with_adapter(adapter);
        d.start(&AddonContext::recording().0);
        assert_eq!(d.report_section(), crate::addons::report::Section::failed(REPORT_TITLE, REPORT_READING), "asked first, it starts reading");
        until("the devices are read", || d.report_section().failure.is_none());
        let section = d.report_section();
        assert_eq!(section.rows, [crate::addons::report::Row::plain("Broken NIC", problems::row_text(&DeviceDriver { problem: 28, ..device("Broken NIC") }))]);
    }

    #[test]
    fn opening_every_tab_reads_with_normal_rights_and_launches_nothing() {
        let broken = DeviceDriver { problem: 28, ..device("Broken NIC") };
        let adapter = Fake::devices(vec![Ok(vec![broken, device("Alpha GPU")])]);
        for scope in ["hardware", "builtin", "problems", "kernel", "store", "filters"] {
            let (mut host, runner) = host_with(&adapter, json!({ "enabled": true, "settings": { "scope": scope } }));
            until("the page is drawn", || !shown(&mut host).is_empty());
            std::thread::sleep(std::time::Duration::from_millis(50));
            assert!(runner.launches().is_empty(), "{scope}: no PowerShell, no elevation prompt: {:?}", runner.launches());
        }
    }

    #[test]
    fn update_offers_are_matched_against_the_drivers_a_refresh_just_listed() {
        let installed = |version: &str| DeviceDriver { hardware_ids: vec![r"PCI\VEN_1".into()], version: version.into(), date: "2020-01-01".into(), ..device("Alpha GPU") };
        let adapter = Fake::devices(vec![Ok(vec![installed("1.0.0.0")]), Ok(vec![installed("2.0.0.0")])]);
        let offer = engine::DriverUpdate { id: "u1".into(), title: "Acme GPU (2.0.0.0)".into(), hardware_id: r"PCI\VEN_1".into(), date: "2024-01-01".into(), version: "2.0.0.0".into(), ..Default::default() };
        adapter.actions.answer_search(action::Search::Found(vec![offer]));
        let (mut host, _) = host_with(&adapter, json!({ "enabled": true, "settings": { "checkOnOpen": true } }));

        until("the offer is newer than the installed driver", || shown(&mut host).contains("New: 2.0.0.0"));

        assert!(host.refresh("drivers"));
        until("the refresh lists the driver the offer now equals", || !shown(&mut host).contains("New: 2.0.0.0"));
        let page = shown(&mut host);
        assert!(page.contains("Up to date"), "{page}");
        assert!(page.contains(&page::fill(crate::i18n::t(system::WORDS.updates.older_offer), &["2.0.0.0"])), "{page}");
        assert_eq!(adapter.devices_asked(), 2);
    }

    /// An adapter whose security band answers `security`.
    struct Secure(engine::SecurityReading);

    impl DriversAdapter for Secure {
        fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
            Ok(vec![device("Alpha GPU")])
        }
        fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
            Ok(Vec::new())
        }
        fn security(&self) -> engine::SecurityReading {
            self.0.clone()
        }
        fn store(&self) -> Result<Vec<crate::addons::drivers::store::StorePackage>, String> {
            Err("this adapter does not read the driver store".into())
        }
        fn filters(&self) -> crate::addons::drivers::filters::FilterRead {
            crate::addons::drivers::filters::FilterRead::Failed("this adapter does not list filters".into())
        }
        fn signature(&self, _path: &str) -> crate::addons::drivers::signature::Signature {
            crate::addons::drivers::signature::Signature::CouldNotCheck("this adapter does not check signatures".into())
        }
        crate::addons::drivers::fake::fake_actions!();
    }

    fn secure_host(memory: engine::Reading, blocklist: engine::Reading) -> AddonHost {
        let adapter: Arc<dyn DriversAdapter> = Arc::new(Secure(engine::SecurityReading { kernel_isolation: memory, signing_policy: blocklist }));
        let entries = vec![Entry::Addon(Box::new(Drivers::with_adapter(adapter)))];
        AddonHost::for_tests_with(entries, &json!({ "drivers": { "enabled": true } })).0
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_a_mac_the_security_strip_shows_sip_and_gatekeeper() {
        use engine::Reading::Value;
        let mut host = secure_host(Value(1), Value(0));
        until("the strip is read", || shown(&mut host).contains("Gatekeeper is off"));
        let page = shown(&mut host);
        assert!(page.contains("System Integrity Protection:") && page.contains("Gatekeeper:") && page.contains("Open Privacy & Security"), "{page}");
        assert!(!page.contains("Windows Security") && !page.contains("Memory integrity"), "{page}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_the_security_strip_names_no_system_and_has_no_link() {
        use engine::Reading::Value;
        let mut host = secure_host(Value(1), Value(0));
        until("the strip is read", || shown(&mut host).contains("Kernel protection is off"));
        let page = shown(&mut host);
        assert!(page.contains("Driver signature checks:") && page.contains("Read-only: this page never changes them."), "{page}");
        // The strip only: the rest of the page's words are proven by the
        // headless check (src/app/system_words.rs).
        for other in ["Windows Security", "Memory integrity", "blocklist", "Open Privacy", "Gatekeeper"] {
            assert!(!page.contains(other), "no {other:?} on Linux: {page}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_security_strip_shows_each_state_with_its_own_text() {
        use engine::Reading::{Failed, Value};
        let mut host = secure_host(Value(1), Value(0));
        until("the strip is read", || shown(&mut host).contains("The blocklist is off"));
        let page = shown(&mut host);
        assert!(page.contains("Security") && page.contains("Memory integrity:") && page.contains("On") && page.contains("Off"), "{page}");
        assert!(page.contains("The blocklist is off: Windows does not block known vulnerable drivers."), "{page}");
        assert!(page.contains("Open Windows Security") && page.contains("Read-only: change them in Windows Security."), "{page}");

        let mut host = secure_host(Failed("access is denied".into()), Failed("access is denied".into()));
        until("the unreadable strip is shown", || shown(&mut host).contains("could not be read"));
        let page = shown(&mut host);
        assert!(page.contains("Windows did not let us read these settings, so we do not guess."), "{page}");
        assert!(!page.contains("Memory integrity is off") && !page.contains("The blocklist is off"), "an unreadable value is never shown as off: {page}");

        // A missing value is filled in by the adapter (`windows_listing`), so
        // the band only ever shows a value or a failed read.
        let mut host = secure_host(windows_listing::memory_integrity_reading(None), Value(1));
        until("the missing memory integrity value is shown as off", || shown(&mut host).contains("Memory integrity is off"));
        let page = shown(&mut host);
        assert!(!page.contains("Not set") && !page.contains("could not be read"), "a missing value is off, as Windows Security shows it: {page}");
    }

    /// An adapter whose Filter Manager read answers `filters`.
    struct Filtered(filters::FilterRead);

    impl DriversAdapter for Filtered {
        fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
            Ok(vec![device("Alpha GPU")])
        }
        fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
            Ok(Vec::new())
        }
        fn filters(&self) -> filters::FilterRead {
            self.0.clone()
        }
        fn security(&self) -> crate::addons::drivers::engine::SecurityReading {
            crate::addons::drivers::engine::SecurityReading::unreadable("this adapter does not read the security settings")
        }
        fn store(&self) -> Result<Vec<crate::addons::drivers::store::StorePackage>, String> {
            Err("this adapter does not read the driver store".into())
        }
        fn signature(&self, _path: &str) -> crate::addons::drivers::signature::Signature {
            crate::addons::drivers::signature::Signature::CouldNotCheck("this adapter does not check signatures".into())
        }
        crate::addons::drivers::fake::fake_actions!();
    }

    fn filters_host(read: filters::FilterRead) -> AddonHost {
        let adapter: Arc<dyn DriversAdapter> = Arc::new(Filtered(read));
        let entries = vec![Entry::Addon(Box::new(Drivers::with_adapter(adapter)))];
        AddonHost::for_tests_with(entries, &json!({ "drivers": { "enabled": true, "settings": { "scope": "filters" } } })).0
    }

    #[test]
    fn the_filter_drivers_tab_lists_name_altitude_instances_and_frame_and_has_no_action() {
        let list = vec![
            filters::FilterDriver { name: "WdFilter".into(), altitude: "328010".into(), instances: 5, frame: 0 },
            filters::FilterDriver { name: "bindflt".into(), altitude: "409800".into(), instances: 1, frame: 0 },
        ];
        let mut host = filters_host(filters::FilterRead::Filters(list));
        until("the filters are shown", || shown(&mut host).contains("WdFilter"));
        let page = shown(&mut host);
        for want in ["Filter drivers", "Filter\n", "Altitude", "Instances", "Frame", "bindflt", "409800", "328010", crate::i18n::t(filters::FILTERS_INTRO), crate::i18n::t(filters::FILTERS_READ_ONLY), crate::i18n::t(filters::FILTERS_SIDE)] {
            assert!(page.contains(want), "{want:?} in {page}");
        }
        assert!(!page.contains("Unload") && !page.contains("Alpha GPU"), "no action, and no device rows here: {page}");
    }

    #[test]
    fn filters_that_need_administrator_rights_show_the_message_and_no_list() {
        let mut host = filters_host(filters::FilterRead::NeedsAdmin);
        until("the message is shown", || shown(&mut host).contains("Needs administrator rights to list filters."));
        assert!(!shown(&mut host).contains("Altitude"), "no table without a list");
    }

    #[test]
    fn an_adapter_without_a_filter_read_says_the_filters_could_not_be_listed() {
        let adapter = Fake::devices(vec![Ok(vec![device("Alpha GPU")])]);
        let (mut host, _) = host_with(&adapter, json!({ "enabled": true, "settings": { "scope": "filters" } }));
        until("the failure is shown", || shown(&mut host).contains("Filters could not be listed"));
        assert!(shown(&mut host).contains("this adapter does not list filters"));
    }

    #[test]
    fn an_adapter_without_a_security_read_shows_it_as_unreadable() {
        let adapter = Fake::devices(vec![Ok(vec![device("Alpha GPU")])]);
        let mut host = on(&adapter);
        let unreadable = crate::i18n::t(engine::security_words().both_unreadable);
        until("the strip is shown", || shown(&mut host).contains(unreadable));
    }

    #[test]
    fn the_security_link_opens_the_settings_page_of_this_system_and_nothing_else() {
        let (ctx, runner) = AddonContext::recording();
        let mut addon = Drivers::with_no_drivers();
        addon.start(&ctx);
        addon.page().unwrap().open_security_settings();
        // No link where the band has no settings page (Linux).
        let opened: Vec<_> = engine::security_words().link.map(|(_, to)| crate::platform::Launch::Open(to.into())).into_iter().collect();
        assert_eq!(runner.launches(), opened);
    }
}
