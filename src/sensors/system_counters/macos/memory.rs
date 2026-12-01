//! macOS memory counters, from the Mach VM statistics (`host_statistics64`)
//! and the `vm.swapusage` and `kern.memorystatus_vm_pressure_level` sysctls.

use std::time::Instant;

use crate::perfdata::{counter, PressureLevel, PERF_INFO};
use crate::sensors::model::{CounterSet, Instance};

/// The page counts of one `host_statistics64(HOST_VM_INFO64)` read, with the page size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VmPages {
    pub page_size: u64,
    pub free: u64,
    pub inactive: u64,
    pub speculative: u64,
    pub purgeable: u64,
    pub wired: u64,
    /// File-backed pages (`external_page_count`).
    pub file_backed: u64,
    /// The pages the compressor occupies (`compressor_page_count`).
    pub compressor: u64,
}

/// The memory figures the pages give, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Memory {
    pub available: u64,
    pub cached: u64,
    pub compressed: u64,
    pub wired: u64,
}

/// The memory figures of `vm`. Available memory is what the system can
/// hand out without swapping: the free, inactive, speculative (read ahead,
/// not used yet; not part of `free_count`) and purgeable pages. Subtracting
/// the compressor's pages, as sysinfo does, gives 0 B on a Mac that
/// compresses much.
pub fn memory_of(vm: &VmPages) -> Memory {
    let bytes = |pages: u64| pages.saturating_mul(vm.page_size);
    Memory {
        available: bytes(vm.free + vm.inactive + vm.speculative + vm.purgeable),
        cached: bytes(vm.file_backed),
        compressed: bytes(vm.compressor),
        wired: bytes(vm.wired),
    }
}

/// One read of the system's memory: the VM pages, the pages read from disk
/// since boot, the swap (total and used bytes) and the kernel's memory
/// pressure level (`kern.memorystatus_vm_pressure_level`: 1 normal, 2
/// warning, 4 critical).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub vm: VmPages,
    pub pageins: u64,
    pub swap: Option<(u64, u64)>,
    pub pressure_level: Option<i32>,
}

/// The memory counters query: the pages read at the previous read, to say
/// how many were read per second since.
#[derive(Default)]
pub struct Reader {
    pageins: Option<(u64, Instant)>,
}

impl Reader {
    /// What the system counts now; nothing when the VM statistics cannot be read.
    pub fn read(&mut self, at: Instant) -> Vec<CounterSet> {
        sample().map(|s| self.counted(&s, at)).unwrap_or_default()
    }

    /// The counters of `sample`, in the shapes the Windows and Linux
    /// providers give them, so the sampler fills the same figures:
    /// - `pagein`: the pages read per second since the previous read
    ///   (nothing on the first read), the tally since boot as the raw value;
    /// - `compr`: the memory the compressor occupies;
    /// - `pagefile`: the swap in use, in percent (0 while the Mac has no swap file);
    /// - `perfinfo`: the cached (file-backed), wired and available memory;
    /// - `pressure`: the pressure level as `memory_level` (0 normal, 1 warning, 2 critical).
    pub fn counted(&mut self, sample: &Sample, at: Instant) -> Vec<CounterSet> {
        let memory = memory_of(&sample.vm);
        let mut pages_read = Vec::new();
        if let Some((before, then)) = self.pageins.replace((sample.pageins, at)) {
            let secs = at.saturating_duration_since(then).as_secs_f64();
            if sample.pageins >= before && secs > 0.0 {
                pages_read.push(Instance::new("", (sample.pageins - before) as f64 / secs).with_raw(sample.pageins as i64));
            }
        }
        let swap = sample.swap.map(|(total, used)| Instance::new("_total", if total == 0 { 0.0 } else { (used as f64 / total as f64 * 100.0).clamp(0.0, 100.0) }));
        let level = sample.pressure_level.and_then(level_of).map(|l| Instance::new("memory_level", l as u8 as f64));
        vec![
            CounterSet::new(counter::PAGEIN, pages_read),
            CounterSet::new(counter::COMPR, vec![Instance::new("compressor", memory.compressed as f64)]),
            CounterSet::new(counter::PAGEFILE, swap.into_iter().collect()),
            CounterSet::new(
                PERF_INFO,
                vec![Instance::new("cached", memory.cached as f64), Instance::new("wired", memory.wired as f64), Instance::new("available", memory.available as f64)],
            ),
            CounterSet::new(counter::PRESSURE, level.into_iter().collect()),
        ]
    }
}

/// The level of the kernel's memory pressure figure; `None` for a figure it does not define.
fn level_of(kernel: i32) -> Option<PressureLevel> {
    match kernel {
        1 => Some(PressureLevel::Normal),
        2 => Some(PressureLevel::Warning),
        4 => Some(PressureLevel::Critical),
        _ => None,
    }
}

/// Reads the system's memory; `None` when the VM statistics cannot be read.
fn sample() -> Option<Sample> {
    // SAFETY: host_statistics64 fills at most `count` integers of the
    // zeroed plain-data struct it is given; the port is this task's host port.
    let stats = unsafe {
        let mut stats: libc::vm_statistics64 = std::mem::zeroed();
        let mut count = libc::HOST_VM_INFO64_COUNT;
        #[allow(deprecated)]
        let host = libc::mach_host_self();
        let ok = libc::host_statistics64(host, libc::HOST_VM_INFO64, &mut stats as *mut _ as *mut _, &mut count);
        if ok != libc::KERN_SUCCESS {
            return None;
        }
        stats
    };
    let page_size: u64 = sysctl("hw.pagesize")?;
    let vm = VmPages {
        page_size,
        free: stats.free_count as u64,
        inactive: stats.inactive_count as u64,
        speculative: stats.speculative_count as u64,
        purgeable: stats.purgeable_count as u64,
        wired: stats.wire_count as u64,
        file_backed: stats.external_page_count as u64,
        compressor: stats.compressor_page_count as u64,
    };
    let swap = sysctl::<libc::xsw_usage>("vm.swapusage").map(|s| (s.xsu_total, s.xsu_used));
    Some(Sample { vm, pageins: stats.pageins, swap, pressure_level: sysctl::<i32>("kern.memorystatus_vm_pressure_level") })
}

/// The value of the sysctl `name`, of the plain-data type `T`.
fn sysctl<T: Copy>(name: &str) -> Option<T> {
    let name = std::ffi::CString::new(name).ok()?;
    let mut value = std::mem::MaybeUninit::<T>::zeroed();
    let mut size = std::mem::size_of::<T>();
    // SAFETY: sysctlbyname writes at most `size` bytes into `value`; the
    // size it reports back is checked to be the whole value.
    let ok = unsafe { libc::sysctlbyname(name.as_ptr(), value.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) };
    (ok == 0 && size == std::mem::size_of::<T>()).then(|| unsafe { value.assume_init() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A read of a 16 GB Apple Silicon Mac under memory pressure (`vm_stat`).
    fn captured() -> VmPages {
        VmPages { page_size: 16_384, free: 3_551, inactive: 175_229, speculative: 15_386, purgeable: 4, wired: 195_641, file_backed: 138_393, compressor: 427_249 }
    }

    #[test]
    fn available_memory_is_the_free_inactive_speculative_and_purgeable_pages() {
        // The compressor holds more pages than are free or inactive: the
        // figure a subtraction of them would give is 0 B.
        assert_eq!(memory_of(&captured()).available, 3_181_281_280);
    }

    /// Reads this Mac.
    #[test]
    fn real_mac_memory_has_a_total_and_the_available_memory_fits_in_it() {
        let total: u64 = sysctl("hw.memsize").expect("hw.memsize");
        let sample = sample().expect("the VM statistics of this Mac");
        let available = memory_of(&sample.vm).available;
        assert!(total > 0);
        assert!(available > 0 && available <= total, "available {available} of {total}");
        assert!(sample.pressure_level.and_then(level_of).is_some(), "pressure level {:?}", sample.pressure_level);
    }

    #[test]
    fn cached_compressed_and_wired_memory_come_from_their_pages() {
        let m = memory_of(&captured());
        assert_eq!((m.cached, m.compressed, m.wired), (2_267_430_912, 7_000_047_616, 3_205_382_144));
    }
}
