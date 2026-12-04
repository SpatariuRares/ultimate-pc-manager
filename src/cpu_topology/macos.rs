//! macOS: which processors are performance and efficiency cores, and the
//! processor's fixed facts (name, sockets, cores per type, caches,
//! virtualisation), read from `sysctl` keys. The conversions take the keys
//! through a lookup, so they are tested on captured values.
//!
//! Apple Silicon describes each core type as a performance level:
//! `hw.perflevel0.*` is the fastest (the performance cores), every higher
//! level a slower one (`hw.perflevel1.*`, the efficiency cores). An Intel
//! Mac has no levels and is not hybrid.

use crate::perfdata::CpuInfo;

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
fn sysctl_number(name: &str) -> Option<u64> {
    let b = sysctl_bytes(name)?;
    match b.len() {
        4 => Some(u32::from_ne_bytes(b[..4].try_into().ok()?) as u64),
        8 => Some(u64::from_ne_bytes(b[..8].try_into().ok()?)),
        _ => None,
    }
}

/// The text the `sysctl` key `name` holds, without its terminating zero.
fn sysctl_text(name: &str) -> Option<String> {
    let b = sysctl_bytes(name)?;
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    Some(String::from_utf8_lossy(&b[..end]).trim().to_string()).filter(|s| !s.is_empty())
}

/// The processor's marketing name ("Apple M4").
pub fn cpu_name() -> String {
    sysctl_text("machdep.cpu.brand_string").unwrap_or_default()
}

/// A `sysctl` number by its name; `None` when the key is not there.
pub type Lookup<'a> = &'a dyn Fn(&str) -> Option<u64>;

/// The number of performance levels (1 when the system names none).
fn levels(get: Lookup) -> u64 {
    get("hw.nperflevels").unwrap_or(1).max(1)
}

/// The efficiency class of every logical processor (the highest class for
/// the performance cores, lower ones for slower levels); empty when the
/// processor is not hybrid. The kernel numbers the slower clusters first
/// (on an Apple M4: processors 0-5 are the efficiency cores, 6-9 the
/// performance cores), so the slowest level's processors come first.
pub fn efficiency_classes_from(get: Lookup) -> Vec<u8> {
    let n = levels(get);
    if n < 2 {
        return Vec::new();
    }
    let mut classes = Vec::new();
    for level in (0..n).rev() {
        let Some(count) = get(&format!("hw.perflevel{level}.logicalcpu")) else { return Vec::new() };
        let class = (n - 1 - level) as u8;
        classes.extend(std::iter::repeat_n(class, count as usize));
    }
    classes
}

/// The processor's fixed facts: sockets, physical cores (and how many of
/// each type on a hybrid processor), cache sizes, whether virtualisation is
/// on offer and whether this is a virtual machine. The rated clock is given
/// only by Intel Macs (`hw.cpufrequency`); a fact the system does not give
/// stays at its blank value.
pub fn cpu_facts_from(get: Lookup) -> CpuInfo {
    let cores = get("hw.physicalcpu").unwrap_or(0);
    let mut info = CpuInfo {
        sockets: get("hw.packages").unwrap_or(1) as u32,
        cores: cores as u32,
        l3: get("hw.l3cachesize").unwrap_or(0),
        base_mhz: get("hw.cpufrequency").map_or(0, |hz| (hz / 1_000_000) as u32),
        virtualization: get("kern.hv_support").map(|v| v != 0),
        vm: get("kern.hv_vmm_present").is_some_and(|v| v != 0),
        ..Default::default()
    };
    let n = levels(get);
    if get("hw.nperflevels").is_some() {
        for level in 0..n {
            let key = |k: &str| get(&format!("hw.perflevel{level}.{k}"));
            let physical = key("physicalcpu").unwrap_or(0);
            info.l1 += (key("l1icachesize").unwrap_or(0) + key("l1dcachesize").unwrap_or(0)) * physical;
            // One L2 for every `cpusperl2` cores of the level.
            let per_l2 = key("cpusperl2").filter(|c| *c > 0).unwrap_or(physical.max(1));
            info.l2 += key("l2cachesize").unwrap_or(0) * physical.div_ceil(per_l2);
            if n >= 2 {
                if level == 0 {
                    info.performance_cores += physical as u32;
                } else {
                    info.efficiency_cores += physical as u32;
                }
            }
        }
    } else {
        info.l1 = (get("hw.l1icachesize").unwrap_or(0) + get("hw.l1dcachesize").unwrap_or(0)) * cores;
        info.l2 = get("hw.l2cachesize").unwrap_or(0) * cores;
    }
    info
}

/// The efficiency classes of this Mac.
pub fn efficiency_classes() -> Vec<u8> {
    efficiency_classes_from(&sysctl_number)
}

/// This Mac's processor facts.
pub fn cpu_facts() -> CpuInfo {
    cpu_facts_from(&sysctl_number)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// The keys of an Apple M4 (4 performance, 6 efficiency cores), as
    /// `sysctl` printed them.
    fn apple_m4() -> HashMap<&'static str, u64> {
        HashMap::from([
            ("hw.nperflevels", 2),
            ("hw.packages", 1),
            ("hw.physicalcpu", 10),
            ("hw.logicalcpu", 10),
            ("hw.perflevel0.physicalcpu", 4),
            ("hw.perflevel0.logicalcpu", 4),
            ("hw.perflevel0.l1icachesize", 196_608),
            ("hw.perflevel0.l1dcachesize", 131_072),
            ("hw.perflevel0.l2cachesize", 16_777_216),
            ("hw.perflevel0.cpusperl2", 4),
            ("hw.perflevel1.physicalcpu", 6),
            ("hw.perflevel1.logicalcpu", 6),
            ("hw.perflevel1.l1icachesize", 131_072),
            ("hw.perflevel1.l1dcachesize", 65_536),
            ("hw.perflevel1.l2cachesize", 4_194_304),
            ("hw.perflevel1.cpusperl2", 6),
            ("kern.hv_support", 1),
            ("kern.hv_vmm_present", 0),
        ])
    }

    /// The keys of an Intel Mac: no performance levels.
    fn intel_mac() -> HashMap<&'static str, u64> {
        HashMap::from([
            ("hw.packages", 1),
            ("hw.physicalcpu", 4),
            ("hw.logicalcpu", 8),
            ("hw.l1icachesize", 32_768),
            ("hw.l1dcachesize", 32_768),
            ("hw.l2cachesize", 262_144),
            ("hw.l3cachesize", 8_388_608),
            ("hw.cpufrequency", 2_300_000_000),
            ("kern.hv_support", 1),
        ])
    }

    fn lookup(keys: HashMap<&'static str, u64>) -> impl Fn(&str) -> Option<u64> {
        move |k| keys.get(k).copied()
    }

    #[test]
    fn apple_silicon_levels_map_onto_efficiency_classes_slowest_first() {
        let classes = efficiency_classes_from(&lookup(apple_m4()));
        assert_eq!(classes, vec![0, 0, 0, 0, 0, 0, 1, 1, 1, 1]);
        let topology = crate::cpu_topology::CoreTopology::from_efficiency_classes(&classes);
        assert_eq!(topology.efficiency_count(10), 6);
    }

    #[test]
    fn a_mac_without_performance_levels_is_not_hybrid() {
        assert_eq!(efficiency_classes_from(&lookup(intel_mac())), Vec::<u8>::new());
        let mut one_level = apple_m4();
        one_level.insert("hw.nperflevels", 1);
        assert_eq!(efficiency_classes_from(&lookup(one_level)), Vec::<u8>::new());
    }

    #[test]
    fn the_per_level_counts_give_cores_by_type_and_the_caches() {
        let c = cpu_facts_from(&lookup(apple_m4()));
        assert_eq!((c.sockets, c.cores, c.performance_cores, c.efficiency_cores), (1, 10, 4, 6));
        // L1: 4 x (192 + 128) KB + 6 x (128 + 64) KB; L2: one 16 MB and one 4 MB cluster.
        assert_eq!((c.l1, c.l2, c.l3), (4 * 327_680 + 6 * 196_608, 20 << 20, 0));
        assert_eq!((c.virtualization, c.vm, c.base_mhz), (Some(true), false, 0));
    }

    #[test]
    fn an_intel_mac_gives_its_caches_and_rated_clock_and_no_core_types() {
        let c = cpu_facts_from(&lookup(intel_mac()));
        assert_eq!((c.cores, c.performance_cores, c.efficiency_cores), (4, 0, 0));
        assert_eq!((c.l1, c.l2, c.l3), (4 * 65_536, 4 * 262_144, 8 << 20));
        assert_eq!(c.base_mhz, 2300);
    }

    #[test]
    fn real_mac_has_at_least_one_performance_core() {
        let c = cpu_facts();
        let n = std::thread::available_parallelism().map_or(0, |n| n.get());
        let (performance, _) = crate::cpu_topology::CoreTopology::from_efficiency_classes(&efficiency_classes()).split(&vec![0u8; n]);
        assert!(!performance.is_empty(), "{c:?}");
        assert!(c.cores >= 1 && c.l1 > 0, "{c:?}");
        if c.efficiency_cores > 0 {
            assert!(c.performance_cores >= 1, "{c:?}");
            assert_eq!(efficiency_classes().len(), n, "every logical processor is placed");
        }
        assert!(!cpu_name().is_empty());
    }
}
