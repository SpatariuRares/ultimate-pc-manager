//! macOS: the GPU counters from the I/O Kit accelerators' performance
//! statistics (`IOAccelerator` › `PerformanceStatistics`), in the shape the
//! Sampler already builds the GPU page from (see `perfdata::gpu_adapters`).
//!
//! - `Device Utilization %` is the whole GPU's utilisation (the "Overall"
//!   engine); `Renderer Utilization %` and `Tiler Utilization %` are its
//!   3D and tiler engines.
//! - `In use system memory` is the memory the GPU uses now. An Apple GPU has
//!   no memory of its own: it shares the system's, so the figure is shared
//!   memory and there is no dedicated one.
//!
//! The accelerators are numbered in the order I/O Kit lists them; the number
//! plays the part of Windows' adapter id, as the card number does on Linux.

use crate::platform::macos::iokit::{self, Dict};
use crate::perfdata::counter;
use crate::sensors::model::{CounterSet, Instance};
use crate::availability::SystemFacility;

/// The system facilities this reader implements here: the graphics usage of
/// each card as a whole; the accelerators' statistics are not per process.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::GpuUsage];

/// The I/O Kit class of the GPUs.
const ACCELERATOR: &str = "IOAccelerator";

/// The GPU counters query.
pub struct Counters;

impl Counters {
    pub fn open() -> Self {
        Counters
    }

    pub fn availability(&self) -> Result<(), String> {
        if statistics().is_empty() {
            return Err("no graphics card reports its statistics".into());
        }
        Ok(())
    }

    /// What the GPUs count now; `None` when no GPU reports statistics.
    pub fn read(&mut self) -> Option<Vec<CounterSet>> {
        let gpus = statistics();
        (!gpus.is_empty()).then(|| counted(&gpus))
    }
}

/// The performance statistics of every accelerator that has them, in the
/// order I/O Kit lists them.
fn statistics() -> Vec<Dict> {
    iokit::services(ACCELERATOR)
        .iter()
        .filter_map(|gpu| gpu.properties())
        .filter_map(|props| iokit::dict(&props, "PerformanceStatistics").cloned())
        .collect()
}

/// The GPU counters of the accelerators' `PerformanceStatistics`
/// dictionaries: the engines' utilisation (`GPU`), no dedicated memory
/// (`GDED`) and the memory in use (`GSH`). A figure a GPU does not report is
/// left out.
pub fn counted(gpus: &[Dict]) -> Vec<CounterSet> {
    let (mut engines, mut shared) = (Vec::new(), Vec::new());
    for (index, stats) in gpus.iter().enumerate() {
        let adapter = luid(index);
        let engine_names = [("Device Utilization %", "Overall"), ("Renderer Utilization %", "3D"), ("Tiler Utilization %", "Tiler")];
        for (number, (key, ty)) in engine_names.into_iter().enumerate() {
            if let Some(percent) = iokit::number(stats, key) {
                engines.push(Instance::new(&format!("{adapter}_eng_{number}_engtype_{ty}"), (percent as f64).clamp(0.0, 100.0)));
            }
        }
        if let Some(bytes) = iokit::number(stats, "In use system memory").filter(|b| *b >= 0) {
            shared.push(Instance::new(&adapter, bytes as f64));
        }
    }
    vec![CounterSet::new(counter::GPU, engines), CounterSet::new(counter::GDED, Vec::new()), CounterSet::new(counter::GSH, shared)]
}

/// How the Windows counters name an adapter: the GPU's number as its id.
fn luid(index: usize) -> String {
    format!("luid_0x00000000_0x{index:08X}_phys_0")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::macos::iokit::Value;

    /// `PerformanceStatistics` of an Apple M4's `AGXAcceleratorG16G`, as
    /// `ioreg -r -c IOAccelerator` printed it.
    fn m4() -> Dict {
        [
            ("In use system memory (driver)", 0),
            ("Alloc system memory", 3_837_902_848),
            ("Tiler Utilization %", 19),
            ("recoveryCount", 0),
            ("lastRecoveryTime", 0),
            ("Renderer Utilization %", 17),
            ("TiledSceneBytes", 1_212_416),
            ("Device Utilization %", 23),
            ("SplitSceneCount", 0),
            ("Allocated PB Size", 63_569_920),
            ("In use system memory", 503_431_168),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), Value::Number(v)))
        .collect()
    }

    fn pairs(sets: &[CounterSet], key: &str) -> Vec<(String, f64)> {
        let set = sets.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("no counter {key}"));
        set.instances.iter().map(|i| (i.name.clone(), i.value)).collect()
    }

    #[test]
    fn the_gpu_page_shows_an_apple_gpus_utilisation_engines_and_memory_in_use() {
        let sets = counted(&[m4()]);
        let adapters = crate::perfdata::gpu_adapters(&pairs(&sets, counter::GPU), &pairs(&sets, counter::GDED), &pairs(&sets, counter::GSH));
        assert_eq!(adapters.len(), 1);
        let gpu = &adapters[0];
        assert_eq!(gpu.util, 23.0, "the device's utilisation, the busiest of its engines");
        assert_eq!(gpu.engines, vec![("Overall".to_string(), 23.0), ("3D".to_string(), 17.0), ("Tiler".to_string(), 19.0)]);
        assert_eq!((gpu.dedicated, gpu.shared), (0, 503_431_168), "unified memory: what is in use is shared, none is dedicated");
    }

    #[test]
    fn a_gpu_that_reports_no_figures_gives_none() {
        let mut stats = m4();
        stats.retain(|k, _| k == "recoveryCount");
        let sets = counted(&[stats]);
        assert!(sets.iter().all(|s| s.instances.is_empty()), "{sets:?}");
    }

    /// Whether `ioreg` itself lists `key` for the accelerators: a virtual
    /// machine's GPU may have no statistics, or statistics without utilisation.
    fn ioreg_lists(key: &str) -> bool {
        let out = std::process::Command::new("ioreg").args(["-r", "-c", ACCELERATOR]).output().expect("ioreg is part of macOS");
        String::from_utf8_lossy(&out.stdout).contains(&format!("\"{key}\""))
    }

    #[test]
    fn real_mac_reads_the_apple_gpus_statistics() {
        let mut counters = Counters::open();
        let has_statistics = ioreg_lists("PerformanceStatistics");
        assert_eq!(counters.availability().is_ok(), has_statistics);
        let Some(sets) = counters.read() else {
            assert!(!has_statistics, "ioreg lists statistics the reader did not find");
            return;
        };
        let engines = pairs(&sets, counter::GPU);
        let has_utilisation = ioreg_lists("Device Utilization %");
        assert_eq!(engines.iter().any(|(n, _)| n.ends_with("_eng_0_engtype_Overall")), has_utilisation, "{engines:?}");
        if has_utilisation {
            // An Apple GPU counts its utilisation and the memory it has in use.
            assert!(pairs(&sets, counter::GSH).first().is_some_and(|(_, b)| *b > 0.0), "{sets:?}");
        }
    }
}
