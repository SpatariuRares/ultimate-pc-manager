//! App history's totals: the CPU time and disk traffic each program used
//! since the app opened (or since the last Delete usage history). They live
//! outside the page so another thread (the MCP endpoint inside the running
//! app) reads the same figures the page shows.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::sampler::Snapshot;

/// What one program used since [`AppHistory::since`].
#[derive(Clone, Debug, PartialEq)]
pub struct ProgramUsage {
    pub name: String,
    pub cpu_seconds: f64,
    pub disk_bytes: f64,
}

/// The shared App history totals; clones share them. Every method holds the
/// lock only for its own short step and no guard leaves this type, so a
/// reader on another thread never keeps the UI thread waiting.
#[derive(Clone)]
pub struct AppHistory {
    inner: Arc<Mutex<Totals>>,
}

struct Totals {
    /// Per program name, (CPU seconds, disk bytes).
    by_name: BTreeMap<String, (f64, f64)>,
    /// When the totals started: when they were made, or the last clear.
    since: Instant,
    /// What the totals count up to: the time of the previous sample's
    /// process rows (see [`Snapshot::procs_at`]); a sample counts the time
    /// since it.
    counted_to: Option<Instant>,
}

impl AppHistory {
    /// Empty totals, counted from now.
    pub fn new() -> Self {
        let totals = Totals { by_name: BTreeMap::new(), since: Instant::now(), counted_to: None };
        AppHistory { inner: Arc::new(Mutex::new(totals)) }
    }

    /// [`AppHistory::record_at`] now.
    pub fn record(&self, snapshot: &Snapshot) {
        self.record_at(snapshot, Instant::now());
    }

    /// Adds what every process of `snapshot` used since the previous sample,
    /// counted from the second sample on. Rows the sampler stamped with the
    /// time of their refresh ([`Snapshot::procs_at`]) count their rates over
    /// the time since the previous refresh, which is the window the rates
    /// were averaged over: a refresh is counted once and in full, whatever
    /// the samples between refreshes (they carry its time and add nothing),
    /// and however long its window. Rows with no stamp count up to `now`,
    /// at most 10 seconds' worth (a laptop asleep, say).
    pub fn record_at(&self, snapshot: &Snapshot, now: Instant) {
        let mut t = self.lock();
        let to = snapshot.procs_at.unwrap_or(now);
        if let Some(prev) = t.counted_to {
            let dt = to.saturating_duration_since(prev).as_secs_f64();
            let dt = if snapshot.procs_at.is_some() { dt } else { dt.min(10.0) };
            let ncpu = snapshot.cpu_per_core.len().max(1) as f64;
            for p in &snapshot.procs {
                let e = t.by_name.entry(p.name.clone()).or_default();
                e.0 += p.cpu as f64 / 100.0 * ncpu * dt;
                e.1 += (p.disk_read + p.disk_write) * dt;
            }
        }
        t.counted_to = Some(to);
    }

    /// Every program counted so far, most CPU time first.
    pub fn usage(&self) -> Vec<ProgramUsage> {
        let mut rows: Vec<ProgramUsage> = self
            .lock()
            .by_name
            .iter()
            .map(|(name, &(cpu_seconds, disk_bytes))| ProgramUsage { name: name.clone(), cpu_seconds, disk_bytes })
            .collect();
        rows.sort_by(|a, b| b.cpu_seconds.partial_cmp(&a.cpu_seconds).unwrap_or(std::cmp::Ordering::Equal));
        rows
    }

    /// When the totals started counting.
    pub fn since(&self) -> Instant {
        self.lock().since
    }

    /// Delete usage history: every total is lost and counting starts again
    /// from now.
    pub fn clear(&self) {
        let mut t = self.lock();
        t.by_name.clear();
        t.since = Instant::now();
    }

    /// The totals; a panic elsewhere while they were held leaves them
    /// usable, not poisoned for good.
    fn lock(&self) -> std::sync::MutexGuard<'_, Totals> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Default for AppHistory {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sampler::ProcRow;
    use std::time::Duration;

    const MIB: f64 = 1024.0 * 1024.0;

    /// One process at `cpu`% of a machine with `cores` logical processors,
    /// reading and writing `disk` MiB/s.
    fn running(name: &str, cpu: f32, disk: f64, cores: usize) -> Snapshot {
        let p = ProcRow { name: name.into(), cpu, disk_read: disk * MIB / 2.0, disk_write: disk * MIB / 2.0, ..Default::default() };
        Snapshot { procs: vec![p], cpu_per_core: vec![0.0; cores], ..Default::default() }
    }

    #[test]
    fn the_first_sample_counts_nothing() {
        let history = AppHistory::new();
        history.record_at(&running("busy", 100.0, 10.0, 2), Instant::now());
        assert_eq!(history.usage().iter().map(|u| u.cpu_seconds + u.disk_bytes).sum::<f64>(), 0.0);
    }

    #[test]
    fn the_next_sample_counts_the_time_since_the_previous_one() {
        let history = AppHistory::new();
        let t0 = Instant::now();
        history.record_at(&running("busy", 100.0, 10.0, 2), t0);
        history.record_at(&running("busy", 100.0, 10.0, 2), t0 + Duration::from_secs(2));
        // Two cores at 100% for 2 s is 4 s of CPU time; 10 MiB/s for 2 s is 20 MiB.
        assert_eq!(history.usage(), vec![ProgramUsage { name: "busy".into(), cpu_seconds: 4.0, disk_bytes: 20.0 * MIB }]);
    }

    #[test]
    fn totals_add_up_and_rank_by_cpu_time_most_first() {
        let history = AppHistory::new();
        let t0 = Instant::now();
        let two = || {
            let row = |name: &str, cpu| ProcRow { name: name.into(), cpu, ..Default::default() };
            Snapshot { procs: vec![row("light", 10.0), row("heavy", 50.0)], cpu_per_core: vec![0.0], ..Default::default() }
        };
        for s in 0..3 {
            history.record_at(&two(), t0 + Duration::from_secs(s));
        }
        let usage = history.usage();
        let names: Vec<&str> = usage.iter().map(|u| u.name.as_str()).collect();
        assert_eq!(names, ["heavy", "light"]);
        assert_eq!(usage[0].cpu_seconds, 1.0, "50% of one core for 2 s");
        assert!((usage[1].cpu_seconds - 0.2).abs() < 1e-9, "10% of one core for 2 s: {usage:?}");
    }

    #[test]
    fn a_long_gap_between_samples_counts_at_most_ten_seconds() {
        let history = AppHistory::new();
        let t0 = Instant::now();
        history.record_at(&running("busy", 100.0, 0.0, 2), t0);
        // The app was suspended for a minute (a laptop asleep, say).
        history.record_at(&running("busy", 100.0, 0.0, 2), t0 + Duration::from_secs(60));
        assert_eq!(history.usage()[0].cpu_seconds, 20.0);
    }

    /// The CPU seconds a program used between `from` and `to` seconds, on
    /// a one-processor machine: 10% at rest, 80% from 12 s to 31 s.
    fn used(from: f64, to: f64) -> f64 {
        let busy = (to.min(31.0) - from.max(12.0)).max(0.0);
        0.1 * (to - from) + 0.7 * busy
    }

    /// The CPU seconds App History counts when a sample comes every second
    /// up to `end` and at each refresh of the process list, the list
    /// refreshed at each of `refreshes` (seconds, from 0): a refresh gives
    /// the average share since the one before, and the samples until the
    /// next carry it with the refresh's time, as the sampler does.
    fn counted(end: u64, refreshes: &[f64]) -> f64 {
        use crate::sampler::ProcessPart;
        let history = AppHistory::new();
        let t0 = Instant::now();
        let at = |secs: f64| t0 + Duration::from_secs_f64(secs);
        let mut ticks: Vec<f64> = (0..=end).map(|s| s as f64).chain(refreshes.iter().copied()).collect();
        ticks.sort_by(f64::total_cmp);
        ticks.dedup();
        let mut carried = ProcessPart::default();
        let mut last = 0.0;
        for tick in ticks {
            if refreshes.contains(&tick) {
                let share = if tick > last { used(last, tick) / (tick - last) * 100.0 } else { 0.0 };
                let mut refreshed = running("busy", share as f32, 0.0, 1);
                refreshed.procs_at = Some(at(tick));
                carried = ProcessPart::of(&refreshed);
                last = tick;
            }
            let mut snap = Snapshot { cpu_per_core: vec![0.0], ..Default::default() };
            carried.put(&mut snap);
            history.record_at(&snap, at(tick));
        }
        history.usage()[0].cpu_seconds
    }

    /// Refreshes every `each` seconds from 0 up to `until`.
    fn every(each: u64, until: u64) -> Vec<f64> {
        (0..=until).step_by(each as usize).map(|s| s as f64).collect()
    }

    #[test]
    fn refreshed_every_second_5_s_or_60_s_the_list_counts_every_cpu_second_up_to_its_last_refresh() {
        for each in [1, 5, 60] {
            let counted = counted(300, &every(each, 300));
            assert!((counted - used(0.0, 300.0)).abs() < 1e-3, "every {each} s: {counted} against {}", used(0.0, 300.0));
        }
    }

    #[test]
    fn a_restore_in_the_middle_of_a_5_s_window_counts_exactly() {
        // Minimized, refreshed every 5 s; restored at 12.5 s, then every second.
        let refreshes: Vec<f64> = every(5, 10).into_iter().chain([12.5]).chain((13..=40).map(|s| s as f64)).collect();
        let counted = counted(40, &refreshes);
        assert!((counted - used(0.0, 40.0)).abs() < 1e-3, "{counted} against {}", used(0.0, 40.0));
    }

    #[test]
    fn a_restore_in_the_middle_of_a_60_s_window_counts_exactly() {
        // Refreshed every 60 s; restored at 150.5 s, then every second.
        let refreshes: Vec<f64> = every(60, 120).into_iter().chain([150.5]).chain((151..=200).map(|s| s as f64)).collect();
        let counted = counted(200, &refreshes);
        assert!((counted - used(0.0, 200.0)).abs() < 1e-3, "{counted} against {}", used(0.0, 200.0));
    }

    #[test]
    fn clear_empties_the_totals_and_starts_since_again() {
        let history = AppHistory::new();
        let before = history.since();
        let t0 = Instant::now();
        history.record_at(&running("busy", 100.0, 1.0, 1), t0);
        history.record_at(&running("busy", 100.0, 1.0, 1), t0 + Duration::from_secs(1));
        std::thread::sleep(Duration::from_millis(5));
        history.clear();
        assert!(history.usage().is_empty());
        assert!(history.since() > before, "since is the moment of the clear");
    }

    #[test]
    fn a_clone_on_another_thread_reads_the_same_totals() {
        let history = AppHistory::new();
        let t0 = Instant::now();
        history.record_at(&running("busy", 100.0, 0.0, 1), t0);
        history.record_at(&running("busy", 100.0, 0.0, 1), t0 + Duration::from_secs(3));
        let reader = history.clone();
        let read = std::thread::spawn(move || reader.usage()).join().expect("reader thread");
        assert_eq!(read, history.usage());
        assert_eq!(read[0].cpu_seconds, 3.0);
    }
}
