//! macOS: the physical disks and the disk counters, from the I/O Kit
//! block-storage statistics: the idle time, the read and write speed with the
//! bytes since boot, and the seconds per transfer, as the four disk counters
//! the Sampler consumes. The idle and response times are left out for a disk
//! whose statistics do not count service time. The physical disks
//! ([`physical_disks`]) also give the machine's disk list and System Info's
//! disk lines.

use std::time::Instant;

use crate::sensors::disk_tally::{rates_of, Tally};
use crate::perfdata::counter;
use crate::platform::macos::iokit::{self, dict, number, text, Dict};
use crate::sensors::model::{CounterSet, Instance};

/// The disks' tallies of the last read, by disk number, and when.
pub type Previous = Option<(Instant, Vec<(u32, Tally)>)>;

/// The disk counters of the disks I/O Kit reports now.
pub fn read(previous: &mut Previous) -> Vec<CounterSet> {
    counters(&read_disks(), previous, Instant::now())
}

/// The four disk counters, one instance per physical disk named by its
/// number ("0 disk0"): `IDLE` (percent idle), `DREAD` and `DWRITE` (bytes per
/// second, with the bytes since boot) and `DRESP` (seconds per transfer).
/// Nothing is counted on the first read: a rate needs a span.
pub fn counters(disks: &[Counted], previous: &mut Previous, at: Instant) -> Vec<CounterSet> {
    let before = previous.replace((at, disks.iter().map(|c| (c.disk.number, c.tally)).collect()));
    let (mut idle, mut read, mut write, mut resp) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    if let Some((was_at, was)) = before {
        let secs = at.saturating_duration_since(was_at).as_secs_f64();
        for c in disks {
            let Some(b) = was.iter().find(|t| t.0 == c.disk.number).map(|t| t.1) else { continue };
            let Some(r) = rates_of(&b, &c.tally, secs, c.timed) else { continue };
            let name = format!("{} {}", c.disk.number, c.disk.name);
            if c.timed {
                idle.push(Instance::new(&name, 100.0 - r.active));
                resp.push(Instance::new(&name, r.response));
            }
            read.push(Instance::new(&name, r.read_bps).with_raw(c.tally.bytes_read as i64));
            write.push(Instance::new(&name, r.write_bps).with_raw(c.tally.bytes_written as i64));
        }
    }
    vec![CounterSet::new(counter::IDLE, idle), CounterSet::new(counter::DREAD, read), CounterSet::new(counter::DWRITE, write), CounterSet::new(counter::DRESP, resp)]
}

// The physical disks of a Mac and their I/O tallies, from the I/O Kit
// block-storage statistics.
//
// A physical disk is an `IOBlockStorageDriver`: its `Statistics` dictionary
// counts the bytes, operations and service time since boot; its provider
// (the block-storage device) says the model, the medium and the link; its
// whole `IOMedia` child says the BSD name ("disk0") and the size. APFS
// containers and their volumes are synthesized media, not drivers, so they
// are not disks here; nor are disk images (a "Virtual Interface" link).
//
// A disk's number is its BSD unit ("disk4" is 4), which is what
// `diskutil list` shows; the pages and the counters share it.

/// One physical disk.
#[derive(Clone, Debug, PartialEq)]
pub struct PhysicalDisk {
    pub number: u32,
    /// The BSD name ("disk0").
    pub name: String,
    /// The model the device reports; empty when it does not.
    pub model: String,
    /// What kind of disk it is: "NVMe", "SSD", "HDD" or "External"; empty when unknown.
    pub kind: &'static str,
    pub capacity: u64,
}

/// One disk's reading: the disk and what its statistics counted since boot.
#[derive(Clone, Debug, PartialEq)]
pub struct Counted {
    pub disk: PhysicalDisk,
    pub tally: Tally,
    /// Whether the statistics count the time the disk spent on transfers,
    /// which gives the active time and the response time.
    pub timed: bool,
}

/// The kind of disk the block-storage device's properties say: an external
/// link is "External", whatever the medium; an internal PCI Express or
/// Apple Fabric link is NVMe; otherwise the medium says "SSD" or "HDD".
pub fn kind_of(device: &Dict) -> &'static str {
    let protocol = dict(device, "Protocol Characteristics");
    let link = protocol.and_then(|p| text(p, "Physical Interconnect")).unwrap_or("");
    let location = protocol.and_then(|p| text(p, "Physical Interconnect Location")).unwrap_or("");
    let medium = dict(device, "Device Characteristics").and_then(|d| text(d, "Medium Type")).unwrap_or("");
    if location == "External" {
        "External"
    } else if matches!(link, "PCI-Express" | "PCI" | "Apple Fabric") {
        "NVMe"
    } else if medium == "Solid State" {
        "SSD"
    } else if medium == "Rotational" {
        "HDD"
    } else {
        ""
    }
}

/// Whether the device is a disk image or another virtual disk, not a physical one.
pub fn is_virtual(device: &Dict) -> bool {
    let link = dict(device, "Protocol Characteristics").and_then(|p| text(p, "Physical Interconnect"));
    matches!(link, Some("Virtual Interface" | "File"))
}

/// What a driver's `Statistics` dictionary counted, with whether it counts
/// time; `None` when the byte and operation tallies are missing. The times
/// are in nanoseconds; [`Tally`] keeps milliseconds, and its busy time is
/// the read and write service time together.
pub fn tally_of(stats: &Dict) -> Option<(Tally, bool)> {
    let count = |key: &str| number(stats, key).and_then(|n| u64::try_from(n).ok());
    let ms = |key: &str| count(key).map(|ns| ns / 1_000_000);
    let (reading, writing) = (ms("Total Time (Read)"), ms("Total Time (Write)"));
    let timed = reading.is_some() && writing.is_some();
    let (reading, writing) = (reading.unwrap_or(0), writing.unwrap_or(0));
    let tally = Tally {
        reads: count("Operations (Read)")?,
        bytes_read: count("Bytes (Read)")?,
        ms_reading: reading,
        writes: count("Operations (Write)")?,
        bytes_written: count("Bytes (Write)")?,
        ms_writing: writing,
        ms_busy: reading + writing,
    };
    Some((tally, timed))
}

/// The disk a driver's whole medium and its device describe; `None` when
/// the medium has no BSD disk name.
pub fn disk_of(media: &Dict, device: &Dict) -> Option<PhysicalDisk> {
    let name = text(media, "BSD Name")?;
    let number: u32 = name.strip_prefix("disk")?.parse().ok()?;
    let model = dict(device, "Device Characteristics").and_then(|d| text(d, "Product Name")).unwrap_or("").trim().to_string();
    let capacity = number_u64(media, "Size");
    Some(PhysicalDisk { number, name: name.to_string(), model, kind: kind_of(device), capacity })
}

fn number_u64(d: &Dict, key: &str) -> u64 {
    number(d, key).and_then(|n| u64::try_from(n).ok()).unwrap_or(0)
}

/// The physical disks and their tallies now, in number order.
pub fn read_disks() -> Vec<Counted> {
    let mut all: Vec<Counted> = iokit::services("IOBlockStorageDriver")
        .into_iter()
        .filter_map(|driver| {
            let device = driver.parent()?.properties()?;
            if is_virtual(&device) {
                return None;
            }
            let (tally, timed) = tally_of(dict(&driver.properties()?, "Statistics")?)?;
            let media = driver.children().into_iter().filter_map(|c| c.properties()).find(|p| matches!(p.get("Whole"), Some(iokit::Value::Bool(true))))?;
            Some(Counted { disk: disk_of(&media, &device)?, tally, timed })
        })
        .collect();
    all.sort_by_key(|c| c.disk.number);
    all
}

/// The physical disks now, in number order.
pub fn physical_disks() -> Vec<PhysicalDisk> {
    read_disks().into_iter().map(|c| c.disk).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::macos::iokit::Value;
    use std::time::Duration;

    fn counted(number: u32, tally: Tally, timed: bool) -> Counted {
        Counted { disk: PhysicalDisk { number, name: format!("disk{number}"), model: String::new(), kind: "NVMe", capacity: 0 }, tally, timed }
    }

    fn values(sets: &[CounterSet], key: &str) -> Vec<(String, f64)> {
        sets.iter().find(|s| s.key == key).unwrap().instances.iter().map(|i| (i.name.clone(), i.value)).collect()
    }

    #[test]
    fn the_first_read_counts_no_disk_and_the_next_one_counts_the_span() {
        let at = Instant::now();
        let mut previous = None;
        let before = Tally { reads: 10, bytes_read: 1_000, writes: 10, ..Tally::default() };
        let first = counters(&[counted(0, before, true)], &mut previous, at);
        assert!(first.iter().all(|s| s.instances.is_empty()), "a rate needs a span");
        let now = Tally { reads: 20, bytes_read: 3_000, writes: 10, bytes_written: 500, ms_reading: 200, ms_writing: 50, ms_busy: 250 };
        let sets = counters(&[counted(0, now, true)], &mut previous, at + Duration::from_secs(1));
        assert_eq!(values(&sets, counter::IDLE), [("0 disk0".to_string(), 75.0)]);
        assert_eq!(values(&sets, counter::DREAD), [("0 disk0".to_string(), 2_000.0)]);
        assert_eq!(values(&sets, counter::DWRITE), [("0 disk0".to_string(), 500.0)]);
        assert_eq!(values(&sets, counter::DRESP), [("0 disk0".to_string(), 0.025)], "250 ms over 10 transfers");
    }

    #[test]
    fn a_disk_without_service_time_has_speeds_but_no_active_time() {
        let at = Instant::now();
        let mut previous = None;
        let t = Tally { bytes_read: 1_000, ..Tally::default() };
        counters(&[counted(4, t, false)], &mut previous, at);
        let sets = counters(&[counted(4, Tally { bytes_read: 2_000, ..t }, false)], &mut previous, at + Duration::from_secs(1));
        assert!(values(&sets, counter::IDLE).is_empty() && values(&sets, counter::DRESP).is_empty());
        assert_eq!(values(&sets, counter::DREAD), [("4 disk4".to_string(), 1_000.0)]);
    }

    #[test]
    fn real_mac_the_counters_count_at_least_one_disk() {
        let mut previous = None;
        read(&mut previous);
        std::thread::sleep(Duration::from_millis(200));
        let sets = read(&mut previous);
        assert!(!values(&sets, counter::DREAD).is_empty(), "{sets:?}");
    }

    fn d(pairs: &[(&str, Value)]) -> Dict {
        pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }
    fn t(s: &str) -> Value {
        Value::Text(s.into())
    }
    fn n(v: i64) -> Value {
        Value::Number(v)
    }

    /// The `Statistics` of the internal disk of an Apple Silicon Mac (captured with `ioreg -c IOBlockStorageDriver -l`).
    fn captured_statistics() -> Dict {
        d(&[
            ("Operations (Write)", n(80_883_871)),
            ("Latency Time (Write)", n(0)),
            ("Bytes (Read)", n(5_595_221_696_512)),
            ("Errors (Write)", n(0)),
            ("Total Time (Read)", n(154_926_203_395_378)),
            ("Latency Time (Read)", n(0)),
            ("Retries (Read)", n(0)),
            ("Errors (Read)", n(0)),
            ("Total Time (Write)", n(5_612_946_116_680)),
            ("Bytes (Write)", n(2_630_652_792_832)),
            ("Operations (Read)", n(247_449_895)),
            ("Retries (Write)", n(0)),
        ])
    }

    /// The properties of a block-storage device, as `ioreg` shows them.
    fn device(link: &str, location: &str, medium: &str, product: &str) -> Dict {
        d(&[
            ("Device Characteristics", Value::Dict(d(&[("Medium Type", t(medium)), ("Product Name", t(product)), ("Serial Number", t("0ba0291202102a0c"))]))),
            ("Protocol Characteristics", Value::Dict(d(&[("Physical Interconnect", t(link)), ("Physical Interconnect Location", t(location))]))),
        ])
    }

    #[test]
    fn the_statistics_give_the_bytes_operations_and_service_time_since_boot() {
        let (tally, timed) = tally_of(&captured_statistics()).unwrap();
        assert!(timed);
        assert_eq!((tally.bytes_read, tally.bytes_written, tally.reads, tally.writes), (5_595_221_696_512, 2_630_652_792_832, 247_449_895, 80_883_871));
        assert_eq!((tally.ms_reading, tally.ms_writing), (154_926_203, 5_612_946), "nanoseconds become milliseconds");
        assert_eq!(tally.ms_busy, 154_926_203 + 5_612_946, "busy is the read and write service time together");
        let mut untimed = captured_statistics();
        untimed.remove("Total Time (Read)");
        untimed.remove("Total Time (Write)");
        assert_eq!(tally_of(&untimed).map(|(t, timed)| (t.ms_busy, timed)), Some((0, false)), "no service time, not timed");
    }

    #[test]
    fn statistics_without_byte_tallies_count_nothing() {
        let mut stats = captured_statistics();
        stats.remove("Bytes (Write)");
        assert!(tally_of(&stats).is_none());
        assert!(tally_of(&Dict::new()).is_none());
    }

    #[test]
    fn the_device_properties_say_the_disk_type() {
        assert_eq!(kind_of(&device("Apple Fabric", "Internal", "Solid State", "APPLE SSD AP0512Z")), "NVMe");
        assert_eq!(kind_of(&device("PCI-Express", "Internal", "Solid State", "APPLE SSD SM0256G")), "NVMe");
        assert_eq!(kind_of(&device("SATA", "Internal", "Solid State", "Samsung SSD 870")), "SSD");
        assert_eq!(kind_of(&device("SATA", "Internal", "Rotational", "WDC WD40EFRX")), "HDD");
        assert_eq!(kind_of(&device("USB", "External", "Solid State", "Samsung T7")), "External");
        assert_eq!(kind_of(&device("Thunderbolt", "External", "Rotational", "LaCie")), "External");
        assert_eq!(kind_of(&Dict::new()), "", "no characteristics, no type");
    }

    #[test]
    fn disk_images_are_not_physical_disks() {
        assert!(is_virtual(&device("Virtual Interface", "Virtual", "", "Disk Image")));
        assert!(!is_virtual(&device("Apple Fabric", "Internal", "Solid State", "APPLE SSD AP0512Z")));
    }

    #[test]
    fn the_whole_medium_gives_the_disk_number_name_and_size() {
        let media = d(&[("BSD Name", t("disk0")), ("Size", n(500_277_790_720)), ("Whole", Value::Bool(true))]);
        let disk = disk_of(&media, &device("Apple Fabric", "Internal", "Solid State", "APPLE SSD AP0512Z ")).unwrap();
        assert_eq!(disk, PhysicalDisk { number: 0, name: "disk0".into(), model: "APPLE SSD AP0512Z".into(), kind: "NVMe", capacity: 500_277_790_720 });
        let usb = d(&[("BSD Name", t("disk4")), ("Size", n(1_000_204_886_016))]);
        assert_eq!(disk_of(&usb, &device("USB", "External", "Solid State", "Samsung T7")).map(|d| d.number), Some(4));
        assert!(disk_of(&Dict::new(), &Dict::new()).is_none(), "no BSD name");
    }

    #[test]
    fn real_mac_reads_at_least_one_disk_with_its_tallies() {
        let disks = read_disks();
        assert!(!disks.is_empty(), "a Mac has a startup disk");
        let first = &disks[0];
        assert!(first.tally.bytes_read > 0 && first.disk.capacity > 0, "{first:?}");
        assert!(!first.disk.kind.is_empty(), "{first:?}");
    }
}
