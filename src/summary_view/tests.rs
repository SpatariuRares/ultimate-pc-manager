//! The Summary view's tests.

use super::*;
use crate::app::TaskApp;
use crate::perfdata::PerfLive;
use crate::sampler::Snapshot;
use crate::settings::{Settings, SPEEDS};

const GB: u64 = 1 << 30;

/// A sample of a PC whose CPU runs at 110% of a 3.40 GHz base clock
/// (sysinfo still reports a stale 2.90 GHz).
fn sample() -> Snapshot {
    Snapshot {
        seq: 1,
        cpu_total: 15.4,
        cpu_per_core: vec![20.0, 10.0],
        cpu_freq_mhz: 2_900,
        mem_total: 64 * GB,
        mem_used: 25 * GB,
        perf: PerfLive { cpu_perf_pct: 110.0, ..Default::default() },
        procs: vec![ProcRow { pid: 16244, name: "Code.exe".into(), cpu: 8.0, mem: 4_300_000_000, ..Default::default() }],
        ..Default::default()
    }
}

/// The machine's fixed facts with a base clock of `base_mhz`.
pub(crate) fn clocked(base_mhz: u32) -> crate::perfdata::StaticInfo {
    crate::perfdata::StaticInfo { cpu: crate::perfdata::CpuInfo { base_mhz, ..Default::default() }, ..Default::default() }
}

/// `snap` as read on a machine with a 3.40 GHz base clock.
fn on_this_machine(mut snap: Snapshot) -> Snapshot {
    snap.machine = Some(std::sync::Arc::new(clocked(3_400)));
    snap
}

/// The Summary view of a headless app on `snap`, with a base clock of
/// `base_mhz`.
fn view_of(snap: Snapshot, base_mhz: u32) -> SummaryView {
    view_with(&Settings::default(), snap, base_mhz)
}

/// The same with the settings given.
fn view_with(settings: &Settings, snap: Snapshot, base_mhz: u32) -> SummaryView {
    view_as(settings, snap, base_mhz, crate::availability::Availability::everything())
}

/// The same on a system with only the facilities `availability` has.
fn view_as(settings: &Settings, mut snap: Snapshot, base_mhz: u32, availability: crate::availability::Availability) -> SummaryView {
    snap.machine = Some(std::sync::Arc::new(clocked(base_mhz)));
    let lent = crate::core_page::testing::Lent { availability, ..Default::default() };
    SummaryView::build(&lent.ctx(settings, &snap), None)
}

#[test]
fn cpu_speed_is_the_base_clock_times_the_live_performance_level() {
    let view = view_of(sample(), 3_400);
    assert_eq!(view.cpu.sub_text(), "3.74 GHz", "3400 MHz x 110%, not sysinfo's 2.90 GHz");
    assert!(view.band.sub.contains("at 3.74 GHz"), "the band reads the same speed: {}", view.band.sub);
}

#[test]
fn without_a_live_clock_or_a_base_clock_the_speed_is_a_gap_on_card_and_band() {
    let no_clock = Snapshot { perf: PerfLive { cpu_perf_pct: 0.0, ..Default::default() }, ..sample() };
    for (view, why) in [(view_of(no_clock, 3_400), "no live performance level"), (view_of(sample(), 0), "no base clock")] {
        assert_eq!(view.cpu.sub_text(), GAP, "{why}: the card shows a gap, not 0.00 GHz");
        assert!(!view.band.sub.contains("GHz"), "{why}: the band leaves the speed out: {}", view.band.sub);
    }
}

#[test]
fn before_the_first_sample_every_card_is_a_gap_and_the_page_waits() {
    let view = view_of(Snapshot::default(), 3_400);
    assert!(view.waiting);
    for card in view.cards() {
        assert_eq!(card.value_text(), GAP, "{} shows no 0% / 0 B/s", card.metric.title());
        assert_eq!(card.sub_text(), GAP, "{} has no sub-line yet", card.metric.title());
    }
    assert_eq!(view.band.sub, "Waiting for the first sample");
}

#[test]
fn paused_updates_keep_the_last_view() {
    let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
    feed.send(on_this_machine(sample())).expect("sent");
    app.pull_samples();
    let before = app.summary_view().clone();
    assert_eq!(before.cpu.value_text(), "15%", "the first sample reached the view");
    app.settings.speed = SPEEDS.iter().position(|s| s.1 == 0).expect("a Paused speed");
    feed.send(Snapshot { seq: 2, cpu_total: 99.0, ..on_this_machine(sample()) }).expect("sent");
    app.pull_samples();
    let paused = app.summary_view().clone();
    assert_eq!(paused.cards(), before.cards(), "paused, the figures stay those of the last sample");
    assert_eq!(paused.band.sub, before.band.sub);
    assert_eq!(paused.band.headline, "Updates paused", "the page says it is paused");
}

const MIB: f64 = 1_048_576.0;

/// A sample whose processes did 500 MB/s of I/O (mostly network and
/// device traffic) while the two physical disks read 4 MB/s and wrote
/// 6 MB/s, and whose Ethernet (most bytes since boot) and Wi-Fi carry
/// 2 MB/s together; a third adapter never carried a byte.
fn traffic() -> Snapshot {
    use crate::perfdata::DiskLive;
    use crate::sampler::NetRow;
    Snapshot {
        disk_read_bps: 300.0 * MIB,
        disk_write_bps: 200.0 * MIB,
        perf: PerfLive {
            cpu_perf_pct: 110.0,
            disks: vec![
                DiskLive { number: 0, read_bps: MIB, write_bps: 2.0 * MIB, ..Default::default() },
                DiskLive { number: 1, read_bps: 3.0 * MIB, write_bps: 4.0 * MIB, ..Default::default() },
            ],
            ..Default::default()
        },
        net: vec![
            NetRow { rx_bps: 1_000_000.0, tx_bps: 250_000.0, total_rx: 90 * GB, total_tx: 10 * GB },
            NetRow { rx_bps: 500_000.0, tx_bps: 250_000.0, total_rx: GB, total_tx: GB },
            NetRow { ..Default::default() },
        ],
        ..sample()
    }
}

#[test]
fn the_disk_card_sums_every_physical_disk_not_the_process_io() {
    let view = view_of(traffic(), 3_400);
    assert_eq!(view.disk.value_text(), "10.0 MB/s", "1+2+3+4 MB/s of disk bytes, not 500 MB/s of process I/O");
    assert_eq!(view.disk.sub_text(), "R 4.0 MB/s  W 6.0 MB/s");
}

#[test]
fn the_network_card_combines_every_adapter_and_counts_them() {
    let view = view_of(traffic(), 3_400);
    assert_eq!(view.network.value_text(), "16.0 Mbps", "2 MB/s over both adapters, not Ethernet's 10.0 Mbps alone");
    assert_eq!(view.network.sub_text(), "2 adapters combined", "the adapter that never carried a byte is not counted");
}

#[test]
fn with_no_adapter_the_network_card_is_a_gap() {
    let view = view_of(Snapshot { net: vec![], ..traffic() }, 3_400);
    assert_eq!(view.network.value_text(), GAP, "not 0 B/s");
    assert_eq!(view.network.sub_text(), "No adapter");
}

#[test]
fn the_disk_and_network_graphs_follow_the_new_figures() {
    let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
    let mut second = traffic();
    second.seq = 2;
    second.perf.disks.truncate(1);
    second.net.truncate(1);
    for snap in [traffic(), second] {
        feed.send(snap).expect("sent");
        app.pull_samples();
    }
    let view = app.summary_view().clone();
    assert_eq!(view.disk.history, vec![(10.0 * MIB) as f32, (3.0 * MIB) as f32], "disk bytes per second");
    assert_eq!(view.network.history, vec![2_000_000.0, 1_250_000.0], "all adapters' bytes per second");
}

#[test]
fn the_disk_card_is_a_gap_when_a_disk_counter_failed() {
    for failed in ["dread", "dwrite"] {
        let mut snap = traffic();
        snap.perf.unanswered = [failed].into_iter().collect();
        let view = view_of(snap, 3_400);
        assert_eq!(view.disk.value_text(), GAP, "{failed} failed: no stale or partial disk figure");
        assert_eq!(view.disk.sub_text(), GAP, "{failed} failed");
    }
}

/// A sample with 40 busy processes (pid 101..=140, CPU 1..=40) plus the
/// idle process and the app itself, the busiest of all.
fn crowded() -> Snapshot {
    let mut procs: Vec<ProcRow> = (1..=40)
        .map(|i| ProcRow { pid: 100 + i, name: format!("p{i}.exe"), cpu: i as f32, mem: 1_000, ..Default::default() })
        .collect();
    procs.push(ProcRow { pid: 0, name: "System Idle Process".into(), cpu: 95.0, ..Default::default() });
    procs.push(ProcRow { pid: std::process::id(), name: "tests.exe".into(), cpu: 99.0, ..Default::default() });
    Snapshot { procs, ..sample() }
}

/// The PIDs "who is using it" names for `metric`.
fn users_of(view: &SummaryView, metric: Metric) -> Vec<u32> {
    view.consumers.iter().find(|c| c.metric == metric).map(|c| c.top.iter().map(|p| p.pid).collect()).unwrap_or_default()
}

#[test]
fn who_is_using_it_names_the_three_busiest_processes_of_each_resource() {
    let mut snap = crowded();
    snap.procs.push(ProcRow { pid: 300, name: "writer.exe".into(), disk_write: 8.0 * MIB, ..Default::default() });
    snap.procs.push(ProcRow { pid: 301, name: "game.exe".into(), gpu: 55.0, mem: 9_000_000_000, ..Default::default() });
    let view = view_of(snap, 3_400);
    assert_eq!(users_of(&view, Metric::Cpu), vec![140, 139, 138]);
    assert_eq!(users_of(&view, Metric::Memory), vec![301, 101, 102], "most memory first; equal memory keeps the list order");
    assert_eq!(users_of(&view, Metric::Disk), vec![300], "only processes that read or write");
    assert_eq!(users_of(&view, Metric::Gpu), vec![301]);
    let cpu = &view.consumers[0].top[0];
    assert_eq!((cpu.name.as_str(), cpu.figure.as_str()), ("p40.exe", "40.0%"));
    let disk = &view.consumers.iter().find(|c| c.metric == Metric::Disk).expect("disk group").top[0];
    assert_eq!(disk.figure, "8.0 MB/s");
}

#[test]
fn a_bar_is_the_share_of_the_whole_resource_and_on_the_disk_of_the_busiest() {
    let mut snap = crowded();
    snap.mem_total = 16_000_000_000;
    snap.procs.push(ProcRow { pid: 300, name: "writer.exe".into(), disk_write: 8.0 * MIB, ..Default::default() });
    snap.procs.push(ProcRow { pid: 302, name: "reader.exe".into(), disk_read: 2.0 * MIB, ..Default::default() });
    snap.procs.push(ProcRow { pid: 301, name: "game.exe".into(), gpu: 55.0, mem: 4_000_000_000, ..Default::default() });
    let view = view_of(snap, 3_400);
    let shares = |m: Metric| view.consumers.iter().find(|c| c.metric == m).expect("group").top.iter().map(|p| p.share).collect::<Vec<f32>>();
    assert_eq!(shares(Metric::Cpu), [0.40, 0.39, 0.38], "a share of the whole CPU");
    assert_eq!(shares(Metric::Memory)[0], 0.25, "4 of 16 GB");
    assert_eq!(shares(Metric::Gpu), [0.55]);
    assert_eq!(shares(Metric::Disk), [1.0, 0.25], "against the busiest, the whole disk being unknown");
}

#[test]
fn without_a_process_on_the_gpu_there_is_no_gpu_group() {
    let view = view_of(crowded(), 3_400);
    assert!(view.consumers.iter().all(|c| c.metric != Metric::Gpu));
}

#[test]
fn the_app_itself_and_the_idle_process_are_left_out_of_who_is_using_it() {
    let view = view_of(crowded(), 3_400);
    let cpu = users_of(&view, Metric::Cpu);
    assert!(!cpu.contains(&std::process::id()), "Show Task Manager in Reports is off");
    assert!(!cpu.contains(&0), "the idle process is left out");
    assert_eq!(cpu.len(), CONSUMERS, "the next busiest process takes the app's place");
}

#[test]
fn the_app_itself_is_named_when_shown_in_reports() {
    // Hide Microsoft Services and Processes does not reach Summary.
    let mut settings = Settings::default();
    settings.show_self_in_reports = true;
    settings.hide_microsoft = true;
    let view = view_with(&settings, crowded(), 3_400);
    assert_eq!(users_of(&view, Metric::Cpu).first(), Some(&std::process::id()), "the busiest, so first");
}

#[test]
fn a_tie_goes_to_the_process_with_more_memory() {
    let mut snap = crowded();
    snap.procs.push(ProcRow { pid: 200, name: "heavy.exe".into(), cpu: 40.0, mem: 9_000, ..Default::default() });
    assert_eq!(users_of(&view_of(snap, 3_400), Metric::Cpu), vec![200, 140, 139]);
}

#[test]
fn before_the_first_sample_nobody_is_using_anything() {
    assert!(view_of(Snapshot::default(), 3_400).consumers.is_empty());
}

/// A card for `metric` at `pressure`, showing `value`.
fn card(metric: Metric, pressure: Option<Pressure>, value: &str) -> Card {
    Card { metric, pressure, value: Some(value.into()), sub: Some(format!("{} line", metric.title())), ..Default::default() }
}

fn uses(metric: Metric, name: &str, figure: &str) -> Consumers {
    Consumers { metric, top: vec![Consumer { pid: 1, name: name.into(), figure: figure.into(), share: 0.5 }] }
}

#[test]
fn a_percentage_turns_busy_at_60_and_saturated_at_90_and_memory_only_near_full() {
    for metric in [Metric::Cpu, Metric::Disk, Metric::Gpu] {
        assert_eq!([59.9, 60.0, 89.9, 90.0].map(|p| pressure(metric, p)), [Pressure::Calm, Pressure::Busy, Pressure::Busy, Pressure::Saturated], "{metric:?}");
    }
    assert_eq!([66.0, 80.0, 91.9, 92.0].map(|p| pressure(Metric::Memory, p)), [Pressure::Calm, Pressure::Busy, Pressure::Busy, Pressure::Saturated]);
}

#[test]
fn a_calm_pc_says_so_with_the_band_line() {
    let (cpu, mem) = (card(Metric::Cpu, Some(Pressure::Calm), "5%"), card(Metric::Memory, Some(Pressure::Calm), "30%"));
    let v = verdict(false, &[&cpu, &mem], &[], "CPU 5.0% \u{b7} memory 30.0% \u{b7} 80 processes");
    assert_eq!(v.pressure, Some(Pressure::Calm));
    assert_eq!(v.headline, "Your PC is running smoothly");
    assert_eq!(v.reason, "CPU 5.0% \u{b7} memory 30.0% \u{b7} 80 processes");
}

#[test]
fn the_worst_resource_makes_the_verdict_and_its_busiest_process_explains_it() {
    let cpu = card(Metric::Cpu, Some(Pressure::Busy), "72%");
    let mem = card(Metric::Memory, Some(Pressure::Saturated), "97%");
    let net = card(Metric::Network, None, "1 Mbps");
    let v = verdict(false, &[&cpu, &mem, &net], &[uses(Metric::Cpu, "rustc", "40.0%"), uses(Metric::Memory, "chrome", "12.0 GB")], "");
    assert_eq!(v.pressure, Some(Pressure::Saturated));
    assert_eq!(v.headline, "Your PC is under load: the memory is saturated");
    assert_eq!(v.reason, "Most memory goes to chrome (12.0 GB)");
}

#[test]
fn on_a_tie_the_first_row_makes_the_verdict() {
    let cpu = card(Metric::Cpu, Some(Pressure::Busy), "72%");
    let disk = card(Metric::Disk, Some(Pressure::Busy), "40 MB/s");
    let v = verdict(false, &[&cpu, &disk], &[], "");
    assert_eq!(v.headline, "Your PC is busy: CPU at 72%");
    assert_eq!(v.reason, "CPU line", "no process to name: the row's own line");
}

#[test]
fn without_a_reading_or_before_the_first_sample_there_is_no_verdict() {
    let net = card(Metric::Network, None, "1 Mbps");
    let v = verdict(false, &[&net], &[], "band");
    assert_eq!((v.pressure, v.headline.as_str()), (None, "Nothing to judge by yet"));
    let v = verdict(true, &[&net], &[], "band");
    assert_eq!((v.pressure, v.headline.as_str(), v.reason.as_str()), (None, "Waiting for the first sample", ""));
}

#[test]
fn the_disk_pressure_is_the_busiest_disks_active_time_and_the_network_has_none() {
    let view = view_of(traffic(), 3_400);
    assert!(view.disk.pressure.is_some(), "the idle-time counter answered");
    assert_eq!(view.network.pressure, None);
    let failed = Snapshot { perf: PerfLive { unanswered: ["idle"].into_iter().collect(), ..traffic().perf }, ..traffic() };
    assert_eq!(view_of(failed, 3_400).disk.pressure, None, "no active time: nothing to judge by");
}

/// `sample()` with these performance counters failed.
fn with_failed(counters: &[&'static str]) -> Snapshot {
    let s = sample();
    Snapshot { perf: PerfLive { unanswered: counters.iter().copied().collect(), ..s.perf.clone() }, ..s }
}

#[test]
fn every_counter_answered_is_healthy() {
    let view = view_of(sample(), 3_400);
    assert_eq!(view.band.providers, ProviderState::Healthy);
    assert_eq!(view.band.headline, "Native providers healthy");
}

#[test]
fn counters_a_healthy_pc_may_never_answer_keep_it_healthy() {
    let view = view_of(with_failed(&["perf", "compr", "pagefile"]), 3_400);
    assert_eq!(view.band.providers, ProviderState::Healthy);
    assert_eq!(view.cpu.sub_text(), GAP, "their own figures are still gaps");
}

#[test]
fn some_failed_counters_are_degraded_and_their_figures_are_gaps() {
    // The speed counter failed: its stale 110% must not be applied.
    let view = view_of(with_failed(&["perf", "dread"]), 3_400);
    assert_eq!(view.band.providers, ProviderState::Degraded);
    assert_eq!(view.band.headline, "Native providers degraded");
    assert_eq!(view.cpu.sub_text(), GAP, "the speed whose counter failed is a gap, not a figure");
    assert!(!view.band.sub.contains("GHz"), "the band leaves the failed speed out: {}", view.band.sub);
    assert_eq!(view.cpu.value_text(), "15%", "figures from other sources are still shown");
}

#[test]
fn no_counter_answered_is_unavailable() {
    let every: Vec<&'static str> = crate::perfdata::COUNTERS.iter().chain(crate::perfdata::OPTIONAL).copied().chain([PERF_INFO]).collect();
    let view = view_of(with_failed(&every), 3_400);
    assert_eq!(view.band.providers, ProviderState::Unavailable);
    assert_eq!(view.band.headline, "Native providers unavailable");
    assert_eq!(view.cpu.sub_text(), GAP);
}

#[test]
fn the_status_bar_says_what_the_band_says() {
    let app = TaskApp::headless(Settings::default(), with_failed(&["dread"]));
    let [status, ..] = status_parts(false, ProviderState::of(&app.snap), 1, "", 1);
    assert_eq!(status, "Native providers degraded");
    assert_eq!(view_of(with_failed(&["dread"]), 3_400).band.headline, status);
}

#[test]
fn the_cpu_footer_names_the_logical_processors_and_the_shared_speed() {
    let view = view_of(sample(), 3_400);
    assert_eq!(view.cpu_footer, "2 logical processors \u{b7} Speed 3.74 GHz");
}

#[test]
fn without_a_speed_the_cpu_footer_shows_a_gap() {
    let view = view_of(sample(), 0);
    assert_eq!(view.cpu_footer, "2 logical processors \u{b7} Speed \u{2014}");
}

#[test]
fn without_the_processor_clocks_the_card_and_footer_leave_the_speed_out() {
    use crate::availability::{Availability, SystemFacility};
    let view = view_as(&Settings::default(), sample(), 3_400, Availability::everything_without(&[SystemFacility::CpuClocks]));
    assert_eq!(view.cpu_footer, "2 logical processors");
    assert_eq!(view.cpu.sub_text(), "", "no dash where the speed would be");
}

/// `sample()` with 39 GB available, 12 GB cached and 2 GB of page file used.
fn with_memory() -> Snapshot {
    let s = sample();
    Snapshot {
        mem_avail: 39 * GB,
        swap_total: 16 * GB,
        swap_used: 2 * GB,
        perf: PerfLive { cached: 12 * GB, ..s.perf.clone() },
        ..s
    }
}

#[test]
fn the_memory_card_shows_available_cached_and_swap() {
    let view = view_of(with_memory(), 3_400);
    assert_eq!(view.memory_footer, "Available 39.0 GB \u{b7} Cached 12.0 GB \u{b7} Swap 2.0 GB");
}

#[test]
fn swap_is_a_gap_when_no_source_read_the_page_file() {
    // sysinfo saw no page file and the page-file counter failed.
    let failed = Snapshot { swap_total: 0, swap_used: 0, perf: PerfLive { unanswered: ["pagefile"].into_iter().collect(), ..with_memory().perf }, ..with_memory() };
    let view = view_of(failed, 3_400);
    assert_eq!(view.memory_footer, "Available 39.0 GB \u{b7} Cached 12.0 GB \u{b7} Swap \u{2014}", "an unreadable page file is not 0 B");
}

#[test]
fn swap_read_by_sysinfo_is_shown_when_only_the_page_file_counter_failed() {
    let failed = Snapshot { perf: PerfLive { unanswered: ["pagefile"].into_iter().collect(), ..with_memory().perf }, ..with_memory() };
    let view = view_of(failed, 3_400);
    assert_eq!(view.memory_footer, "Available 39.0 GB \u{b7} Cached 12.0 GB \u{b7} Swap 2.0 GB", "sysinfo read 2 GB of page file in use");
}

#[test]
fn a_failed_performance_info_call_is_degraded_and_cached_is_a_gap() {
    let failed = Snapshot { perf: PerfLive { unanswered: [crate::perfdata::PERF_INFO].into_iter().collect(), ..with_memory().perf }, ..with_memory() };
    let view = view_of(failed, 3_400);
    assert_eq!(view.band.providers, ProviderState::Degraded, "healthy only when every source answered");
    assert_eq!(view.band.headline, "Native providers degraded");
    assert_eq!(view.memory_footer, "Available 39.0 GB \u{b7} Cached \u{2014} \u{b7} Swap 2.0 GB");
}

#[test]
fn a_failed_disk_read_is_a_gap_in_the_disk_graph_not_zero() {
    let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
    let mut failed = traffic();
    failed.seq = 2;
    failed.perf.unanswered = ["dwrite"].into_iter().collect();
    for snap in [traffic(), failed] {
        feed.send(snap).expect("sent");
        app.pull_samples();
    }
    let history = app.summary_view().disk.history.clone();
    assert_eq!(history.len(), 2, "one point per sample");
    assert_eq!(history[0], (10.0 * MIB) as f32);
    assert!(history[1].is_nan(), "the failed sample is a gap, not 0 or a partial sum: {history:?}");
}

#[test]
fn who_is_using_it_follows_show_task_manager_in_reports_at_once() {
    let mut app = TaskApp::headless(Settings::default(), crowded());
    app.rebuild_summary();
    assert!(!users_of(app.summary_view(), Metric::Cpu).contains(&std::process::id()));
    app.settings.show_self_in_reports = true;
    assert_eq!(users_of(app.summary_view(), Metric::Cpu).first(), Some(&std::process::id()), "rebuilt without waiting for a new sample");
}
