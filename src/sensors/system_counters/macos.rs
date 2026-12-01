//! macOS: the system counters. Each reader adds its `CounterSet`s in
//! [`Counters::read`], from its own submodule:
//! - disks (`disk`): the I/O Kit block-storage statistics.

use crate::sensors::model::CounterSet;

mod disk;

/// The system counters query: the previous tallies, to say what happened since.
pub struct Counters {
    disks: disk::Previous,
}

impl Counters {
    pub fn open() -> Self {
        Counters { disks: None }
    }

    pub fn availability(&self) -> Result<(), String> {
        Ok(())
    }

    /// What the counters count now.
    pub fn read(&mut self) -> Option<Vec<CounterSet>> {
        let mut sets = Vec::new();
        sets.extend(disk::read(&mut self.disks));
        Some(sets)
    }
}
