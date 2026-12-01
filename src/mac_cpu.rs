//! macOS: the processor's time tallies and fixed facts. The tallies come
//! from the Mach host processor information (`host_processor_info`,
//! `PROCESSOR_CPU_LOAD_INFO`: user, system, idle and nice ticks per logical
//! processor), the facts from `sysctl` keys. Each read is a thin call; the
//! conversions are pure and tested on captured values.

use crate::perfdata::counter;
use crate::sensors::model::{CounterSet, Instance};
use crate::sensors::proc_stat::{Stat, Times};

/// The raw value of the `sysctl` key `name`; `None` when it is not there.
fn sysctl_bytes(name: &str) -> Option<Vec<u8>> {
    let key = std::ffi::CString::new(name).ok()?;
    let mut len: libc::size_t = 0;
    // SAFETY: a size query (null buffer), then a read into a buffer of that size.
    unsafe {
        if libc::sysctlbyname(key.as_ptr(), std::ptr::null_mut(), &mut len, std::ptr::null_mut(), 0) != 0 || len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len];
        if libc::sysctlbyname(key.as_ptr(), buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) != 0 {
            return None;
        }
        buf.truncate(len);
        Some(buf)
    }
}

/// The number the `sysctl` key `name` holds (a 32- or 64-bit integer).
pub fn sysctl_number(name: &str) -> Option<u64> {
    let b = sysctl_bytes(name)?;
    match b.len() {
        4 => Some(u32::from_ne_bytes(b[..4].try_into().ok()?) as u64),
        8 => Some(u64::from_ne_bytes(b[..8].try_into().ok()?)),
        _ => None,
    }
}

/// The text the `sysctl` key `name` holds, without its terminating zero.
pub fn sysctl_text(name: &str) -> Option<String> {
    let b = sysctl_bytes(name)?;
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    Some(String::from_utf8_lossy(&b[..end]).trim().to_string()).filter(|s| !s.is_empty())
}

/// The processor's marketing name ("Apple M4").
pub fn cpu_name() -> String {
    sysctl_text("machdep.cpu.brand_string").unwrap_or_default()
}

/// One logical processor's Mach ticks, in the order of `cpu_ticks`:
/// user, system, idle, nice.
pub type Ticks = [u32; 4];

/// The tallies of every processor and of all, from each processor's ticks
/// (in logical order). Nice time counts as user work, as on Linux.
pub fn stat_from_ticks(cores: &[Ticks]) -> Stat {
    let times = |t: &Ticks| Times { user: t[0] as u64 + t[3] as u64, kernel: t[1] as u64, idle: t[2] as u64, other: 0 };
    let cores: Vec<(usize, Times)> = cores.iter().map(times).enumerate().collect();
    let total = cores.iter().fold(Times::default(), |a, (_, t)| Times { user: a.user + t.user, kernel: a.kernel + t.kernel, idle: a.idle + t.idle, other: 0 });
    Stat { total, cores }
}

/// The tallies now, from the Mach host processor information; `None` when
/// the kernel does not answer.
pub fn read_ticks() -> Option<Stat> {
    let mut count: libc::natural_t = 0;
    let mut info: libc::processor_info_array_t = std::ptr::null_mut();
    let mut info_count: libc::mach_msg_type_number_t = 0;
    // SAFETY: the out-pointers are valid; the kernel allocates `info` in this
    // task, and it is read only within `info_count` and freed below.
    unsafe {
        #[allow(deprecated)]
        let host = libc::mach_host_self();
        if libc::host_processor_info(host, libc::PROCESSOR_CPU_LOAD_INFO, &mut count, &mut info, &mut info_count) != libc::KERN_SUCCESS || info.is_null() {
            return None;
        }
        let words = std::slice::from_raw_parts(info as *const libc::integer_t, info_count as usize);
        let state = libc::CPU_STATE_MAX as usize;
        let ticks: Vec<Ticks> = words
            .chunks_exact(state)
            .take(count as usize)
            .map(|c| [c[libc::CPU_STATE_USER as usize] as u32, c[libc::CPU_STATE_SYSTEM as usize] as u32, c[libc::CPU_STATE_IDLE as usize] as u32, c[libc::CPU_STATE_NICE as usize] as u32])
            .collect();
        #[allow(deprecated)]
        libc::vm_deallocate(libc::mach_task_self(), info as libc::vm_address_t, info_count as usize * std::mem::size_of::<libc::integer_t>());
        Some(stat_from_ticks(&ticks))
    }
}

/// Kernel time in percent, per processor (named by its number) and in total
/// ("_Total"). Nothing is counted on the first read: a rate needs a span.
pub fn kernel_counter(before: Option<&Stat>, now: &Stat) -> CounterSet {
    let mut instances = Vec::new();
    if let Some(before) = before {
        if let Some(u) = now.total.since(&before.total) {
            instances.push(Instance::new("_Total", u.kernel));
        }
        for (n, times) in &now.cores {
            let was = before.cores.iter().find(|c| c.0 == *n).map(|c| &c.1);
            if let Some(u) = was.and_then(|w| times.since(w)) {
                instances.push(Instance::new(&n.to_string(), u.kernel));
            }
        }
    }
    CounterSet::new(counter::KERNEL, instances)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Two reads of a 2-processor Mac, captured one span apart.
    const BEFORE: [Ticks; 2] = [[600, 200, 4000, 0], [400, 300, 4000, 0]];
    const AFTER: [Ticks; 2] = [[1000, 400, 4400, 0], [500, 400, 4600, 100]];

    #[test]
    fn mach_ticks_become_user_kernel_and_idle_tallies() {
        let s = stat_from_ticks(&AFTER);
        assert_eq!(s.cores, vec![(0, Times { user: 1000, kernel: 400, idle: 4400, other: 0 }), (1, Times { user: 600, kernel: 400, idle: 4600, other: 0 })]);
        assert_eq!(s.total, Times { user: 1600, kernel: 800, idle: 9000, other: 0 });
    }

    #[test]
    fn a_span_of_ticks_splits_into_user_and_kernel_time() {
        let (a, b) = (stat_from_ticks(&BEFORE), stat_from_ticks(&AFTER));
        // Processor 0: 1000 ticks passed, user +400, kernel +200.
        let u = b.cores[0].1.since(&a.cores[0].1).unwrap();
        assert_eq!((u.user, u.kernel, u.busy), (40.0, 20.0, 60.0));
    }

    #[test]
    fn the_kernel_counter_names_each_processor_and_the_total() {
        let (a, b) = (stat_from_ticks(&BEFORE), stat_from_ticks(&AFTER));
        let k = kernel_counter(Some(&a), &b);
        assert_eq!(k.key, counter::KERNEL);
        assert_eq!(k.instance("0").map(|i| i.value), Some(20.0));
        // Processor 1: 900 ticks passed, kernel +100.
        assert_eq!(k.instance("1").map(|i| (i.value * 10.0).round()), Some(111.0));
        // All: 1900 ticks, kernel +300.
        assert_eq!(k.instance("_Total").map(|i| (i.value * 10.0).round()), Some(158.0));
        assert!(kernel_counter(None, &b).instances.is_empty(), "the first read counts nothing");
    }

    #[test]
    fn real_mac_ticks_are_read_for_every_logical_processor() {
        let s = read_ticks().expect("the Mach host answers");
        let n = std::thread::available_parallelism().map_or(0, |n| n.get());
        assert_eq!(s.cores.len(), n);
        assert!(s.total.user + s.total.kernel + s.total.idle > 0);
    }
}
