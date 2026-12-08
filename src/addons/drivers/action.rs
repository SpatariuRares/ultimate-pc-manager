//! What the Drivers adapter's actions answer: one typed outcome per action,
//! never a script's raw output. Each system's adapter fills them in its own
//! words; the shared engine turns them into the page's state.

use super::engine::DriverUpdate;
use super::store::PackageRun;

/// What the system's Drivers adapter offers: one switch per action family,
/// and whether it reads the driver store and the filter drivers. The page
/// shows a menu entry, button, tab, setting or export column exactly when
/// what it needs is offered; anything else is hidden, never greyed
/// (ADR-0001).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offered {
    /// Searching for driver updates (with the update-check settings and the
    /// update column of the list and the export).
    pub search_updates: bool,
    /// Installing the driver updates found.
    pub install_updates: bool,
    /// Installing a driver package the user picks.
    pub install_package: bool,
    /// Removing driver store packages.
    pub remove_packages: bool,
    /// Backing up (exporting) driver store packages.
    pub back_up_packages: bool,
    /// Disabling, enabling, restarting and rolling back a device.
    pub device_actions: bool,
    /// Opening the system's device manager (Windows' Device Manager).
    pub device_manager: bool,
    /// Scanning for hardware changes.
    pub scan_hardware: bool,
    /// Unloading a kernel driver.
    pub unload: bool,
    /// Reading the driver store (its tab, and a driver's package folder).
    pub reads_store: bool,
    /// Reading the file-system filter drivers (their tab).
    pub reads_filters: bool,
}

impl Offered {
    /// Nothing: no driver action, no driver store and no filter drivers.
    #[cfg_attr(windows, allow(dead_code))] // see "Answers by system" below
    pub const NONE: Offered = Offered {
        search_updates: false,
        install_updates: false,
        install_package: false,
        remove_packages: false,
        back_up_packages: false,
        device_actions: false,
        device_manager: false,
        scan_hardware: false,
        unload: false,
        reads_store: false,
        reads_filters: false,
    };
    /// Every action family, the driver store and the filter drivers.
    #[cfg_attr(not(windows), allow(dead_code))] // see "Answers by system" below
    pub const ALL: Offered = Offered {
        search_updates: true,
        install_updates: true,
        install_package: true,
        remove_packages: true,
        back_up_packages: true,
        device_actions: true,
        device_manager: true,
        scan_hardware: true,
        unload: true,
        reads_store: true,
        reads_filters: true,
    };
}

// Answers by system. Each system's adapter builds only the answers it gives,
// so outside tests some are never built on a given system: macOS answers
// every action `Unsupported` and offers `Offered::NONE`, Linux answers every
// action but Unload and the update search and install `Unsupported`, so most other answers and `Offered::ALL`
// are Windows-only today; the Windows adapter
// offers every action, so `Unsupported` and `Offered::NONE` are never built
// there. The allows below are tied to those systems, so a Windows build
// still warns about any other answer nobody builds, and the other systems
// warn about an unused `Unsupported`.

/// What a search for driver updates found.
#[derive(Clone, Debug)]
#[cfg_attr(not(windows), allow(dead_code))] // see "Answers by system" above
pub enum Search {
    /// The updates the system offers (none is an empty list).
    Found(Vec<DriverUpdate>),
    /// The search failed or was stopped: why.
    Failed(String),
    /// This system has no update search.
    #[cfg_attr(windows, allow(dead_code))] // see "Answers by system" above
    Unsupported,
}

/// How an action that changes the system ended.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))] // see "Answers by system" above
pub enum Outcome<T> {
    /// The action ran; what it reported (which may be its own failure).
    Ran(Ran<T>),
    /// The action could not be started: why.
    Failed(String),
    /// The administrator prompt was dismissed, so nothing ran: what to tell.
    Cancelled(String),
    /// The restore point asked for could not be made, so the change did not
    /// run: why (the page asks whether to go on without one).
    RestoreRefused(String),
    /// This system has no such action.
    #[cfg_attr(windows, allow(dead_code))] // see "Answers by system" above
    Unsupported,
}

/// What an action that ran reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ran<T> {
    /// The restore point's message, when one was asked for and made.
    pub restore_note: Option<String>,
    /// The system needs a restart to finish the change.
    pub restart: bool,
    /// What the action itself reported.
    pub value: T,
}

/// A tool's verdict, in this system's words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub message: String,
    /// The message tells a failure.
    pub error: bool,
    /// The tool's own text (empty when it printed nothing).
    pub output: String,
}

/// What installing driver updates reported.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdatesInstalled {
    /// The ids of the updates now installed.
    pub installed: Vec<String>,
    pub message: String,
    /// The message tells a failure.
    pub error: bool,
}

/// What removing or exporting driver store packages did with each one, in
/// the order run, or why the tool's result could not be read.
pub type PackageRuns = Result<Vec<PackageRun>, String>;

/// Asks `adapter` for every action and checks each one answers
/// "unsupported" and that none is offered (a system without driver actions:
/// macOS).
#[cfg(all(test, target_os = "macos"))]
pub fn assert_every_action_unsupported(adapter: &dyn super::DriversAdapter) {
    use super::engine::DeviceAction;
    assert_eq!(adapter.offers(), Offered::NONE, "no family, no store and no filters are offered");
    let names = vec!["x".to_string()];
    assert!(matches!(adapter.search_updates(&std::sync::atomic::AtomicBool::new(false)), Search::Unsupported));
    assert_eq!(adapter.install_updates(&names, true), Outcome::Unsupported);
    assert_eq!(adapter.install_package("x.inf", true), Outcome::Unsupported);
    assert_eq!(adapter.remove_packages(&names, false, true), Outcome::Unsupported);
    assert_eq!(adapter.export_packages(&names, "backup"), Outcome::Unsupported);
    for action in [DeviceAction::Disable, DeviceAction::Enable, DeviceAction::Restart, DeviceAction::Rollback] {
        assert_eq!(adapter.device_action(action, "PCI\\X", true), Outcome::Unsupported, "{action:?}");
    }
    assert_eq!(adapter.scan_hardware(), Outcome::Unsupported);
    assert_eq!(adapter.unload("x"), Outcome::Unsupported);
}
