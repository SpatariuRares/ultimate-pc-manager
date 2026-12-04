//! A disk's I/O tally since boot and what two tallies say about the span
//! between them: the activity, the read and write speed and the response
//! time. Shared by Linux (`/proc/diskstats`) and macOS (the I/O Kit
//! block-storage statistics, whose times are converted into the same shape).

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
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn rates_of(before: &Tally, now: &Tally, secs: f64, timed: bool) -> Option<Rates> {
    let r = rates(before, now, secs)?;
    Some(if timed { r } else { Rates { active: 0.0, response: 0.0, ..r } })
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

    #[test]
    fn statistics_without_service_time_give_speeds_only() {
        let before = Tally { ms_reading: 0, ms_writing: 0, ms_busy: 0, ..captured_tally() };
        let mut now = before;
        now.bytes_read += 1_000;
        let r = rates_of(&before, &now, 1.0, false).unwrap();
        assert_eq!((r.read_bps, r.active, r.response), (1_000.0, 0.0, 0.0));
    }
}
