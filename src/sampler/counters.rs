//! What the sensor service's counter providers counted, put into a
//! snapshot: one fill per counter, and the memory figures that need the
//! counters and the system's own reading together.

use crate::perfdata::{counter, PerfLive};
use crate::sensors::model::{CounterSet, Instance};

use super::Snapshot;

/// What fills `perf` from one counter that answered.
type Fill1 = fn(&mut PerfLive, &CounterSet);

/// Every counter the provider state counts ([`crate::perfdata::COUNTERS`],
/// [`crate::perfdata::OPTIONAL`] and the GetPerformanceInfo call), with what
/// it fills. A counter that gave nothing (no frame yet, a provider with a
/// problem or not responding) is in `perf.unanswered` and its figures are
/// gaps, not zeros: this table is the one place a reading becomes an answer
/// or a gap, and [`crate::app::ProviderState::of`] the one place the gaps
/// become a state. The GPU and energy counters are in no health list (a PC
/// without a GPU driver or an energy meter never answers them), so they are
/// filled apart.
pub(super) const FILLS: &[(&str, Fill1)] = &[
    (counter::PERF, performance_level),
    (counter::IDLE, disk_activity),
    (counter::DREAD, disk_reads),
    (counter::DWRITE, disk_writes),
    (counter::DRESP, disk_response),
    (counter::KERNEL, kernel_time),
    (counter::PAGEIN, pages_read),
    (counter::COMPR, compressed_memory),
    (counter::PAGEFILE, page_file),
    (crate::perfdata::PERF_INFO, performance_info),
];

/// The counter `key` of `frame`, when it answered.
fn answered<'a>(frame: Option<&'a crate::sensors::Frame>, key: &str) -> Option<&'a CounterSet> {
    frame.and_then(|f| f.counter(key)).filter(|c| c.answered())
}

/// Puts what the sensor service's providers counted into `perf`: the CPU
/// performance level, every disk's activity and rates (with the totals since
/// boot), the memory counters, the GPU adapters with each process's GPU
/// share and the package power.
pub(super) fn counters_into(perf: &mut PerfLive, frame: Option<&crate::sensors::Frame>) {
    for &(key, fill) in FILLS {
        match answered(frame, key) {
            Some(counted) => fill(perf, counted),
            None => {
                perf.unanswered.insert(key);
            }
        }
    }
    gpus_into(perf, frame);
    power_into(perf, answered(frame, counter::POWER));
    let pressure = |what: &str| answered(frame, counter::PRESSURE).and_then(|c| c.instance(what)).map(|i| i.value as f32);
    perf.cpu_pressure = pressure("cpu");
    perf.memory_pressure = pressure("memory");
    perf.io_pressure = pressure("io");
    perf.memory_pressure_level = pressure("memory_level").and_then(|v| crate::perfdata::PressureLevel::of_counted(v as f64));
}

fn performance_level(perf: &mut PerfLive, counted: &CounterSet) {
    perf.cpu_perf_pct = counted.instance("_Total").map_or(0.0, |i| i.value as f32);
}

/// The disk numbered `number`, added in order when `perf` has none yet.
fn disk_of(perf: &mut PerfLive, number: u32) -> &mut crate::perfdata::DiskLive {
    let at = perf.disks.binary_search_by_key(&number, |d| d.number).unwrap_or_else(|at| {
        perf.disks.insert(at, crate::perfdata::DiskLive { number, ..Default::default() });
        at
    });
    &mut perf.disks[at]
}

/// Gives every disk instance ("0 C:", not "_Total") of `counted` to `fill`.
fn for_each_disk(perf: &mut PerfLive, counted: &CounterSet, fill: impl Fn(&mut crate::perfdata::DiskLive, &Instance)) {
    for instance in &counted.instances {
        if let Some(number) = crate::sensors::disk::disk_number(&instance.name) {
            fill(disk_of(perf, number), instance);
        }
    }
}

/// The bytes since boot an instance counted.
fn since_boot(instance: &Instance) -> u64 {
    instance.raw.map_or(0, |r| r.max(0) as u64)
}

fn disk_activity(perf: &mut PerfLive, counted: &CounterSet) {
    for_each_disk(perf, counted, |disk, i| disk.active = (100.0 - i.value as f32).clamp(0.0, 100.0));
}

fn disk_reads(perf: &mut PerfLive, counted: &CounterSet) {
    for_each_disk(perf, counted, |disk, i| (disk.read_bps, disk.total_read) = (i.value.max(0.0), since_boot(i)));
}

fn disk_writes(perf: &mut PerfLive, counted: &CounterSet) {
    for_each_disk(perf, counted, |disk, i| (disk.write_bps, disk.total_written) = (i.value.max(0.0), since_boot(i)));
}

/// Seconds per transfer, shown in milliseconds.
fn disk_response(perf: &mut PerfLive, counted: &CounterSet) {
    for_each_disk(perf, counted, |disk, i| disk.resp_ms = (i.value * 1000.0) as f32);
}

/// Kernel time per processor (in processor order) and in total.
fn kernel_time(perf: &mut PerfLive, counted: &CounterSet) {
    let mut cores: Vec<(usize, f32)> = Vec::new();
    for i in &counted.instances {
        if i.name == "_Total" {
            perf.kernel_total = (i.value as f32).clamp(0.0, 100.0);
        } else if let Ok(n) = i.name.parse::<usize>() {
            cores.push((n, (i.value as f32).clamp(0.0, 100.0)));
        }
    }
    cores.sort_by_key(|c| c.0);
    perf.kernel_per_core = cores.into_iter().map(|c| c.1).collect();
}

/// The pages read from disk, per second and since boot.
fn pages_read(perf: &mut PerfLive, counted: &CounterSet) {
    let Some(first) = counted.instances.first() else { return };
    perf.hard_faults = first.value as f32;
    perf.page_ins = since_boot(first);
}

/// The memory the compression process holds.
fn compressed_memory(perf: &mut PerfLive, counted: &CounterSet) {
    perf.compressed = counted.instances.first().map_or(0, |i| i.value.max(0.0) as u64);
}

/// The page file in use, in percent.
fn page_file(perf: &mut PerfLive, counted: &CounterSet) {
    perf.pagefile_pct = counted.instances.first().map_or(0.0, |i| i.value as f32);
}

/// GetPerformanceInfo: threads, handles, commit, its limit and the cache.
fn performance_info(perf: &mut PerfLive, counted: &CounterSet) {
    let named = |name: &str| counted.instance(name).map_or(0.0, |i| i.value.max(0.0));
    (perf.threads, perf.handles) = (named("threads") as u32, named("handles") as u32);
    (perf.commit, perf.commit_limit, perf.cached) = (named("commit") as u64, named("commit_limit") as u64, named("cached") as u64);
    let measured = |name: &str| counted.instance(name).map(|i| i.value.max(0.0) as u64);
    (perf.available, perf.wired) = (measured("available"), measured("wired"));
}

/// The GPU adapters and each process's share. No GPU counters (no driver) is
/// no adapter, not a gap.
fn gpus_into(perf: &mut PerfLive, frame: Option<&crate::sensors::Frame>) {
    let instances = |key: &str| answered(frame, key).map(|c| c.instances.iter().map(|i| (i.name.clone(), i.value)).collect::<Vec<_>>()).unwrap_or_default();
    let engines = instances(counter::GPU);
    perf.gpu_by_pid = crate::perfdata::gpu_by_pid(&engines);
    perf.gpus = crate::perfdata::gpu_adapters(&engines, &instances(counter::GDED), &instances(counter::GSH));
}

/// Windows' energy meter reports the RAPL package rail in milliwatts.
fn power_into(perf: &mut PerfLive, counted: Option<&CounterSet>) {
    perf.cpu_power_w = counted
        .and_then(|c| {
            c.instances.iter().find(|i| {
                let name = i.name.to_ascii_lowercase();
                name.contains("package0") && name.ends_with("_pkg")
            })
        })
        .map(|i| i.value as f32 / 1000.0);
}


/// The memory figures that need the counters and the system's own reading
/// together: the compressed memory is the compression process's working set
/// when the counter did not give it, and the page file in use is its
/// percentage of the total when the system reported none. The available
/// memory the counters measured (macOS) replaces the system's reading.
pub(super) fn memory_from_counters(snap: &mut Snapshot) {
    snap.compressed = match snap.perf.compressed {
        0 => snap
            .procs
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case("Memory Compression"))
            .map(|p| p.mem)
            .unwrap_or(0),
        c => c,
    };
    if let Some(available) = snap.perf.available {
        snap.mem_avail = available;
    }
    if snap.swap_used == 0 && snap.perf.pagefile_pct > 0.0 {
        snap.swap_used = (snap.swap_total as f64 * snap.perf.pagefile_pct as f64 / 100.0) as u64;
    }
}
