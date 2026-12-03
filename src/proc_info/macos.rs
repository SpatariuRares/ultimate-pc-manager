//! macOS: the per-process facts, from libproc (task info for threads,
//! times, memory and priority; resource usage for the I/O counters and the
//! footprint; vnode path info for the working folder; the file descriptors
//! for the open files and sockets), the process-arguments sysctl
//! (`KERN_PROCARGS2`) for the command line and environment, and the
//! program's Mach-O header for the architecture.
//!
//! The pure conversions (`parse_procargs`, `architecture_of`,
//! `socket_name`, `display_name`) are tested on captured buffers; the reads
//! are tested on the tests' own process (the `real_mac_` tests). A read the
//! system refuses for another user's process is `Missing::Denied` and one
//! of a process that has gone `Missing::Exited`, never an empty success.

use super::Counts;
use std::collections::HashMap;
use crate::availability::SystemFacility;

/// The system facilities this reader implements here: the architecture (the
/// program's Mach-O header) and the open files and sockets (libproc's file
/// descriptors); no handle counts nor registry keys.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::ProcessArchitecture, SystemFacility::OpenHandles];

/// The Apps, the windows of a process and Bring to front.
pub mod app_windows;
pub use app_windows::{bring_to_front, windows, windows_of};

/// The command line and the environment in a `KERN_PROCARGS2` buffer:
/// `argc`, the executable's path padded with NULs, the `argc` arguments,
/// then the environment's `NAME=VALUE` strings up to an empty one (the
/// loader's own strings follow it). `None` for a buffer without arguments.
pub fn parse_procargs(buf: &[u8]) -> Option<(Vec<String>, Vec<(String, String)>)> {
    let argc = i32::from_ne_bytes(buf.get(..4)?.try_into().ok()?);
    if argc < 1 {
        return None;
    }
    let rest = &buf[4..];
    // Skip the executable's path, then the NULs that pad it.
    let path_end = rest.iter().position(|&b| b == 0)?;
    let mut at = path_end;
    while rest.get(at) == Some(&0) {
        at += 1;
    }
    let mut strings = rest[at..].split(|&b| b == 0).map(|s| String::from_utf8_lossy(s).into_owned());
    let args: Vec<String> = strings.by_ref().take(argc as usize).collect();
    if args.is_empty() {
        return None;
    }
    let env = strings
        .take_while(|s| !s.is_empty())
        .filter_map(|s| s.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
        .collect();
    Some((args, env))
}

const MH_MAGIC_64: u32 = 0xfeed_facf;
const MH_MAGIC: u32 = 0xfeed_face;
const FAT_MAGIC: u32 = 0xcafe_babe;
const FAT_MAGIC_64: u32 = 0xcafe_babf;
const CPU_TYPE_ARM64: u32 = 0x0100_000c;
const CPU_TYPE_X86_64: u32 = 0x0100_0007;

/// The view's word for a Mach-O CPU type ("" for one it has no word for).
fn word_of_cpu(cputype: u32) -> &'static str {
    match cputype {
        CPU_TYPE_ARM64 => "ARM64",
        CPU_TYPE_X86_64 => "x64",
        7 => "x86",
        12 => "ARM",
        _ => "",
    }
}

/// The architecture a process runs as, from the first bytes of its
/// program's Mach-O file: a thin file's CPU type; for a universal file the
/// machine's own (`native`) when it holds it, else its first. A process
/// translated by Rosetta runs as Intel whatever the file holds. `""` for a
/// file that is not Mach-O.
pub fn architecture_of(header: &[u8], translated: bool, native: &'static str) -> &'static str {
    if translated {
        return "x64";
    }
    let word = |at: usize, big: bool| -> Option<u32> {
        let b: [u8; 4] = header.get(at..at + 4)?.try_into().ok()?;
        Some(if big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) })
    };
    match (word(0, false), word(0, true)) {
        (Some(MH_MAGIC_64 | MH_MAGIC), _) => word(4, false).map_or("", word_of_cpu),
        (_, Some(magic @ (FAT_MAGIC | FAT_MAGIC_64))) => {
            let size = if magic == FAT_MAGIC { 20 } else { 32 };
            let count = word(4, true).unwrap_or(0).min(32) as usize;
            let inside: Vec<&str> = (0..count).filter_map(|i| word(8 + i * size, true)).map(word_of_cpu).collect();
            if inside.contains(&native) { native } else { inside.first().copied().unwrap_or("") }
        }
        _ => "",
    }
}

/// The name a process is listed under: the system's short name (cut at 16
/// characters), unless the executable's file name says more. When the
/// short name is missing or is not the start of the file name (a stale
/// name such as "deleted"), the file name is used.
pub fn display_name(short: &str, exe: &str) -> String {
    let file = std::path::Path::new(exe).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    if file.is_empty() { short.to_string() } else { file }
}

/// The `soi_kind` of an internet, a TCP and a Unix-domain socket.
const SOCKINFO_IN: i32 = 1;
const SOCKINFO_TCP: i32 = 2;
const SOCKINFO_UN: i32 = 3;
/// Where the facts sit in a `socket_fdinfo` (checked against the SDK's
/// `<sys/proc_info.h>`): the kind, then the protocol's own facts.
const SOI_KIND: usize = 256;
const SOI_PROTO: usize = 264;
/// The size of a `socket_fdinfo`.
const SOCKET_FDINFO_SIZE: usize = 792;

/// The words of the TCP states of `<netinet/tcp_fsm.h>`.
fn tcp_state(code: i32) -> &'static str {
    match code {
        0 => "closed",
        1 => "listening",
        2 => "syn sent",
        3 => "syn received",
        4 => "established",
        5 => "close wait",
        6 => "fin wait 1",
        7 => "closing",
        8 => "last ack",
        9 => "fin wait 2",
        10 => "time wait",
        _ => "",
    }
}

/// How a socket shows in the Inspector, from a `socket_fdinfo` buffer, in
/// the words the other systems use: "TCP local -> remote (state)", "TCP
/// local listening", "UDP local", "Unix socket path". `None` for a buffer
/// too short or a kind the view has no word for.
pub fn socket_name(info: &[u8]) -> Option<String> {
    if info.len() < SOCKET_FDINFO_SIZE {
        return None;
    }
    let int = |at: usize| i32::from_ne_bytes(info[at..at + 4].try_into().unwrap_or_default());
    let p = &info[SOI_PROTO..];
    match int(SOI_KIND) {
        SOCKINFO_UN => {
            let path = &p[18..18 + 104];
            let path = String::from_utf8_lossy(&path[..path.iter().position(|&b| b == 0).unwrap_or(path.len())]).into_owned();
            Some(if path.is_empty() { "Unix socket".to_string() } else { format!("Unix socket {path}") })
        }
        kind @ (SOCKINFO_IN | SOCKINFO_TCP) => {
            let port = |at: usize| u16::from_be_bytes([p[at], p[at + 1]]);
            let address = |at: usize, port: u16| -> String {
                if p[24] & 0x2 != 0 {
                    let bytes: [u8; 16] = p[at..at + 16].try_into().unwrap_or_default();
                    format!("[{}]:{port}", std::net::Ipv6Addr::from(bytes))
                } else {
                    format!("{}:{port}", std::net::Ipv4Addr::new(p[at + 12], p[at + 13], p[at + 14], p[at + 15]))
                }
            };
            let local = address(48, port(4));
            if kind == SOCKINFO_IN {
                return Some(format!("UDP {local}"));
            }
            let remote = address(32, port(0));
            Some(match tcp_state(int(SOI_PROTO + 80)) {
                "listening" => format!("TCP {local} listening"),
                "" => format!("TCP {local} -> {remote}"),
                state => format!("TCP {local} -> {remote} ({state})"),
            })
        }
        _ => None,
    }
}

/// The priority class (the words of the process view) of a nice value.
pub fn class_of_nice(nice: i32) -> &'static str {
    match nice {
        ..=-10 => "High",
        -9..=-1 => "Above normal",
        0 => "Normal",
        1..=9 => "Below normal",
        _ => "Low",
    }
}

/// The base priority (on the scale the view's fallback reads) of a class.
fn base_priority_of(class: &str) -> i32 {
    match class {
        "High" => 13,
        "Above normal" => 10,
        "Normal" => 8,
        "Below normal" => 6,
        _ => 4,
    }
}

/// The `p_flag` bit of a process Rosetta translates (`<sys/proc.h>`).
const P_TRANSLATED: i32 = 0x0002_0000;

/// Whether a process's flags say Rosetta translates it.
pub fn is_translated(p_flag: i32) -> bool {
    p_flag & P_TRANSLATED != 0
}

/// The machine's own architecture, in the view's words.
const NATIVE: &str = if cfg!(target_arch = "aarch64") { "ARM64" } else { "x64" };

/// libproc's flavours this file asks for that the `libc` crate does not name.
const PROC_PIDFDVNODEPATHINFO: i32 = 2;
const PROC_PIDFDSOCKETINFO: i32 = 3;
/// Where the path sits in a `vnode_fdinfowithpath`, and its size.
const VNODE_PATH_AT: usize = 176;
const VNODE_FDINFO_SIZE: usize = 1200;
/// `kinfo_proc`: its size and where `kp_proc.p_flag` sits.
const KINFO_PROC_SIZE: usize = 648;
const P_FLAG_AT: usize = 32;

/// A C string in a fixed buffer, up to its NUL.
fn c_string(bytes: &[u8]) -> String {
    String::from_utf8_lossy(&bytes[..bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len())]).into_owned()
}

/// One `proc_pidinfo` read of a fixed-size struct; `None` when refused.
fn pid_info<T>(pid: u32, flavor: i32) -> Option<T> {
    let mut out = std::mem::MaybeUninit::<T>::zeroed();
    let size = std::mem::size_of::<T>() as i32;
    // SAFETY: the buffer is a zeroed `T` of `size` bytes; the kernel writes
    // at most that many, and a full answer is a whole `T` of plain data.
    let got = unsafe { libc::proc_pidinfo(pid as i32, flavor, 0, out.as_mut_ptr().cast(), size) };
    // SAFETY: zeroed plain-data structs are valid, filled or not.
    (got == size).then(|| unsafe { out.assume_init() })
}

/// Why a read of the process failed: it has gone, it belongs to another
/// user (the system refuses), or neither.
fn refusal(pid: u32) -> super::Missing {
    // SAFETY: kill with signal 0 only checks the process; geteuid has no
    // preconditions.
    let alive = unsafe { libc::kill(pid as i32, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
    if !alive {
        return super::Missing::Exited;
    }
    let mine = pid_info::<libc::proc_bsdinfo>(pid, libc::PROC_PIDTBSDINFO).is_some_and(|b| b.pbi_uid == unsafe { libc::geteuid() });
    if mine || unsafe { libc::geteuid() } == 0 { super::Missing::Unavailable } else { super::Missing::Denied }
}

/// The IDs of every process.
fn pids() -> Vec<u32> {
    // SAFETY: a null buffer asks for the count only.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if count <= 0 {
        return Vec::new();
    }
    let mut buf = vec![0i32; count as usize + 64];
    // SAFETY: the buffer holds `buf.len()` pids and its size in bytes is given.
    let got = unsafe { libc::proc_listallpids(buf.as_mut_ptr().cast(), (buf.len() * 4) as i32) };
    buf.truncate(got.max(0) as usize);
    buf.into_iter().filter(|&p| p > 0).map(|p| p as u32).collect()
}

/// The CPU times of `proc_taskinfo` are in Mach absolute time units.
fn mach_to_duration(ticks: u64) -> std::time::Duration {
    static TIMEBASE: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
    /// `mach_timebase_info_data_t` of `<mach/mach_time.h>`.
    #[repr(C)]
    struct Timebase {
        numer: u32,
        denom: u32,
    }
    unsafe extern "C" {
        fn mach_timebase_info(info: *mut Timebase) -> i32;
    }
    let (numer, denom) = *TIMEBASE.get_or_init(|| {
        let mut info = Timebase { numer: 0, denom: 0 };
        // SAFETY: `info` is a valid out-param of the C layout.
        if unsafe { mach_timebase_info(&mut info) } != 0 || info.denom == 0 {
            return (1, 1);
        }
        (info.numer, info.denom)
    });
    std::time::Duration::from_nanos((ticks as u128 * numer as u128 / denom as u128) as u64)
}

/// The descriptors the process holds open; `Err` with why when refused.
fn fds(pid: u32) -> Result<Vec<libc::proc_fdinfo>, super::Missing> {
    // SAFETY: a null buffer asks for the size only.
    let size = unsafe { libc::proc_pidinfo(pid as i32, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    if size <= 0 {
        return Err(refusal(pid));
    }
    let each = std::mem::size_of::<libc::proc_fdinfo>();
    let mut buf: Vec<libc::proc_fdinfo> = Vec::with_capacity(size as usize / each + 16);
    // SAFETY: the buffer has room for its capacity of `proc_fdinfo`, its
    // size in bytes is given, and only the returned count is kept.
    let got = unsafe { libc::proc_pidinfo(pid as i32, libc::PROC_PIDLISTFDS, 0, buf.as_mut_ptr().cast(), (buf.capacity() * each) as i32) };
    if got <= 0 {
        return Err(refusal(pid));
    }
    // SAFETY: the kernel wrote `got` bytes of whole `proc_fdinfo`s.
    unsafe { buf.set_len(got as usize / each) };
    Ok(buf)
}

/// One `proc_pidfdinfo` read into a byte buffer of `size`.
fn fd_info(pid: u32, fd: i32, flavor: i32, size: usize) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; size];
    // SAFETY: the buffer is `size` bytes long and its size is given.
    let got = unsafe { libc::proc_pidfdinfo(pid as i32, fd, flavor, buf.as_mut_ptr().cast(), size as i32) };
    (got as usize == size).then_some(buf)
}

/// Everything the view takes from one process; `None` when it has gone or
/// the system does not answer.
fn counts_of(pid: u32) -> Option<Counts> {
    let all = pid_info::<libc::proc_taskallinfo>(pid, libc::PROC_PIDTASKALLINFO)?;
    let (bsd, task) = (all.pbsd, all.ptinfo);
    let class = class_of_nice(bsd.pbi_nice);
    let mut c = Counts {
        threads: task.pti_threadnum.max(0) as u32,
        handles: bsd.pbi_nfiles,
        page_faults: task.pti_faults.max(0) as u32,
        cpu_time: mach_to_duration(task.pti_total_user + task.pti_total_system),
        kernel_time: mach_to_duration(task.pti_total_system),
        user_time: mach_to_duration(task.pti_total_user),
        working_set: task.pti_resident_size,
        base_priority: base_priority_of(class),
        // The start time in the 100 ns units of `Counts::created`.
        created: (bsd.pbi_start_tvsec as i64) * 10_000_000 + (bsd.pbi_start_tvusec as i64) * 10,
        suspended: bsd.pbi_status == libc::SSTOP,
        ..Counts::default()
    };
    if let Ok(open) = fds(pid) {
        c.handles = open.len() as u32;
    }
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // SAFETY: the buffer is a zeroed `rusage_info_v4`, the flavour asked.
    if unsafe { libc::proc_pid_rusage(pid as i32, libc::RUSAGE_INFO_V4, usage.as_mut_ptr().cast()) } == 0 {
        // SAFETY: filled by the call (and zeroed plain data before).
        let u = unsafe { usage.assume_init() };
        c.io_read = u.ri_diskio_bytesread;
        c.io_write = u.ri_diskio_byteswritten;
        c.private_ws = u.ri_phys_footprint;
        c.commit = u.ri_phys_footprint;
        c.peak_mem = u.ri_lifetime_max_phys_footprint.max(c.working_set);
    }
    Some(c)
}

/// One read of every process.
pub fn counts(_buf: &mut Vec<u64>) -> HashMap<u32, Counts> {
    pids().into_iter().filter_map(|pid| Some((pid, counts_of(pid)?))).collect()
}

/// The path of the process's program.
pub fn exe_path(pid: u32) -> Option<String> {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is as long as the size given.
    let got = unsafe { libc::proc_pidpath(pid as i32, buf.as_mut_ptr().cast(), buf.len() as u32) };
    (got > 0).then(|| String::from_utf8_lossy(&buf[..got as usize]).into_owned())
}

/// The process's `kp_proc.p_flag`, from the process sysctl.
fn p_flag(pid: u32) -> Option<i32> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, pid as i32];
    let mut buf = vec![0u8; KINFO_PROC_SIZE];
    let mut len = buf.len();
    // SAFETY: the buffer is `len` bytes long and `len` is updated in place.
    let ok = unsafe { libc::sysctl(mib.as_mut_ptr(), 4, buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) } == 0;
    (ok && len >= P_FLAG_AT + 4).then(|| i32::from_ne_bytes(buf[P_FLAG_AT..P_FLAG_AT + 4].try_into().unwrap_or_default()))
}

/// Not available: wait chains are a Windows facility.
pub fn thread_ids(_pid: u32) -> Option<Vec<u32>> {
    None
}

/// The architecture the process runs as (its program's Mach-O header, or
/// Intel when Rosetta translates it), and processor group 0 (macOS has no
/// processor groups).
pub fn identity(pid: u32) -> (&'static str, u16) {
    let translated = p_flag(pid).is_some_and(is_translated);
    let header = exe_path(pid)
        .and_then(|path| {
            use std::io::Read;
            let mut head = Vec::with_capacity(4096);
            std::fs::File::open(path).ok()?.take(4096).read_to_end(&mut head).ok()?;
            Some(head)
        })
        .unwrap_or_default();
    (architecture_of(&header, translated, NATIVE), 0)
}

/// The priority class of the process, from its nice value.
pub fn priority_class(pid: u32) -> Option<&'static str> {
    pid_info::<libc::proc_bsdinfo>(pid, libc::PROC_PIDTBSDINFO).map(|b| class_of_nice(b.pbi_nice))
}


/// The working folder of the process, from its vnode path info.
pub fn working_folder(pid: u32) -> Option<String> {
    let info = pid_info::<libc::proc_vnodepathinfo>(pid, libc::PROC_PIDVNODEPATHINFO)?;
    // SAFETY: `vip_path` is 1024 plain bytes; viewing them as `u8` is sound.
    let bytes: &[u8] = unsafe { std::slice::from_raw_parts(info.pvi_cdir.vip_path.as_ptr().cast(), 1024) };
    Some(c_string(bytes)).filter(|p| !p.is_empty())
}


/// The raw `KERN_PROCARGS2` buffer of the process; `Err` with why when refused.
fn procargs(pid: u32) -> Result<Vec<u8>, super::Missing> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as i32];
    let mut max_arg: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>();
    let mut arg_max_mib = [libc::CTL_KERN, libc::KERN_ARGMAX];
    // SAFETY: `max_arg` is an int out-param of `len` bytes.
    if unsafe { libc::sysctl(arg_max_mib.as_mut_ptr(), 2, (&mut max_arg as *mut libc::c_int).cast(), &mut len, std::ptr::null_mut(), 0) } != 0 {
        max_arg = 1 << 20;
    }
    let mut buf = vec![0u8; max_arg.max(4096) as usize];
    let mut size = buf.len();
    // SAFETY: the buffer is `size` bytes long and `size` is updated in place.
    if unsafe { libc::sysctl(mib.as_mut_ptr(), 3, buf.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) } != 0 {
        return Err(refusal(pid));
    }
    buf.truncate(size);
    Ok(buf)
}

/// The command line (words joined by spaces) and the environment of the
/// process, from the process-arguments sysctl. Another user's process is
/// refused ("Access denied"), never an empty success.
pub fn command_line_and_environment(pid: u32) -> super::CommandAndEnvironment {
    match procargs(pid).map(|buf| parse_procargs(&buf)) {
        Ok(Some((args, env))) => (Ok(args.join(" ")), Ok(env)),
        Ok(None) => (Err(super::Missing::Unavailable), Err(super::Missing::Unavailable)),
        Err(why) => (Err(why), Err(why)),
    }
}

/// The files, sockets and pipes the process holds open, from its file
/// descriptors. Sorted by kind and name, without repeats.
pub fn open_resources(pid: u32, _each: std::time::Duration) -> Result<Vec<super::Resource>, super::Missing> {
    use super::{Resource, ResourceKind};
    let mut list: Vec<Resource> = fds(pid)?
        .into_iter()
        .filter_map(|fd| match fd.proc_fdtype as i32 {
            libc::PROX_FDTYPE_VNODE => {
                let info = fd_info(pid, fd.proc_fd, PROC_PIDFDVNODEPATHINFO, VNODE_FDINFO_SIZE)?;
                let path = c_string(&info[VNODE_PATH_AT..]);
                path.starts_with('/').then_some(Resource { kind: ResourceKind::File, name: path })
            }
            libc::PROX_FDTYPE_SOCKET => {
                let info = fd_info(pid, fd.proc_fd, PROC_PIDFDSOCKETINFO, SOCKET_FDINFO_SIZE)?;
                Some(Resource { kind: ResourceKind::Socket, name: socket_name(&info).unwrap_or_else(|| "Socket".into()) })
            }
            libc::PROX_FDTYPE_PIPE => Some(Resource { kind: ResourceKind::Socket, name: "Pipe".into() }),
            _ => None,
        })
        .collect();
    list.sort();
    list.dedup();
    Ok(list)
}

/// The NT names of the drives: none on macOS.
#[allow(dead_code)] // read by the Windows trace
pub fn drive_devices() -> Vec<(String, String)> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `KERN_PROCARGS2` buffer as the kernel gives it: argc, the
    /// executable path padded with NULs, the arguments, the environment,
    /// then the loader's own strings after an empty one.
    fn procargs(argc: i32, exec: &str, words: &[&str], apple: &[&str]) -> Vec<u8> {
        let mut buf = argc.to_ne_bytes().to_vec();
        buf.extend_from_slice(exec.as_bytes());
        buf.extend_from_slice(&[0, 0, 0, 0]);
        for w in words {
            buf.extend_from_slice(w.as_bytes());
            buf.push(0);
        }
        buf.push(0);
        for w in apple {
            buf.extend_from_slice(w.as_bytes());
            buf.push(0);
        }
        buf
    }

    #[test]
    fn the_arguments_and_the_environment_are_read_from_a_captured_argument_buffer() {
        let buf = procargs(
            3,
            "/usr/bin/grep",
            &["grep", "-r", "two words", "PATH=/usr/bin:/bin", "LANG=en_US.UTF-8", "EMPTY="],
            &["executable_path=/usr/bin/grep", "ptr_munge="],
        );
        let (args, env) = parse_procargs(&buf).unwrap();
        assert_eq!(args, ["grep", "-r", "two words"]);
        assert_eq!(
            env,
            [("PATH".into(), "/usr/bin:/bin".into()), ("LANG".into(), "en_US.UTF-8".into()), ("EMPTY".into(), String::new())]
        );
    }

    #[test]
    fn a_process_without_environment_has_only_its_arguments() {
        let (args, env) = parse_procargs(&procargs(1, "/sbin/launchd", &["/sbin/launchd"], &[])).unwrap();
        assert_eq!(args, ["/sbin/launchd"]);
        assert!(env.is_empty());
    }

    #[test]
    fn a_short_or_empty_buffer_is_not_a_command_line() {
        assert_eq!(parse_procargs(&[]), None);
        assert_eq!(parse_procargs(&[1, 0]), None);
        assert_eq!(parse_procargs(&0i32.to_ne_bytes()), None);
    }

    /// The first bytes of a thin 64-bit Mach-O file for `cputype`.
    fn thin(cputype: u32) -> Vec<u8> {
        let mut h = 0xfeed_facf_u32.to_le_bytes().to_vec();
        h.extend_from_slice(&cputype.to_le_bytes());
        h.extend_from_slice(&[0; 24]);
        h
    }

    /// The first bytes of a universal file holding the `cputypes`.
    fn fat(cputypes: &[u32]) -> Vec<u8> {
        let mut h = 0xcafe_babe_u32.to_be_bytes().to_vec();
        h.extend_from_slice(&(cputypes.len() as u32).to_be_bytes());
        for &c in cputypes {
            h.extend_from_slice(&c.to_be_bytes());
            h.extend_from_slice(&[0; 16]);
        }
        h
    }

    const ARM64: u32 = 0x0100_000c;
    const X86_64: u32 = 0x0100_0007;

    #[test]
    fn the_architecture_comes_from_the_mach_o_header() {
        assert_eq!(architecture_of(&thin(ARM64), false, "ARM64"), "ARM64");
        assert_eq!(architecture_of(&thin(X86_64), false, "x64"), "x64");
        assert_eq!(architecture_of(b"#!/bin/sh\n", false, "ARM64"), "");
        assert_eq!(architecture_of(&[], false, "ARM64"), "");
    }

    #[test]
    fn a_universal_program_runs_as_the_machine_unless_it_is_translated() {
        let both = fat(&[X86_64, ARM64]);
        assert_eq!(architecture_of(&both, false, "ARM64"), "ARM64");
        assert_eq!(architecture_of(&both, false, "x64"), "x64");
        assert_eq!(architecture_of(&fat(&[X86_64]), false, "ARM64"), "x64", "only Intel inside");
    }

    #[test]
    fn a_translated_process_shows_as_intel() {
        assert_eq!(architecture_of(&fat(&[X86_64, ARM64]), true, "ARM64"), "x64");
        assert_eq!(architecture_of(&thin(X86_64), true, "ARM64"), "x64");
    }

    #[test]
    fn the_name_comes_from_the_executable_path_when_the_short_name_is_missing_or_stale() {
        let helper = "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper (Renderer)";
        assert_eq!(display_name("Google Chrome He", helper), "Google Chrome Helper (Renderer)", "cut short");
        assert_eq!(display_name("", "/usr/sbin/syslogd"), "syslogd", "missing");
        assert_eq!(display_name("deleted", "/usr/libexec/trustd"), "trustd", "stale");
        assert_eq!(display_name("kernel_task", ""), "kernel_task", "no path: kept");
        assert_eq!(display_name("zsh", "/bin/zsh"), "zsh");
    }

    /// A `socket_fdinfo` as the kernel lays it out (792 bytes): the family
    /// at 184, the kind at 256 and the protocol's own facts from 264.
    fn socket(family: i32, kind: i32, fill: impl Fn(&mut [u8])) -> Vec<u8> {
        let mut b = vec![0u8; 792];
        b[184..188].copy_from_slice(&family.to_ne_bytes());
        b[256..260].copy_from_slice(&kind.to_ne_bytes());
        fill(&mut b[264..]);
        b
    }

    /// An IPv4 `in_sockinfo` (ports in network order in their words).
    fn inet4(p: &mut [u8], local: [u8; 4], lport: u16, remote: [u8; 4], fport: u16) {
        p[0..2].copy_from_slice(&fport.to_be_bytes());
        p[4..6].copy_from_slice(&lport.to_be_bytes());
        p[24] = 1;
        p[44..48].copy_from_slice(&remote);
        p[60..64].copy_from_slice(&local);
    }

    #[test]
    fn a_tcp_socket_is_named_with_its_addresses_and_state() {
        let listening = socket(2, 2, |p| {
            inet4(p, [127, 0, 0, 1], 8080, [0; 4], 0);
            p[80..84].copy_from_slice(&1i32.to_ne_bytes());
        });
        assert_eq!(socket_name(&listening).as_deref(), Some("TCP 127.0.0.1:8080 listening"));
        let connected = socket(2, 2, |p| {
            inet4(p, [192, 168, 1, 5], 50123, [1, 1, 1, 1], 443);
            p[80..84].copy_from_slice(&4i32.to_ne_bytes());
        });
        assert_eq!(socket_name(&connected).as_deref(), Some("TCP 192.168.1.5:50123 -> 1.1.1.1:443 (established)"));
    }

    #[test]
    fn udp_ipv6_and_unix_sockets_are_named() {
        let udp = socket(2, 1, |p| inet4(p, [0, 0, 0, 0], 5353, [0; 4], 0));
        assert_eq!(socket_name(&udp).as_deref(), Some("UDP 0.0.0.0:5353"));
        let v6 = socket(30, 1, |p| {
            p[4..6].copy_from_slice(&53u16.to_be_bytes());
            p[24] = 2;
            p[63] = 1;
        });
        assert_eq!(socket_name(&v6).as_deref(), Some("UDP [::1]:53"));
        let unix = socket(1, 3, |p| p[18..34].copy_from_slice(b"/var/run/syslog\0"));
        assert_eq!(socket_name(&unix).as_deref(), Some("Unix socket /var/run/syslog"));
        let nameless = socket(1, 3, |_| {});
        assert_eq!(socket_name(&nameless).as_deref(), Some("Unix socket"));
        assert_eq!(socket_name(&[0; 10]), None, "too short");
    }

    #[test]
    fn the_priority_class_comes_from_the_nice_value() {
        let classes: Vec<&str> = [-20, -10, -5, 0, 5, 10, 19].into_iter().map(class_of_nice).collect();
        assert_eq!(classes, ["High", "High", "Above normal", "Normal", "Below normal", "Low", "Low"]);
    }

    #[test]
    fn the_translated_flag_marks_a_rosetta_process() {
        assert!(is_translated(0x0002_0000 | 0x4));
        assert!(!is_translated(0x4));
    }

    /// The tests' own process, a process of root's, and the reads of both.
    fn me() -> u32 {
        std::process::id()
    }

    #[test]
    fn real_mac_this_test_process_is_found_with_a_path_and_arm64() {
        // Spend CPU so the process has a time to show, in real seconds.
        let start = std::time::Instant::now();
        let mut x = 0u64;
        while start.elapsed() < std::time::Duration::from_millis(200) {
            x = std::hint::black_box(x.wrapping_add(1));
        }
        let all = counts(&mut Vec::new());
        let c = all.get(&me()).expect("this process is listed");
        assert!(c.threads >= 1, "{c:?}");
        assert!(c.working_set > 0 && c.cpu_time >= std::time::Duration::from_millis(150), "{c:?}");
        // The loop above runs in user mode, but the times are the whole process's:
        // tests running in parallel threads add kernel time of their own.
        assert!(c.cpu_time >= c.user_time && c.user_time >= std::time::Duration::from_millis(150), "{c:?}");
        assert!(c.handles >= 3, "stdin, stdout, stderr: {c:?}");
        assert!(!c.suspended);
        assert!(!exe_path(me()).unwrap_or_default().is_empty());
        #[cfg(target_arch = "aarch64")]
        assert_eq!(identity(me()), ("ARM64", 0));
        // A CI runner may start the tests at another nice value, so the class is the
        // one of the nice value the OS itself reports for this process.
        let nice = unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) };
        assert_eq!(priority_class(me()), Some(class_of_nice(nice)));
    }

    #[test]
    fn real_mac_the_command_line_environment_and_working_folder_of_this_process_are_read() {
        let (cmd, env) = command_line_and_environment(me());
        let cmd = cmd.unwrap();
        let program = std::env::current_exe().unwrap();
        let program = program.file_name().unwrap().to_string_lossy();
        assert!(cmd.split(' ').next().unwrap().ends_with(&*program), "{cmd}");
        assert!(env.unwrap().iter().any(|(k, _)| k == "PATH"));
        let here = std::env::current_dir().unwrap();
        assert_eq!(working_folder(me()).map(std::path::PathBuf::from), Some(here));
    }

    #[test]
    fn real_mac_the_open_files_and_sockets_of_this_process_are_listed() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let dir = std::env::temp_dir().join(format!("upm-open-{}", me()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("held.txt");
        let file = std::fs::File::create(&path).unwrap();
        let list = open_resources(me(), std::time::Duration::from_millis(100)).unwrap();
        let held = std::fs::canonicalize(&path).unwrap().to_string_lossy().into_owned();
        assert!(list.iter().any(|r| r.kind == super::super::ResourceKind::File && r.name == held), "{list:?}");
        let name = format!("TCP 127.0.0.1:{port} listening");
        assert!(list.iter().any(|r| r.kind == super::super::ResourceKind::Socket && r.name == name), "{list:?}");
        drop((file, listener));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn real_mac_another_users_process_is_refused_not_empty() {
        // SAFETY: geteuid has no preconditions.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let (cmd, env) = command_line_and_environment(1);
        assert_eq!(cmd, Err(super::super::Missing::Denied));
        assert_eq!(env, Err(super::super::Missing::Denied));
        assert_eq!(open_resources(1, std::time::Duration::from_millis(100)), Err(super::super::Missing::Denied));
    }

    #[test]
    fn real_mac_a_process_that_has_gone_reads_as_exited() {
        let mut child = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        let (cmd, _) = command_line_and_environment(pid);
        assert_eq!(cmd, Err(super::super::Missing::Exited));
    }
}

/// Said when Bring to front finds no application to activate or macOS refuses.
pub const FRONT_FAILED: &str = "macOS could not bring this process's application to the front.";

/// The windows of one process, as the Inspector lists them.
pub fn windows_of_process(pid: u32) -> Option<super::ProcessWindows> {
    Some(windows_of(pid))
}

/// The name a process is listed under: see [`display_name`].
pub fn process_name(short: &str, exe: &str) -> String {
    display_name(short, exe)
}
