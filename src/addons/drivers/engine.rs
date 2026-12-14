//! Drivers: the shared engine behind the Drivers page, on every supported
//! system (ADR-0001).
//!
//! - It holds what the page shows: the devices and their drivers, the
//!   kernel drivers (kernel modules and extensions), the driver store, the
//!   filter drivers, the security settings, the signatures and the driver
//!   updates found.
//! - Everything is read through the system's Drivers adapter
//!   ([`DriversAdapter`]); a system without an adapter answers why, and the
//!   page shows it as unavailable, never as an empty list.
//! - Every change (installing updates or a driver package, removing or
//!   backing up store packages, the device actions, scanning for hardware
//!   changes and unloading a driver) is asked of the adapter ([`Hub::act`]),
//!   one job at a time, and its typed outcome goes into the state. The
//!   engine runs no program and no script of its own, and its words that
//!   depend on the system come from that system's module ([`words`]).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::i18n::{t as tr, tf, tn};
use crate::platform::install_queue::{Request, Work};
use crate::platform::series::{Run, Series};
use crate::platform::{AddonContext, Generation};

use super::action::{Outcome, PackageRuns, Search, Told, UpdatesInstalled};
use super::signature::{Signature, SignatureBook};
use super::store::{self, StorePackage};
use super::DriversAdapter;

mod model;
pub use model::*;
mod state;
pub use state::*;
mod hub;
#[cfg(test)]
use hub::*;
mod jobs;
mod updates;
pub use updates::*;
mod security;
pub use security::*;

#[derive(Clone)]
pub struct Hub {
    st: Arc<Mutex<State>>,
    /// The add-on's context: the app's install queue.
    ctx: AddonContext,
    /// Where the devices and kernel drivers are read from.
    adapter: Arc<dyn DriversAdapter>,
    /// Runs the listing, the search and the installs one at a time.
    /// Stopped once by [`Hub::stop`]: from then on its work publishes
    /// nothing and no new work starts; driver installs are not cut short.
    series: Series<State>,
    /// Set by [`Hub::stop`]: ends a running update search at once.
    halt: Arc<AtomicBool>,
    /// The signature checks: their cache and whether a pass is running.
    signing: Arc<Signing>,
}

/// How many results the signature pass publishes at a time.
const SIGNATURE_BATCH: usize = 16;

/// A file as the signature cache knows it: its path, size and modification
/// time. A file that changed is checked again.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Stamp {
    path: String,
    size: u64,
    modified: Option<std::time::SystemTime>,
}

#[derive(Default)]
struct Signing {
    /// The results worth keeping; a failed check is tried again later.
    cache: Mutex<HashMap<Stamp, Signature>>,
    /// A pass runs on its background thread.
    running: AtomicBool,
}

/// One job asking the adapter for an action (see [`Hub::act`]).
struct ActionJob {
    /// What the page shows while it runs.
    busy: String,
    /// It ends before the add-on turns off (see [`Hub::spawn`]).
    uninterruptible: bool,
    /// Asks the app's install queue for a turn first (an install).
    queue: Option<Vec<(String, String)>>,
    /// What "Continue" runs again when the restore point was refused; none
    /// for an action that makes no restore point.
    redo: Option<Redo>,
}

/// What a finished job puts into the state.
struct Finish {
    message: (String, bool),
    reboot: bool,
    /// The tool's text; `None` keeps the last one.
    output: Option<String>,
    /// The change may have happened: the lists are read again (never after
    /// a dismissed prompt).
    refresh: bool,
    /// Anything else the outcome changes in the state.
    edit: Option<Box<dyn FnOnce(&mut State) + Send>>,
}

/// The install queue's items for installing the updates `ids`.
pub(super) fn update_queue_items(ids: &[String]) -> Vec<(String, String)> {
    ids.iter().map(|id| (UPDATE_SOURCE.to_string(), id.clone())).collect()
}

/// "4.22.1.0" -> [4, 22, 1, 0]; None when it is not a dotted version.
pub(super) fn parse_version(v: &str) -> Option<Vec<u64>> {
    let parts: Option<Vec<u64>> = v.trim().split('.').map(|p| p.parse().ok()).collect();
    parts.filter(|p| !p.is_empty())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod kernel_scope_tests;

/// Signature checks in the hub (#25): background, cached and stopped with
/// the add-on.
#[cfg(test)]
mod signature_tests;

/// Searching for driver updates, by hand and when the page opens, through
/// the adapter fake.
#[cfg(test)]
mod search_tests;

#[cfg(test)]
mod check_tests;

#[cfg(test)]
mod listing_tests;

/// What the page offers for unloading a kernel driver, and its states.
#[cfg(test)]
mod outcome_tests;

/// The Security band: which state a value shows, what the band says, and
/// the read through the hub (#32).
#[cfg(test)]
mod security_tests;

/// The driver store is read with the listing, with normal rights (#26).
#[cfg(test)]
mod store_tests;
