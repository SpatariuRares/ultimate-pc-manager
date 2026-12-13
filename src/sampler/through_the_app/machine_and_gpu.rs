//! The machine facts and the GPU figures the providers report, and a
//! provider that stops answering.

use super::*;

/// Fixed facts a fake PC reports: rated 3.4 GHz, 8 cores, one disk.
fn machine_facts(base_mhz: u32) -> crate::perfdata::StaticInfo {
    crate::perfdata::StaticInfo {
        cpu: crate::perfdata::CpuInfo { base_mhz, cores: 8, ..Default::default() },
        disks: vec![crate::perfdata::DiskInfo { number: 0, model: "Fake SSD".into(), ..Default::default() }],
        ..Default::default()
    }
}

fn row(app: &TaskApp, item: PerfItem, name: &str) -> Option<String> {
    app.stats(item).table.into_iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

#[test]
fn the_core_pages_show_the_machine_facts_their_providers_report() {
    let script = Script::new(counted(110.0));
    *script.machine.lock().unwrap() = Some(machine_facts(3_400));
    let (mut app, _service) = app_over(&script, NORMAL);
    // The facts join the frame after the first figures (a read of their own).
    pull_until(&mut app, "the machine facts", |a| a.snap.seq >= 1 && a.snap.machine.is_some());
    let top = app.stats(PerfItem::Cpu).top;
    assert!(top.iter().any(|(k, v)| k == "Speed" && v == "3.74 GHz"), "the base clock the provider reported x the performance level: {top:?}");
    assert_eq!(row(&app, PerfItem::Cpu, "Base speed:").as_deref(), Some("3.40 GHz"));
    assert_eq!(row(&app, PerfItem::Cpu, "Physical cores:").as_deref(), Some("8"));
}

#[test]
fn without_machine_facts_the_speed_and_base_speed_are_blank() {
    let script = Script::new(counted(110.0));
    let (mut app, _service) = app_over(&script, NORMAL);
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    let top = app.stats(PerfItem::Cpu).top;
    assert!(top.iter().any(|(k, v)| k == "Speed" && v == "\u{2014}"), "no base clock: no speed: {top:?}");
    assert_eq!(row(&app, PerfItem::Cpu, "Base speed:").as_deref(), Some("\u{2014}"));
}

#[test]
fn the_override_of_the_machine_wins_over_what_the_providers_report() {
    let script = Script::new(counted(110.0));
    *script.machine.lock().unwrap() = Some(machine_facts(3_400));
    let (mut app, _service) = app_over(&script, NORMAL);
    app.machine_info = Some(crate::summary_view::tests::clocked(2_000));
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1 && a.snap.machine.is_some());
    let top = app.stats(PerfItem::Cpu).top;
    assert!(top.iter().any(|(k, v)| k == "Speed" && v == "2.20 GHz"), "the override: {top:?}");
}

#[test]
fn the_machine_facts_stay_when_a_later_reading_has_none() {
    let script = Script::new(counted(110.0));
    *script.machine.lock().unwrap() = Some(machine_facts(3_400));
    let (mut app, _service) = app_over(&script, NORMAL);
    pull_until(&mut app, "the first sample", |a| a.snap.machine.is_some());
    let seq = app.snap.seq;
    *script.machine.lock().unwrap() = None;
    pull_until(&mut app, "a later sample", |a| a.snap.seq >= seq + 2);
    assert_eq!(row(&app, PerfItem::Cpu, "Base speed:").as_deref(), Some("3.40 GHz"), "the last facts stand");
}

/// The real providers on this PC (needs Windows counters): what the sampler
/// builds from them.
#[test]
#[ignore = "reads this PC's performance counters"]
fn on_this_pc_the_real_counter_providers_fill_the_snapshot() {
    let service = SensorService::grouped(crate::sensors::provider::standard(crate::availability::Availability::everything()));
    let mut app = TaskApp::headless_over(settings(NORMAL), service.clone(), |_: &mut Snapshot| {});
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    let perf = &app.snap.perf;
    eprintln!("perf {:?} power {:?} gaps {:?}", perf.cpu_perf_pct, perf.cpu_power_w, perf.unanswered);
    for d in &perf.disks {
        eprintln!("disk {} active {} read {} write {} total_read {} total_written {}", d.number, d.active, d.read_bps, d.write_bps, d.total_read, d.total_written);
    }
    assert!(perf.answered(counter::IDLE) && perf.answered(counter::DREAD) && perf.answered(counter::DWRITE), "disk counters answered");
    assert!(perf.disks.iter().any(|d| d.total_read > 0), "raw totals since boot come through");
    assert!(perf.cpu_perf_pct > 0.0, "the processor performance level");
    for key in [counter::KERNEL, counter::PAGEIN, counter::DRESP, crate::perfdata::PERF_INFO] {
        assert!(perf.answered(key), "{key} answered");
    }
    assert!(perf.threads > 0 && perf.handles > 0 && perf.commit > 0, "GetPerformanceInfo's figures: {perf:?}");
    assert!(perf.page_ins > 0, "pages read since boot");
    assert_eq!(service.threads_in(ProviderGroup::Hardware), 0, "only the counters run");
}

/// What one adapter counts (luid 0x1670C): per-process engine instances, an
/// engine of the same type twice, and the adapter's memory.
fn gpu_counted() -> Vec<CounterSet> {
    let engine = |pid: u32, eng: u32, ty: &str, v: f64| Instance::new(&format!("pid_{pid}_luid_0x00000000_0x0001670C_phys_0_eng_{eng}_engtype_{ty}"), v);
    vec![
        CounterSet::new(
            counter::GPU,
            vec![engine(1234, 0, "3D", 10.0), engine(88, 0, "3D", 20.0), engine(88, 1, "Copy", 1.5), engine(5, 2, "VideoDecode", 5.0), engine(1234, 3, "Copy", 2.5)],
        ),
        CounterSet::new(counter::GDED, vec![Instance::new("luid_0x00000000_0x0001670C_phys_0", 2_000_000_000.0)]),
        CounterSet::new(counter::GSH, vec![Instance::new("luid_0x00000000_0x0001670C_phys_0", 500_000_000.0)]),
    ]
}

const LUID: u64 = 0x1670C;

#[test]
fn the_gpu_figures_of_the_core_pages_come_from_the_provider() {
    let script = Script::new(counted(110.0).into_iter().chain(gpu_counted()).collect());
    let (mut app, _service) = app_over(&script, NORMAL);
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    let gpus = &app.snap.perf.gpus;
    assert_eq!(gpus.len(), 1);
    let gpu = &gpus[0];
    assert_eq!(gpu.luid, LUID);
    let named = |v: &[(String, f32)]| v.iter().map(|(n, x)| (n.clone(), *x)).collect::<Vec<_>>();
    assert_eq!(named(&gpu.cells), [("3D".to_string(), 30.0), ("Copy 1".into(), 1.5), ("Video decode".into(), 5.0), ("Copy 2".into(), 2.5)], "every engine in index order, repeated types numbered");
    assert_eq!(named(&gpu.engines), [("3D".to_string(), 30.0), ("Copy".into(), 2.5), ("Video decode".into(), 5.0)], "the busiest engine of each type");
    assert_eq!((gpu.util, gpu.dedicated, gpu.shared), (30.0, 2_000_000_000, 500_000_000));
    // The same figures, built by hand, give the same page.
    let hand_gpu = crate::perfdata::GpuLive { luid: LUID, util: 30.0, engines: gpu.engines.clone(), cells: gpu.cells.clone(), dedicated: 2_000_000_000, shared: 500_000_000 };
    let hand = TaskApp::headless(settings(NORMAL), Snapshot { seq: 1, perf: PerfLive { gpus: vec![hand_gpu], ..Default::default() }, ..Default::default() });
    let top = app.stats(PerfItem::Gpu(LUID)).top.clone();
    assert!(top.iter().any(|(k, v)| k == "Utilization" && v.starts_with("30")), "{top:?}");
    assert_eq!(top, hand.stats(PerfItem::Gpu(LUID)).top, "the GPU page");
    assert_eq!(ProviderState::of(&app.snap), ProviderState::Healthy, "a GPU never degrades the state");
}

#[test]
fn each_process_shows_the_gpu_of_its_engines_and_one_without_engines_shows_zero() {
    let script = Script::new(counted(110.0).into_iter().chain(gpu_counted()).collect());
    let mut app = TaskApp::headless_over(settings(NORMAL), counters_over(&script), |snap: &mut Snapshot| {
        let row = |pid, gpu| crate::sampler::ProcRow { pid, gpu, ..Default::default() };
        snap.procs = vec![row(1234, 99.0), row(88, 99.0), row(77, 99.0)];
    });
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    let by_pid: Vec<(u32, f32)> = app.snap.procs.iter().map(|p| (p.pid, p.gpu)).collect();
    assert_eq!(by_pid, [(1234, 12.5), (88, 21.5), (77, 0.0)]);
}

#[test]
fn flight_recorder_is_handed_the_gpu_engines_in_every_sample() {
    let script = Script::new(counted(110.0).into_iter().chain(gpu_counted()).collect());
    let (app, _service) = app_over(&script, NORMAL);
    // The samples as they go to the add-ons (the app hands each one on).
    let mut seen = Vec::new();
    let end = Instant::now() + Duration::from_secs(10);
    while seen.len() < 3 {
        assert!(Instant::now() < end, "timed out waiting for three samples");
        if let Ok(sample) = app.sampler.rx.recv_timeout(Duration::from_millis(100)) {
            seen.push(sample);
        }
    }
    for s in &seen {
        let engines = crate::addons::flight_recorder::layout::engines_of(&s.perf.gpus, &[]);
        assert_eq!(engines.map(|e| e.cells.len()), Some(4), "sample {} carries the engines: {:?}", s.seq, s.perf.gpus);
    }
}

#[test]
fn a_pc_whose_gpu_counters_give_nothing_has_no_gpu_figures_and_no_gap_for_them() {
    let script = Script::new(counted(110.0));
    let (mut app, _service) = app_over(&script, NORMAL);
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    assert!(app.snap.perf.gpus.is_empty() && app.snap.perf.gpu_by_pid.is_empty());
    assert_eq!(ProviderState::of(&app.snap), ProviderState::Healthy, "no GPU driver is not a problem");
}

#[test]
fn the_first_figures_do_not_wait_for_the_machine_facts() {
    let script = Script::new(counted(110.0));
    *script.machine.lock().unwrap() = Some(machine_facts(3_400));
    *script.machine_delay.lock().unwrap() = Duration::from_millis(1_500);
    let start = Instant::now();
    let app = TaskApp::headless_over(settings(FAST), counters_over(&script), |_: &mut Snapshot| {});
    let first = next_sample(&app);
    assert!(start.elapsed() < Duration::from_millis(700), "the first snapshot waited for the facts: {:?}", start.elapsed());
    assert_eq!(first.perf.cpu_perf_pct, 110.0, "with its counter figures");
    assert!(first.machine.is_none(), "the facts come when they are read");
    let mut seen = first;
    while seen.machine.is_none() {
        seen = next_sample(&app);
    }
    assert_eq!(seen.machine.unwrap().cpu.base_mhz, 3_400);
}

#[test]
fn a_provider_that_stops_answering_turns_its_figures_into_gaps_and_degrades_the_state() {
    let (disks, rest): (Vec<_>, Vec<_>) = counted(110.0).into_iter().partition(|c| [counter::PERF, counter::IDLE, counter::DREAD, counter::DWRITE, counter::POWER].contains(&c.key));
    let (disks, rest) = (Script::new(disks), Script::new(rest));
    let service = SensorService::grouped(vec![(ProviderGroup::Counters, fake::provider("Disk counters", &disks)), (ProviderGroup::Counters, fake::provider("System counters", &rest))]);
    let mut app = TaskApp::headless_over(settings(FAST), service, sysinfo_part);
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    assert_eq!(kernel_last(&app), Some(6.0));
    assert_eq!(ProviderState::of(&app.snap), ProviderState::Healthy);
    // The system counters stop answering (a read that never ends).
    rest.slow(Duration::from_secs(20));
    pull_until(&mut app, "the read timeout", |a| !a.snap.perf.answered(counter::KERNEL));
    assert!(kernel_last(&app).is_some_and(|v| v.is_nan()), "a gap, not 0 and not the old figure");
    assert_eq!(ProviderState::of(&app.snap), ProviderState::Degraded);
    assert_eq!(crate::app::status_parts(false, ProviderState::of(&app.snap), 0, "", 1)[0], "Native providers degraded");
    assert!(app.snap.perf.answered(counter::DREAD), "the other provider's figures stay");
}

#[test]
fn one_reading_gives_a_core_page_and_an_addon_the_same_speed() {
    let script = Script::cpu(crate::sensors::cpu::CpuSample { name: "Test CPU".into(), base_mhz: Some(3_400.0), performance_percent: Some(110.0), ..Default::default() });
    *script.machine.lock().unwrap() = Some(machine_facts(3_400));
    let service = counters_over(&script);
    let mut app = TaskApp::headless_over(settings(FAST), service.clone(), |_: &mut Snapshot| {});
    // What an add-on reads: the latest frame, as Power & Freq's Core Average does.
    let addon = service.interest();
    for (level, shown) in [(110.0, "3.74 GHz"), (150.0, "5.10 GHz")] {
        script.cpu.lock().unwrap().as_mut().unwrap().performance_percent = Some(level);
        script.set(vec![CounterSet::new(counter::PERF, vec![Instance::new("_Total", level)])]);
        pull_until(&mut app, "a sample of this reading", |a| a.snap.perf.cpu_perf_pct == level as f32 && a.snap.machine.is_some());
        let frame = addon.latest().expect("a frame");
        let hz = frame.reading(crate::sensors::cpu::CORE_AVERAGE).and_then(|r| r.value).expect("Core Average");
        assert_eq!(crate::metrics::fmt_ghz((hz / 1e6) as f32), shown, "the add-on");
        assert_eq!(top(&app, PerfItem::Cpu, "Speed"), shown, "the core page");
    }
}
