use super::*;
use super::counters::FILLS;
use super::system_fill::{cpu_share, process_refresh, services_by_host, CpuShares, DiskSchedule};
use crate::perfdata::{counter, PerfLive};
use crate::sensors::model::{CounterSet, Instance};
use sysinfo::UpdateKind;

#[test]
fn updates_resumed_while_a_paused_sample_was_taken_sample_at_once() {
    // The speed went from paused to 60 s before the thread began to wait.
    let interval = AtomicU64::new(60_000);
    let refresh = AtomicBool::new(false);
    let start = Instant::now();
    wait_until_due(&interval, &refresh, start, 0);
    assert!(start.elapsed() < Duration::from_secs(1), "waited {:?}", start.elapsed());
}

#[test]
fn a_sample_taken_at_a_speed_waits_that_speed() {
    let interval = AtomicU64::new(150);
    let refresh = AtomicBool::new(false);
    let start = Instant::now();
    wait_until_due(&interval, &refresh, start, 150);
    assert!(start.elapsed() >= Duration::from_millis(150), "waited {:?}", start.elapsed());
}

#[test]
fn a_process_using_3_of_8_cores_reads_37_5_percent_over_any_window() {
    let three_cores = |window: Duration| (window.as_secs_f64() * 3.0 * 1000.0).round() as u64;
    for secs in [1.0, 5.0, 60.0] {
        let window = Duration::from_secs_f64(secs);
        assert_eq!(cpu_share(three_cores(window), window, 8), 37.5, "over {secs} s");
    }
    assert_eq!(cpu_share(9_000, Duration::from_secs(1), 8), 100.0, "never more than the whole machine");
    assert_eq!(cpu_share(500, Duration::ZERO, 8), 0.0, "no time, no share");
}

#[test]
fn a_restore_that_lands_mid_window_reads_the_share_over_the_time_since_the_last_refresh() {
    let mut shares = CpuShares::default();
    let (pid, start) = (42, 1_000);
    // 3 of 8 cores busy: 3,000 CPU ms per second.
    let mut cpu_ms = 7_000;
    assert_eq!(shares.share(pid, start, cpu_ms, Duration::from_secs(1), 8), 0.0, "first seen: nothing to compare");
    shares.finish();
    cpu_ms += 15_000;
    assert_eq!(shares.share(pid, start, cpu_ms, Duration::from_secs(5), 8), 37.5, "a 5 s window");
    shares.finish();
    cpu_ms += 180_000;
    assert_eq!(shares.share(pid, start, cpu_ms, Duration::from_secs(60), 8), 37.5, "a 60 s window");
    shares.finish();
    // Restored 2.3 s into the next window: the forced refresh reads 2.3 s.
    cpu_ms += 6_900;
    assert_eq!(shares.share(pid, start, cpu_ms, Duration::from_millis(2_300), 8), 37.5, "a restore mid-window");
    shares.finish();
    assert_eq!(shares.share(pid, start + 1, cpu_ms + 3_000, Duration::from_secs(1), 8), 0.0, "the PID used again by a new process");
    shares.finish();
    assert_eq!(shares.share(pid, start, cpu_ms + 3_000, Duration::from_secs(1), 8), 0.0, "a process the last refresh did not see");
}

/// What a test's fill call does with the process list: refresh it over
/// the time since the last call.
const REFRESH: ProcessList = ProcessList::Refresh { window: None };

/// This test process's row in `snap`.
fn own(snap: &Snapshot) -> &ProcRow {
    snap.procs.iter().find(|p| p.pid == std::process::id()).expect("this process is listed")
}

/// Keeps a core busy for a moment, so this process has CPU use to show.
fn spin() {
    let end = Instant::now() + Duration::from_millis(300);
    let mut x = 0u64;
    while Instant::now() < end {
        x = std::hint::black_box(x.wrapping_add(1));
    }
}

#[test]
fn a_tick_that_wants_no_facts_or_services_leaves_them_empty_and_fills_the_rest() {
    let mut fill = system_fill();
    fill(&mut Snapshot::default(), Wanted::NONE, REFRESH);
    spin();
    let mut snap = Snapshot::default();
    fill(&mut snap, Wanted::NONE, REFRESH);
    let me = own(&snap);
    assert_eq!((me.threads, me.peak_mem, me.app_id.clone()), (0, 0, None), "no facts read");
    assert!(snap.services.is_empty(), "no services listed");
    assert!(snap.mem_total > 0 && !snap.cpu_per_core.is_empty(), "the system totals");
    assert!(!snap.net.is_empty(), "the network");
    assert!(!me.name.is_empty() && me.cpu > 0.0, "each process's name and CPU: {:?} {}", me.name, me.cpu);
    assert!(me.mem > 0, "and memory");
}

#[test]
fn the_drives_are_read_every_tenth_wanted_tick_and_at_once_when_wanted_again() {
    let mut schedule = DiskSchedule::default();
    let read: Vec<usize> = (0..12).filter(|_| schedule.due(true)).collect();
    assert_eq!(read, [0, 10], "the first wanted tick, then every 10th");
    assert!(!schedule.due(false) && !schedule.due(false), "a tick that does not want them does not read them");
    assert!(schedule.due(true), "the first tick that wants them again reads them");
    assert!(!schedule.due(true), "then every 10th again");
}

#[test]
fn a_tick_that_wants_no_disks_lists_none_and_one_that_wants_them_lists_the_drives() {
    let mut fill = system_fill();
    let mut snap = Snapshot::default();
    fill(&mut snap, Wanted::NONE, REFRESH);
    assert!(snap.disks.is_empty(), "no drives listed: {:?}", snap.disks);
    let mut snap = Snapshot::default();
    fill(&mut snap, Wanted { disks: true, ..Wanted::NONE }, REFRESH);
    assert!(!snap.disks.is_empty(), "the mounted drives");
}

#[test]
fn facts_and_services_turned_back_on_are_in_the_next_sample() {
    let mut fill = system_fill();
    fill(&mut Snapshot::default(), Wanted::NONE, REFRESH);
    let mut snap = Snapshot::default();
    fill(&mut snap, Wanted::ALL, REFRESH);
    let me = own(&snap);
    assert!(me.threads > 0 && me.peak_mem > 0, "the facts of a process already listed: {} threads, peak {}", me.threads, me.peak_mem);
    if cfg!(any(windows, target_os = "macos")) {
        assert!(!snap.services.is_empty(), "the services under their hosts");
    }
}

#[test]
fn a_tick_without_the_process_list_leaves_its_rows_out_and_fills_the_totals() {
    let mut fill = system_fill();
    fill(&mut Snapshot::default(), Wanted::NONE, REFRESH);
    let mut snap = Snapshot::default();
    fill(&mut snap, Wanted::ALL, ProcessList::Carry);
    assert!(snap.procs.is_empty() && snap.services.is_empty(), "no rows and no services: the sampler carries the last ones");
    assert!(snap.mem_total > 0 && !snap.cpu_per_core.is_empty() && !snap.net.is_empty(), "the totals and the network");
    spin();
    let mut snap = Snapshot::default();
    fill(&mut snap, Wanted::NONE, REFRESH);
    assert!(own(&snap).cpu > 0.0, "the next refresh of the list has the CPU since the last one");
}

#[test]
fn the_process_list_reads_processes_without_their_threads() {
    // On Linux sysinfo lists every thread (/proc/<pid>/task) as a process
    // of its own unless told not to: 2759 rows for 520 processes, and a
    // tree summing each process's memory once per thread.
    let kind = process_refresh();
    assert!(!kind.tasks(), "threads are not processes");
    assert!(kind.cpu() && kind.memory() && kind.disk_usage(), "the columns still read: {kind:?}");
    assert_eq!((kind.exe(), kind.user(), kind.cmd()), (UpdateKind::OnlyIfNotSet, UpdateKind::OnlyIfNotSet, UpdateKind::OnlyIfNotSet));
}

#[test]
fn each_process_gets_its_gpu_and_one_without_engines_gets_zero() {
    let row = |pid, gpu| ProcRow { pid, gpu, ..Default::default() };
    let mut procs = vec![row(1234, 0.0), row(77, 9.0)];
    merge_gpu(&mut procs, &[(1234, 13.0)].into_iter().collect());
    assert_eq!(procs.iter().map(|p| (p.pid, p.gpu)).collect::<Vec<_>>(), [(1234, 13.0), (77, 0.0)]);
}

#[test]
fn each_service_names_its_host_group_registration_and_description() {
    let svchost = ProcRow { pid: 2148, name: "svchost.exe".into(), cmd: r"C:\Windows\system32\svchost.exe -k netsvcs -p".into(), ..Default::default() };
    let spooler = ProcRow { pid: 3000, name: "spoolsv.exe".into(), ..Default::default() };
    let running = |pid, name: &str, display: &str, shared| crate::services::RunningService { pid, name: name.into(), display: display.into(), shared };
    let services = [running(2148, "Winmgmt", "Windows Management Instrumentation", true), running(3000, "Spooler", "Print Spooler", false), running(9, "Gone", "No host", false)];
    let descriptions = [("Winmgmt".to_string(), "Provides a common interface.".to_string())].into_iter().collect();
    let by_host = services_by_host(&services, &[svchost, spooler], &descriptions);
    assert_eq!(
        by_host[&2148],
        [ServiceInfo {
            name: "Winmgmt".into(),
            display_name: "Windows Management Instrumentation".into(),
            description: "Provides a common interface.".into(),
            host: "svchost.exe (2148)".into(),
            group: "netsvcs".into(),
            registration: "Shared process".into(),
        }]
    );
    assert_eq!((by_host[&3000][0].group.as_str(), by_host[&3000][0].registration.as_str()), ("", "Own process"));
    assert!(!by_host.contains_key(&9), "a service whose host is not listed is left out");
}

#[test]
fn every_source_the_provider_state_counts_has_a_way_into_the_snapshot() {
    let filled: Vec<&str> = FILLS.iter().map(|f| f.0).collect();
    for key in crate::perfdata::COUNTERS.iter().chain(crate::perfdata::OPTIONAL).copied().chain([crate::perfdata::PERF_INFO]) {
        assert!(filled.contains(&key), "{key} is in FILLS");
    }
    assert_eq!(filled.len(), crate::perfdata::COUNTERS.len() + crate::perfdata::OPTIONAL.len() + 1, "and nothing else");
}

fn frame_of(sets: Vec<CounterSet>) -> crate::sensors::Frame {
    let mut frame = crate::sensors::Frame::build(1, &[], Vec::new());
    frame.counters = sets;
    frame
}

/// What a PC with two disks and an energy meter counts.
fn counted() -> Vec<CounterSet> {
    vec![
        CounterSet::new(counter::PERF, vec![Instance::new("_Total", 108.5), Instance::new("0,_Total", 108.5), Instance::new("0,0", 90.0)]),
        CounterSet::new(counter::IDLE, vec![Instance::new("0 C:", 75.0), Instance::new("1 D:", 100.0), Instance::new("_Total", 80.0)]),
        CounterSet::new(counter::DREAD, vec![Instance::new("0 C:", 2_000.0).with_raw(9_000_000), Instance::new("1 D:", 0.0).with_raw(5), Instance::new("_Total", 2_000.0).with_raw(9_000_005)]),
        CounterSet::new(counter::DWRITE, vec![Instance::new("0 C:", 500.0).with_raw(7_000_000), Instance::new("1 D:", 0.0).with_raw(0), Instance::new("_Total", 500.0).with_raw(7_000_000)]),
        CounterSet::new(counter::POWER, vec![Instance::new("rapl_package0_core0_core", 3_000.0), Instance::new("rapl_package0_pkg", 47_500.0)]),
        CounterSet::new(counter::DRESP, vec![Instance::new("0 C:", 0.0035), Instance::new("_Total", 0.0035)]),
        CounterSet::new(counter::KERNEL, vec![Instance::new("1", 4.0), Instance::new("0", 8.0), Instance::new("_Total", 6.0)]),
        CounterSet::new(counter::PAGEIN, vec![Instance::new("", 120.0).with_raw(9_000)]),
        CounterSet::new(counter::COMPR, vec![Instance::new("memory compression", 4096.0)]),
        CounterSet::new(counter::PAGEFILE, vec![Instance::new("_total", 40.0)]),
        CounterSet::new(crate::perfdata::PERF_INFO, vec![Instance::new("threads", 2_000.0), Instance::new("handles", 90_000.0), Instance::new("commit", 8e9), Instance::new("commit_limit", 3e10), Instance::new("cached", 4e9)]),
    ]
}

#[test]
fn the_performance_level_the_disks_and_the_package_power_come_from_the_frame() {
    let mut perf = PerfLive::default();
    counters_into(&mut perf, Some(&frame_of(counted())));
    assert_eq!(perf.cpu_perf_pct, 108.5);
    let disks: Vec<(u32, f32, f64, f64, u64, u64)> = perf.disks.iter().map(|d| (d.number, d.active, d.read_bps, d.write_bps, d.total_read, d.total_written)).collect();
    assert_eq!(disks, [(0, 25.0, 2_000.0, 500.0, 9_000_000, 7_000_000), (1, 0.0, 0.0, 0.0, 5, 0)], "_Total is not a disk");
    assert_eq!(perf.cpu_power_w, Some(47.5));
    assert!(perf.unanswered.is_empty(), "every counter answered: {:?}", perf.unanswered);
}

#[test]
fn the_system_counters_come_from_the_frame_with_the_kernel_cores_in_order() {
    let mut perf = PerfLive::default();
    counters_into(&mut perf, Some(&frame_of(counted())));
    assert_eq!(perf.disks[0].resp_ms, 3.5, "seconds per transfer, shown in ms");
    assert_eq!((perf.kernel_total, perf.kernel_per_core.clone()), (6.0, vec![8.0, 4.0]));
    assert_eq!((perf.hard_faults, perf.page_ins), (120.0, 9_000));
    assert_eq!((perf.compressed, perf.pagefile_pct), (4096, 40.0));
    assert_eq!((perf.threads, perf.handles, perf.commit, perf.commit_limit, perf.cached), (2_000, 90_000, 8_000_000_000, 30_000_000_000, 4_000_000_000));
}

#[test]
fn a_counter_nobody_answered_is_a_gap_and_the_others_are_not() {
    let mut perf = PerfLive::default();
    let only_idle = counted().into_iter().filter(|c| c.key == counter::IDLE).collect();
    counters_into(&mut perf, Some(&frame_of(only_idle)));
    let gaps: Vec<&str> = perf.unanswered.iter().copied().collect();
    assert_eq!(gaps, [counter::COMPR, counter::DREAD, counter::DRESP, counter::DWRITE, counter::KERNEL, counter::PAGEFILE, counter::PAGEIN, counter::PERF, crate::perfdata::PERF_INFO]);
    assert!(perf.answered(counter::IDLE));
    assert_eq!(perf.cpu_power_w, None, "no energy meter: no figure");
}

#[test]
fn without_a_frame_no_provided_counter_answered() {
    let mut perf = PerfLive::default();
    counters_into(&mut perf, None);
    let gaps: Vec<&str> = perf.unanswered.iter().copied().collect();
    assert_eq!(gaps, [counter::COMPR, counter::DREAD, counter::DRESP, counter::DWRITE, counter::IDLE, counter::KERNEL, counter::PAGEFILE, counter::PAGEIN, counter::PERF, crate::perfdata::PERF_INFO]);
    assert!(perf.disks.is_empty());
}

#[test]
fn a_counter_that_gave_no_instance_has_not_answered() {
    let mut perf = PerfLive::default();
    let mut sets = counted();
    sets[2] = CounterSet::new(counter::DREAD, Vec::new());
    counters_into(&mut perf, Some(&frame_of(sets)));
    assert!(!perf.answered(counter::DREAD) && perf.answered(counter::DWRITE));
}
