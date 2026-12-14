//! Linux: the per-process facts, read from `/proc/<pid>/` through an
//! [`FsRoot`] (so tests read a fixture tree, never the running system).
//!
//! [`ProcFiles`] is the per-process reader: one method per file of the
//! process (`status`, `stat`, `io`, `cgroup`, `fd`, `cmdline`, `environ`,
//! `cwd`, `exe`), each returning `None` when the file is missing or the
//! process may not be asked for it. The facts that need permission (the I/O
//! counters, the open files, the executable) are simply missing for another
//! user's process, and the row keeps its defaults: they are hidden, not
//! guessed. The functions below it build what the process view asks for
//! (`counts`, `identity`, `windows`, ...) out of those reads; a later fact
//! is one more method on [`ProcFiles`] and one more line there.
//!
//! # Apps and Background processes
//!
//! A process is an App when it lives in a desktop application unit of the
//! user's service manager: a cgroup component named `app-*.scope` or
//! `app-*.service`. When the cgroup says nothing about a user session (no
//! `.slice` in it: a minimal system, a container), the fallback is: the
//! process belongs to a user (not root, not a system account), has no
//! controlling terminal, and its environment names a display
//! (`DISPLAY` or `WAYLAND_DISPLAY`).

use super::{CommandAndEnvironment, Counts, Missing, Resource, ResourceKind, Windows};
use crate::fs_root::FsRoot;
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;
use crate::availability::SystemFacility;

mod sockets;
mod units;

use sockets::{resource_of, SocketNames};
pub use sockets::{parse_inet_sockets, parse_unix_sockets};
use units::is_app_unit;
pub use units::app_id_of;

/// The system facilities this reader implements here: the open-file counts, the
/// architecture (the program's ELF header) and the open files and sockets
/// (`/proc/<pid>/fd`); there are no registry keys.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::ProcessHandleCounts, SystemFacility::ProcessArchitecture, SystemFacility::OpenHandles];

/// The kernel's clock tick (`getconf CLK_TCK`): 100 on every mainstream
/// build, and the unit of the CPU times and of the start time in `stat`.
const TICKS_PER_SECOND: u64 = 100;
/// The start time of a process in the 100 ns units [`Counts::created`] uses.
const UNITS_PER_TICK: i64 = 10_000_000 / TICKS_PER_SECOND as i64;
/// The first user ID of a person; below it are the system's accounts.
const FIRST_USER_UID: u32 = 1000;

/// The facts of `/proc/<pid>/status` that the process view uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// The real user ID.
    pub uid: u32,
    /// The resident memory, in bytes.
    pub resident: u64,
    /// The peak resident memory, in bytes.
    pub resident_peak: u64,
    /// The resident memory that is not backed by a file, in bytes.
    pub anonymous: u64,
    /// The size of the data segment (private writable memory), in bytes.
    pub data: u64,
}

/// The facts of `/proc/<pid>/stat that the process view uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stat {
    pub state: char,
    /// The session ID.
    pub session: u32,
    /// The controlling terminal's device number; 0 when there is none.
    pub tty: u32,
    pub minor_faults: u64,
    pub major_faults: u64,
    /// CPU time in user mode, in ticks.
    pub user_ticks: u64,
    /// CPU time in kernel mode, in ticks.
    pub kernel_ticks: u64,
    /// The nice value, -20 (most favourable) to 19.
    pub nice: i32,
    pub threads: u32,
    /// When the process started, in ticks after boot.
    pub start_ticks: u64,
    /// The scheduling policy: 0 normal, 1 FIFO and 2 round-robin (the
    /// real-time ones), 3 batch, 5 idle...
    pub policy: u32,
}

/// The facts of `/proc/<pid>/io`, which only the process's owner may read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Io {
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub read_ops: u64,
    pub write_ops: u64,
}

/// The reader of one process's `/proc/<pid>/` folder.
pub struct ProcFiles<'a> {
    root: &'a FsRoot,
    pid: u32,
}

impl<'a> ProcFiles<'a> {
    pub fn new(root: &'a FsRoot, pid: u32) -> Self {
        Self { root, pid }
    }

    fn rel(&self, file: &str) -> String {
        format!("proc/{}/{file}", self.pid)
    }

    /// Whether the process is there at all.
    pub fn exists(&self) -> bool {
        self.root.probe(&format!("proc/{}", self.pid))
    }

    /// The whole file, as bytes (the kernel's lists end in NUL bytes that
    /// `FsRoot::read` would trim).
    fn bytes(&self, file: &str) -> std::io::Result<Vec<u8>> {
        std::fs::read(self.root.path(&self.rel(file)))
    }

    pub fn status(&self) -> Option<Status> {
        parse_status(&self.root.read(&self.rel("status"))?)
    }

    pub fn stat(&self) -> Option<Stat> {
        parse_stat(&self.root.read(&self.rel("stat"))?)
    }

    pub fn io(&self) -> Option<Io> {
        parse_io(&self.root.read(&self.rel("io"))?)
    }

    /// The process's control group path (like
    /// `/user.slice/user-1000.slice/.../app-firefox-1.scope`).
    pub fn cgroup(&self) -> Option<String> {
        cgroup_path(&self.root.read(&self.rel("cgroup"))?)
    }

    /// How many files and sockets the process holds open (`fd`).
    pub fn open_files(&self) -> Option<u32> {
        let entries = std::fs::read_dir(self.root.path(&self.rel("fd"))).ok()?;
        Some(entries.filter(|e| e.is_ok()).count() as u32)
    }

    /// The command line, one word per argument.
    pub fn command_line(&self) -> Result<Vec<String>, Missing> {
        let words = split_words(&self.bytes("cmdline").map_err(|e| self.missing(&e))?);
        if words.is_empty() { Err(Missing::Unavailable) } else { Ok(words) }
    }

    /// The environment variables, in the order they were given.
    pub fn environment(&self) -> Result<Vec<(String, String)>, Missing> {
        let words = split_words(&self.bytes("environ").map_err(|e| self.missing(&e))?);
        Ok(words
            .into_iter()
            .filter_map(|w| w.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
            .collect())
    }

    /// The files, sockets and pipes the process holds open (`fd`), in
    /// descriptor order. Sockets are named from the system's socket tables.
    pub fn open_resources(&self) -> Result<Vec<Resource>, Missing> {
        let entries = std::fs::read_dir(self.root.path(&self.rel("fd"))).map_err(|e| self.missing(&e))?;
        let mut links: Vec<(u32, String)> = entries
            .filter_map(|e| {
                let entry = e.ok()?;
                let number = entry.file_name().to_str()?.parse().ok()?;
                let target = std::fs::read_link(entry.path()).ok()?;
                Some((number, target.to_string_lossy().into_owned()))
            })
            .collect();
        links.sort();
        let sockets = SocketNames::read(self.root, self.pid);
        let mut list: Vec<Resource> = links.into_iter().filter_map(|(_, target)| resource_of(&target, &sockets)).collect();
        list.sort();
        list.dedup();
        Ok(list)
    }

    /// The process's working folder.
    pub fn cwd(&self) -> Option<PathBuf> {
        std::fs::read_link(self.root.path(&self.rel("cwd"))).ok()
    }

    /// The path of the process's program file.
    // Read by the Inspector and the publisher/description columns.
    #[allow(dead_code)]
    pub fn exe(&self) -> Option<PathBuf> {
        std::fs::read_link(self.root.path(&self.rel("exe"))).ok()
    }

    /// The architecture the program file was built for, from its ELF header.
    pub fn architecture(&self) -> &'static str {
        let Ok(mut file) = std::fs::File::open(self.root.path(&self.rel("exe"))) else { return "" };
        let mut header = [0u8; 20];
        if file.read_exact(&mut header).is_err() {
            return "";
        }
        architecture_of(&header)
    }

    /// Why a read failed: permission, the process having ended, or neither.
    fn missing(&self, error: &std::io::Error) -> Missing {
        match error.kind() {
            std::io::ErrorKind::PermissionDenied => Missing::Denied,
            std::io::ErrorKind::NotFound if !self.exists() => Missing::Exited,
            _ => Missing::Unavailable,
        }
    }

    /// Whether the process is an App (see the module docs).
    pub fn is_app(&self) -> bool {
        match self.cgroup() {
            Some(path) if path.split('/').any(|c| c.ends_with(".slice")) => path.split('/').any(is_app_unit),
            _ => self.looks_like_desktop_app(),
        }
    }

    /// The fallback of [`Self::is_app`] for a system without a user session
    /// in the cgroups.
    fn looks_like_desktop_app(&self) -> bool {
        let user = self.status().is_some_and(|s| s.uid >= FIRST_USER_UID);
        let no_terminal = self.stat().is_some_and(|s| s.tty == 0);
        user && no_terminal
            && self
                .environment()
                .is_ok_and(|e| e.iter().any(|(k, v)| (k == "DISPLAY" || k == "WAYLAND_DISPLAY") && !v.is_empty()))
    }
}

/// The NUL-separated words of `cmdline` and `environ`.
fn split_words(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|&b| b == 0)
        .filter(|w| !w.is_empty())
        .map(|w| String::from_utf8_lossy(w).into_owned())
        .collect()
}

/// The path of the unified (or, failing that, the systemd) hierarchy in a
/// `cgroup` file.
pub fn cgroup_path(text: &str) -> Option<String> {
    let mut systemd = None;
    for line in text.lines() {
        let mut parts = line.splitn(3, ':');
        let (_, controllers, path) = (parts.next()?, parts.next()?, parts.next()?);
        if controllers.is_empty() {
            return Some(path.to_string());
        }
        if controllers.contains("name=systemd") {
            systemd = Some(path.to_string());
        }
    }
    systemd
}

fn kib(value: &str) -> u64 {
    value.split_whitespace().next().and_then(|n| n.parse::<u64>().ok()).unwrap_or(0) * 1024
}

/// The parts of `/proc/<pid>/status` the view uses; `None` without a state.
pub fn parse_status(text: &str) -> Option<Status> {
    let mut status = Status { uid: 0, resident: 0, resident_peak: 0, anonymous: 0, data: 0 };
    let mut has_state = false;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else { continue };
        let value = value.trim();
        match key {
            "State" => has_state = !value.is_empty(),
            "Uid" => status.uid = value.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0),
            "VmRSS" => status.resident = kib(value),
            "VmHWM" => status.resident_peak = kib(value),
            "RssAnon" => status.anonymous = kib(value),
            "VmData" => status.data = kib(value),
            _ => {}
        }
    }
    has_state.then_some(status)
}

/// The parts of `/proc/<pid>/stat` the view uses. The name (field 2) may hold
/// spaces and parentheses, so the rest is read after the last `)`.
pub fn parse_stat(text: &str) -> Option<Stat> {
    let rest = text.rsplit_once(')')?.1;
    let f: Vec<&str> = rest.split_whitespace().collect();
    // f[0] is field 3 (the state); field n is f[n - 3].
    let num = |n: usize| f.get(n - 3).and_then(|v| v.parse::<i64>().ok());
    Some(Stat {
        state: f.first()?.chars().next()?,
        session: num(6)? as u32,
        tty: num(7)? as u32,
        minor_faults: num(10)? as u64,
        major_faults: num(12)? as u64,
        user_ticks: num(14)? as u64,
        kernel_ticks: num(15)? as u64,
        nice: num(19)? as i32,
        threads: num(20)? as u32,
        start_ticks: num(22)? as u64,
        policy: num(41).unwrap_or(0) as u32,
    })
}

/// The counters of `/proc/<pid>/io`.
pub fn parse_io(text: &str) -> Option<Io> {
    let mut io = Io { read_bytes: 0, write_bytes: 0, read_ops: 0, write_ops: 0 };
    let mut seen = false;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else { continue };
        let Ok(value) = value.trim().parse::<u64>() else { continue };
        match key {
            "rchar" => io.read_bytes = value,
            "wchar" => io.write_bytes = value,
            "syscr" => io.read_ops = value,
            "syscw" => io.write_ops = value,
            _ => continue,
        }
        seen = true;
    }
    seen.then_some(io)
}

/// The architecture named by the first 20 bytes of an ELF file: `""` for a
/// file that is not ELF or built for a machine the view has no word for.
pub fn architecture_of(header: &[u8; 20]) -> &'static str {
    if header[..4] != *b"\x7fELF" {
        return "";
    }
    let machine = match header[5] {
        1 => u16::from_le_bytes([header[18], header[19]]),
        2 => u16::from_be_bytes([header[18], header[19]]),
        _ => return "",
    };
    match machine {
        3 => "x86",
        62 => "x64",
        40 => "ARM",
        183 => "ARM64",
        243 => "RISC-V",
        _ => "",
    }
}

/// The priority class (the words of the process view) of a nice value and
/// scheduling policy: a real-time policy is Realtime, then the nice value
/// decides.
pub fn priority_class_of(policy: u32, nice: i32) -> &'static str {
    match (policy, nice) {
        (1 | 2, _) => "Realtime",
        (_, ..=-10) => "High",
        (_, -9..=-1) => "Above normal",
        (_, 0) => "Normal",
        (_, 1..=9) => "Below normal",
        _ => "Low",
    }
}

/// The base priority (on the scale the view's fallback reads) of a class.
fn base_priority_of(class: &str) -> i32 {
    match class {
        "Realtime" => 24,
        "High" => 13,
        "Above normal" => 10,
        "Normal" => 8,
        "Below normal" => 6,
        _ => 4,
    }
}

/// Everything the view takes from one process; `None` when it has ended
/// (or its `stat` cannot be read).
fn counts_of(files: &ProcFiles) -> Option<Counts> {
    let stat = files.stat()?;
    let status = files.status();
    let io = files.io();
    let tick = |t: u64| Duration::from_millis(t * 1000 / TICKS_PER_SECOND);
    let class = priority_class_of(stat.policy, stat.nice);
    let mut c = Counts {
        threads: stat.threads,
        handles: files.open_files().unwrap_or(0),
        page_faults: (stat.minor_faults + stat.major_faults).min(u32::MAX as u64) as u32,
        cpu_time: tick(stat.user_ticks + stat.kernel_ticks),
        kernel_time: tick(stat.kernel_ticks),
        user_time: tick(stat.user_ticks),
        session: stat.session,
        base_priority: base_priority_of(class),
        created: stat.start_ticks as i64 * UNITS_PER_TICK,
        suspended: stat.state == 'T',
        ..Counts::default()
    };
    if let Some(s) = status {
        c.working_set = s.resident;
        c.peak_mem = s.resident_peak;
        c.commit = s.data;
        c.private_ws = s.anonymous;
    }
    if let Some(io) = io {
        c.io_read = io.read_bytes;
        c.io_write = io.write_bytes;
        c.io_read_ops = io.read_ops;
        c.io_write_ops = io.write_ops;
    }
    Some(c)
}

/// The Memory column's figure of `pid` under the root: its private memory
/// (RssAnon), as Windows shows the private working set; the resident set
/// counts shared pages once per process that maps them.
pub fn memory_in(root: &FsRoot, pid: u32) -> Option<u64> {
    ProcFiles::new(root, pid).status().map(|s| s.anonymous)
}

/// The Memory column's figure of `pid`, see [`memory_in`].
pub fn memory(pid: u32) -> Option<u64> {
    memory_in(&FsRoot::system(), pid)
}

/// The IDs of the processes under the root.
fn pids(root: &FsRoot) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir(root.path("proc")) else { return Vec::new() };
    entries.filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok()).collect()
}

#[cfg(test)]
/// One read of every process.
pub fn counts_in(root: &FsRoot) -> HashMap<u32, Counts> {
    counts_of_pids(root, pids(root))
}

fn counts_of_pids(root: &FsRoot, pids: impl IntoIterator<Item = u32>) -> HashMap<u32, Counts> {
    pids.into_iter().filter_map(|pid| Some((pid, counts_of(&ProcFiles::new(root, pid))?))).collect()
}

#[cfg(test)]
/// The processes listed as Apps; Linux has no hung-window check and the
/// view's "Bring to front" has no window walk to ask yet.
pub fn windows_in(root: &FsRoot) -> Windows {
    windows_of_pids(root, pids(root))
}

fn windows_of_pids(root: &FsRoot, pids: impl IntoIterator<Item = u32>) -> Windows {
    let mut windows = Windows::default();
    for pid in pids {
        let files = ProcFiles::new(root, pid);
        if files.is_app() {
            windows.apps.insert(pid);
            if let Some(id) = files.cgroup().as_deref().and_then(app_id_of) {
                windows.app_ids.insert(pid, id);
            }
        }
    }
    windows
}

/// The systemd service unit a process runs in: the last component of its
/// cgroup path when it is a `*.service` that is not a desktop application's.
pub fn service_unit_of(cgroup: &str) -> Option<&str> {
    cgroup.rsplit('/').next().filter(|c| c.ends_with(".service") && !is_app_unit(c))
}

/// The service units that run, each with the process that hosts it: the
/// lowest PID of the processes in its cgroup (the daemon starts before the
/// workers it forks). Sorted by PID.
pub fn hosted_units_in(root: &FsRoot) -> Vec<(u32, String)> {
    let mut hosts: HashMap<String, u32> = HashMap::new();
    for pid in pids(root) {
        let Some(cgroup) = ProcFiles::new(root, pid).cgroup() else { continue };
        let Some(unit) = service_unit_of(&cgroup) else { continue };
        let host = hosts.entry(unit.to_string()).or_insert(pid);
        *host = (*host).min(pid);
    }
    let mut hosted: Vec<(u32, String)> = hosts.into_iter().map(|(unit, pid)| (pid, unit)).collect();
    hosted.sort();
    hosted
}

/// The service units that run (from the processes' cgroups), each with the
/// PID of the process that hosts it. Linux services read them from here.
pub fn hosted_units() -> Vec<(u32, String)> {
    hosted_units_in(&FsRoot::system())
}

/// The command line (words joined by spaces) and the environment of one process.
pub fn command_line_and_environment_in(root: &FsRoot, pid: u32) -> CommandAndEnvironment {
    let files = ProcFiles::new(root, pid);
    (files.command_line().map(|words| words.join(" ")), files.environment())
}

/// The priority class of one process.
pub fn priority_class_in(root: &FsRoot, pid: u32) -> Option<&'static str> {
    let stat = ProcFiles::new(root, pid).stat()?;
    Some(priority_class_of(stat.policy, stat.nice))
}

/// One read of every process.
pub fn counts(_buf: &mut Vec<u64>) -> HashMap<u32, Counts> {
    // The list of processes comes from kernel notifications where the
    // system has them, from a scan of `/proc` otherwise.
    counts_of_pids(&FsRoot::system(), crate::proc_fast::system_pids())
}

/// Not available yet.
pub fn thread_ids(_pid: u32) -> Option<Vec<u32>> {
    None
}

/// The architecture of the process's program, and processor group 0 (Linux
/// has no processor groups).
pub fn identity(pid: u32) -> (&'static str, u16) {
    (ProcFiles::new(&FsRoot::system(), pid).architecture(), 0)
}

/// The priority class of the process, from its nice value and policy.
pub fn priority_class(pid: u32) -> Option<&'static str> {
    priority_class_in(&FsRoot::system(), pid)
}

/// The Apps among the processes.
pub fn windows() -> super::Windows {
    windows_of_pids(&FsRoot::system(), crate::proc_fast::system_pids())
}

/// Not available yet.
pub fn bring_to_front(_pid: u32) -> bool {
    false
}

/// The command line and the environment of the process, from `/proc`.
pub fn command_line_and_environment(pid: u32) -> super::CommandAndEnvironment {
    command_line_and_environment_in(&FsRoot::system(), pid)
}

/// The open files, sockets and pipes of one process.
pub fn open_resources_in(root: &FsRoot, pid: u32) -> Result<Vec<Resource>, Missing> {
    ProcFiles::new(root, pid).open_resources()
}

/// The open files, sockets and pipes of the process, from `/proc`.
pub fn open_resources(pid: u32, _each: std::time::Duration) -> Result<Vec<Resource>, Missing> {
    open_resources_in(&FsRoot::system(), pid)
}

/// The working folder of the process, from `/proc`.
pub fn working_folder(pid: u32) -> Option<String> {
    ProcFiles::new(&FsRoot::system(), pid).cwd().map(|p| p.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests;

/// Said when Bring to front finds no window to bring up or Windows refuses.
pub const FRONT_FAILED: &str = "Windows could not bring this process's window to the front.";

/// The windows of one process: this system does not list them.
pub fn windows_of_process(_pid: u32) -> Option<super::ProcessWindows> {
    None
}

/// The name a process is listed under: its short name as it is.
pub fn process_name(short: &str, _exe: &str) -> String {
    short.to_string()
}
