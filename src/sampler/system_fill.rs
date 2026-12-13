//! The system's own reading of a snapshot (sysinfo and `proc_info`):
//! processes, the services under their hosts, CPU, memory, networks and
//! disks.

use std::collections::HashMap;

use sysinfo::{
    Disks, Networks, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind,
    Users,
};

use super::*;

/// The running services by host PID, as the Processes tree lists them:
/// each names its host ("svchost.exe (2148)"), the svchost group from the
/// host's "-k" argument, its registration and its description from
/// `descriptions` (by service name; empty when unknown).
pub(super) fn services_by_host(running: &[crate::services::RunningService], procs: &[ProcRow], descriptions: &HashMap<String, String>) -> HashMap<u32, Vec<ServiceInfo>> {
    let hosts: HashMap<u32, &ProcRow> = procs.iter().map(|p| (p.pid, p)).collect();
    let mut out: HashMap<u32, Vec<ServiceInfo>> = HashMap::new();
    for s in running {
        let Some(host) = hosts.get(&s.pid) else { continue };
        let mut args = host.cmd.split_whitespace();
        let group = args.by_ref().find(|a| a.eq_ignore_ascii_case("-k")).and_then(|_| args.next()).unwrap_or_default();
        out.entry(s.pid).or_default().push(ServiceInfo {
            name: s.name.clone(),
            display_name: s.display.clone(),
            description: descriptions.get(&s.name).cloned().unwrap_or_default(),
            host: format!("{} ({})", host.name, host.pid),
            group: group.to_string(),
            registration: if s.shared { "Shared process" } else { "Own process" }.to_string(),
        });
    }
    out
}


/// What each refresh reads of every process. Not its threads: Linux lists
/// each one as a task that sysinfo would add as a process of its own.
pub(super) fn process_refresh() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .without_tasks()
        .with_cpu()
        .with_memory()
        .with_disk_usage()
        .with_exe(UpdateKind::OnlyIfNotSet)
        .with_user(UpdateKind::OnlyIfNotSet)
        .with_cmd(UpdateKind::OnlyIfNotSet)
}

/// A process's CPU share, in percent of the whole machine of `ncpu`
/// logical processors: the `cpu_ms` milliseconds of CPU time it used over
/// a `window` of real time.
pub(super) fn cpu_share(cpu_ms: u64, window: Duration, ncpu: usize) -> f32 {
    let capacity_ms = window.as_secs_f64() * 1000.0 * ncpu.max(1) as f64;
    if capacity_ms <= 0.0 {
        return 0.0;
    }
    (cpu_ms as f64 / capacity_ms * 100.0).clamp(0.0, 100.0) as f32
}

/// Each process's CPU share over the real time between two refreshes of
/// the process list, from the CPU time it used since it started (sysinfo's
/// `accumulated_cpu_time`, CPU milliseconds on every system). sysinfo's own
/// share does not hold over a window longer than a tick: on Linux it
/// divides the process's CPU time since the last refresh of the list by the
/// processors' time since their last reading (every tick), caps that at
/// ncpu x 100, and skips the reading within 200 ms of the last one.
#[derive(Default)]
pub(super) struct CpuShares {
    /// The CPU time each process had at the previous refresh, by PID and
    /// start time (a PID used again is another process).
    before: HashMap<(u32, u64), u64>,
    /// The CPU times seen by this refresh so far.
    now: HashMap<(u32, u64), u64>,
}

impl CpuShares {
    /// The share of the process `pid` started at `start`, whose CPU time is
    /// now `cpu_ms`, over the `window` since the previous refresh; 0 for a
    /// process the previous refresh did not see.
    pub(super) fn share(&mut self, pid: u32, start: u64, cpu_ms: u64, window: Duration, ncpu: usize) -> f32 {
        self.now.insert((pid, start), cpu_ms);
        match self.before.get(&(pid, start)) {
            Some(&before) => cpu_share(cpu_ms.saturating_sub(before), window, ncpu),
            None => 0.0,
        }
    }

    /// Ends a refresh: the next one counts from the CPU times it saw.
    pub(super) fn finish(&mut self) {
        self.before = std::mem::take(&mut self.now);
    }
}

/// When the mounted drives are read again: on every 10th tick that wants
/// them, counting from the first tick they are wanted after a gap.
#[derive(Default)]
pub(super) struct DiskSchedule {
    ticks: u32,
}

impl DiskSchedule {
    /// Whether this tick reads the drives, given whether it wants them.
    pub(super) fn due(&mut self, wanted: bool) -> bool {
        if !wanted {
            self.ticks = 0;
            return false;
        }
        self.ticks += 1;
        self.ticks % 10 == 1
    }
}

/// Fills a snapshot from the system (see [`Fill`]); built on the sampler's
/// thread, where it warms up.
pub(super) fn system_fill() -> Fill {
    let mut sys = System::new();
    let users = Users::new_with_refreshed_list();
    let mut disks = Disks::new_with_refreshed_list();
    let mut networks = Networks::new_with_refreshed_list();
    let kind = process_refresh();
    sys.refresh_cpu_all();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    let mut last = Instant::now();
    let mut disk_schedule = DiskSchedule::default();
    let mut facts = crate::proc_info::Reader::default();
    let mut descriptions: HashMap<String, String> = HashMap::new();
    // The CPU times of the warm-up, so the first sample has CPU shares.
    let mut cpu_shares = CpuShares::default();
    for (pid, p) in sys.processes() {
        cpu_shares.share(pid.as_u32(), p.start_time(), p.accumulated_cpu_time(), Duration::ZERO, 1);
    }
    cpu_shares.finish();
    // A short first wait so CPU usage has two points to compare.
    thread::sleep(Duration::from_millis(250));
    Box::new(move |snap: &mut Snapshot, wanted: Wanted, list: ProcessList| {
            sys.refresh_cpu_all();
            sys.refresh_memory();
            if list.refreshed() {
                sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
            }
            networks.refresh(true);
            if disk_schedule.due(wanted.disks) {
                disks.refresh(true);
            }
            let now = Instant::now();
            let secs = now.duration_since(last).as_secs_f64().max(0.05);
            last = now;
            let ncpu = sys.cpus().len();

            if let ProcessList::Refresh { window } = list {
                let window = window.unwrap_or(Duration::from_secs_f64(secs)).max(Duration::from_millis(50));
                let process_secs = window.as_secs_f64();
                let mut dr = 0.0;
                let mut dw = 0.0;
                for (pid, p) in sys.processes() {
                    let du = p.disk_usage();
                    let r = du.read_bytes as f64 / process_secs;
                    let w = du.written_bytes as f64 / process_secs;
                    dr += r;
                    dw += w;
                    let user = p
                        .user_id()
                        .and_then(|u| users.get_user_by_id(u))
                        .map(|u| u.name().to_string())
                        .unwrap_or_default();
                    let cmd = p
                        .cmd()
                        .iter()
                        .map(|s| s.to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join(" ");
                    let exe = p.exe().map(|e| e.display().to_string()).unwrap_or_default();
                    snap.procs.push(ProcRow {
                        pid: pid.as_u32(),
                        parent: p.parent().map(|x| x.as_u32()),
                        name: crate::proc_info::process_name(&p.name().to_string_lossy(), &exe),
                        // `proc_info` reads the real status below.
                        status: "Running".into(),
                        user,
                        cpu: cpu_shares.share(pid.as_u32(), p.start_time(), p.accumulated_cpu_time(), window, ncpu),
                        mem: p.memory(),
                        disk_read: r,
                        disk_write: w,
                        run_time: p.run_time(),
                        exe,
                        cmd,
                        ..Default::default()
                    });
                }
                cpu_shares.finish();
                // Always read, unlike the facts below.
                crate::proc_info::fill_memory(&mut snap.procs);
                // The rows are new each tick: facts turned back on fill every
                // process, also the ones listed while they were off.
                if wanted.facts {
                    facts.fill(&mut snap.procs);
                }
                // The services under their hosts; a description is read once per
                // service.
                if wanted.services {
                    let running = crate::services::running_services();
                    for s in &running {
                        if !descriptions.contains_key(&s.name) {
                            descriptions.insert(s.name.clone(), crate::services::service_description(&s.name));
                        }
                    }
                    snap.services = Arc::new(services_by_host(&running, &snap.procs, &descriptions));
                }
                snap.disk_read_bps = dr;
                snap.disk_write_bps = dw;
            }
            snap.cpu_total = sys.global_cpu_usage();
            snap.cpu_per_core = sys.cpus().iter().map(|c| c.cpu_usage()).collect();
            snap.cpu_freq_mhz = sys.cpus().first().map(|c| c.frequency()).unwrap_or(0);
            snap.cpu_freqs = sys.cpus().iter().map(|c| c.frequency()).collect();
            snap.mem_total = sys.total_memory();
            snap.mem_used = sys.used_memory();
            snap.mem_avail = sys.available_memory();
            snap.swap_total = sys.total_swap();
            snap.swap_used = sys.used_swap();
            for (_, data) in networks.iter() {
                snap.net.push(NetRow {
                    rx_bps: data.received() as f64 / secs,
                    tx_bps: data.transmitted() as f64 / secs,
                    total_rx: data.total_received(),
                    total_tx: data.total_transmitted(),
                });
            }
            snap.net.sort_by(|a, b| {
                (b.total_rx + b.total_tx).cmp(&(a.total_rx + a.total_tx))
            });
            let listed = if wanted.disks { disks.list() } else { &[] };
            for d in crate::disks::real_drives(listed.iter().collect(), |d| d.mount_point().to_string_lossy().into_owned()) {
                snap.disks.push(DiskRow {
                    name: d.name().to_string_lossy().into_owned(),
                    mount: d.mount_point().display().to_string(),
                    fs: d.file_system().to_string_lossy().into_owned(),
                    kind: format!("{:?}", d.kind()),
                    total: d.total_space(),
                    free: d.available_space(),
                    removable: d.is_removable(),
                });
            }
            snap.uptime = System::uptime();
    })
}
