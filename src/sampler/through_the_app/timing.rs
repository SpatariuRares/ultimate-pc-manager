//! When the Sampler takes a sample: Refresh and speed changes during a
//! long interval, pausing, the parts the app wants and the slower process
//! list of a minimized window.

use super::*;

/// Far longer than any test waits: a sample within [`PROMPTLY`] was not due.
const LONG_INTERVAL_MS: u64 = 60_000;
const PROMPTLY: Duration = Duration::from_secs(2);

#[test]
fn refresh_now_during_a_long_interval_takes_a_sample_promptly() {
    let script = Script::new(counted(110.0));
    let sampler = sampler_every(&script, LONG_INTERVAL_MS, Box::new(|| {}));
    sampler.refresh();
    let snap = sampler.rx.recv_timeout(PROMPTLY).expect("Refresh samples well before the interval ends");
    assert_eq!((snap.seq, snap.forced), (2, true));
}

#[test]
fn a_speed_change_during_a_long_interval_takes_effect_promptly() {
    let script = Script::new(counted(110.0));
    let sampler = sampler_every(&script, LONG_INTERVAL_MS, Box::new(|| {}));
    sampler.set_interval_ms(20);
    let snap = sampler.rx.recv_timeout(PROMPTLY).expect("the new speed applies well before the old interval ends");
    assert_eq!((snap.seq, snap.forced), (2, false));
    assert!(sampler.rx.recv_timeout(PROMPTLY).is_ok(), "and the samples keep coming at it");
}

#[test]
fn a_speed_change_from_paused_takes_a_sample_promptly() {
    let script = Script::new(counted(110.0));
    let sampler = sampler_every(&script, 0, Box::new(|| {}));
    sampler.set_interval_ms(LONG_INTERVAL_MS);
    let snap = sampler.rx.recv_timeout(PROMPTLY).expect("leaving pause samples at once");
    assert_eq!((snap.seq, snap.forced), (2, false));
}

#[test]
fn while_paused_no_sample_is_taken_until_refresh() {
    let script = Script::new(counted(110.0));
    let sampler = sampler_every(&script, 0, Box::new(|| {}));
    assert!(sampler.rx.recv_timeout(Duration::from_millis(300)).is_err(), "paused: no sample");
    sampler.refresh();
    let snap = sampler.rx.recv_timeout(PROMPTLY).expect("Refresh samples while paused");
    assert_eq!((snap.seq, snap.forced), (2, true));
    assert!(sampler.rx.recv_timeout(Duration::from_millis(300)).is_err(), "and then it stays paused");
}

#[test]
fn pausing_during_an_interval_takes_no_more_samples() {
    let script = Script::new(counted(110.0));
    let sampler = sampler_every(&script, 200, Box::new(|| {}));
    sampler.set_interval_ms(0);
    assert!(sampler.rx.recv_timeout(Duration::from_millis(500)).is_err(), "paused before the next tick: no sample");
}

#[test]
fn each_tick_fills_the_parts_the_app_last_wanted() {
    use crate::sampler::Wanted;
    let script = Script::new(counted(110.0));
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = seen.clone();
    let sampler = crate::sampler::Sampler::start_with(0, counters_over(&script), Box::new(|| {}), move || Box::new(move |_: &mut Snapshot, wanted, _| record.lock().unwrap().push(wanted)));
    sampler.rx.recv_timeout(Duration::from_secs(10)).expect("the sample taken at start");
    sampler.set_wanted(Wanted::NONE);
    sampler.refresh();
    sampler.rx.recv_timeout(PROMPTLY).expect("Refresh samples while paused");
    sampler.set_wanted(Wanted { facts: true, ..Wanted::NONE });
    sampler.refresh();
    sampler.rx.recv_timeout(PROMPTLY).expect("Refresh samples while paused");
    assert_eq!(*seen.lock().unwrap(), [Wanted::ALL, Wanted::NONE, Wanted { facts: true, ..Wanted::NONE }], "everything until the app says otherwise, then what it said");
}

#[test]
fn turning_a_part_on_takes_a_sample_at_once_also_while_paused() {
    use crate::sampler::Wanted;
    let script = Script::new(counted(110.0));
    let sampler = sampler_every(&script, 0, Box::new(|| {}));
    sampler.set_wanted(Wanted::NONE);
    sampler.set_wanted(Wanted::NONE);
    assert!(sampler.rx.recv_timeout(Duration::from_millis(300)).is_err(), "turning parts off takes no sample");
    sampler.set_wanted(Wanted { facts: true, ..Wanted::NONE });
    let snap = sampler.rx.recv_timeout(PROMPTLY).expect("a part turned on samples at once");
    assert_eq!((snap.seq, snap.forced), (2, true), "as Refresh does, so it counts while paused");
    sampler.set_wanted(Wanted { facts: true, ..Wanted::NONE });
    assert!(sampler.rx.recv_timeout(Duration::from_millis(300)).is_err(), "the same parts again take no sample");
}

/// A Sampler at `interval_ms` whose fill numbers each refresh of the process
/// list: the refresh `n` lists one process of PID `n`, with `n` B/s read.
/// It records, per tick, what the tick did with the list.
fn sampler_numbering_refreshes(script: &Arc<Script>, interval_ms: u64) -> (crate::sampler::Sampler, Arc<std::sync::Mutex<Vec<crate::sampler::ProcessList>>>) {
    use crate::sampler::ProcRow;
    let ticks = Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = ticks.clone();
    let sampler = crate::sampler::Sampler::start_with(interval_ms, counters_over(script), Box::new(|| {}), move || {
        let mut refreshes = 0u32;
        Box::new(move |snap: &mut Snapshot, _, list: crate::sampler::ProcessList| {
            record.lock().unwrap().push(list);
            snap.cpu_total = 7.0;
            if list.refreshed() {
                refreshes += 1;
                snap.procs.push(ProcRow { pid: refreshes, ..Default::default() });
                snap.disk_read_bps = refreshes as f64;
            }
        })
    });
    sampler.rx.recv_timeout(Duration::from_secs(10)).expect("the sample taken at start");
    (sampler, ticks)
}

#[test]
fn at_the_minimized_rate_the_process_list_refreshes_less_often_and_the_totals_every_tick() {
    let script = Script::new(counted(110.0));
    let (sampler, ticks) = sampler_numbering_refreshes(&script, 50);
    sampler.set_process_interval_ms(500);
    ticks.lock().unwrap().clear();
    let started = std::time::Instant::now();
    let samples: Vec<Snapshot> = (0..20).map(|_| sampler.rx.recv_timeout(Duration::from_secs(10)).expect("a sample per tick")).collect();
    let elapsed = started.elapsed();
    let refreshed = ticks.lock().unwrap().iter().take(20).filter(|p| p.refreshed()).count();
    // The list follows the clock, not the tick count: a slow machine takes
    // longer over 20 ticks, so it may refresh more often, never more than once
    // per 500 ms (one more for the refresh that may open the window).
    let most = elapsed.as_millis() as usize / 500 + 2;
    assert!((1..=most).contains(&refreshed), "at most one refresh per 500 ms: {refreshed} in {elapsed:?}");
    for s in &samples {
        assert_eq!(s.cpu_total, 7.0, "the totals on every tick");
        assert_eq!(s.procs.len(), 1, "every sample carries the rows of the last refresh");
        assert_eq!(s.disk_read_bps, s.procs[0].pid as f64, "and the disk rates summed from them");
    }
    for pair in samples.windows(2) {
        let same_refresh = pair[0].procs[0].pid == pair[1].procs[0].pid;
        assert!(pair[0].procs_at.is_some(), "the rows carry the time of their refresh");
        assert_eq!(pair[0].procs_at == pair[1].procs_at, same_refresh, "a carried sample keeps that time, a new refresh has its own");
    }
    sampler.set_process_interval_ms(0);
    // The samples of the ticks before, up to the one the restore took.
    while !sampler.rx.recv_timeout(Duration::from_secs(10)).expect("a sample").forced {}
    ticks.lock().unwrap().clear();
    for _ in 0..3 {
        sampler.rx.recv_timeout(Duration::from_secs(10)).expect("a sample");
    }
    assert!(ticks.lock().unwrap().iter().take(3).all(|p| p.refreshed()), "back at the update speed, every tick refreshes the list");
}

#[test]
fn restoring_refreshes_the_process_list_at_once() {
    let script = Script::new(counted(110.0));
    let started = Instant::now();
    let (sampler, ticks) = sampler_numbering_refreshes(&script, LONG_INTERVAL_MS);
    sampler.set_process_interval_ms(crate::sampler::MINIMIZED_PROCESS_MS);
    assert!(sampler.rx.recv_timeout(Duration::from_millis(300)).is_err(), "a longer interval takes no sample");
    sampler.set_process_interval_ms(0);
    let snap = sampler.rx.recv_timeout(PROMPTLY).expect("the restore samples at once");
    assert_eq!((snap.seq, snap.forced), (2, true));
    assert_eq!(snap.procs.iter().map(|p| p.pid).collect::<Vec<_>>(), [2], "with a new refresh of the list");
    let Some(&crate::sampler::ProcessList::Refresh { window: Some(window) }) = ticks.lock().unwrap().last() else { panic!("the restore refreshes over a known window") };
    assert!(window >= Duration::from_millis(300) && window <= started.elapsed(), "its rates are over the real time since the last refresh: {window:?}");
}
