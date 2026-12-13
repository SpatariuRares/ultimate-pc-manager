//! The memory, disk and kernel figures the counter providers count, shown
//! as hand-built ones are, and which of their counters are optional.

use super::*;

#[test]
fn the_memory_and_disk_figures_the_provider_counted_show_as_hand_built_ones_do() {
    let script = Script::new(counted(110.0));
    let mut app = app_filled(&script, |snap: &mut Snapshot| {
        sysinfo_part(snap);
        snap.swap_used = 2_000_000_000;
    });
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    let mut hand = by_hand(110.0);
    for key in ["Committed", "Cached", "Compressed", "Page ins", "Hard faults", "Swap used"] {
        assert_eq!(top(&app, PerfItem::Memory, key), top(&hand, PerfItem::Memory, key), "Memory > {key}");
    }
    assert_eq!(top(&app, PerfItem::Memory, "Page ins"), "9000");
    assert_eq!(top(&app, PerfItem::Disk(0), "Avg. response time"), "3.50 ms", "the disk response time still shows");
    assert_eq!(top(&app, PerfItem::Cpu, "Threads"), "2000");
    assert_eq!(app.summary_view().memory_footer, hand.summary_view().memory_footer);
    assert_eq!(ProviderState::of(&app.snap), ProviderState::Healthy);
}

#[test]
fn kernel_time_from_the_provider_fills_the_kernel_series_and_a_failed_counter_is_a_gap() {
    let script = Script::new(counted(110.0));
    let mut app = app_filled(&script, sysinfo_part);
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    assert_eq!(kernel_last(&app), Some(6.0), "kernel time of the whole CPU");
    assert_eq!(ProviderState::of(&app.snap), ProviderState::Healthy);

    script.set(counted(110.0).into_iter().filter(|c| c.key != counter::KERNEL).collect());
    let seq = app.snap.seq;
    pull_until(&mut app, "a sample without the kernel counter", |a| a.snap.seq > seq && !a.snap.perf.answered(counter::KERNEL));
    assert!(kernel_last(&app).is_some_and(|v| v.is_nan()), "a gap in the kernel series, not 0");
    assert_eq!(ProviderState::of(&app.snap), ProviderState::Degraded, "kernel time is a required counter");
}

#[test]
fn a_failed_page_input_or_response_time_counter_degrades_the_state() {
    for gone in [counter::PAGEIN, counter::DRESP] {
        let script = Script::new(counted(110.0).into_iter().filter(|c| c.key != gone).collect());
        let mut app = app_filled(&script, sysinfo_part);
        pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
        assert!(!app.snap.perf.answered(gone), "{gone} did not answer");
        assert_eq!(ProviderState::of(&app.snap), ProviderState::Degraded, "{gone} is a required counter");
    }
}

#[test]
fn the_compressed_memory_and_the_page_file_counters_are_optional() {
    for gone in [counter::COMPR, counter::PAGEFILE] {
        let script = Script::new(counted(110.0).into_iter().filter(|c| c.key != gone).collect());
        let mut app = app_filled(&script, sysinfo_part);
        pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
        assert!(!app.snap.perf.answered(gone));
        assert_eq!(ProviderState::of(&app.snap), ProviderState::Healthy, "{gone}: an optional counter never degrades");
    }
}

#[test]
fn a_failed_performance_info_call_is_degraded_and_cached_is_a_gap() {
    let script = Script::new(counted(110.0).into_iter().filter(|c| c.key != crate::perfdata::PERF_INFO).collect());
    let mut app = app_filled(&script, sysinfo_part);
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    assert_eq!(ProviderState::of(&app.snap), ProviderState::Degraded);
    assert!(app.summary_view().memory_footer.contains("Cached \u{2014}"), "cached is a gap: {}", app.summary_view().memory_footer);
}

#[test]
fn without_a_compression_counter_the_compressed_memory_is_the_compression_process() {
    let compression = |snap: &mut Snapshot| {
        sysinfo_part(snap);
        snap.procs.push(crate::sampler::ProcRow { pid: 4, name: "Memory Compression".into(), mem: 300 * 1024 * 1024, ..Default::default() });
    };
    let script = Script::new(counted(110.0).into_iter().filter(|c| c.key != counter::COMPR).collect());
    let mut app = app_filled(&script, compression);
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    assert_eq!(top(&app, PerfItem::Memory, "Compressed"), "300.0 MB");
    // The counter, when it answers, wins over the process.
    let script = Script::new(counted(110.0));
    let mut app = app_filled(&script, compression);
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    assert_eq!(top(&app, PerfItem::Memory, "Compressed"), "512.0 MB");
}

#[test]
fn when_sysinfo_sees_no_page_file_use_the_page_file_counters_percent() {
    let script = Script::new(counted(110.0));
    let mut app = app_filled(&script, sysinfo_part);
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    assert_eq!(app.snap.swap_used, 4_000_000_000, "40 % of the 10 GB page file");
    // What sysinfo read wins.
    let mut app = app_filled(&script, |snap: &mut Snapshot| {
        sysinfo_part(snap);
        snap.swap_used = 1_000_000_000;
    });
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    assert_eq!(app.snap.swap_used, 1_000_000_000);
}
