//! What each system's own providers give the core pages (Linux disk
//! tallies, macOS VM statistics) and the memory panel without a commit
//! charge.

use super::*;

/// The Summary Disk tile of a Linux PC shows the activity and speeds that
/// `/proc/diskstats` counted, through the real Linux counters provider.
#[cfg(target_os = "linux")]
#[test]
fn on_linux_the_summary_disk_tile_shows_the_activity_of_the_kernel_tallies() {
    use crate::sensors::system_counters::linux::Counters;
    let at = Instant::now();
    // Disk 1 ("sda") had counted 500 ms of work and 5 MB read a second before the fixture's tallies.
    let before = "   8       0 sda 900 0 10240 400 1900 0 40000 1400 0 500 1900 0 0 0 0\n";
    let sets = Counters::seeded(crate::fs_root::fixture("disks"), before, at).read_at(at + Duration::from_secs(1)).unwrap();
    let script = Script::new(sets);
    let facts = crate::perfdata::StaticInfo { disks: vec![crate::perfdata::DiskInfo { number: 1, model: "Samsung SSD 870 EVO 1TB".into(), bus: "SSD", ..Default::default() }], ..Default::default() };
    *script.machine.lock().unwrap() = Some(facts);
    let (mut app, _service) = app_over(&script, NORMAL);
    pull_until(&mut app, "the disk figures", |a| a.snap.seq >= 1 && a.snap.machine.is_some());
    let view = app.summary_view();
    let tile = view.tiles.iter().find(|t| t.kind == crate::summary_tiles::TileKind::Disk(1)).expect("a disk tile");
    assert_eq!(tile.value_text(), "Active 50.0%", "500 ms busy in 1 s");
    assert!(tile.lines[1].starts_with("Read 4.77 MB/sec"), "{:?}", tile.lines);
}

/// On a Mac the Summary Memory footer and the Performance memory panel show
/// what the Mach VM statistics counted, through the real macOS memory
/// counters; sysinfo's "0 B" available memory does not show.
#[cfg(target_os = "macos")]
#[test]
fn on_macos_the_memory_footer_and_panel_show_the_vm_statistics() {
    use crate::sensors::system_counters::macos::memory::{Reader, Sample, VmPages};
    const MIB: u64 = 1 << 20;
    // A 16 GB Apple Silicon Mac under memory pressure (`vm_stat`, `sysctl vm.swapusage`).
    let vm = VmPages { page_size: 16_384, free: 3_551, inactive: 175_229, speculative: 15_386, purgeable: 4, wired: 195_641, file_backed: 138_393, compressor: 427_249 };
    let sample = Sample { vm, pageins: 268_841_040, swap: Some((21_504 * MIB, 19_967 * MIB)), pressure_level: Some(2) };
    let script = Script::new(Reader::default().counted(&sample, Instant::now()));
    let mut app = app_filled(&script, |snap: &mut Snapshot| {
        // What sysinfo reads on this Mac: the total, no available memory, the swap.
        snap.mem_total = 16 << 30;
        snap.mem_avail = 0;
        snap.swap_total = 21_504 * MIB;
        snap.swap_used = 19_967 * MIB;
    });
    pull_until(&mut app, "the first sample", |a| a.snap.seq >= 1);
    assert_eq!(app.summary_view().memory_footer, "Available 3.0 GB \u{b7} Cached 2.1 GB \u{b7} Swap 19.5 GB");
    assert_eq!(top(&app, PerfItem::Memory, "Available"), "3.0 GB");
    assert_eq!(top(&app, PerfItem::Memory, "Cached"), "2.1 GB");
    assert_eq!(top(&app, PerfItem::Memory, "Compressed"), "6.5 GB");
    let table = app.stats(PerfItem::Memory).table;
    let row = |key: &str| table.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
    assert_eq!(row("Wired:").as_deref(), Some("3.0 GB"));
    assert_eq!(row("Pressure:").as_deref(), Some("Warning"));
}

/// A system without a commit charge (macOS) shows no Committed figure, not 0 B.
#[test]
fn without_a_commit_charge_the_memory_panel_shows_no_committed_figure() {
    use crate::availability::{Availability, SystemFacility};
    let mut hand = by_hand(110.0);
    assert_eq!(top(&hand, PerfItem::Memory, "Committed"), "7.5 GB", "where the system has one");
    hand.availability = Availability::everything_without(&[SystemFacility::CommitCharge]);
    let tops = hand.stats(PerfItem::Memory).top;
    assert!(tops.iter().all(|(k, _)| k != "Committed"), "{tops:?}");
    assert_eq!(top(&hand, PerfItem::Memory, "Cached"), "3.7 GB", "the other figures stay");
}

/// On a Mac, with the real memory, CPU, disk and GPU providers reporting
/// available, the Summary band no longer says "Native providers unavailable"
/// and the GPU panel has the Apple GPU.
#[cfg(target_os = "macos")]
#[test]
fn real_mac_the_band_is_healthy_and_the_gpu_is_shown_over_the_native_providers() {
    use crate::sensors::provider::Provider;
    use crate::sensors::{gpu_counters::GpuCounters, system_counters::SystemCounters};
    assert_eq!(SystemCounters::new().availability(), Ok(()));
    assert_eq!(GpuCounters::new().availability(), Ok(()));
    let service = SensorService::grouped(vec![
        (ProviderGroup::Counters, Arc::new(|| Box::new(GpuCounters::new()) as Box<dyn Provider>)),
        (ProviderGroup::Counters, Arc::new(|| Box::new(SystemCounters::new()) as Box<dyn Provider>)),
    ]);
    let mut app = TaskApp::headless_over(settings(FAST), service.clone(), sysinfo_part);
    pull_until(&mut app, "a sample with rates", |a| a.snap.seq >= 2 && !a.snap.perf.gpus.is_empty());
    let unanswered = app.snap.perf.unanswered.clone();
    let headline = app.summary_view().band.headline.clone();
    assert_ne!(headline, "Native providers unavailable");
    assert_eq!(headline, "Native providers healthy", "every required counter answered: {unanswered:?}");
    assert!(app.snap.perf.gpus[0].shared > 0, "the memory the GPU uses");
}
