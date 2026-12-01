//! macOS: the system counters. Today: the memory counters (see [`memory`]).
//! Each further reader adds its `CounterSet`s in [`Counters::read`].

pub(crate) mod memory;

use std::time::Instant;

use crate::sensors::model::CounterSet;

/// The system counters query: each reader's previous tallies.
pub struct Counters {
    memory: memory::Reader,
}

impl Counters {
    pub fn open() -> Self {
        Counters { memory: memory::Reader::default() }
    }

    /// The Mach VM statistics every Mac has.
    pub fn availability(&self) -> Result<(), String> {
        Ok(())
    }

    /// What the counters count now; `None` when nothing could be read.
    pub fn read(&mut self) -> Option<Vec<CounterSet>> {
        let sets = self.memory.read(Instant::now());
        (!sets.is_empty()).then_some(sets)
    }
}
