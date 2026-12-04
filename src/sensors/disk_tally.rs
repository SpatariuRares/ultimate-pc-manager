//! A disk's I/O tally since boot and what two tallies say about the span
//! between them: the activity, the read and write speed and the response
//! time. Shared by Linux (`/proc/diskstats`) and macOS (the I/O Kit
//! block-storage statistics, whose times are converted into the same shape),
//! and the four disk counters both systems build from them.

use crate::perfdata::counter;
use crate::sensors::model::{CounterSet, Instance};

/// What the system has counted for one disk since boot.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tally {
    pub reads: u64,
    pub bytes_read: u64,
    pub ms_reading: u64,
    pub writes: u64,
    pub bytes_written: u64,
    pub ms_writing: u64,
    /// Milliseconds the disk had requests in flight.
    pub ms_busy: u64,
}

/// A disk's figures over a span.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rates {
    /// Percent of the span the disk had requests in flight.
    pub active: f64,
    pub read_bps: f64,
    pub write_bps: f64,
    /// Seconds per transfer; 0 when none finished.
    pub response: f64,
}

/// What `now` says about the span since `before`, `secs` long; `None` for no span
/// or a tally that went back (the device was replaced).
pub fn rates(before: &Tally, now: &Tally, secs: f64) -> Option<Rates> {
    if secs <= 0.0 {
        return None;
    }
    let d = |a: u64, b: u64| b.checked_sub(a);
    let transfers = d(before.reads, now.reads)? + d(before.writes, now.writes)?;
    let ms = d(before.ms_reading, now.ms_reading)? + d(before.ms_writing, now.ms_writing)?;
    Some(Rates {
        active: (d(before.ms_busy, now.ms_busy)? as f64 / (secs * 1000.0) * 100.0).clamp(0.0, 100.0),
        read_bps: d(before.bytes_read, now.bytes_read)? as f64 / secs,
        write_bps: d(before.bytes_written, now.bytes_written)? as f64 / secs,
        response: if transfers == 0 { 0.0 } else { ms as f64 / transfers as f64 / 1000.0 },
    })
}

/// What a disk did over a span `secs` long: [`rates`], without the active
/// and response times when the statistics do not count time (`timed` false).
/// Used on macOS, whose statistics may not count time.
pub fn rates_of(before: &Tally, now: &Tally, secs: f64, timed: bool) -> Option<Rates> {
    let r = rates(before, now, secs)?;
    Some(if timed { r } else { Rates { active: 0.0, response: 0.0, ..r } })
}

/// One disk's tallies at both ends of a span.
#[derive(Clone, Copy, Debug)]
pub struct DiskSpan<'a> {
    pub number: u32,
    /// The system's name for the disk ("sda", "disk0").
    pub name: &'a str,
    pub before: Tally,
    pub now: Tally,
    /// Whether the statistics count time; without it the disk has no idle
    /// or response instance.
    pub timed: bool,
}

/// The four disk counters, one instance per disk named by its number
/// ("1 sda"): `IDLE` (percent idle), `DREAD` and `DWRITE` (bytes per second,
/// with the bytes since boot) and `DRESP` (seconds per transfer), over a span
/// `secs` long. A disk whose tally went back counts nothing, nor does any
/// disk without a span.
pub fn counter_sets(disks: &[DiskSpan], secs: f64) -> Vec<CounterSet> {
    let (mut idle, mut read, mut write, mut resp) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for d in disks {
        let Some(r) = rates_of(&d.before, &d.now, secs, d.timed) else { continue };
        let name = format!("{} {}", d.number, d.name);
        if d.timed {
            idle.push(Instance::new(&name, 100.0 - r.active));
            resp.push(Instance::new(&name, r.response));
        }
        read.push(Instance::new(&name, r.read_bps).with_raw(d.now.bytes_read as i64));
        write.push(Instance::new(&name, r.write_bps).with_raw(d.now.bytes_written as i64));
    }
    vec![CounterSet::new(counter::IDLE, idle), CounterSet::new(counter::DREAD, read), CounterSet::new(counter::DWRITE, write), CounterSet::new(counter::DRESP, resp)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tally of the internal disk of an Apple Silicon Mac (captured with
    /// `ioreg -c IOBlockStorageDriver -l`; nanoseconds made milliseconds).
    fn captured_tally() -> Tally {
        let (ms_reading, ms_writing) = (154_926_203, 5_612_946);
        Tally { reads: 247_449_895, bytes_read: 5_595_221_696_512, ms_reading, writes: 80_883_871, bytes_written: 2_630_652_792_832, ms_writing, ms_busy: ms_reading + ms_writing }
    }

    #[test]
    fn rates_over_a_span_give_activity_speed_and_response_time() {
        let before = Tally { reads: 100, bytes_read: 1_000_000, ms_reading: 50, writes: 100, bytes_written: 0, ms_writing: 50, ms_busy: 100 };
        let now = Tally { reads: 200, bytes_read: 3_000_000, ms_reading: 150, writes: 150, bytes_written: 1_000_000, ms_writing: 100, ms_busy: 600 };
        let r = rates(&before, &now, 2.0).unwrap();
        assert_eq!(r.active, 25.0, "500 ms busy of 2 s");
        assert_eq!((r.read_bps, r.write_bps), (1_000_000.0, 500_000.0));
        // 150 ms over 150 transfers.
        assert!((r.response - 0.001).abs() < 1e-12);
        assert!(rates(&before, &now, 0.0).is_none(), "no span");
        assert!(rates(&now, &before, 2.0).is_none(), "a tally that went back");
    }

    #[test]
    fn an_idle_disk_has_no_response_time_to_divide() {
        let t = Tally { reads: 5, ..Tally::default() };
        assert_eq!(rates(&t, &t, 1.0).map(|r| (r.active, r.response)), Some((0.0, 0.0)));
    }

    #[test]
    fn two_readings_give_the_speed_active_time_and_response_time() {
        let before = captured_tally();
        // In 2 s: 4 MB read in 100 operations, 2 MB written in 100, 500 ms of service time.
        let now = Tally {
            reads: before.reads + 100,
            bytes_read: before.bytes_read + 4_000_000,
            ms_reading: before.ms_reading + 400,
            writes: before.writes + 100,
            bytes_written: before.bytes_written + 2_000_000,
            ms_writing: before.ms_writing + 100,
            ms_busy: before.ms_busy + 500,
        };
        let r = rates_of(&before, &now, 2.0, true).unwrap();
        assert_eq!((r.read_bps, r.write_bps), (2_000_000.0, 1_000_000.0));
        assert_eq!(r.active, 25.0, "500 ms of 2 s");
        assert!((r.response - 0.0025).abs() < 1e-12, "500 ms over 200 transfers: {}", r.response);
    }

    fn values(sets: &[CounterSet], key: &str) -> Vec<(String, f64, Option<i64>)> {
        sets.iter().find(|s| s.key == key).unwrap().instances.iter().map(|i| (i.name.clone(), i.value, i.raw)).collect()
    }

    #[test]
    fn two_tallies_per_disk_give_the_four_disk_counters() {
        let before = Tally { reads: 10, bytes_read: 1_000, writes: 10, ..Tally::default() };
        let now = Tally { reads: 20, bytes_read: 3_000, writes: 10, bytes_written: 500, ms_reading: 200, ms_writing: 50, ms_busy: 250 };
        let sets = counter_sets(&[DiskSpan { number: 1, name: "sda", before, now, timed: true }], 1.0);
        let keys: Vec<&str> = sets.iter().map(|s| s.key).collect();
        assert_eq!(keys, [counter::IDLE, counter::DREAD, counter::DWRITE, counter::DRESP]);
        assert_eq!(values(&sets, counter::IDLE), [("1 sda".to_string(), 75.0, None)]);
        assert_eq!(values(&sets, counter::DREAD), [("1 sda".to_string(), 2_000.0, Some(3_000))]);
        assert_eq!(values(&sets, counter::DWRITE), [("1 sda".to_string(), 500.0, Some(500))]);
        assert_eq!(values(&sets, counter::DRESP), [("1 sda".to_string(), 0.025, None)], "250 ms over 10 transfers");
    }

    #[test]
    fn an_untimed_disk_gets_speeds_but_no_idle_or_response() {
        let before = Tally { bytes_read: 1_000, ..Tally::default() };
        let now = Tally { bytes_read: 2_000, ..before };
        let sets = counter_sets(&[DiskSpan { number: 4, name: "disk4", before, now, timed: false }], 1.0);
        assert!(values(&sets, counter::IDLE).is_empty() && values(&sets, counter::DRESP).is_empty());
        assert_eq!(values(&sets, counter::DREAD), [("4 disk4".to_string(), 1_000.0, Some(2_000))]);
    }

    #[test]
    fn a_disk_whose_tally_went_back_or_no_span_counts_nothing() {
        let t = Tally { reads: 5, bytes_read: 500, ..Tally::default() };
        let back = counter_sets(&[DiskSpan { number: 0, name: "sda", before: t, now: Tally::default(), timed: true }], 1.0);
        assert!(back.iter().all(|s| s.instances.is_empty()), "the device was replaced");
        let no_span = counter_sets(&[DiskSpan { number: 0, name: "sda", before: t, now: t, timed: true }], 0.0);
        assert_eq!(no_span.len(), 4);
        assert!(no_span.iter().all(|s| s.instances.is_empty()));
    }

    #[test]
    fn statistics_without_service_time_give_speeds_only() {
        let before = Tally { ms_reading: 0, ms_writing: 0, ms_busy: 0, ..captured_tally() };
        let mut now = before;
        now.bytes_read += 1_000;
        let r = rates_of(&before, &now, 1.0, false).unwrap();
        assert_eq!((r.read_bps, r.active, r.response), (1_000.0, 0.0, 0.0));
    }
}
