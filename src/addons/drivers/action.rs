//! What the Drivers adapter's actions answer: one typed outcome per action,
//! never a script's raw output. Each system's adapter fills them in its own
//! words; the shared engine turns them into the page's state.

// The engine still runs its own jobs: these are read only by tests until
// it asks the adapter for its actions (spec #201).
#![cfg_attr(not(test), allow(dead_code))]

use super::engine::DriverUpdate;
use super::store::PackageRun;

/// What a search for driver updates found.
#[derive(Clone, Debug)]
pub enum Search {
    /// The updates the system offers (none is an empty list).
    Found(Vec<DriverUpdate>),
    /// The search failed or was stopped: why.
    Failed(String),
    /// This system has no update search.
    Unsupported,
}

/// How an action that changes the system ended.
#[derive(Clone, Debug, PartialEq, Eq)]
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
/// "unsupported" (a system without driver actions: macOS and Linux).
#[cfg(all(test, not(windows)))]
pub fn assert_every_action_unsupported(adapter: &dyn super::DriversAdapter) {
    use super::engine::DeviceAction;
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
