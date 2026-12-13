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
    /// When the previous sample arrived; a sample counts the time since it.
    last_sample_at: Option<Instant>,
}

impl AppHistory {
    /// Empty totals, counted from now.
    pub fn new() -> Self {
        let totals = Totals { by_name: BTreeMap::new(), since: Instant::now(), last_sample_at: None };
        AppHistory { inner: Arc::new(Mutex::new(totals)) }
    }

    /// [`AppHistory::record_at`] now.
    pub fn record(&self, snapshot: &Snapshot) {
        self.record_at(snapshot, Instant::now());
    }

    /// Adds what every process of `snapshot` used since the previous sample
    /// (counted from the second sample on, at most 10 seconds' worth).
    pub fn record_at(&self, snapshot: &Snapshot, now: Instant) {
        let mut t = self.lock();
        if let Some(prev) = t.last_sample_at {
            let dt = now.saturating_duration_since(prev).as_secs_f64().min(10.0);
            let ncpu = snapshot.cpu_per_core.len().max(1) as f64;
            for p in &snapshot.procs {
                let e = t.by_name.entry(p.name.clone()).or_default();
                e.0 += p.cpu as f64 / 100.0 * ncpu * dt;
                e.1 += (p.disk_read + p.disk_write) * dt;
            }
        }
        t.last_sample_at = Some(now);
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

    /// A program's CPU share, in percent of a one-processor machine, in
    /// the second after `second`: 10% at rest, 80% from 12 s to 31 s.
    fn load(second: u64) -> f32 {
        if (12..31).contains(&second) {
            80.0
        } else {
            10.0
        }
    }

    /// The CPU seconds App History counts over `span` seconds sampled
    /// every second, the process list refreshed every `every` seconds: a
    /// refresh gives the average share since the one before, and the
    /// samples in between carry it, as the sampler does.
    fn counted_over(span: u64, every: u64) -> f64 {
        use crate::sampler::ProcessPart;
        let history = AppHistory::new();
        let t0 = Instant::now();
        let mut carried = ProcessPart::of(&running("busy", 0.0, 0.0, 1));
        for second in 0..=span {
            let mut snap = Snapshot { cpu_per_core: vec![0.0], ..Default::default() };
            if second > 0 && second % every == 0 {
                let share = (second - every..second).map(load).sum::<f32>() / every as f32;
                carried = ProcessPart::of(&running("busy", share, 0.0, 1));
            }
            carried.put(&mut snap);
            history.record_at(&snap, t0 + Duration::from_secs(second));
        }
        history.usage()[0].cpu_seconds
    }

    #[test]
    fn a_minimized_stretch_counts_what_the_visible_one_does_within_one_refresh_of_the_process_list() {
        let visible = counted_over(60, 1);
        assert!((visible - 19.3).abs() < 1e-3, "10% for 60 s and 70% more for 19 s: {visible}");
        let minimized = counted_over(60, crate::sampler::MINIMIZED_PROCESS_MS / 1000);
        // The carried shares lag by one refresh: at most 5 s at the share the
        // stretch ends with (10% of a processor, 0.5 CPU seconds).
        assert!((minimized - visible).abs() <= 0.5 + 1e-3, "minimized {minimized} against visible {visible}");
    }

    #[test]
    fn refreshed_every_60_s_the_list_still_counts_every_cpu_second_one_refresh_late() {
        // The samples keep the update speed, so each one integrates the
        // carried share over 1 s and the 10 s cap on a step never bites.
        let visible = counted_over(300, 1);
        assert!((visible - 43.3).abs() < 1e-3, "10% for 300 s and 70% more for 19 s: {visible}");
        let minimized = counted_over(300, 60);
        // The busy stretch is counted in full; only the last refresh is
        // still to come: under 60 s at the share the span ends with (10%).
        assert!(minimized < visible && visible - minimized <= 6.0 + 1e-3, "minimized {minimized} against visible {visible}");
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
