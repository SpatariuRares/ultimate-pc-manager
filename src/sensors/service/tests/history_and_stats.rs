//! The history window, its graph and caption, and the run's statistics.

use super::*;

/// A frame with one reading of `id` worth `v`, read `secs` after `t0`.
fn point(id: &str, t0: Instant, secs: f64, v: f64) -> Frame {
    let at = t0 + Duration::from_secs_f64(secs);
    Frame::build(1, &[vec![Reading::measure(id, Device::cpu("CPU"), Group::Clocks, id, Unit::Hz, "t", at).with(Some(v), "")]], Vec::new())
}

/// Feeds `history` one reading every `step` seconds for `secs` seconds.
fn feed(history: &mut History, t0: Instant, from: f64, secs: f64, step: f64) {
    let mut s = from;
    while s <= from + secs + 1e-9 {
        history.record(point("clock", t0, s, s).readings());
        s += step;
    }
}

#[test]
fn history_drops_points_older_than_the_window_whatever_the_interval() {
    for step in [0.5, 1.0, 2.0] {
        let t0 = Instant::now();
        let mut history = History::new(Duration::from_secs(60));
        feed(&mut history, t0, 0.0, 300.0, step);
        let values = history.values("clock");
        assert_eq!((values.first().copied(), values.last().copied()), (Some(240.0), Some(300.0)), "at {step} s the last 60 s are kept");
        assert_eq!(history.caption("clock"), "Last minute", "at {step} s");
    }
}

#[test]
fn the_caption_states_the_window_or_the_real_span_while_filling() {
    let t0 = Instant::now();
    let mut two = History::new(Duration::from_secs(120));
    assert_eq!(two.caption("clock"), "Last 2 minutes", "nothing read yet: the window");
    feed(&mut two, t0, 0.0, 40.0, 2.0);
    assert_eq!(two.caption("clock"), "Last 40 seconds", "filling");
    feed(&mut two, t0, 42.0, 200.0, 2.0);
    assert_eq!(two.caption("clock"), "Last 2 minutes");
    let mut one = History::new(Duration::from_secs(60));
    feed(&mut one, t0, 0.0, 0.0, 1.0);
    assert_eq!(one.caption("clock"), "Last second", "a single point");
}

#[test]
fn changing_the_update_speed_does_not_shrink_the_history() {
    let t0 = Instant::now();
    let mut history = History::new(Duration::from_secs(60));
    feed(&mut history, t0, 0.0, 120.0, 2.0);
    feed(&mut history, t0, 120.5, 5.0, 0.5);
    let values = history.values("clock");
    assert_eq!(values.first().copied(), Some(66.0), "still a full minute after speeding up");
    assert_eq!(history.caption("clock"), "Last minute");
}

#[test]
fn the_graph_spreads_the_points_over_the_window_by_time() {
    let t0 = Instant::now();
    let mut history = History::new(Duration::from_secs(60));
    feed(&mut history, t0, 0.0, 100.0, 2.0);
    let graph = history.graph("clock", 61);
    assert_eq!(graph.len(), 61, "a full window fills the graph at 2 s too");
    assert_eq!((graph[0], graph[1], graph[60]), (40.0, 41.0, 100.0), "one slot per second, in between interpolated");
    let mut filling = History::new(Duration::from_secs(60));
    feed(&mut filling, t0, 0.0, 30.0, 0.5);
    assert_eq!(filling.graph("clock", 61).len(), 31, "half a window fills half the graph");
    assert!(History::new(Duration::from_secs(60)).graph("clock", 61).is_empty());
}

#[test]
fn it_keeps_the_last_window_of_each_metric_by_age() {
    let (f, _) = fake("a", 0, None);
    let service = SensorService::new(vec![f]);
    let interest = service.interest();
    interest.set_history_window(Duration::from_millis(20));
    interest.set_interval_ms(5);
    // Kept by count (60 points), the first read would stay for 60 reads.
    until("the first read left the window", || interest.history("a.reads").first().is_some_and(|&v| v > 1.0));
    let h = interest.history("a.reads");
    assert!(h.windows(2).all(|w| w[0] < w[1]), "oldest first");
    assert!(h.len() < 60, "trimmed by age: {} points kept of 20 ms read every 5 ms", h.len());
    assert!(interest.history_caption("a.reads").starts_with("Last "));
}

#[test]
fn its_history_is_dropped_when_nobody_asks_any_more() {
    let (f, reads) = fake("a", 0, None);
    let service = SensorService::new(vec![f]);
    let interest = service.interest();
    interest.set_interval_ms(1);
    until("many reads", || reads.load(Ordering::SeqCst) > 10);
    // A read is counted as it begins and kept once it ends.
    until("a minute keeps every read", || interest.history("a.reads").len() > 10);
    interest.set_interval_ms(1000);
    drop(interest);
    let interest = service.interest();
    assert!(interest.history("a.reads").len() <= 1, "a new run starts a new history");
}

#[test]
fn statistics_count_every_published_frame() {
    let (f, reads) = fake("a", 0, None);
    let service = SensorService::new(vec![f]);
    let interest = service.interest();
    interest.set_interval_ms(1);
    until("a few reads", || reads.load(Ordering::SeqCst) > 3);
    let stats = interest.stats();
    let (lo, hi) = stats.min_max("a.reads").expect("frames counted");
    assert_eq!(lo, 1.0, "the first frame counts");
    assert!(hi > lo);
    let avg = stats.avg("a.reads").unwrap();
    assert!(lo < avg && avg <= hi, "avg {avg} within [{lo}, {hi}]");
}

#[test]
fn a_slow_provider_is_counted_once_per_read_not_once_per_frame() {
    let (fast, fast_reads) = fake("fast", 0, None);
    let (slow, slow_reads) = fake("slow", 40, None);
    let service = SensorService::new(vec![fast, slow]);
    let interest = service.interest();
    interest.set_interval_ms(1);
    until("a few slow reads", || slow_reads.load(Ordering::SeqCst) >= 4);
    let stats = interest.stats();
    let read = slow_reads.load(Ordering::SeqCst) as u64;
    assert!(fast_reads.load(Ordering::SeqCst) as u64 > read, "the fast provider published more frames");
    let counted = stats.samples("slow.reads");
    assert!((1..=read).contains(&counted), "the slow value counted {counted} times, read {read} times");
    assert!(stats.samples("fast.reads") <= fast_reads.load(Ordering::SeqCst) as u64);
}

#[test]
fn statistics_survive_while_any_interest_is_held() {
    let (f, reads) = fake("a", 0, None);
    let service = SensorService::new(vec![f]);
    let recorder = service.interest();
    let page = service.interest();
    page.set_interval_ms(1);
    until("a few reads", || reads.load(Ordering::SeqCst) > 3);
    let since = page.stats().since();
    drop(page); // the page is left
    let page = service.interest(); // and reopened
    assert_eq!(page.stats().min_max("a.reads").map(|(lo, _)| lo), Some(1.0), "the first frame is still counted");
    assert_eq!(page.stats().since(), since, "same epoch");
    drop(recorder);
}

#[test]
fn statistics_clear_when_the_last_interest_drops() {
    let (f, reads) = fake("a", 0, None);
    let service = SensorService::new(vec![f]);
    let interest = service.interest();
    interest.set_interval_ms(1);
    until("a few reads", || reads.load(Ordering::SeqCst) > 3);
    interest.set_interval_ms(1000);
    drop(interest);
    let interest = service.interest();
    let lo = interest.stats().min_max("a.reads").map(|(lo, _)| lo);
    assert!(lo.is_none_or(|lo| lo > 1.0), "a new run starts new statistics, got {lo:?}");
}

#[test]
fn reset_statistics_starts_a_new_epoch_for_every_interest() {
    let (f, reads) = fake("a", 0, None);
    let service = SensorService::new(vec![f]);
    let page = service.interest();
    let tile = service.interest();
    page.set_interval_ms(1);
    until("a few reads", || reads.load(Ordering::SeqCst) > 3);
    // Only the read in progress (value `before`) can still publish.
    let before = reads.load(Ordering::SeqCst) as f64;
    page.reset_stats();
    let lo = tile.stats().min_max("a.reads").map(|(lo, _)| lo);
    assert!(lo.is_none_or(|lo| lo >= before), "only frames after the reset count, got {lo:?} (reads before the reset {before})");
    assert!(tile.stats().since() >= page.stats().since() && page.stats().since() > 0, "the epoch is the reset's local time");
    until("counted again", || tile.stats().min_max("a.reads").is_some());
}
