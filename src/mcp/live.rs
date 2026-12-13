//! The readers of the running app: what its pages show, read from the
//! endpoint's threads without holding up the UI.

use super::Readers;
use crate::app_history::AppHistory;
use crate::availability::Availability;
use crate::sampler::{LatestSnapshot, Snapshot};
use crate::system_lists::SystemLists;
use std::sync::Arc;

/// The app's latest snapshot, this system's facilities and the system
/// lists the Services and Startup apps pages read.
pub struct Live {
    pub latest: LatestSnapshot,
    pub availability: Availability,
    pub system: Arc<dyn SystemLists + Send + Sync>,
    /// The App history page's totals (clones share them).
    pub history: AppHistory,
}

impl Readers for Live {
    fn snapshot(&self) -> Snapshot {
        (*self.latest.get()).clone()
    }

    fn availability(&self) -> Availability {
        self.availability
    }

    fn system_facts(&self, snapshot: &Snapshot) -> Vec<(&'static str, String)> {
        crate::page_system::facts(snapshot, self.availability, None)
    }

    fn system_lists(&self) -> &dyn SystemLists {
        &*self.system
    }

    fn app_history(&self) -> super::app_history::Totals {
        super::app_history::Totals { programs: self.history.usage(), counted_for: self.history.since().elapsed() }
    }
}
