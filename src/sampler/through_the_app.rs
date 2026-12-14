//! The Sampler and the app over a sensor service of fake providers: the
//! counters of the core pages come from the shared service, per provider
//! group.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::app::{PerfItem, ProviderState, TaskApp};
use crate::perfdata::{counter, DiskLive, PerfLive};
use crate::sampler::Snapshot;
use crate::sensors::fake::{self, Script};
use crate::sensors::model::{CounterSet, Instance};
use crate::sensors::service::ProviderGroup;
use crate::sensors::SensorService;
use crate::settings::Settings;

mod counter_figures;
mod machine_and_gpu;
mod per_system;
mod timing;

const NORMAL: usize = 2;
const PAUSED: usize = 4;

fn settings(speed: usize) -> Settings {
    let mut settings = Settings::default();
    settings.speed = speed;
    settings
}

/// What a PC counts: the performance level, one disk, the package power.
fn counted(perf: f64) -> Vec<CounterSet> {
    vec![
        CounterSet::new(counter::PERF, vec![Instance::new("_Total", perf)]),
        CounterSet::new(counter::IDLE, vec![Instance::new("0 C:", 50.0), Instance::new("_Total", 50.0)]),
        CounterSet::new(counter::DREAD, vec![Instance::new("0 C:", 3_000_000.0).with_raw(9_000_000), Instance::new("_Total", 3_000_000.0)]),
        CounterSet::new(counter::DWRITE, vec![Instance::new("0 C:", 1_000_000.0).with_raw(4_000_000), Instance::new("_Total", 1_000_000.0)]),
        CounterSet::new(counter::POWER, vec![Instance::new("rapl_package0_pkg", 47_500.0)]),
    ]
    .into_iter()
    .chain(more_counted())
    .collect()
}

/// An app whose counters are what `script` says, over the sysinfo part of a
/// PC.
fn app_over(script: &Arc<Script>, speed: usize) -> (TaskApp, SensorService) {
    let service = counters_over(script);
    let app = TaskApp::headless_over(settings(speed), service.clone(), sysinfo_part);
    (app, service)
}

/// Pulls samples until `cond` holds.
fn pull_until(app: &mut TaskApp, what: &str, cond: impl Fn(&TaskApp) -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        app.pull_samples();
        if cond(app) {
            return;
        }
        assert!(Instant::now() < end, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_headless_app_over_fake_providers_shows_their_figures_on_the_core_pages() {
    let script = Script::new(counted(110.0));
    let (mut app, _service) = app_over(&script, NORMAL);
    app.machine_info = Some(crate::summary_view::tests::clocked(3_400));
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    let mut hand = by_hand(110.0);
    hand.machine_info = Some(crate::summary_view::tests::clocked(3_400));
    let top = |a: &TaskApp, item| a.stats(item).top.clone();
    assert!(top(&app, PerfItem::Cpu).iter().any(|(k, v)| k == "Speed" && v == "3.74 GHz"), "base clock x the fake performance level");
    assert_eq!(top(&app, PerfItem::Cpu), top(&hand, PerfItem::Cpu), "the CPU page");
    assert!(!top(&app, PerfItem::Disk(0)).is_empty());
    assert_eq!(top(&app, PerfItem::Disk(0)), top(&hand, PerfItem::Disk(0)), "the disk page: activity, rates and totals");
    assert_eq!(app.snap.perf.cpu_power_w, Some(47.5));
    assert_eq!(ProviderState::of(&app.snap), ProviderState::Healthy);
}

#[test]
fn a_required_counter_with_no_value_is_a_gap_and_degrades_the_state_an_optional_one_does_not() {
    let script = Script::new(counted(110.0).into_iter().filter(|c| c.key != counter::DWRITE).collect());
    let (mut app, _service) = app_over(&script, NORMAL);
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    assert!(!app.snap.perf.answered(counter::DWRITE), "no write rate: a gap");
    assert_eq!(ProviderState::of(&app.snap), ProviderState::Degraded);

    let script = Script::new(counted(110.0).into_iter().filter(|c| c.key != counter::PERF).collect());
    let (mut app, _service) = app_over(&script, NORMAL);
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    assert!(!app.snap.perf.answered(counter::PERF), "no performance level: a gap");
    assert_eq!(ProviderState::of(&app.snap), ProviderState::Healthy, "an optional counter never degrades");
}

#[test]
fn when_no_counter_answers_the_state_is_unavailable() {
    let script = Script::new(Vec::new());
    let (mut app, _service) = app_over(&script, NORMAL);
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    assert_eq!(ProviderState::of(&app.snap), ProviderState::Unavailable);
    assert_eq!(ProviderState::of(&Snapshot::default()), ProviderState::Waiting, "nothing sampled yet");
}

#[test]
fn paused_a_new_reading_does_not_change_the_pages_and_refresh_reads_once_after_the_request() {
    let script = Script::new(counted(110.0));
    let (mut app, _service) = app_over(&script, PAUSED);
    pull_until(&mut app, "the sample taken at start", |a| a.snap.seq >= 1);
    assert_eq!(app.snap.perf.cpu_perf_pct, 110.0);
    let reads = script.reads();
    // The PC changes while updates are paused.
    script.set(counted(55.0));
    script.slow(Duration::from_millis(150));
    std::thread::sleep(Duration::from_millis(300));
    app.pull_samples();
    assert_eq!(app.snap.perf.cpu_perf_pct, 110.0, "paused: the pages keep their figures");
    assert_eq!(script.reads(), reads, "paused: nothing is read");
    app.refresh_now();
    pull_until(&mut app, "the Refresh sample", |a| a.snap.seq >= 2);
    assert_eq!(app.snap.perf.cpu_perf_pct, 55.0, "built from a frame read after the Refresh, not the old one");
    assert_eq!(script.reads(), reads + 1, "Refresh reads once");
}

#[test]
fn the_first_figures_do_not_wait_for_the_hardware_sensors() {
    let counters = Script::new(counted(110.0));
    let hardware = Script::new(Vec::new());
    hardware.slow(Duration::from_secs(30));
    let service = SensorService::grouped(vec![(ProviderGroup::Counters, fake::provider("Windows counters", &counters)), (ProviderGroup::Hardware, fake::provider("Vendor GPU", &hardware))]);
    // A page is looking: the hardware provider is reading (for a long time).
    let _page = service.interest();
    let mut app = TaskApp::headless_over(settings(NORMAL), service.clone(), |_: &mut Snapshot| {});
    crate::addons::until("the hardware provider is reading", || hardware.reads() == 1);
    let start = Instant::now();
    while app.snap.seq == 0 {
        app.pull_samples();
        assert!(start.elapsed() < Duration::from_secs(1), "the first figures wait for the hardware");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(app.snap.perf.cpu_perf_pct, 110.0);
    assert_eq!(hardware.reads(), 1, "and the hardware provider is still in its first read");
}

const FAST: usize = 0;

/// The next sample the Sampler sends.
fn next_sample(app: &TaskApp) -> Snapshot {
    app.sampler.rx.recv_timeout(Duration::from_secs(10)).expect("the Sampler sends a sample")
}

fn counters_over(script: &Arc<Script>) -> SensorService {
    SensorService::grouped(vec![(ProviderGroup::Counters, fake::provider("Windows counters", script))])
}

#[test]
fn the_sampler_brings_a_frame_at_once_for_every_sample_it_sends() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let ctx = egui::Context::default();
    let at_once = Arc::new(AtomicUsize::new(0));
    let counter = at_once.clone();
    ctx.set_request_repaint_callback(move |info| {
        if info.delay.is_zero() {
            counter.fetch_add(1, Ordering::SeqCst);
        }
    });
    let script = Script::new(counted(110.0));
    let sampler = sampler_every(&script, settings(FAST).interval_ms(), crate::app::repaint_on_sample(ctx.clone()));
    // The first sample was taken at start; each one asks for a frame at once.
    for n in 1..=3 {
        let end = Instant::now() + Duration::from_secs(5);
        while at_once.load(Ordering::SeqCst) < n {
            assert!(Instant::now() < end, "{} frames asked at once for {n} samples", at_once.load(Ordering::SeqCst));
            std::thread::sleep(Duration::from_millis(5));
        }
        // The frame it asked for, so the next sample asks again.
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        if n < 3 {
            sampler.rx.recv_timeout(Duration::from_secs(10)).expect("the Sampler sends a sample");
        }
    }
}

#[test]
fn the_counters_are_read_once_per_tick_at_the_settings_speed_whatever_interval_an_addon_asks() {
    let script = Script::new(counted(110.0));
    let service = counters_over(&script);
    let app = TaskApp::headless_over(settings(FAST), service.clone(), |_: &mut Snapshot| {});
    // An add-on that wants the sensors every 20 ms (Power & Freq does).
    let addon = service.interest();
    addon.set_interval_ms(20);
    for tick in 1..=3 {
        let snap = next_sample(&app);
        assert_eq!(snap.seq, tick);
        assert_eq!(script.reads(), tick as usize, "one read per Sampler tick, not one per 20 ms: tick {tick}");
    }
    drop(addon);
}

#[test]
fn a_snapshots_counters_come_from_a_read_that_began_after_its_tick() {
    let script = Script::new(counted(100.0));
    let app = TaskApp::headless_over(settings(FAST), counters_over(&script), |_: &mut Snapshot| {});
    assert_eq!(next_sample(&app).perf.cpu_perf_pct, 100.0);
    for level in [120.0, 140.0, 90.0] {
        // The PC changes right after a sample: the next tick starts a quarter of a second later.
        script.set(counted(level));
        assert_eq!(next_sample(&app).perf.cpu_perf_pct, level as f32, "not a frame read before the tick");
    }
}

#[test]
fn the_settings_speed_is_the_counters_speed_and_not_the_hardwares() {
    let counters = Script::new(counted(110.0));
    let hardware = Script::new(Vec::new());
    let service = SensorService::grouped(vec![(ProviderGroup::Counters, fake::provider("Windows counters", &counters)), (ProviderGroup::Hardware, fake::provider("Vendor GPU", &hardware))]);
    let looking = service.interest_in(ProviderGroup::Hardware);
    looking.set_interval_ms(10);
    let app = TaskApp::headless_over(settings(FAST), service.clone(), |_: &mut Snapshot| {});
    for tick in 1..=2 {
        next_sample(&app);
        assert_eq!(counters.reads(), tick, "the counters read at the settings speed");
    }
    // The page asked for 10 ms, far faster than the counters' ticks: on a
    // loaded machine the reads come later, so wait for them (up to ten
    // seconds) instead of counting what a short window happened to hold.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while hardware.reads() <= 10 && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(hardware.reads() > 10, "the hardware at the speed of the page that looks: {}", hardware.reads());
}

#[test]
fn the_hardware_stops_with_the_last_page_while_the_sampler_keeps_the_counters() {
    let counters = Script::new(counted(110.0));
    let hardware = Script::new(Vec::new());
    let service = SensorService::grouped(vec![(ProviderGroup::Counters, fake::provider("Windows counters", &counters)), (ProviderGroup::Hardware, fake::provider("Vendor GPU", &hardware))]);
    let mut app = TaskApp::headless_over(settings(NORMAL), service.clone(), |_: &mut Snapshot| {});
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    assert_eq!(service.threads_in(ProviderGroup::Hardware), 0, "nobody looks at the hardware: it is not read");
    assert_eq!(hardware.reads(), 0);
    app.read_summary_sensors();
    crate::addons::until("the hardware runs for Summary", || service.threads_in(ProviderGroup::Hardware) > 0);
    app.addons.end_frame(); // Summary was drawn in this frame
    app.addons.end_frame(); // another page: Summary did not ask
    crate::addons::until("the hardware stops", || service.threads_in(ProviderGroup::Hardware) == 0);
    assert_eq!(service.threads_in(ProviderGroup::Counters), 1, "the sampler still reads the counters");
}

/// What the providers of the rest of the counters count: kernel time per
/// core, pages read, a disk's response time, the compressed memory, the page
/// file and what GetPerformanceInfo returns.
fn more_counted() -> Vec<CounterSet> {
    let named = |name: &str, value: f64| Instance::new(name, value);
    vec![
        CounterSet::new(counter::KERNEL, vec![named("0", 8.0), named("1", 4.0), named("_Total", 6.0)]),
        CounterSet::new(counter::PAGEIN, vec![Instance::new("", 120.0).with_raw(9_000)]),
        CounterSet::new(counter::DRESP, vec![named("0 C:", 0.0035), named("_Total", 0.0035)]),
        CounterSet::new(counter::COMPR, vec![named("memory compression", 512.0 * 1024.0 * 1024.0)]),
        CounterSet::new(counter::PAGEFILE, vec![named("_total", 40.0)]),
        CounterSet::new(crate::perfdata::PERF_INFO, vec![named("threads", 2_000.0), named("handles", 90_000.0), named("commit", 8e9), named("commit_limit", 3e10), named("cached", 4e9)]),
    ]
}

/// A hand-built snapshot with the same figures `counted(perf_level)` counts.
fn by_hand(perf_level: f32) -> TaskApp {
    let disk = DiskLive { number: 0, active: 50.0, read_bps: 3_000_000.0, write_bps: 1_000_000.0, total_read: 9_000_000, total_written: 4_000_000, resp_ms: 3.5, ..Default::default() };
    let perf = PerfLive {
        cpu_perf_pct: perf_level,
        disks: vec![disk],
        cpu_power_w: Some(47.5),
        kernel_total: 6.0,
        kernel_per_core: vec![8.0, 4.0],
        hard_faults: 120.0,
        page_ins: 9_000,
        compressed: 512 * 1024 * 1024,
        pagefile_pct: 40.0,
        threads: 2_000,
        handles: 90_000,
        commit: 8_000_000_000,
        commit_limit: 30_000_000_000,
        cached: 4_000_000_000,
        ..Default::default()
    };
    TaskApp::headless(settings(NORMAL), Snapshot { seq: 1, perf, compressed: 512 * 1024 * 1024, swap_total: 10_000_000_000, swap_used: 2_000_000_000, mem_total: 16_000_000_000, cpu_total: 20.0, cpu_per_core: vec![30.0, 10.0], ..Default::default() })
}

/// What the PC's sysinfo part reads: 20 % busy, a 10 GB page file.
fn sysinfo_part(snap: &mut Snapshot) {
    snap.cpu_total = 20.0;
    snap.cpu_per_core = vec![30.0, 10.0];
    snap.mem_total = 16_000_000_000;
    snap.swap_total = 10_000_000_000;
}

fn app_filled(script: &Arc<Script>, fill: impl FnMut(&mut Snapshot) + Send + 'static) -> TaskApp {
    TaskApp::headless_over(settings(NORMAL), counters_over(script), fill)
}

fn top(app: &TaskApp, item: PerfItem, key: &str) -> String {
    app.stats(item).top.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()).unwrap_or_else(|| panic!("no {key}"))
}

/// The newest point of Performance's kernel-time series (`cpu.k`).
fn kernel_last(app: &TaskApp) -> Option<f32> {
    app.ph.get("cpu.k").and_then(|h| h.back().copied())
}

/// A Sampler over `script`'s counters taking a sample every `interval_ms`
/// (0: paused), calling `on_sample` after each sample it sends, with an
/// empty fill; its first sample (taken at start) is already received.
fn sampler_every(script: &Arc<Script>, interval_ms: u64, on_sample: crate::sampler::OnSample) -> crate::sampler::Sampler {
    let sampler = crate::sampler::Sampler::start_with(interval_ms, counters_over(script), on_sample, || Box::new(|_: &mut Snapshot, _, _| {}));
    let first = sampler.rx.recv_timeout(Duration::from_secs(10)).expect("the sample taken at start");
    assert_eq!(first.seq, 1);
    sampler
}
