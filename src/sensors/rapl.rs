//! Linux: the CPU package power from the kernel's powercap energy counters
//! (RAPL), under `/sys/class/powercap`.
//!
//! Each package is a top-level zone (`intel-rapl:0`, `amd-rapl:0`; AMD
//! processors are often listed under `intel-rapl` too) whose `name` is
//! `package-<N>`. Its `energy_uj` counts microjoules and wraps at
//! `max_energy_range_uj`; the power is the energy used between two reads.
//! Sub-zones (`intel-rapl:0:0`, cores and uncore), the platform zone
//! (`psys`) and the MMIO copy (`intel-rapl-mmio:0`) are left out.
//!
//! Most kernels let only root read `energy_uj`. Then the row is grey and
//! says it needs permission and how to grant it ([`NEEDS_PERMISSION`]),
//! never an empty or zero value; the app does not ask for elevation on
//! each sample.

use std::collections::HashMap;
use std::time::Instant;

use super::model::{Device, Group, Reading, Unit};
use super::provider::Provider;
use crate::fs_root::FsRoot;

/// The provider's name in "Sources on this PC" / "Read from".
pub const SOURCE: &str = "Energy counters (powercap)";
/// The metric of the CPU package power (shared with the Energy Meter).
pub use super::cpu::PACKAGE_POWER as PACKAGE;
/// Why the package power is missing when the kernel lets only root read
/// the energy counters, and how to grant reading them.
pub const NEEDS_PERMISSION: &str = "needs permission to read the energy counters (/sys/class/powercap/*/energy_uj, root-only by default); a udev rule that makes them readable grants it, e.g. SUBSYSTEM==\"powercap\", ACTION==\"add\", RUN+=\"/bin/chmod a+r /sys%p/energy_uj\"";
/// The CPU Power tile's figure when the counters need permission.
pub const PERMISSION_NEEDED: &str = "Needs permission";
/// The CPU Power tile's line on how to grant reading the counters.
pub const HOW_TO_GRANT: &str = "allow reading the powercap energy counters, e.g. with a udev rule";
/// Why the package power has no figure yet: it needs two reads.
pub const MEASURING: &str = "measuring (needs a second reading)";
/// Why the package power has no figure this time: the counter went back
/// without saying where it wraps (a reset).
pub const COUNTER_RESET: &str = "the energy counter was reset; measuring again";
/// Why the provider is not listed: no package zone.
pub const NO_PACKAGE: &str = "no package energy counter";

const POWERCAP: &str = "sys/class/powercap";

/// The system facilities the powercap reader implements: CPU power on
/// Linux (a root-only counter is a grey row that says how to grant it, so
/// the facility is there either way), none elsewhere.
#[cfg(target_os = "linux")]
pub const FACILITIES: &[crate::availability::SystemFacility] = &[crate::availability::SystemFacility::CpuPower];
#[cfg(not(target_os = "linux"))]
pub const FACILITIES: &[crate::availability::SystemFacility] = &[];
/// The reasons it names for a missing system facility: none.
pub const REASONS: &[(crate::availability::SystemFacility, &str)] = &[];

/// One package zone: its folder under [`POWERCAP`] and its number.
#[derive(Clone, Debug, PartialEq)]
struct Zone {
    dir: String,
    package: u32,
}

/// The package zones, by package number.
fn zones(root: &FsRoot) -> Vec<Zone> {
    let mut out: Vec<Zone> = root
        .list_dir(POWERCAP)
        .into_iter()
        .filter(|n| {
            let Some((kind, rest)) = n.split_once(':') else { return false };
            ["intel-rapl", "amd-rapl"].contains(&kind) && !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
        })
        .filter_map(|n| {
            let dir = format!("{POWERCAP}/{n}");
            let name = root.read(&format!("{dir}/name"))?;
            let package = name.strip_prefix("package-")?.parse().ok()?;
            Some(Zone { dir, package })
        })
        .collect();
    out.sort_by_key(|z| z.package);
    out.dedup_by_key(|z| z.package);
    out
}

/// What reading a zone's counter gave.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Count {
    /// Microjoules, and where the counter wraps (when the zone says).
    Energy(u64, Option<u64>),
    /// The counter is there but cannot be read (root-only).
    NoPermission,
    /// Missing or not a number.
    Missing,
}

fn count(root: &FsRoot, zone: &Zone) -> Count {
    let rel = format!("{}/energy_uj", zone.dir);
    match root.read(&rel) {
        Some(text) => match text.parse() {
            Ok(uj) => Count::Energy(uj, root.read(&format!("{}/max_energy_range_uj", zone.dir)).and_then(|t| t.parse().ok()).filter(|m| *m > 0)),
            Err(_) => Count::Missing,
        },
        None if root.probe(&rel) => Count::NoPermission,
        None => Count::Missing,
    }
}

/// The microjoules used from `before` to `now`, across one wrap at `max`.
fn used(before: u64, now: u64, max: Option<u64>) -> Option<u64> {
    if now >= before {
        return Some(now - before);
    }
    let max = max?;
    (before <= max).then(|| max - before + now)
}

/// The provider list's factory: built on Linux only.
pub fn factory() -> Option<super::provider::Factory> {
    #[cfg(target_os = "linux")]
    return Some(std::sync::Arc::new(|| Box::new(Rapl::at(FsRoot::system()))));
    #[cfg(not(target_os = "linux"))]
    None
}

/// The provider: the package zones are listed at each read.
pub struct Rapl {
    root: FsRoot,
    /// The CPU device's name (the one the processor rows use).
    cpu: String,
    /// The count of each package at the last read.
    last: HashMap<u32, (Instant, u64)>,
}

impl Rapl {
    pub fn at(root: FsRoot) -> Self {
        let cpu = cpu_name(&root);
        Rapl { root, cpu, last: HashMap::new() }
    }

    /// One package's power now, or why it has none.
    fn power(&mut self, zone: &Zone, at: Instant) -> Result<f64, &'static str> {
        let (uj, max) = match count(&self.root, zone) {
            Count::Energy(uj, max) => (uj, max),
            Count::NoPermission => {
                self.last.remove(&zone.package);
                return Err(NEEDS_PERMISSION);
            }
            Count::Missing => {
                self.last.remove(&zone.package);
                return Err(NO_PACKAGE);
            }
        };
        let Some((then, before)) = self.last.insert(zone.package, (at, uj)) else { return Err(MEASURING) };
        let secs = at.saturating_duration_since(then).as_secs_f64();
        if secs <= 0.0 {
            self.last.insert(zone.package, (then, before));
            return Err(MEASURING);
        }
        let used = used(before, uj, max).ok_or(COUNTER_RESET)?;
        Ok(used as f64 / 1e6 / secs)
    }
}

/// The processor's name as the CPU rows give it (from `/proc/cpuinfo`).
fn cpu_name(root: &FsRoot) -> String {
    #[cfg(target_os = "linux")]
    return root.read("proc/cpuinfo").map(|t| crate::cpu_topology::cpu_name_from(&t)).unwrap_or_default();
    #[cfg(not(target_os = "linux"))]
    {
        let _ = root;
        String::new()
    }
}

impl Provider for Rapl {
    fn name(&self) -> &'static str {
        SOURCE
    }

    fn availability(&mut self) -> Result<(), String> {
        if zones(&self.root).is_empty() {
            return Err(NO_PACKAGE.into());
        }
        Ok(())
    }

    /// Only a PC whose kernel lists a package zone lists this source.
    fn for_this_pc(&mut self) -> bool {
        !zones(&self.root).is_empty()
    }

    fn read(&mut self, at: Instant) -> Vec<Reading> {
        let zones = zones(&self.root);
        let cpu = Device::cpu(&self.cpu);
        let row = |id: &str, name: &str| Reading::measure(id, cpu.clone(), Group::Powers, name, Unit::Watt, SOURCE, at);
        let powers: Vec<(u32, Result<f64, &'static str>)> = zones.iter().map(|z| (z.package, self.power(z, at))).collect();
        let Some(first) = powers.first() else { return Vec::new() };
        // The package row is the sum of every package; it has a figure only
        // when each of them has one, else the first package's reason.
        let total: Result<f64, &'static str> = powers.iter().map(|(_, p)| *p).sum();
        let why = powers.iter().find_map(|(_, p)| p.err()).unwrap_or(first.1.err().unwrap_or(MEASURING));
        let package = row(PACKAGE, "CPU Package").with(total.ok(), why);
        let mut out = vec![if why == NEEDS_PERMISSION { package.needing_permission() } else { package }];
        if powers.len() > 1 {
            for (n, p) in &powers {
                out.push(row(&format!("cpu.package{n}.power_w"), &format!("Package {n}")).with(p.ok(), p.err().unwrap_or("")));
            }
        }
        out
    }
}

// RAPL is read from Linux's powercap folders, whose names (`intel-rapl:0`)
// are not file names Windows allows: its tests run where it is read.
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use crate::sensors::hwmon::fixture::Tree;
    use crate::sensors::model::Frame;
    use crate::sensors::provider::Factory;
    use crate::sensors::service::SensorService;

    /// The frame the sensor service builds over this provider on `tree`.
    fn frame_of(tree: &Tree) -> Arc<Frame> {
        let root = tree.root();
        let factory: Factory = Arc::new(move || Box::new(Rapl::at(root.clone())));
        let service = SensorService::new(vec![factory]);
        let interest = service.interest();
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(frame) = interest.latest() {
                return frame;
            }
            assert!(Instant::now() < end, "timed out waiting for the first frame");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    const ZONE: &str = "sys/class/powercap/intel-rapl:0";

    /// A desktop: one package zone with its cores sub-zone, the MMIO copy
    /// and the platform zone, the package counter at `energy_uj`.
    fn desktop(energy_uj: u64) -> Tree {
        Tree::empty()
            .file("proc/cpuinfo", "processor\t: 0\nmodel name\t: AMD Ryzen 5 7600X 6-Core Processor\n")
            .file(&format!("{ZONE}/name"), "package-0")
            .file(&format!("{ZONE}/energy_uj"), &energy_uj.to_string())
            .file(&format!("{ZONE}/max_energy_range_uj"), "262143328850")
            .file(&format!("{ZONE}/intel-rapl:0:0/name"), "core")
            .file(&format!("{ZONE}/intel-rapl:0:0/energy_uj"), "1000")
            .file("sys/class/powercap/intel-rapl:0:0/name", "core")
            .file("sys/class/powercap/intel-rapl:0:0/energy_uj", "1000")
            .file("sys/class/powercap/intel-rapl-mmio:0/name", "package-0")
            .file("sys/class/powercap/intel-rapl-mmio:0/energy_uj", "99")
            .file("sys/class/powercap/intel-rapl:1/name", "psys")
            .file("sys/class/powercap/intel-rapl:1/energy_uj", "5")
    }

    /// The package row after reading `first` then `second` microjoules
    /// `secs` apart (the second tree replaces the first, as the kernel's
    /// counter moves on).
    fn two_reads(first: Tree, second: Tree, secs: u64) -> Reading {
        let mut provider = Rapl::at(first.root());
        let t = Instant::now();
        provider.read(t);
        provider.root = second.root();
        let rows = provider.read(t + Duration::from_secs(secs));
        rows.into_iter().find(|r| r.id == PACKAGE).expect("the package row")
    }

    #[test]
    fn a_readable_counter_gives_the_package_power_in_watts_from_two_reads() {
        let power = two_reads(desktop(5_000_000), desktop(95_000_000), 2);
        assert_eq!(power.value, Some(45.0), "90 J in 2 s");
        assert_eq!(power.text(), "45.0 W");
        assert_eq!(power.source, SOURCE);
        assert_eq!(power.device, Device::cpu("AMD Ryzen 5 7600X 6-Core Processor"), "joins the processor's rows");
        assert_eq!(power.group, Group::Powers);
    }

    #[test]
    fn a_counter_that_wrapped_around_still_gives_the_power() {
        let max = 262_143_328_850u64;
        let power = two_reads(desktop(max - 10_000_000), desktop(30_000_000), 1);
        assert_eq!(power.value, Some(40.0), "10 J before the wrap and 30 J after it, in 1 s");
    }

    #[test]
    fn the_first_read_says_it_is_measuring_never_a_zero() {
        let frame = frame_of(&desktop(5_000_000));
        let row = frame.reading(PACKAGE).expect("the package row");
        assert_eq!(row.value, None);
        assert_eq!(row.text(), MEASURING);
    }

    #[test]
    fn an_unreadable_counter_shows_that_it_needs_permission_and_how_to_grant_it() {
        // `energy_uj` is there but cannot be read (a folder stands in for
        // the kernel's root-only file, so the test does not depend on
        // which user runs it).
        let tree = Tree::empty().file(&format!("{ZONE}/name"), "package-0").folder(&format!("{ZONE}/energy_uj")).file(&format!("{ZONE}/max_energy_range_uj"), "262143328850");
        let frame = frame_of(&tree);
        assert_eq!(frame.sources.iter().find(|s| s.name == SOURCE).and_then(|s| s.problem.clone()), None, "the source is listed, not failing");
        let row = frame.reading(PACKAGE).expect("the package row is shown, never left out");
        assert_eq!(row.value, None, "never an empty or wrong value");
        assert_eq!(row.text(), NEEDS_PERMISSION);
        assert_eq!(row.gap, crate::sensors::model::Gap::NeedsPermission, "the tile offers how to grant it");
        assert!(row.text().contains("needs permission") && row.text().contains("udev rule"), "{}", row.text());
        let mut provider = Rapl::at(tree.root());
        let t = Instant::now();
        provider.read(t);
        let again = provider.read(t + Duration::from_secs(1));
        assert_eq!(again[0].text(), NEEDS_PERMISSION, "still the permission path on later reads, no figure made up");
    }

    #[test]
    fn a_counter_that_went_back_without_a_wrap_point_gives_no_figure() {
        let without_max = |uj: u64| Tree::empty().file(&format!("{ZONE}/name"), "package-0").file(&format!("{ZONE}/energy_uj"), &uj.to_string());
        let power = two_reads(without_max(50_000_000), without_max(1_000), 1);
        assert_eq!((power.value, power.text()), (None, COUNTER_RESET.to_string()));
    }

    #[test]
    fn an_amd_rapl_zone_counts_too() {
        let zone = |uj: u64| Tree::empty().file("sys/class/powercap/amd-rapl:0/name", "package-0").file("sys/class/powercap/amd-rapl:0/energy_uj", &uj.to_string());
        assert_eq!(two_reads(zone(0), zone(12_000_000), 4).value, Some(3.0));
    }

    #[test]
    fn two_packages_sum_into_the_cpu_package_row_and_each_has_its_own() {
        let two = |a: u64, b: u64| {
            Tree::empty()
                .file("sys/class/powercap/intel-rapl:0/name", "package-0")
                .file("sys/class/powercap/intel-rapl:0/energy_uj", &a.to_string())
                .file("sys/class/powercap/intel-rapl:1/name", "package-1")
                .file("sys/class/powercap/intel-rapl:1/energy_uj", &b.to_string())
        };
        let (earlier, later) = (two(0, 0), two(20_000_000, 30_000_000));
        let mut provider = Rapl::at(earlier.root());
        let t = Instant::now();
        provider.read(t);
        provider.root = later.root();
        let rows = provider.read(t + Duration::from_secs(1));
        let value = |id: &str| rows.iter().find(|r| r.id == id).and_then(|r| r.value);
        assert_eq!(value(PACKAGE), Some(50.0));
        assert_eq!(value("cpu.package0.power_w"), Some(20.0));
        assert_eq!(value("cpu.package1.power_w"), Some(30.0));
    }

    #[test]
    fn a_pc_without_a_package_zone_does_not_list_the_source() {
        let tree = Tree::empty().file("sys/class/powercap/intel-rapl:1/name", "psys").file("sys/class/powercap/intel-rapl:1/energy_uj", "5");
        let mut provider = Rapl::at(tree.root());
        assert_eq!(provider.availability(), Err(NO_PACKAGE.to_string()));
        assert!(!provider.for_this_pc());
        assert!(provider.read(Instant::now()).is_empty());
    }

    /// Reads this PC's powercap counters twice and prints the package row.
    #[test]
    #[ignore]
    fn reads_this_pc_package_power() {
        let mut p = Rapl::at(FsRoot::system());
        let t = Instant::now();
        p.read(t);
        std::thread::sleep(Duration::from_secs(1));
        for r in p.read(Instant::now()) {
            println!("{:<12} {}", r.name, r.text());
        }
    }
}
