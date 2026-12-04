//! macOS: the system counters. Each reader adds its `CounterSet`s in
//! [`Counters::read`]:
//! - kernel time per processor and in total, from the Mach host processor
//!   information (see `proc_stat::macos`);
//! - memory ([`memory`]): the Mach VM statistics, the swap and the pressure level;
//! - disks (`disk`): the I/O Kit block-storage statistics.

/// The system facilities the system counters implement on macOS: none, there
/// is no commit charge.
pub const FACILITIES: &[crate::availability::SystemFacility] = &[];

pub(crate) mod memory;

use std::time::Instant;

use crate::sensors::model::CounterSet;
use crate::sensors::proc_stat::Stat;

pub(crate) mod disk;

/// The system counters query: the previous tallies, to say what happened since.
pub struct Counters {
    previous: Option<Stat>,
    memory: memory::Reader,
    disks: disk::Previous,
}

impl Counters {
    pub fn open() -> Self {
        Counters { previous: None, memory: memory::Reader::default(), disks: None }
    }

    /// The Mach host processor tallies and VM statistics every Mac has.
    pub fn availability(&self) -> Result<(), String> {
        match crate::sensors::proc_stat::macos::read_ticks() {
            Some(_) => Ok(()),
            None => Err(crate::sensors::proc_stat::UNREADABLE.into()),
        }
    }

    /// What the counters count now; `None` when the kernel's tallies cannot be read.
    pub fn read(&mut self) -> Option<Vec<CounterSet>> {
        let now = crate::sensors::proc_stat::macos::read_ticks()?;
        let before = self.previous.replace(now.clone());
        let mut sets = vec![crate::sensors::proc_stat::macos::kernel_counter(before.as_ref(), &now)];
        sets.extend(self.memory.read(Instant::now()));
        sets.extend(disk::read(&mut self.disks));
        Some(sets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_mac_counts_kernel_time_per_processor_from_the_second_read() {
        let mut c = Counters::open();
        assert_eq!(c.availability(), Ok(()));
        let first = c.read().expect("the tallies");
        assert!(first[0].instances.is_empty(), "a rate needs a span");
        std::thread::sleep(std::time::Duration::from_millis(50));
        let second = c.read().expect("the tallies");
        let n = std::thread::available_parallelism().map_or(0, |n| n.get());
        assert_eq!(second[0].key, crate::perfdata::counter::KERNEL);
        assert!(second[0].instance("_Total").is_some(), "{:?}", second[0]);
        assert!(second[0].instances.len() <= n + 1);
    }
}
