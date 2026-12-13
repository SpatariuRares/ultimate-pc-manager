//! The readers of the running app: what its pages show, read from the
//! endpoint's threads without holding up the UI.

use super::Readers;
use crate::availability::Availability;
use crate::sampler::{LatestSnapshot, Snapshot};

/// The app's latest snapshot and this system's facilities.
pub struct Live {
    pub latest: LatestSnapshot,
    pub availability: Availability,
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
}
