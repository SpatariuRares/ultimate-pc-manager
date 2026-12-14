//! Background sampler: reads processes, CPU, memory, disks and network at the
//! chosen update speed and hands snapshots to the UI.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::sensors::service::{Interest, ProviderGroup, Ticket};
use crate::sensors::SensorService;

mod counters;
mod system_fill;

use counters::{counters_into, memory_from_counters};
use system_fill::system_fill;

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct ProcRow {
    pub pid: u32,
    pub parent: Option<u32>,
    pub name: String,
    pub status: String,
    pub user: String,
    /// Percent of the whole machine (0..=100).
    pub cpu: f32,
    /// The Memory column, in bytes: sysinfo's resident set, or the figure
    /// the system's process reader gives instead (Linux: private memory).
    pub mem: u64,
    pub disk_read: f64,
    pub disk_write: f64,
    pub run_time: u64,
    pub exe: String,
    pub cmd: String,
    /// The facts below come from `proc_info` (0 or empty when unknown).
    pub threads: u32,
    /// The process's GPU engine utilisation summed over its engines, in
    /// percent (0 when it has none).
    pub gpu: f32,
    pub handles: u32,
    /// The largest working set the process has had, in bytes.
    pub peak_mem: u64,
    pub page_faults: u32,
    /// Kernel plus user time spent on the processors.
    pub cpu_time: Duration,
    /// A priority class from `process_actions::PRIORITIES` ("Normal", "High", ...).
    pub priority: &'static str,
    /// "x64", "x86", "ARM64" or "ARM".
    pub arch: &'static str,
    /// The process owns a visible top-level window: it is listed under
    /// Apps, not Background processes.
    pub app: bool,
    /// The app's desktop id where the system names it (Linux: the unit of
    /// its cgroup); with the program file, it finds the process's icon.
    pub app_id: Option<String>,
    /// The Windows session the process runs in.
    pub session: u32,
    /// The parts of `cpu_time` spent in the kernel and in user mode.
    pub kernel_time: Duration,
    pub user_time: Duration,
    /// The working set and the commit size (private bytes), in bytes.
    pub working_set: u64,
    pub commit: u64,
    /// Bytes read, written and moved by other I/O since the process started.
    pub io_read: u64,
    pub io_write: u64,
    pub io_other: u64,
    /// Read and write operations since the process started.
    pub io_read_ops: u64,
    pub io_write_ops: u64,
    /// The scheduler's base priority (8 for Normal).
    pub base_priority: i32,
    /// The processor group the process runs in.
    pub group: u16,
    /// Set on a service row under its host process (none until the rows
    /// list services).
    pub service: Option<ServiceInfo>,
}

/// What the details pane shows for a service row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServiceInfo {
    /// The short name ("Winmgmt").
    pub name: String,
    pub display_name: String,
    pub description: String,
    /// The process the service runs in ("svchost.exe (2148)").
    pub host: String,
    /// The service group it is started with.
    pub group: String,
    /// How the service is registered ("Shared process", "Own process").
    pub registration: String,
}

#[derive(Clone, Debug, Default)]
pub struct NetRow {
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub total_rx: u64,
    pub total_tx: u64,
}

#[derive(Clone, Debug, Default)]
pub struct DiskRow {
    pub name: String,
    pub mount: String,
    pub fs: String,
    pub kind: String,
    pub total: u64,
    pub free: u64,
    pub removable: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub procs: Vec<ProcRow>,
    pub cpu_total: f32,
    pub cpu_per_core: Vec<f32>,
    pub cpu_freq_mhz: u64,
    pub cpu_freqs: Vec<u64>,
    pub mem_total: u64,
    pub mem_used: u64,
    pub mem_avail: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub disk_read_bps: f64,
    pub disk_write_bps: f64,
    pub net: Vec<NetRow>,
    pub disks: Vec<DiskRow>,
    pub uptime: u64,
    pub seq: u64,
    /// Extra Windows counters for the Performance page.
    pub perf: crate::perfdata::PerfLive,
    /// Working set of the "Memory Compression" process.
    pub compressed: u64,
    /// The running services by the PID of the process that hosts them.
    pub services: crate::process_view::Services,
    /// Taken on Refresh (also while updates are paused), not on the clock.
    pub forced: bool,
    /// The machine's fixed facts, as the providers reported them (none
    /// until one did).
    pub machine: Option<Arc<crate::perfdata::StaticInfo>>,
    /// When the sampler last refreshed the process list: the rows' CPU
    /// shares and disk rates are averages up to then, over the time since
    /// the refresh before. A sample that carries the rows keeps their time,
    /// so a reader that integrates the rates (App History) counts each
    /// refresh once, over its whole window. None: not stamped (the rows
    /// are this sample's, over the time since the previous sample).
    pub procs_at: Option<Instant>,
}

impl Snapshot {
    /// The average clock of every logical processor, in GHz (0 if unknown).
    pub fn average_clock_ghz(&self) -> f32 {
        if self.cpu_freqs.is_empty() {
            return 0.0;
        }
        self.cpu_freqs.iter().sum::<u64>() as f32 / self.cpu_freqs.len() as f32 / 1000.0
    }
}

/// The snapshot the pages show, for another thread to read (the MCP
/// endpoint inside the running app). The UI thread publishes each sample it
/// takes; a reader gets its own reference to it, so the lock is held only
/// to swap or copy that reference and a reader never keeps the UI waiting.
/// Clones share it.
#[derive(Clone, Default)]
pub struct LatestSnapshot {
    inner: Arc<std::sync::Mutex<Arc<Snapshot>>>,
}

impl LatestSnapshot {
    /// The latest snapshot published (an empty one before the first).
    pub fn get(&self) -> Arc<Snapshot> {
        self.lock().clone()
    }

    /// Makes `snapshot` the latest.
    pub fn publish(&self, snapshot: Snapshot) {
        let new = Arc::new(snapshot);
        // The old one is dropped after the lock is released.
        let _old = std::mem::replace(&mut *self.lock(), new);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Arc<Snapshot>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The parts of a sample that something on screen reads, besides what is
/// always collected (system totals, network, the counters, and each
/// process's name, CPU, memory and disk). The app sets them on each frame
/// ([`Sampler::set_wanted`]); the sampler reads them on each tick and skips
/// the parts nobody wants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    /// The `proc_info` facts: the extra columns and statuses of the
    /// processes.
    pub facts: bool,
    /// The running services under their host processes.
    pub services: bool,
    /// The mounted drives ([`Snapshot::disks`]).
    pub disks: bool,
}

impl Wanted {
    /// Every part (what the sampler takes until the app says otherwise).
    pub const ALL: Wanted = Wanted { facts: true, services: true, disks: true };
    /// Only what is always collected.
    pub const NONE: Wanted = Wanted { facts: false, services: false, disks: false };

    const FACTS: u8 = 1;
    const SERVICES: u8 = 1 << 1;
    const DISKS: u8 = 1 << 2;

    /// The parts as bit flags, to share through an atomic.
    fn bits(self) -> u8 {
        (if self.facts { Self::FACTS } else { 0 }) | (if self.services { Self::SERVICES } else { 0 }) | (if self.disks { Self::DISKS } else { 0 })
    }

    fn from_bits(bits: u8) -> Wanted {
        Wanted { facts: bits & Self::FACTS != 0, services: bits & Self::SERVICES != 0, disks: bits & Self::DISKS != 0 }
    }
}

/// What a tick does with the process list (see [`Fill`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessList {
    /// Refreshed this tick. Its CPU shares and disk rates are averages over
    /// `window`, the real time since its last refresh; `None` is the time
    /// since the fill last ran (or warmed up).
    Refresh { window: Option<Duration> },
    /// Not refreshed: the fill leaves the process rows, the services and
    /// the disk rates summed from the rows alone, and the sampler carries
    /// the last ones.
    Carry,
}

impl ProcessList {
    /// The list is refreshed this tick.
    pub fn refreshed(self) -> bool {
        matches!(self, ProcessList::Refresh { .. })
    }
}

/// What fills a snapshot with everything the sensor service does not give
/// it: processes, memory, networks, disks, given the parts wanted this tick
/// and what it does with the process list. It runs on the sampler's thread.
pub type Fill = Box<dyn FnMut(&mut Snapshot, Wanted, ProcessList)>;

/// The milliseconds between two refreshes of the process list while the
/// window is minimized or hidden (the totals keep the update speed).
pub const MINIMIZED_PROCESS_MS: u64 = 5_000;

/// What the process list gives a sample: the rows, the services under
/// them and the disk rates summed from them. The samples taken between two
/// refreshes of the list carry the last one, so a reader of the rows (App
/// History integrates their rates over the time between samples) sees the
/// rates of the last refresh, averaged over the time since the one before.
#[derive(Clone, Default)]
pub(crate) struct ProcessPart {
    procs: Vec<ProcRow>,
    services: crate::process_view::Services,
    disk_read_bps: f64,
    disk_write_bps: f64,
    /// When the list was refreshed ([`Snapshot::procs_at`]).
    at: Option<Instant>,
}

impl ProcessPart {
    /// The process part of `snap`.
    pub(crate) fn of(snap: &Snapshot) -> Self {
        ProcessPart { procs: snap.procs.clone(), services: snap.services.clone(), disk_read_bps: snap.disk_read_bps, disk_write_bps: snap.disk_write_bps, at: snap.procs_at }
    }

    /// Puts this process part into `snap`.
    pub(crate) fn put(&self, snap: &mut Snapshot) {
        snap.procs = self.procs.clone();
        snap.services = self.services.clone();
        (snap.disk_read_bps, snap.disk_write_bps) = (self.disk_read_bps, self.disk_write_bps);
        snap.procs_at = self.at;
    }
}

/// Called by the sampler after each sample it sends (the app asks egui for
/// a frame, so the sample is drawn at once).
pub type OnSample = Box<dyn Fn() + Send>;

/// The longest the sampler waits for the counter providers' frame. A
/// provider that does not answer ends the wait at its own read timeout (it
/// is "not responding"); this is only the backstop.
const FRAME_WAIT: Duration = Duration::from_secs(15);

pub struct Sampler {
    pub rx: Receiver<Snapshot>,
    /// Milliseconds between samples; 0 means paused. Changed with
    /// [`Sampler::set_interval_ms`], which wakes the sampler.
    interval_ms: Arc<AtomicU64>,
    /// Set to take a sample at once ("Refresh", also while paused); the
    /// sampler clears it when it takes one. Set with [`Sampler::refresh`],
    /// which wakes the sampler.
    refresh_requested: Arc<AtomicBool>,
    /// The parts of a sample wanted, as [`Wanted`]'s bits. Changed with
    /// [`Sampler::set_wanted`], read once per tick.
    wanted: Arc<AtomicU8>,
    /// Milliseconds between two refreshes of the process list; 0 refreshes
    /// it on every tick. Changed with [`Sampler::set_process_interval_ms`].
    process_interval_ms: Arc<AtomicU64>,
    /// The sampler's thread, unparked when a setter changes what it waits
    /// for (none for a detached sampler).
    thread: Option<thread::Thread>,
}

impl Sampler {
    /// Starts sampling the PC; the counters the sensor service's providers
    /// read come from `service` (the one every page shares).
    /// `on_sample` is called after each sample is sent.
    pub fn start(interval_ms: u64, service: SensorService, on_sample: OnSample) -> Self {
        Self::start_with(interval_ms, service, on_sample, system_fill)
    }

    /// Like [`Sampler::start`], filling a snapshot with `make_fill()` (built
    /// on the sampler's thread) instead of reading the system.
    pub fn start_with(interval_ms: u64, service: SensorService, on_sample: OnSample, make_fill: impl FnOnce() -> Fill + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let interval = Arc::new(AtomicU64::new(interval_ms));
        let refresh_requested = Arc::new(AtomicBool::new(true));
        let wanted = Arc::new(AtomicU8::new(Wanted::ALL.bits()));
        let process_interval = Arc::new(AtomicU64::new(0));
        // Taken now, so the counters start reading while the rest warms up;
        // held by the sampler's thread for as long as the app runs.
        let interest = service.interest_in(ProviderGroup::Counters);
        let shared = Shared { interval: interval.clone(), refresh_requested: refresh_requested.clone(), wanted: wanted.clone(), process_interval: process_interval.clone() };
        let handle = thread::Builder::new()
            .name("sampler".into())
            .spawn(move || run(tx, on_sample, shared, interest, make_fill()))
            .expect("start sampler thread");
        Sampler { rx, interval_ms: interval, refresh_requested, wanted, process_interval_ms: process_interval, thread: Some(handle.thread().clone()) }
    }

    /// A sampler that never samples (tests feed `rx` themselves).
    #[cfg(test)]
    pub fn detached(rx: Receiver<Snapshot>) -> Self {
        Sampler { rx, interval_ms: Default::default(), refresh_requested: Default::default(), wanted: Default::default(), process_interval_ms: Default::default(), thread: None }
    }

    /// "Refresh": takes a sample now (also while paused). Like every sample
    /// it is made from counters read after it began.
    pub fn refresh(&self) {
        self.refresh_requested.store(true, Ordering::Relaxed);
        self.unpark_thread();
    }

    /// Sets the milliseconds between samples (0 pauses); a new speed acts at
    /// once, from the last sample.
    pub fn set_interval_ms(&self, ms: u64) {
        self.interval_ms.store(ms, Ordering::Relaxed);
        self.unpark_thread();
    }

    /// Sets the parts of a sample that something on screen reads; the next
    /// tick fills only those (see [`Wanted`]). A part just turned on takes
    /// a sample at once, as Refresh does (also while paused), so a page
    /// opened shows it without waiting; otherwise it wakes nothing.
    pub fn set_wanted(&self, wanted: Wanted) {
        let before = self.wanted.swap(wanted.bits(), Ordering::Relaxed);
        if wanted.bits() & !before != 0 {
            self.refresh();
        }
    }

    /// Sets the milliseconds between two refreshes of the process list (0:
    /// on every tick, at the update speed); the totals keep the update
    /// speed. A shorter one than before (the window restored, say) takes a
    /// sample with the process list at once, as Refresh does.
    pub fn set_process_interval_ms(&self, ms: u64) {
        let before = self.process_interval_ms.swap(ms, Ordering::Relaxed);
        if before != 0 && (ms == 0 || ms < before) {
            self.refresh();
        }
    }

    /// Milliseconds between two refreshes of the process list (0: every
    /// tick). Only tests read it back.
    #[cfg(test)]
    pub(crate) fn process_interval_ms(&self) -> u64 {
        self.process_interval_ms.load(Ordering::Relaxed)
    }

    /// The parts last wanted. Only tests read it back: the app sets it on
    /// each frame.
    #[cfg(test)]
    pub(crate) fn wanted(&self) -> Wanted {
        Wanted::from_bits(self.wanted.load(Ordering::Relaxed))
    }

    /// Milliseconds between samples (0: paused). Only tests read it back:
    /// the app keeps the speed in its settings.
    #[cfg(test)]
    pub(crate) fn interval_ms(&self) -> u64 {
        self.interval_ms.load(Ordering::Relaxed)
    }

    /// Whether a Refresh is asked and not yet taken.
    #[cfg(test)]
    pub(crate) fn refresh_requested(&self) -> bool {
        self.refresh_requested.load(Ordering::Relaxed)
    }

    /// Takes the Refresh asked, as the sampler's thread does when it samples
    /// (for tests over a detached sampler); true when one was asked.
    #[cfg(test)]
    pub(crate) fn take_refresh(&self) -> bool {
        self.refresh_requested.swap(false, Ordering::Relaxed)
    }

    /// Wakes the sampler's thread to look again at what it waits for.
    fn unpark_thread(&self) {
        if let Some(thread) = &self.thread {
            thread.unpark();
        }
    }
}

/// Give each process its GPU utilisation from the per-process sums; a
/// process with no GPU engines gets 0.
fn merge_gpu(procs: &mut [ProcRow], by_pid: &std::collections::HashMap<u32, f32>) {
    for p in procs {
        p.gpu = by_pid.get(&p.pid).copied().unwrap_or(0.0);
    }
}

/// The frame the sampler builds a snapshot from: of the providers' reads
/// after `ticket` when it has one, else the latest; waits for the providers'
/// answers (a provider that stops answering ends the wait at its read
/// timeout), never for the hardware ones.
fn counted_frame(interest: &Interest, ticket: Option<&Ticket>) -> Option<Arc<crate::sensors::Frame>> {
    let start = Instant::now();
    loop {
        let frame = match ticket {
            Some(ticket) => interest.latest_after(ticket),
            None => interest.latest(),
        };
        if frame.is_some() || start.elapsed() >= FRAME_WAIT {
            return frame;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// What the [`Sampler`] shares with its thread: the update speed, the
/// Refresh asked, the parts wanted, the process list's interval.
struct Shared {
    interval: Arc<AtomicU64>,
    refresh_requested: Arc<AtomicBool>,
    wanted: Arc<AtomicU8>,
    process_interval: Arc<AtomicU64>,
}

/// Whether the process list is due on a tick at the update speed
/// `interval_ms`: on every tick while its own interval `process_ms` is 0, on
/// Refresh, before any refresh of it, and once `process_ms` passed since the
/// last (within half a tick, so a list due every 5 ticks is not a tick late).
fn processes_due(process_ms: u64, interval_ms: u64, forced: bool, since_last: Option<Duration>) -> bool {
    match since_last {
        _ if process_ms == 0 || forced => true,
        None => true,
        Some(elapsed) => elapsed + Duration::from_millis(interval_ms / 2) >= Duration::from_millis(process_ms),
    }
}

/// The sampler's thread: one snapshot per tick, at the app's update speed
/// (and on Refresh, also while paused), until the app drops the receiver.
/// `counters` is its interest in the counter providers, held for as long as
/// it runs.
fn run(tx: Sender<Snapshot>, on_sample: OnSample, shared: Shared, counters: Interest, mut fill: Fill) {
    let Shared { interval, refresh_requested, wanted, process_interval } = shared;
    let mut seq = 0u64;
    let mut machine = None;
    // When the process list was last refreshed, and what it gave (kept
    // only while it is not refreshed on every tick).
    let mut processes_at: Option<Instant> = None;
    let mut carried: Option<ProcessPart> = None;
    loop {
        let ms = interval.load(Ordering::Relaxed);
        let forced = refresh_requested.swap(false, Ordering::Relaxed);
        if ms == 0 && !forced {
            // Paused: nothing is due until a setter wakes the thread.
            thread::park();
            continue;
        }
        // The counters are read once per tick, whatever any add-on asks of
        // the sensors, and the snapshot is built from a read that began
        // after the tick did: ask now, so they read while `fill` works. The
        // first tick takes the read the providers began with at start.
        let ticket = (seq > 0).then(|| counters.read_now());
        let mut snap = Snapshot::default();
        let tick_at = Instant::now();
        let process_ms = process_interval.load(Ordering::Relaxed);
        let since_last = processes_at.map(|at| tick_at.duration_since(at));
        let due = carried.is_none() || processes_due(process_ms, ms, forced, since_last);
        let list = if due { ProcessList::Refresh { window: since_last } } else { ProcessList::Carry };
        fill(&mut snap, Wanted::from_bits(wanted.load(Ordering::Relaxed)), list);
        match &carried {
            Some(last) if !due => last.put(&mut snap),
            _ => {
                processes_at = Some(tick_at);
                snap.procs_at = processes_at;
                carried = (process_ms != 0).then(|| ProcessPart::of(&snap));
            }
        }
        snap.forced = forced;
        let frame = counted_frame(&counters, ticket.as_ref());
        counters_into(&mut snap.perf, frame.as_deref());
        merge_gpu(&mut snap.procs, &snap.perf.gpu_by_pid);
        memory_from_counters(&mut snap);
        // The facts do not change: the last ones stand while a frame has none.
        machine = frame.and_then(|f| f.machine.clone()).or(machine);
        snap.machine = machine.clone();
        seq += 1;
        snap.seq = seq;
        if tx.send(snap).is_err() {
            return;
        }
        on_sample();
        wait_until_due(&interval, &refresh_requested, Instant::now(), ms);
    }
}

/// Waits until the next sample is due: `interval` after `since`, at once on
/// Refresh, and at once when updates resume after a pause. The setters
/// unpark the thread, so a speed change or "Refresh now" acts at once;
/// paused, it waits for one of them. An unpark that comes before the park is
/// not lost (the park returns at once). `tick_ms` is the speed the last
/// sample was taken at: a sample taken while paused (on Refresh, or at
/// start) counts as paused, so updates resumed while it was being taken
/// sample at once instead of waiting a whole interval.
fn wait_until_due(interval: &AtomicU64, refresh_requested: &AtomicBool, since: Instant, tick_ms: u64) {
    let mut paused = tick_ms == 0;
    loop {
        if refresh_requested.load(Ordering::Relaxed) {
            return;
        }
        match interval.load(Ordering::Relaxed) {
            0 => {
                paused = true;
                thread::park();
            }
            _ if paused => return,
            ms => match Duration::from_millis(ms).checked_sub(since.elapsed()) {
                Some(left) if !left.is_zero() => thread::park_timeout(left),
                _ => return,
            },
        }
    }
}

#[cfg(test)]
mod through_the_app;

#[cfg(test)]
mod tests;
