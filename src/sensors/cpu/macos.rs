//! macOS: the processor's utilisation from the Mach host processor
//! information (see `proc_stat::macos`). Its clocks need root (`powermetrics`), so the
//! sample has none and the pages hide them (`SystemFacility::CpuClocks`).

/// The system facilities the processor reader implements on macOS: none, its
/// clocks need root (`powermetrics`).
pub const FACILITIES: &[crate::availability::SystemFacility] = &[];

/// The reasons the processor reader states for these facilities on this system.
pub const REASONS: &[(crate::availability::SystemFacility, &str)] = &[(crate::availability::SystemFacility::CpuClocks, "availability.reasons.cpuClocksRoot.macos")];

use crate::sensors::cpu::{CoreSample, CpuSample};
use crate::sensors::model::CounterSet;
use crate::sensors::proc_stat::Stat;

/// The provider's name in "Sources on this PC" / "Read from".
pub const SOURCE: &str = "macOS counters";
/// The source of the Limits rows in "Sources on this PC" / "Read from".
pub const LIMITS_SOURCE: &str = "CPU limits (macOS counters)";
/// The source of the Idle states rows in "Sources on this PC" / "Read from".
pub const IDLE_SOURCE: &str = "Idle states (macOS counters)";

/// The processor query: the previous tallies, to say what happened since.
pub struct Counters {
    previous: Option<Stat>,
}

impl Counters {
    pub fn open() -> Self {
        Counters { previous: None }
    }

    pub fn availability(&self) -> Result<(), String> {
        match crate::sensors::proc_stat::macos::read_ticks() {
            Some(_) => Ok(()),
            None => Err(crate::sensors::proc_stat::UNREADABLE.into()),
        }
    }

    /// What the processor does now: utilisation since the last sample (none
    /// on the first), in total and per logical processor.
    pub fn sample(&mut self, name: &str, _machine_mhz: u32, _counted: &mut Vec<CounterSet>) -> CpuSample {
        let mut s = CpuSample { name: name.to_string(), ..Default::default() };
        let Some(now) = crate::sensors::proc_stat::macos::read_ticks() else { return s };
        let before = self.previous.replace(now.clone());
        s.utilization_percent = before.as_ref().and_then(|b| now.total.since(&b.total)).map(|u| u.busy);
        s.cores = now
            .cores
            .iter()
            .map(|(n, times)| {
                let was = before.as_ref().and_then(|b| b.cores.iter().find(|c| c.0 == *n)).map(|c| &c.1);
                CoreSample { utilization_percent: was.and_then(|w| times.since(w)).map(|u| u.busy), ..Default::default() }
            })
            .collect();
        s
    }
}

/// The processor's marketing name, from `sysctl` (see `cpu_topology`).
pub fn cpu_name() -> String {
    crate::cpu_topology::cpu_name()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_mac_sample_has_every_processor_and_no_clock() {
        let mut c = Counters::open();
        let first = c.sample("CPU", 0, &mut Vec::new());
        assert_eq!(first.utilization_percent, None, "a rate needs a span");
        std::thread::sleep(std::time::Duration::from_millis(50));
        let s = c.sample("CPU", 0, &mut Vec::new());
        let n = std::thread::available_parallelism().map_or(0, |n| n.get());
        assert_eq!(s.cores.len(), n);
        assert!(s.cores.iter().all(|c| c.current_mhz.is_none() && c.max_mhz.is_none()));
        assert_eq!(s.base_mhz, None);
    }
}
