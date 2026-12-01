//! macOS: the system counters. Each reader adds its `CounterSet`s in
//! [`Counters::read`], from its own submodule:
//! - memory ([`memory`]): the Mach VM statistics, the swap and the pressure level;
//! - disks (`disk`): the I/O Kit block-storage statistics.

pub(crate) mod memory;

use std::time::Instant;

use crate::sensors::model::CounterSet;

mod disk;

/// The system counters query: the previous tallies, to say what happened since.
pub struct Counters {
    memory: memory::Reader,
    disks: disk::Previous,
}

impl Counters {
    pub fn open() -> Self {
        Counters { memory: memory::Reader::default(), disks: None }
    }

    /// The Mach VM statistics every Mac has.
    pub fn availability(&self) -> Result<(), String> {
        Ok(())
    }

    /// What the counters count now.
    pub fn read(&mut self) -> Option<Vec<CounterSet>> {
        let mut sets = self.memory.read(Instant::now());
        sets.extend(disk::read(&mut self.disks));
        Some(sets)
    }
}
