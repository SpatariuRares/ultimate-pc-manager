//! macOS: the disk counters, from the I/O Kit block-storage statistics of
//! `mac_disks`: the idle time, the read and write speed with the bytes since
//! boot, and the seconds per transfer, as the four disk counters the Sampler
//! consumes. The idle and response times are left out for a disk whose
//! statistics do not count service time.

use std::time::Instant;

use crate::sensors::disk_tally::{rates_of, Tally};
use crate::mac_disks::{self, Counted};
use crate::perfdata::counter;
use crate::sensors::model::{CounterSet, Instance};

/// The disks' tallies of the last read, by disk number, and when.
pub type Previous = Option<(Instant, Vec<(u32, Tally)>)>;

/// The disk counters of the disks I/O Kit reports now.
pub fn read(previous: &mut Previous) -> Vec<CounterSet> {
    counters(&mac_disks::read(), previous, Instant::now())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mac_disks::PhysicalDisk;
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
}
