//! Linux: the four tables from the kernel's socket-diagnostics interface
//! (a `NETLINK_SOCK_DIAG` socket, one dump per table), or, for a table it
//! does not answer, from the kernel's socket tables as text
//! (`/proc/net/{tcp,tcp6,udp,udp6}`); both give the same rows. Each socket's owner found by its
//! inode among the processes' open files (`/proc/<pid>/fd`, a link
//! `socket:[inode]`). A socket whose owner cannot be read (another user's
//! process, or a socket no process holds) keeps [`UNKNOWN_PID`]. Each owner
//! is linked to the systemd service unit it runs in, from its control group
//! (`/proc/<pid>/cgroup`). The local inter-process sockets (Local IPC) are
//! the Unix-domain sockets of `/proc/net/unix`, owned the same way.
//!
//! Reading is independent steps, so another source can stand in for any:
//! where the rows come from ([`socket_tables`], through [`ask_sock_diag`]
//! or the text tables), who owns each socket
//! ([`Owners`]) and which unit each owner runs in ([`service_unit`]).
//!
//! The owners of other users' sockets are read only when the user grants
//! permission, for that one read ([`read_owners_elevated`]): one fixed,
//! read-only command (`find` listing the processes' socket links) runs
//! through `pkexec`, both by their full paths; the app itself never runs as
//! root and nothing is written. Its output is parsed as untrusted text.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use super::{
    assemble, services_by_pid, Inventory, IpcKind, IpcName, IpcSocket, IpcState, Proto, Row, Status, TableError, TcpState, ROW_LIMIT,
    UNKNOWN_PID,
};
use crate::action_elevation::elevated_argv;
use crate::addons::package_manager::readiness::{run_reading, Locale};
use crate::fs_root::FsRoot;
use crate::platform::uninstaller::{no_authentication_agent, pkexec_path, programs_root, root_program};
use crate::platform::{AddonContext, Ran};
use crate::system::System;

/// The Local IPC scope is filled: the Unix-domain sockets are read.
pub const LOCAL_IPC_GAP: Option<(&str, &str)> = None;
/// Every process in a systemd service unit is named with its unit.
pub const SERVICES_OF_HOSTS_ONLY: bool = false;

/// A reading of the four tables (TCP4, TCP6, UDP4, UDP6).
type Tables = [Result<Vec<Row>, TableError>; 4];

/// The owning PID of each socket, by inode.
type Owners = HashMap<u64, u32>;

/// The kernel's socket tables, in table order: (file under `proc/net`,
/// transport, address family and protocol as the socket-diagnostics
/// interface asks for them).
const TABLES: [(&str, Proto, u8, u8); 4] = [
    ("tcp", Proto::Tcp, libc::AF_INET as u8, libc::IPPROTO_TCP as u8),
    ("tcp6", Proto::Tcp, libc::AF_INET6 as u8, libc::IPPROTO_TCP as u8),
    ("udp", Proto::Udp, libc::AF_INET as u8, libc::IPPROTO_UDP as u8),
    ("udp6", Proto::Udp, libc::AF_INET6 as u8, libc::IPPROTO_UDP as u8),
];

/// What the socket-diagnostics interface answered for one table: the
/// datagrams read, in order; None when the socket could not be opened, or
/// the request sent or the answer read.
type DiagReply = Option<Vec<Vec<u8>>>;

/// Asks the socket-diagnostics interface for one table, by (address
/// family, protocol): [`ask_sock_diag`] on this PC, prepared replies in tests.
type AskDiag<'a> = &'a mut dyn FnMut(u8, u8) -> DiagReply;

/// The arguments of the one command run as root, after `find`'s full path:
/// every descriptor of every process that links to a socket, printed as
/// `/proc/<pid>/fd socket:[<inode>]`. Fixed text: nothing in it comes from
/// the user or the system.
const FIND_ARGS: &str = r"/proc -mindepth 3 -maxdepth 3 -path '/proc/[0-9]*/fd/*' -lname 'socket:*' -printf '%h %l\n'";

/// Reads the four tables of this PC.
#[cfg_attr(not(test), allow(dead_code))] // the app reads through `read_granted`
pub fn read() -> Inventory {
    read_granted(&Owners::new())
}

/// Reads the four tables of this PC, the owners in `granted` filling in
/// those this user cannot read.
pub fn read_granted(granted: &Owners) -> Inventory {
    read_with(&FsRoot::system(), granted, &mut ask_sock_diag)
}

/// Reads the four tables as text under `root` (`/` on this PC, a fake tree
/// in tests), and the systemd service unit of each owning process.
#[cfg(test)]
fn read_at(root: &FsRoot) -> Inventory {
    read_with(root, &Owners::new(), &mut |_, _| None)
}

/// Reads the four tables, each through `diag` or, when it does not answer,
/// as text under `root`, with the owners read with administrator
/// permission (`granted`) beside the ones this user can read; a socket held
/// by several processes still goes to the lowest PID.
fn read_with(root: &FsRoot, granted: &Owners, diag: AskDiag) -> Inventory {
    let mut owners = socket_owners(root);
    for (&inode, &pid) in granted {
        owners.entry(inode).and_modify(|p| *p = (*p).min(pid)).or_insert(pid);
    }
    let services = services_by_pid(owners.values().filter_map(|&pid| service_unit(root, pid).map(|unit| (pid, unit))));
    let mut unowned = 0;
    let tables = socket_tables(root, &owners, &mut unowned, diag);
    let inventory = assemble(tables);
    match unix_sockets(root, &owners) {
        Ok(mut ipc) => {
            ipc.truncate(ROW_LIMIT);
            Inventory { services, unowned, ipc, ..inventory }
        }
        // The network tables stand; the inventory is partial.
        Err(TableError) => {
            let status = if inventory.status == Status::Unavailable { Status::Unavailable } else { Status::Partial };
            Inventory { services, unowned, status, ..inventory }
        }
    }
}

/// The Unix-domain sockets from `proc/net/unix` under `root`, each owned
/// through `owners`. A kernel without Unix sockets has no such file: none.
/// Lines are read as bytes (a path need not be UTF-8); a malformed line is
/// left out.
fn unix_sockets(root: &FsRoot, owners: &Owners) -> Result<Vec<IpcSocket>, TableError> {
    match std::fs::read(root.path("proc/net/unix")) {
        Ok(text) => Ok(text.split(|&b| b == b'\n').skip(1).filter_map(|line| unix_line(line, owners)).collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(_) => Err(TableError),
    }
}

/// `__SO_ACCEPTCON` in a Unix socket's flags: it is listening.
const UNIX_LISTENING: u32 = 0x0001_0000;

/// One line of `proc/net/unix`: `Num: RefCount Protocol Flags Type St
/// Inode [Path]`, the path being the rest of the line after one space (it
/// may hold spaces); an abstract name starts with `@`.
fn unix_line(line: &[u8], owners: &Owners) -> Option<IpcSocket> {
    let mut rest = line;
    let mut fields = [&[][..]; 7];
    for field in &mut fields {
        let start = rest.iter().position(|&b| b != b' ')?;
        rest = &rest[start..];
        let end = rest.iter().position(|&b| b == b' ').unwrap_or(rest.len());
        *field = &rest[..end];
        rest = &rest[end..];
    }
    let hex = |f: &[u8]| u32::from_str_radix(std::str::from_utf8(f).ok()?, 16).ok();
    if !fields[0].ends_with(b":") {
        return None;
    }
    let flags = hex(fields[3])?;
    let kind = match hex(fields[4])? {
        1 => IpcKind::Stream,
        2 => IpcKind::Datagram,
        5 => IpcKind::SeqPacket,
        _ => return None,
    };
    let state = match hex(fields[5])? {
        _ if flags & UNIX_LISTENING != 0 => IpcState::Listening,
        1 => IpcState::Unconnected,
        2 => IpcState::Connecting,
        3 => IpcState::Connected,
        4 => IpcState::Disconnecting,
        _ => return None,
    };
    let inode: u64 = std::str::from_utf8(fields[6]).ok()?.parse().ok()?;
    let path = rest.strip_prefix(b" ").unwrap_or(rest);
    let name = match path {
        [] => IpcName::Unnamed,
        [b'@', name @ ..] => IpcName::Abstract(name.to_vec()),
        _ => IpcName::Path(path.to_vec()),
    };
    Some(IpcSocket { kind, state, name, pid: owners.get(&inode).copied().unwrap_or(UNKNOWN_PID) })
}

/// Reads the owner of every socket on the PC as root, for this one read:
/// `pkexec` (by its full path) runs `find` (by its full path in a folder
/// only root writes) with fixed arguments, in a fixed locale, and its
/// output is parsed as untrusted text. `Err` says why nothing was read
/// (pkexec or find missing, the prompt dismissed, permission refused).
pub fn read_owners_elevated(ctx: &AddonContext) -> Result<Owners, String> {
    let root = programs_root(ctx);
    let Some(pkexec) = pkexec_path(&root) else {
        return Err("pkexec is not installed (it comes with polkit)".into());
    };
    let Some(find) = root_program(&root, "find") else {
        return Err("find was not found in /usr/bin, /usr/sbin, /bin, /sbin, /run/current-system/sw/bin".into());
    };
    // No environment is passed on: find shows no window.
    let mut argv = elevated_argv(System::Linux, &format!("{find} {FIND_ARGS}"), &|_| None)?;
    argv[0] = pkexec.to_string();
    let args: Vec<&str> = argv[1..].iter().map(String::as_str).collect();
    let (ran, said) = run_reading(ctx, &argv[0], &args, &std::sync::atomic::AtomicBool::new(false), Locale::Fixed);
    match ran {
        // find ends with 1 when a process ended while it was read: what it
        // printed still holds.
        Ran::Exited(0 | 1) => Ok(said.lines().filter_map(owner_line).collect()),
        // pkexec's own codes: the prompt was dismissed; no authentication
        // agent could ask, or permission was not granted (both 127, told
        // apart by what pkexec said).
        Ran::Exited(126) => Err("the password prompt was closed".into()),
        Ran::Exited(127) if no_authentication_agent(&said) => Err("no authentication agent could ask for the password".into()),
        Ran::Exited(127) => Err("permission was not granted".into()),
        Ran::Exited(code) => Err(format!("find ended with code {code}")),
        Ran::NotStarted(why) => Err(format!("pkexec did not start ({why})")),
        Ran::Stopped => Err("the read was stopped".into()),
    }
}

/// One line of the elevated read, `/proc/<pid>/fd socket:[<inode>]`, as
/// (inode, pid); None for anything else (an error find printed).
fn owner_line(line: &str) -> Option<(u64, u32)> {
    let (pid, link) = line.strip_prefix("/proc/")?.split_once("/fd ")?;
    let inode = link.strip_prefix("socket:[")?.strip_suffix(']')?;
    // Digits only: `parse` would also take a sign.
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    if !digits(pid) || !digits(inode) {
        return None;
    }
    Some((inode.parse().ok()?, pid.parse().ok()?))
}

/// The four tables, each row owned through `owners`: from the
/// socket-diagnostics interface (`diag`), or, for a table it does not
/// answer in full, as text under `root`: only those text tables are read.
/// The rows of a socket some process holds whose owner is not among them
/// are counted in `unowned`. A text table whose file cannot be read fails
/// alone; an IPv6 text table that does not exist beside its IPv4 table,
/// read either way (IPv6 disabled in the kernel), is empty.
fn socket_tables(root: &FsRoot, owners: &Owners, unowned: &mut usize, diag: AskDiag) -> Tables {
    let mut count = |rows: Vec<(Row, u64)>| -> Vec<Row> {
        rows.into_iter()
            .map(|(row, inode)| {
                if row.pid == UNKNOWN_PID && inode != 0 {
                    *unowned += 1;
                }
                row
            })
            .collect()
    };
    let mut tables: Tables = std::array::from_fn(|_| Ok(Vec::new()));
    for (i, (file, proto, family, protocol)) in TABLES.into_iter().enumerate() {
        tables[i] = match diag(family, protocol).and_then(|reply| diag_rows(&reply, proto, owners)) {
            Some(rows) => Ok(count(rows)),
            None => match std::fs::read_to_string(root.path(&format!("proc/net/{file}"))) {
                Ok(text) => Ok(count(text.lines().skip(1).filter_map(|line| parse_line(line, proto, owners)).collect())),
                Err(e) if file.ends_with('6') && e.kind() == std::io::ErrorKind::NotFound && tables[i - 1].is_ok() => Ok(Vec::new()),
                Err(_) => Err(TableError),
            },
        };
    }
    tables
}

/// `SOCK_DIAG_BY_FAMILY`, the request (and each socket of its answer).
const SOCK_DIAG_BY_FAMILY: u16 = 20;
/// The size of a netlink message header (`struct nlmsghdr`).
const NLMSG_HDRLEN: usize = 16;
/// The size of one socket of the answer (`struct inet_diag_msg`).
const INET_DIAG_MSG_LEN: usize = 72;
/// The most datagrams read for one table: far more than any PC's sockets
/// fill, so a kernel that never ends its dump cannot keep the read going.
const MAX_DATAGRAMS: usize = 100_000;
/// The longest one table's answer is waited for, in all.
const DIAG_DEADLINE: std::time::Duration = std::time::Duration::from_secs(3);

/// The request for every socket of one table (`struct nlmsghdr` then
/// `struct inet_diag_req_v2`): a dump of `family`'s `protocol` sockets in
/// every state, with no filter.
fn diag_request(family: u8, protocol: u8) -> [u8; NLMSG_HDRLEN + 56] {
    let mut req = [0u8; NLMSG_HDRLEN + 56];
    req[0..4].copy_from_slice(&((NLMSG_HDRLEN + 56) as u32).to_ne_bytes());
    req[4..6].copy_from_slice(&SOCK_DIAG_BY_FAMILY.to_ne_bytes());
    req[6..8].copy_from_slice(&((libc::NLM_F_REQUEST | libc::NLM_F_DUMP) as u16).to_ne_bytes());
    req[8..12].copy_from_slice(&1u32.to_ne_bytes()); // sequence
    req[16] = family;
    req[17] = protocol;
    req[20..24].copy_from_slice(&u32::MAX.to_ne_bytes()); // every state
    req
}

/// The messages of one datagram as (type, flags, payload), each header's
/// length checked against the datagram; None when a header is cut short or
/// its length does not fit. Every message moves on by at least its header,
/// so the walk always ends.
fn diag_messages(datagram: &[u8]) -> Option<Vec<(u16, u16, &[u8])>> {
    let mut messages = Vec::new();
    let mut at = 0;
    while at < datagram.len() {
        let head = datagram.get(at..at.checked_add(NLMSG_HDRLEN)?)?;
        let len = u32::from_ne_bytes(head[0..4].try_into().ok()?) as usize;
        let kind = u16::from_ne_bytes(head[4..6].try_into().ok()?);
        let flags = u16::from_ne_bytes(head[6..8].try_into().ok()?);
        if len < NLMSG_HDRLEN {
            return None;
        }
        messages.push((kind, flags, datagram.get(at + NLMSG_HDRLEN..at.checked_add(len)?)?));
        // Messages start on four-byte boundaries.
        at = at.checked_add(len.checked_add(3)? & !3)?;
    }
    Some(messages)
}

/// The rows of one table from the interface's datagrams, each with its
/// inode; None unless the dump ended (`NLMSG_DONE`) with every message
/// whole: an error answer (`NLMSG_ERROR`), an interrupted dump
/// (`NLM_F_DUMP_INTR`: sockets changed while it ran, some may be missing),
/// a cut or malformed message or a missing end leave the table to its text
/// form.
fn diag_rows(datagrams: &[Vec<u8>], proto: Proto, owners: &Owners) -> Option<Vec<(Row, u64)>> {
    let mut rows = Vec::new();
    for datagram in datagrams {
        for (kind, flags, payload) in diag_messages(datagram)? {
            if i32::from(flags) & libc::NLM_F_DUMP_INTR != 0 {
                return None;
            }
            match i32::from(kind) {
                libc::NLMSG_DONE => return Some(rows),
                libc::NLMSG_ERROR => return None,
                _ if kind == SOCK_DIAG_BY_FAMILY => rows.extend(diag_row(payload, proto, owners)?),
                // Anything else (a no-op, a later kind) is passed over.
                _ => {}
            }
        }
    }
    None
}

/// One socket of the answer (`struct inet_diag_msg`): family, state, then
/// the ports and addresses in network order, the inode in this machine's.
/// None when the message is too short or of another family; Some(None) for
/// a TCP state outside the inventory's, dropped as the text tables drop it.
fn diag_row(msg: &[u8], proto: Proto, owners: &Owners) -> Option<Option<(Row, u64)>> {
    let msg = msg.get(..INET_DIAG_MSG_LEN)?;
    let addr = |at: usize, port: usize| -> Option<SocketAddr> {
        let port = u16::from_be_bytes([msg[port], msg[port + 1]]);
        let ip = match i32::from(msg[0]) {
            libc::AF_INET => IpAddr::V4(Ipv4Addr::from(<[u8; 4]>::try_from(&msg[at..at + 4]).ok()?)),
            libc::AF_INET6 => IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(&msg[at..at + 16]).ok()?)),
            _ => return None,
        };
        Some(SocketAddr::new(ip, port))
    };
    let (local, remote) = (addr(8, 4)?, addr(24, 6)?);
    let inode = u32::from_ne_bytes([msg[68], msg[69], msg[70], msg[71]]);
    Some(table_row(proto, local, remote, msg[1], u64::from(inode), owners))
}

/// Asks this PC's socket-diagnostics interface for one table and reads the
/// whole answer: a netlink socket of its own, one request, then every
/// datagram until the dump ends or fails. The whole answer is waited for
/// [`DIAG_DEADLINE`] at most, so a kernel that stops answering ends the read.
fn ask_sock_diag(family: u8, protocol: u8) -> DiagReply {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    // SAFETY: a plain socket call; the descriptor is owned (and closed) below.
    let fd = unsafe { libc::socket(libc::AF_NETLINK, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, libc::NETLINK_SOCK_DIAG) };
    if fd < 0 {
        return None;
    }
    // SAFETY: `fd` was just opened and nothing else owns it.
    let socket = unsafe { OwnedFd::from_raw_fd(fd) };
    let deadline = std::time::Instant::now() + DIAG_DEADLINE;
    // Bounds the next wait for a datagram by what is left until the
    // deadline; false once it has passed (or the bound cannot be set).
    let wait_until_deadline = || -> bool {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return false;
        }
        // At least a microsecond: a zero timeout would wait for ever.
        let wait = libc::timeval { tv_sec: left.as_secs() as libc::time_t, tv_usec: left.subsec_micros().max(1) as libc::suseconds_t };
        // SAFETY: `wait` is a timeval of the size given.
        let set = unsafe {
            libc::setsockopt(
                socket.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_RCVTIMEO,
                (&wait as *const libc::timeval).cast(),
                std::mem::size_of::<libc::timeval>() as libc::socklen_t,
            )
        };
        set == 0
    };
    // SAFETY: an all-zero sockaddr_nl is valid; the kernel is port 0.
    let mut kernel: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    kernel.nl_family = libc::AF_NETLINK as libc::sa_family_t;
    let request = diag_request(family, protocol);
    // SAFETY: `request` and `kernel` are valid for the lengths given.
    let sent = unsafe {
        libc::sendto(
            socket.as_raw_fd(),
            request.as_ptr().cast(),
            request.len(),
            0,
            (&kernel as *const libc::sockaddr_nl).cast(),
            std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        )
    };
    if usize::try_from(sent).ok() != Some(request.len()) {
        return None;
    }
    let mut buffer = vec![0u8; 64 * 1024];
    let mut datagrams = Vec::new();
    for _ in 0..MAX_DATAGRAMS {
        if !wait_until_deadline() {
            return None;
        }
        // MSG_TRUNC: the datagram's whole length even when it did not fit.
        // SAFETY: `buffer` is valid for its length.
        let got = unsafe { libc::recv(socket.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len(), libc::MSG_TRUNC) };
        let Ok(got) = usize::try_from(got) else { return None };
        if got == 0 || got > buffer.len() {
            return None;
        }
        let datagram = buffer[..got].to_vec();
        let ended = diag_messages(&datagram)
            .is_none_or(|messages| messages.iter().any(|&(kind, ..)| matches!(i32::from(kind), libc::NLMSG_DONE | libc::NLMSG_ERROR)));
        datagrams.push(datagram);
        if ended {
            return Some(datagrams);
        }
    }
    None
}

/// The systemd service unit process `pid` runs in, from its control group
/// (`proc/<pid>/cgroup`: the unified `0::` line, or the `name=systemd`
/// hierarchy on cgroup v1). None for a process in a scope or a slice only
/// (a login session, an app launched from the desktop, a container) or
/// whose control group cannot be read.
fn service_unit(root: &FsRoot, pid: u32) -> Option<String> {
    let text = root.read(&format!("proc/{pid}/cgroup"))?;
    let path = text
        .lines()
        .find_map(|l| l.strip_prefix("0::"))
        .or_else(|| text.lines().find_map(|l| l.split_once(":name=systemd:").map(|(_, p)| p)))?;
    // The deepest unit wins: a scope below a service (an app the user's
    // service manager launched) is not that service. Folders that are no
    // unit (a service's delegated subgroups) are passed over.
    for part in path.rsplit('/') {
        if part.ends_with(".service") {
            return Some(part.to_string());
        }
        if part.ends_with(".scope") || part.ends_with(".slice") {
            return None;
        }
    }
    None
}

/// The inode → PID map of every socket held by a process whose open files
/// can be read; a socket shared by several processes goes to the lowest PID.
fn socket_owners(root: &FsRoot) -> Owners {
    let mut pids: Vec<u32> = root.list_dir("proc").iter().filter_map(|n| n.parse().ok()).collect();
    pids.sort_unstable();
    let mut owners = Owners::new();
    for pid in pids {
        let fd = format!("proc/{pid}/fd");
        for name in root.list_dir(&fd) {
            let Ok(target) = std::fs::read_link(root.path(&format!("{fd}/{name}"))) else { continue };
            if let Some(inode) = socket_inode(&target.to_string_lossy()) {
                owners.entry(inode).or_insert(pid);
            }
        }
    }
    owners
}

/// The inode of a descriptor link `socket:[12345]`; None for any other file.
fn socket_inode(link: &str) -> Option<u64> {
    link.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok()
}

/// One line of a socket table: `sl local rem st tx:rx tr:when retrnsmt uid
/// timeout inode ...`, and its inode. None for a malformed line or a TCP
/// state outside the inventory's.
fn parse_line(line: &str, proto: Proto, owners: &Owners) -> Option<(Row, u64)> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    let local = endpoint(fields.get(1)?)?;
    let remote = endpoint(fields.get(2)?)?;
    let st = u8::from_str_radix(fields.get(3)?, 16).ok()?;
    let inode: u64 = fields.get(9)?.parse().ok()?;
    table_row(proto, local, remote, st, inode, owners)
}

/// One socket as a row of its table, whichever form it was read from, and
/// its inode: owned through `owners`, a TCP socket with its state (its
/// remote end unless listening), a UDP socket with neither. None for a TCP
/// state outside the inventory's.
fn table_row(proto: Proto, local: SocketAddr, remote: SocketAddr, st: u8, inode: u64, owners: &Owners) -> Option<(Row, u64)> {
    let pid = owners.get(&inode).copied().filter(|_| inode != 0).unwrap_or(UNKNOWN_PID);
    let (remote, state) = match proto {
        Proto::Udp => (None, None),
        Proto::Tcp => {
            let state = tcp_state(st)?;
            ((state != TcpState::Listening).then_some(remote), Some(state))
        }
    };
    Some((Row { proto, local, remote, state, pid }, inode))
}

/// A kernel TCP state (`include/net/tcp_states.h`) as the inventory names it.
fn tcp_state(st: u8) -> Option<TcpState> {
    use TcpState::*;
    Some(match st {
        0x01 => Established,
        0x02 => SynSent,
        // 0x0C NEW_SYN_RECV: a request socket, before the handshake ends.
        0x03 | 0x0C => SynReceived,
        0x04 => FinWait1,
        0x05 => FinWait2,
        0x06 => TimeWait,
        0x07 => Closed,
        0x08 => CloseWait,
        0x09 => LastAck,
        0x0A => Listening,
        0x0B => Closing,
        _ => return None,
    })
}

/// An address `ADDR:PORT` of a socket table: the address as the kernel's
/// 32-bit words in this machine's byte order (one word for IPv4, four for
/// IPv6), the port as a number.
fn endpoint(text: &str) -> Option<SocketAddr> {
    let (addr, port) = text.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    if addr.len() != 8 && addr.len() != 32 {
        return None;
    }
    let mut bytes = Vec::with_capacity(16);
    for chunk in addr.as_bytes().chunks(8) {
        let word = u32::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
        bytes.extend_from_slice(&word.to_ne_bytes());
    }
    let ip = match bytes.len() {
        4 => IpAddr::V4(Ipv4Addr::from(<[u8; 4]>::try_from(bytes).ok()?)),
        16 => IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?)),
        _ => return None,
    };
    Some(SocketAddr::new(ip, port))
}

#[cfg(test)]
mod tests {
    use super::super::{Proto, Row, TcpState};
    use super::*;
    use std::path::PathBuf;

    const HEADER: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode";

    /// A fake root under the temp dir holding `proc/net` tables and
    /// `proc/<pid>/fd` socket links; removed when dropped.
    struct Fake(PathBuf);
    impl Fake {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("upcm-conn-linux-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("proc/net")).unwrap();
            let fake = Fake(dir);
            for t in ["tcp", "tcp6", "udp", "udp6"] {
                fake.table(t, &[]);
            }
            fake
        }
        fn root(&self) -> FsRoot {
            FsRoot::at(&self.0)
        }
        /// `proc/net/<file>`: the header and `lines` (local, remote, state, inode).
        fn table(&self, file: &str, lines: &[(&str, &str, &str, u64)]) {
            let mut text = format!("{HEADER}\n");
            for (i, (local, remote, st, inode)) in lines.iter().enumerate() {
                text.push_str(&format!(
                    "{i:4}: {local} {remote} {st} 00000000:00000000 00:00000000 00000000  1000        0 {inode} 1 0000000000000000 100 0 0 10 0\n"
                ));
            }
            std::fs::write(self.0.join("proc/net").join(file), text).unwrap();
        }
        /// `proc/net/unix`: the header and `lines` as the kernel prints them
        /// (raw bytes: a path need not be UTF-8).
        fn unix(&self, lines: &[&[u8]]) {
            let mut text = b"Num       RefCount Protocol Flags    Type St Inode Path\n".to_vec();
            for line in lines {
                text.extend_from_slice(line);
                text.push(b'\n');
            }
            std::fs::write(self.0.join("proc/net/unix"), text).unwrap();
        }
        /// Process `pid` holds socket `inode` on descriptor `fd`.
        fn socket(&self, pid: u32, fd: u32, inode: u64) {
            let dir = self.0.join(format!("proc/{pid}/fd"));
            std::fs::create_dir_all(&dir).unwrap();
            std::os::unix::fs::symlink(format!("socket:[{inode}]"), dir.join(fd.to_string())).unwrap();
        }
        /// Process `pid`'s control groups, `proc/<pid>/cgroup`.
        fn cgroup(&self, pid: u32, text: &str) {
            let dir = self.0.join(format!("proc/{pid}"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("cgroup"), text).unwrap();
        }
    }
    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_tcp4_listener_is_read_with_its_owning_process() {
        let fake = Fake::new("tcp4-listener");
        // 127.0.0.1:631 listening, as a little-endian kernel prints it.
        fake.table("tcp", &[("0100007F:0277", "00000000:0000", "0A", 4242)]);
        fake.socket(812, 7, 4242);
        let inv = read_at(&fake.root());
        assert_eq!(inv.status, super::super::Status::Full);
        assert_eq!(
            inv.rows,
            [Row { proto: Proto::Tcp, local: "127.0.0.1:631".parse().unwrap(), remote: None, state: Some(TcpState::Listening), pid: 812 }]
        );
    }

    #[test]
    fn unix_sockets_are_read_with_their_name_type_state_and_owner() {
        use super::super::{IpcKind, IpcName, IpcSocket, IpcState, Status};
        let fake = Fake::new("unix");
        fake.unix(&[
            b"0000000000000000: 00000002 00000000 00010000 0001 01 26357 /run/systemd/journal/stdout",
            b"0000000000000000: 00000002 00000000 00000000 0002 01 1001 @/tmp/.X11-unix/X0",
            b"0000000000000000: 00000003 00000000 00000000 0001 03 1002",
            b"0000000000000000: 00000002 00000000 00010000 0005 01 1003 /run/user/1000/my  socket",
            b"0000000000000000: 00000003 00000000 00000000 0001 02 1004 /tmp/\xff\xfe",
            b"0000000000000000: 00000003 00000000 00000000 0001 04 1005",
            b"0000000000000000: garbage",
        ]);
        fake.socket(1, 3, 26357);
        fake.socket(812, 9, 1002);
        let inv = read_at(&fake.root());
        assert_eq!(inv.status, Status::Full);
        let unix = |kind, state, name, pid| IpcSocket { kind, state, name, pid };
        assert_eq!(
            inv.ipc,
            [
                unix(IpcKind::Stream, IpcState::Listening, IpcName::Path(b"/run/systemd/journal/stdout".to_vec()), 1),
                unix(IpcKind::Datagram, IpcState::Unconnected, IpcName::Abstract(b"/tmp/.X11-unix/X0".to_vec()), UNKNOWN_PID),
                unix(IpcKind::Stream, IpcState::Connected, IpcName::Unnamed, 812),
                unix(IpcKind::SeqPacket, IpcState::Listening, IpcName::Path(b"/run/user/1000/my  socket".to_vec()), UNKNOWN_PID),
                unix(IpcKind::Stream, IpcState::Connecting, IpcName::Path(b"/tmp/\xff\xfe".to_vec()), UNKNOWN_PID),
                unix(IpcKind::Stream, IpcState::Disconnecting, IpcName::Unnamed, UNKNOWN_PID),
            ]
        );
        assert!(inv.rows.is_empty(), "local sockets are not network rows");
        assert_eq!(inv.unowned, 0, "the grant prompt counts network connections only");
    }

    #[test]
    fn unreadable_unix_sockets_leave_the_network_tables_and_a_partial_inventory() {
        use super::super::Status;
        let fake = Fake::new("unix-unreadable");
        fake.table("tcp", &[("0100007F:0277", "00000000:0000", "0A", 4242)]);
        std::fs::create_dir_all(fake.0.join("proc/net/unix")).unwrap(); // a read error that is not "missing"
        let inv = read_at(&fake.root());
        assert_eq!((inv.status, inv.rows.len(), inv.ipc.len()), (Status::Partial, 1, 0));
        // A kernel without Unix sockets has no file: nothing to read, not a failure.
        let fake = Fake::new("unix-missing");
        assert_eq!(read_at(&fake.root()).status, Status::Full);
    }

    #[test]
    fn granted_owners_fill_in_the_owners_of_other_users_unix_sockets() {
        let fake = Fake::new("unix-granted");
        fake.unix(&[b"0000000000000000: 00000002 00000000 00010000 0001 01 777 /run/dbus/system_bus_socket"]);
        let inv = read_with(&fake.root(), &Owners::from([(777, 640)]), &mut |_, _| None);
        assert_eq!(inv.ipc[0].pid, 640);
    }

    fn row(proto: Proto, local: &str, remote: Option<&str>, state: Option<TcpState>, pid: u32) -> Row {
        Row { proto, local: local.parse().unwrap(), remote: remote.map(|r| r.parse().unwrap()), state, pid }
    }

    #[test]
    fn every_table_is_read_in_order_with_each_owner() {
        let fake = Fake::new("all-tables");
        fake.table(
            "tcp",
            &[
                // 192.168.1.5:50123 -> 160.79.104.10:443 established
                ("0501A8C0:C3CB", "0A684FA0:01BB", "01", 100),
                // 10.0.0.2:51000 -> 10.0.0.3:22 time wait (no process holds it)
                ("0200000A:C738", "0300000A:0016", "06", 0),
            ],
        );
        // [::]:22 listening
        fake.table("tcp6", &[("00000000000000000000000000000000:0016", "00000000000000000000000000000000:0000", "0A", 200)]);
        // 0.0.0.0:5353, a datagram socket (state 07)
        fake.table("udp", &[("00000000:14E9", "00000000:0000", "07", 300)]);
        // [::1]:323
        fake.table("udp6", &[("00000000000000000000000001000000:0143", "00000000000000000000000000000000:0000", "07", 400)]);
        fake.socket(1500, 31, 100);
        fake.socket(1, 12, 200);
        fake.socket(640, 9, 300);
        fake.socket(641, 3, 400);
        let inv = read_at(&fake.root());
        assert_eq!(inv.status, super::super::Status::Full);
        assert_eq!(
            inv.rows,
            [
                row(Proto::Tcp, "192.168.1.5:50123", Some("160.79.104.10:443"), Some(TcpState::Established), 1500),
                row(Proto::Tcp, "10.0.0.2:51000", Some("10.0.0.3:22"), Some(TcpState::TimeWait), UNKNOWN_PID),
                row(Proto::Tcp, "[::]:22", None, Some(TcpState::Listening), 1),
                row(Proto::Udp, "0.0.0.0:5353", None, None, 640),
                row(Proto::Udp, "[::1]:323", None, None, 641),
            ]
        );
    }

    #[test]
    fn ipv6_rows_and_ipv4_mapped_addresses_keep_their_addresses() {
        let fake = Fake::new("ipv6");
        fake.table(
            "tcp6",
            &[
                // [2a00:1450:4002:41c::5e]:? as kernel words: 2a00:1450 -> 0x5014002A ...
                ("5014002A1C040240000000005E000000:D431", "5014002A1C040240000000005F000000:01BB", "01", 10),
                // [::ffff:192.168.1.5]:22 <- [::ffff:192.168.1.9]:51000, a dual-stack socket
                ("0000000000000000FFFF00000501A8C0:0016", "0000000000000000FFFF00000901A8C0:C738", "01", 11),
                // [fe80::1]:8080 listening
                ("000080FE000000000000000001000000:1F90", "00000000000000000000000000000000:0000", "0A", 12),
            ],
        );
        fake.socket(77, 4, 10);
        fake.socket(77, 5, 11);
        fake.socket(78, 4, 12);
        let rows = read_at(&fake.root()).rows;
        assert_eq!(
            rows,
            [
                row(Proto::Tcp, "[2a00:1450:4002:41c::5e]:54321", Some("[2a00:1450:4002:41c::5f]:443"), Some(TcpState::Established), 77),
                row(Proto::Tcp, "[::ffff:192.168.1.5]:22", Some("[::ffff:192.168.1.9]:51000"), Some(TcpState::Established), 77),
                row(Proto::Tcp, "[fe80::1]:8080", None, Some(TcpState::Listening), 78),
            ]
        );
        assert_eq!(super::super::protocol_text(&rows[1]), "TCP6");
        assert_eq!(super::super::endpoint_text(&rows[1].local), "[::ffff:192.168.1.5]:22");
        assert_eq!(super::super::exposure(&rows[1]), super::super::Exposure::LocalNetwork, "a mapped address is classified as IPv4");
    }

    #[test]
    fn listeners_are_grouped_by_exposure() {
        use crate::addons::connections::groups::arrange;
        use crate::addons::connections::SortColumn;
        use super::super::Exposure;
        let fake = Fake::new("groups");
        fake.table(
            "tcp",
            &[
                ("0100007F:0277", "00000000:0000", "0A", 1), // 127.0.0.1:631 local only
                ("0501A8C0:01BD", "00000000:0000", "0A", 2), // 192.168.1.5:445 LAN
                ("00000000:0016", "00000000:0000", "0A", 3), // 0.0.0.0:22 every interface
                ("0501A8C0:C3CB", "0A684FA0:01BB", "01", 4), // to the Internet
            ],
        );
        let rows = read_at(&fake.root()).rows;
        let groups = arrange(&rows, 0..rows.len(), SortColumn::Application, false, true, |r| r.pid.to_string());
        let shown: Vec<(Option<Exposure>, Vec<usize>)> = groups.into_iter().map(|g| (g.exposure, g.rows)).collect();
        assert_eq!(
            shown,
            [
                (Some(Exposure::AllInterfaces), vec![2]),
                (Some(Exposure::Internet), vec![3]),
                (Some(Exposure::LocalNetwork), vec![1]),
                (Some(Exposure::Loopback), vec![0]),
            ]
        );
    }

    #[test]
    fn a_socket_whose_process_cannot_be_read_has_no_owner() {
        let fake = Fake::new("no-owner");
        fake.table("tcp", &[("00000000:0016", "00000000:0000", "0A", 900)]);
        // Another user's process: its folder is there, its open files are not.
        std::fs::create_dir_all(fake.0.join("proc/1234")).unwrap();
        // A process holding other files only.
        fake.socket(55, 3, 901);
        std::fs::remove_file(fake.0.join("proc/55/fd/3")).unwrap();
        std::os::unix::fs::symlink("/dev/null", fake.0.join("proc/55/fd/3")).unwrap();
        let rows = read_at(&fake.root()).rows;
        assert_eq!(rows, [row(Proto::Tcp, "0.0.0.0:22", None, Some(TcpState::Listening), UNKNOWN_PID)]);
    }

    #[test]
    fn an_unreadable_table_leaves_the_others_and_makes_the_inventory_partial() {
        let fake = Fake::new("unreadable");
        fake.table("tcp", &[("00000000:0016", "00000000:0000", "0A", 5)]);
        // A table that is there but cannot be read as text.
        std::fs::remove_file(fake.0.join("proc/net/udp6")).unwrap();
        std::fs::create_dir(fake.0.join("proc/net/udp6")).unwrap();
        let inv = read_at(&fake.root());
        assert_eq!(inv.status, super::super::Status::Partial);
        assert_eq!(inv.rows, [row(Proto::Tcp, "0.0.0.0:22", None, Some(TcpState::Listening), UNKNOWN_PID)]);
    }

    #[test]
    fn a_missing_ipv4_table_makes_the_inventory_partial() {
        let fake = Fake::new("no-tcp4");
        fake.table("tcp6", &[("00000000000000000000000000000000:0016", "00000000000000000000000000000000:0000", "0A", 5)]);
        std::fs::remove_file(fake.0.join("proc/net/tcp")).unwrap();
        let inv = read_at(&fake.root());
        assert_eq!(inv.status, super::super::Status::Partial);
        assert_eq!(inv.rows, [row(Proto::Tcp, "[::]:22", None, Some(TcpState::Listening), UNKNOWN_PID)]);
    }

    #[test]
    fn without_ipv6_in_the_kernel_the_ipv6_tables_are_empty_not_failed() {
        let fake = Fake::new("no-ipv6");
        fake.table("tcp", &[("00000000:0016", "00000000:0000", "0A", 5)]);
        std::fs::remove_file(fake.0.join("proc/net/tcp6")).unwrap();
        std::fs::remove_file(fake.0.join("proc/net/udp6")).unwrap();
        let inv = read_at(&fake.root());
        assert_eq!(inv.status, super::super::Status::Full);
        assert_eq!(inv.rows, [row(Proto::Tcp, "0.0.0.0:22", None, Some(TcpState::Listening), UNKNOWN_PID)]);
    }

    #[test]
    fn connections_of_a_service_are_linked_to_its_systemd_unit() {
        let fake = Fake::new("units");
        fake.table(
            "tcp",
            &[
                ("00000000:0016", "00000000:0000", "0A", 1), // sshd listener
                ("0501A8C0:0016", "0901A8C0:C738", "01", 2), // an sshd session child, same unit
                ("0100007F:0277", "00000000:0000", "0A", 3), // a user service
                ("0100007F:1F90", "00000000:0000", "0A", 4), // a delegated subgroup of a service
            ],
        );
        fake.socket(700, 3, 1);
        fake.socket(701, 3, 2);
        fake.socket(2100, 5, 3);
        fake.socket(900, 4, 4);
        fake.cgroup(700, "0::/system.slice/sshd.service\n");
        fake.cgroup(701, "0::/system.slice/sshd.service\n");
        fake.cgroup(2100, "0::/user.slice/user-1000.slice/user@1000.service/app.slice/pipewire.service\n");
        fake.cgroup(900, "0::/system.slice/docker.service/payload\n");
        let inv = read_at(&fake.root());
        let unit = |pid: u32| inv.services.get(&pid).cloned();
        assert_eq!(unit(700), Some(vec!["sshd.service".to_string()]));
        assert_eq!(unit(701), Some(vec!["sshd.service".to_string()]));
        assert_eq!(unit(2100), Some(vec!["pipewire.service".to_string()]));
        assert_eq!(unit(900), Some(vec!["docker.service".to_string()]));
    }

    #[test]
    fn a_cgroup_v1_process_is_linked_through_the_systemd_hierarchy() {
        let fake = Fake::new("units-v1");
        fake.table("tcp", &[("00000000:0016", "00000000:0000", "0A", 1)]);
        fake.socket(700, 3, 1);
        fake.cgroup(700, "12:pids:/system.slice/sshd.service\n3:cpu,cpuacct:/\n1:name=systemd:/system.slice/sshd.service\n");
        assert_eq!(read_at(&fake.root()).services.get(&700), Some(&vec!["sshd.service".to_string()]));
    }

    #[test]
    fn processes_outside_a_service_unit_have_no_unit() {
        let fake = Fake::new("no-units");
        fake.table(
            "tcp",
            &[
                ("00000000:0016", "00000000:0000", "0A", 1),
                ("00000000:0017", "00000000:0000", "0A", 2),
                ("00000000:0018", "00000000:0000", "0A", 3),
                ("00000000:0019", "00000000:0000", "0A", 4),
                ("00000000:001A", "00000000:0000", "0A", 5),
            ],
        );
        for (pid, inode) in [(10, 1), (11, 2), (12, 3), (13, 4), (14, 5)] {
            fake.socket(pid, 3, inode);
        }
        // A login session, an app launched from the desktop, the user's own
        // service manager, a container scope; 14 has no readable cgroup.
        fake.cgroup(10, "0::/user.slice/user-1000.slice/session-2.scope\n");
        fake.cgroup(11, "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-org.mozilla.firefox-4242.scope\n");
        fake.cgroup(12, "0::/user.slice/user-1000.slice/user@1000.service/init.scope\n");
        fake.cgroup(13, "0::/machine.slice/libpod-0123abcd.scope/container\n");
        let inv = read_at(&fake.root());
        assert!(inv.services.is_empty(), "{:?}", inv.services);
    }

    #[test]
    fn no_table_under_the_root_makes_it_unavailable() {
        let inv = read_at(&FsRoot::at(std::env::temp_dir().join("upcm-conn-linux-nothing-here")));
        assert_eq!(inv.status, super::super::Status::Unavailable);
    }

    #[test]
    fn every_kernel_tcp_state_maps_onto_the_inventory_and_others_are_dropped() {
        let fake = Fake::new("states");
        let states = ["01", "02", "03", "04", "05", "06", "07", "08", "09", "0A", "0B", "0C", "0D"];
        let lines: Vec<(&str, &str, &str, u64)> = states.iter().map(|s| ("0100007F:1F90", "0100007F:C000", *s, 0)).collect();
        fake.table("tcp", &lines);
        let got: Vec<TcpState> = read_at(&fake.root()).rows.into_iter().filter_map(|r| r.state).collect();
        use TcpState::*;
        assert_eq!(
            got,
            [Established, SynSent, SynReceived, FinWait1, FinWait2, TimeWait, Closed, CloseWait, LastAck, Listening, Closing, SynReceived]
        );
    }

    /// A fake programs root holding pkexec and find where a system keeps them.
    fn programs(fake: &Fake, files: &[&str]) -> FsRoot {
        let dir = fake.0.join("programs");
        for f in files {
            let path = dir.join(f.trim_start_matches('/'));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        FsRoot::at(dir)
    }

    /// The one elevated read: pkexec by its full path, find by its full
    /// path, a fixed argv.
    const ELEVATED: [&str; 12] = [
        "/usr/bin/find", "/proc", "-mindepth", "3", "-maxdepth", "3", "-path", "/proc/[0-9]*/fd/*", "-lname", "socket:*", "-printf", "%h %l\\n",
    ];

    fn elevated_launch(runner: &crate::platform::RecordingRunner) -> Vec<(String, Vec<String>, bool)> {
        runner
            .launches()
            .into_iter()
            .map(|l| match l {
                crate::platform::Launch::Run { program, args, untranslated, .. } => (program, args, untranslated),
                other => panic!("only runs are expected: {other:?}"),
            })
            .collect()
    }

    #[test]
    fn without_permission_other_users_sockets_have_no_owner_and_are_counted() {
        let fake = Fake::new("unowned");
        fake.table(
            "tcp",
            &[
                ("00000000:0016", "00000000:0000", "0A", 900), // another user's listener
                ("0100007F:0277", "00000000:0000", "0A", 901), // the user's own
                ("0200000A:C738", "0300000A:0016", "06", 0),   // time wait: no process holds it
            ],
        );
        fake.socket(55, 3, 901);
        let inv = read_at(&fake.root());
        assert_eq!(inv.rows.iter().map(|r| r.pid).collect::<Vec<_>>(), [UNKNOWN_PID, 55, UNKNOWN_PID]);
        assert_eq!(inv.unowned, 1, "only a socket some process holds counts");
    }

    #[test]
    fn granting_permission_runs_one_fixed_find_through_pkexec_and_fills_the_owners() {
        use crate::platform::{AddonContext, When};
        let fake = Fake::new("granted");
        fake.table("tcp", &[("00000000:0016", "00000000:0000", "0A", 900), ("0100007F:0277", "00000000:0000", "0A", 901)]);
        fake.socket(55, 3, 901);
        let (ctx, runner) = AddonContext::recording();
        let ctx = ctx.with_programs(programs(&fake, &["/usr/bin/pkexec", "/usr/bin/find"]));
        // What find prints as root: every socket link, lines that are not
        // one (an error, a forged name) ignored.
        runner.prepare(
            When::Arg("/usr/bin/find".into()),
            1,
            "/proc/700/fd socket:[900]\n/proc/1/fd socket:[900]\n/proc/55/fd socket:[901]\nfind: '/proc/4242/fd': No such file or directory\n/proc/x/fd socket:[5]\n/proc/9/fd socket:[12]x\n",
        );
        let owners = read_owners_elevated(&ctx).unwrap();
        assert_eq!(elevated_launch(&runner), [("/usr/bin/pkexec".to_string(), ELEVATED.map(String::from).to_vec(), true)]);
        assert_eq!(owners, Owners::from([(900, 1), (901, 55)]));
        let inv = read_with(&fake.root(), &owners, &mut |_, _| None);
        assert_eq!(inv.rows.iter().map(|r| r.pid).collect::<Vec<_>>(), [1, 55]);
        assert_eq!(inv.unowned, 0);
    }

    #[test]
    fn a_dismissed_or_refused_prompt_reads_nothing_and_says_why() {
        use crate::platform::{AddonContext, When};
        let fake = Fake::new("refused");
        const NO_AGENT: &str = "Error executing command as another user: No authentication agent found.\n";
        for (code, said, why) in [
            (126, "/proc/1/fd socket:[900]\n", "the password prompt was closed"),
            (127, "/proc/1/fd socket:[900]\n", "permission was not granted"),
            (127, NO_AGENT, "no authentication agent could ask for the password"),
            (2, "/proc/1/fd socket:[900]\n", "find ended with code 2"),
        ] {
            let (ctx, runner) = AddonContext::recording();
            let ctx = ctx.with_programs(programs(&fake, &["/usr/bin/pkexec", "/usr/bin/find"]));
            runner.prepare(When::Arg("/usr/bin/find".into()), code, said);
            assert_eq!(read_owners_elevated(&ctx), Err(why.to_string()), "exit {code}");
        }
    }

    #[test]
    fn without_pkexec_or_find_nothing_is_launched() {
        use crate::platform::AddonContext;
        let (no_pkexec, no_find) = (Fake::new("no-pkexec"), Fake::new("no-find"));
        let (ctx, runner) = AddonContext::recording();
        let without_pkexec = ctx.clone().with_programs(programs(&no_pkexec, &["/usr/bin/find"]));
        assert_eq!(read_owners_elevated(&without_pkexec), Err("pkexec is not installed (it comes with polkit)".to_string()));
        let without_find = ctx.with_programs(programs(&no_find, &["/usr/bin/pkexec"]));
        assert_eq!(
            read_owners_elevated(&without_find),
            Err("find was not found in /usr/bin, /usr/sbin, /bin, /sbin, /run/current-system/sw/bin".to_string())
        );
        assert!(runner.launches().is_empty());
    }

    #[test]
    fn granted_owners_are_found_through_nixos_wrappers_too() {
        use crate::platform::{AddonContext, When};
        let fake = Fake::new("nixos");
        let (ctx, runner) = AddonContext::recording();
        let ctx = ctx.with_programs(programs(&fake, &["/run/wrappers/bin/pkexec", "/run/current-system/sw/bin/find"]));
        runner.prepare(When::Nth(0), 0, "/proc/3/fd socket:[7]\n");
        assert_eq!(read_owners_elevated(&ctx), Ok(Owners::from([(7, 3)])));
        let (program, args, _) = &elevated_launch(&runner)[0];
        assert_eq!((program.as_str(), args[0].as_str()), ("/run/wrappers/bin/pkexec", "/run/current-system/sw/bin/find"));
    }

    /// A netlink message: its header (length, type, flags, sequence, port)
    /// and `payload`, padded to four bytes.
    fn nlmsg(kind: u16, payload: &[u8]) -> Vec<u8> {
        let mut m = Vec::new();
        m.extend_from_slice(&(16 + payload.len() as u32).to_ne_bytes());
        m.extend_from_slice(&kind.to_ne_bytes());
        m.extend_from_slice(&2u16.to_ne_bytes()); // NLM_F_MULTI
        m.extend_from_slice(&7u32.to_ne_bytes());
        m.extend_from_slice(&0u32.to_ne_bytes());
        m.extend_from_slice(payload);
        while m.len() % 4 != 0 {
            m.push(0);
        }
        m
    }

    /// One socket as the socket-diagnostics interface describes it
    /// (`struct inet_diag_msg`, 72 bytes): ports and addresses in network
    /// order, the inode in this machine's.
    fn diag_socket(state: u8, local: &str, remote: &str, inode: u32) -> Vec<u8> {
        let (local, remote): (SocketAddr, SocketAddr) = (local.parse().unwrap(), remote.parse().unwrap());
        let octets = |a: &SocketAddr| match a.ip() {
            IpAddr::V4(ip) => {
                let mut b = [0u8; 16];
                b[..4].copy_from_slice(&ip.octets());
                b
            }
            IpAddr::V6(ip) => ip.octets(),
        };
        let family = if local.is_ipv4() { 2u8 } else { 10 };
        let mut m = vec![family, state, 0, 0];
        m.extend_from_slice(&local.port().to_be_bytes());
        m.extend_from_slice(&remote.port().to_be_bytes());
        m.extend_from_slice(&octets(&local));
        m.extend_from_slice(&octets(&remote));
        m.extend_from_slice(&[0; 12]); // interface, cookie
        m.extend_from_slice(&[0; 16]); // expires, rqueue, wqueue, uid
        m.extend_from_slice(&inode.to_ne_bytes());
        nlmsg(20, &m)
    }

    /// The end of a dump.
    fn done() -> Vec<u8> {
        nlmsg(3, &0i32.to_ne_bytes())
    }

    /// The same sockets in both forms: text tables under `fake`, and the
    /// socket-diagnostics replies, one list of datagrams per table.
    fn same_sockets(fake: &Fake) -> [Vec<Vec<u8>>; 4] {
        fake.table("tcp", &[("0501A8C0:C3CB", "0A684FA0:01BB", "01", 100), ("0200000A:C738", "0300000A:0016", "06", 0), ("0100007F:1F90", "0100007F:C000", "0D", 7)]);
        fake.table("tcp6", &[("0000000000000000FFFF00000501A8C0:0016", "0000000000000000FFFF00000901A8C0:C738", "01", 200)]);
        fake.table("udp", &[("00000000:14E9", "00000000:0000", "07", 300)]);
        fake.table(
            "udp6",
            &[
                ("00000000000000000000000001000000:0143", "00000000000000000000000000000000:0000", "07", 400),
                ("000080FE000000000000000001000000:1F90", "00000000000000000000000000000000:0000", "07", 401),
            ],
        );
        fake.socket(1500, 31, 100);
        fake.socket(1, 12, 200);
        fake.socket(640, 9, 300);
        fake.socket(641, 4, 401);
        fake.cgroup(1500, "0::/system.slice/sshd.service\n");
        [
            // Two datagrams, with a message the reader does not know between
            // and a TCP state outside the inventory's (0x0D, dropped).
            vec![
                [diag_socket(1, "192.168.1.5:50123", "160.79.104.10:443", 100), nlmsg(99, &[1, 2, 3])].concat(),
                [diag_socket(6, "10.0.0.2:51000", "10.0.0.3:22", 0), diag_socket(0x0D, "127.0.0.1:8080", "127.0.0.1:49152", 7), done()].concat(),
            ],
            vec![[diag_socket(1, "[::ffff:192.168.1.5]:22", "[::ffff:192.168.1.9]:51000", 200), done()].concat()],
            vec![[diag_socket(7, "0.0.0.0:5353", "0.0.0.0:0", 300), done()].concat()],
            vec![[diag_socket(7, "[::1]:323", "[::]:0", 400), diag_socket(7, "[fe80::1]:8080", "[::]:0", 401), done()].concat()],
        ]
    }

    /// The table a socket-diagnostics request is for, by (family, protocol).
    fn table_of(family: u8, protocol: u8) -> usize {
        match (family, protocol) {
            (2, 6) => 0,
            (10, 6) => 1,
            (2, 17) => 2,
            (10, 17) => 3,
            other => panic!("no such table: {other:?}"),
        }
    }

    /// Empties the text tables, so rows can only come from the interface.
    fn empty_tables(fake: &Fake) {
        for t in ["tcp", "tcp6", "udp", "udp6"] {
            fake.table(t, &[]);
        }
    }

    #[test]
    fn the_socket_diagnostics_interface_reads_the_same_rows_as_the_text_tables() {
        let fake = Fake::new("diag-same");
        let replies = same_sockets(&fake);
        let from_text = read_at(&fake.root());
        assert_eq!(from_text.rows.len(), 6, "the fixture's text rows: {:?}", from_text.rows);
        empty_tables(&fake);
        let mut asked = Vec::new();
        let from_diag = read_with(&fake.root(), &Owners::new(), &mut |family, protocol| {
            asked.push((family, protocol));
            Some(replies[table_of(family, protocol)].clone())
        });
        assert_eq!(asked, [(2, 6), (10, 6), (2, 17), (10, 17)]);
        assert_eq!(from_diag.rows, from_text.rows);
        assert_eq!(
            (from_diag.status, from_diag.unowned, &from_diag.services),
            (from_text.status, from_text.unowned, &from_text.services)
        );
    }

    #[test]
    fn a_missing_refused_or_broken_interface_falls_back_to_the_text_tables() {
        let fake = Fake::new("diag-fallback");
        let replies = same_sockets(&fake);
        let from_text = read_at(&fake.root());
        // ENOENT, then the request it answers.
        let error = nlmsg(2, &[(-2i32).to_ne_bytes().as_slice(), &[0; 16]].concat());
        let mut short_length = done();
        short_length[..4].copy_from_slice(&8u32.to_ne_bytes());
        let mut long_length = done();
        long_length[..4].copy_from_slice(&200u32.to_ne_bytes());
        // A dump the kernel says was interrupted (NLM_F_DUMP_INTR): sockets
        // changed while it ran, so it may miss some.
        let mut interrupted = [diag_socket(7, "0.0.0.0:5353", "0.0.0.0:0", 300), done()].concat();
        interrupted[6..8].copy_from_slice(&0x12u16.to_ne_bytes());
        let broken: [(&str, Option<Vec<Vec<u8>>>); 9] = [
            ("an interrupted dump", Some(vec![interrupted])),
            ("socket not opened", None),
            ("no datagram", Some(vec![])),
            ("an error answer", Some(vec![error])),
            ("no end of the dump", Some(vec![diag_socket(7, "0.0.0.0:5353", "0.0.0.0:0", 300)])),
            ("a header cut short", Some(vec![done()[..10].to_vec()])),
            ("a length shorter than its header", Some(vec![short_length])),
            ("a length past the datagram", Some(vec![long_length])),
            ("a socket cut short", Some(vec![[nlmsg(20, &[2, 7, 0, 0]), done()].concat()])),
        ];
        for (why, reply) in broken {
            let inv = read_with(&fake.root(), &Owners::new(), &mut |_, _| reply.clone());
            assert_eq!((inv.status, &inv.rows, inv.unowned), (from_text.status, &from_text.rows, from_text.unowned), "{why}");
        }
        // One table refused: only that one is read as text (here empty).
        empty_tables(&fake);
        let inv = read_with(&fake.root(), &Owners::new(), &mut |family, protocol| {
            let table = table_of(family, protocol);
            (table != 2).then(|| replies[table].clone())
        });
        assert_eq!(inv.status, super::super::Status::Full);
        let without_udp4: Vec<Row> = from_text.rows.iter().filter(|r| r.local.port() != 5353).cloned().collect();
        assert_eq!(inv.rows, without_udp4);
    }

    /// Makes the text tables `files` FIFOs nothing writes to: reading one
    /// waits for ever, so a read that finishes did not touch them.
    fn unreadable(fake: &Fake, files: &[&str]) {
        for f in files {
            let path = fake.0.join("proc/net").join(f);
            std::fs::remove_file(&path).unwrap();
            let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
            // SAFETY: `c` is a valid path string.
            assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        }
    }

    /// `read_with` on another thread; None when it did not finish in time
    /// (it read a table it should not have).
    fn read_within(fake: &Fake, answer: impl Fn(usize) -> bool + Send + 'static, replies: [Vec<Vec<u8>>; 4]) -> Option<Inventory> {
        let root = fake.root();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let inv = read_with(&root, &Owners::new(), &mut |family, protocol| {
                let table = table_of(family, protocol);
                answer(table).then(|| replies[table].clone())
            });
            let _ = tx.send(inv);
        });
        rx.recv_timeout(std::time::Duration::from_secs(5)).ok()
    }

    #[test]
    fn tables_the_interface_answers_are_not_read_as_text() {
        let fake = Fake::new("diag-no-text");
        let replies = same_sockets(&fake);
        let from_text = read_at(&fake.root());
        unreadable(&fake, &["tcp", "tcp6", "udp", "udp6"]);
        let inv = read_within(&fake, |_| true, replies).expect("no text table is read");
        assert_eq!((inv.status, &inv.rows, inv.unowned), (from_text.status, &from_text.rows, from_text.unowned));
    }

    #[test]
    fn only_the_tables_the_interface_does_not_answer_are_read_as_text() {
        let fake = Fake::new("diag-tcp-only");
        let replies = same_sockets(&fake);
        let from_text = read_at(&fake.root());
        unreadable(&fake, &["tcp"]);
        let inv = read_within(&fake, |table| table == 0, replies).expect("the TCP4 text table is not read");
        assert_eq!((inv.status, &inv.rows, inv.unowned), (from_text.status, &from_text.rows, from_text.unowned));
    }

    #[test]
    fn without_ipv6_an_ipv4_table_the_interface_answered_still_makes_ipv6_empty() {
        let fake = Fake::new("diag-no-ipv6");
        let replies = same_sockets(&fake);
        unreadable(&fake, &["tcp", "udp"]);
        std::fs::remove_file(fake.0.join("proc/net/tcp6")).unwrap();
        std::fs::remove_file(fake.0.join("proc/net/udp6")).unwrap();
        // The kernel has no IPv6: the interface answers the IPv4 tables only.
        let inv = read_within(&fake, |table| table % 2 == 0, replies).expect("the IPv4 text tables are not read");
        assert_eq!(inv.status, super::super::Status::Full);
        assert_eq!(inv.rows.len(), 3, "TCP4 and UDP4 rows: {:?}", inv.rows);
    }

    #[test]
    fn any_cut_of_a_reply_reads_without_panicking_and_falls_back() {
        let fake = Fake::new("diag-cuts");
        let replies = same_sockets(&fake);
        let from_text = read_at(&fake.root());
        let whole = replies[0].concat();
        for cut in 0..=whole.len() {
            let inv = read_with(&fake.root(), &Owners::new(), &mut |family, protocol| {
                let table = table_of(family, protocol);
                Some(if table == 0 { vec![whole[..cut].to_vec()] } else { replies[table].clone() })
            });
            assert_eq!(inv.rows, from_text.rows, "cut at {cut}");
        }
    }

    #[test]
    fn the_request_asks_for_every_socket_of_one_table() {
        let req = diag_request(10, 17);
        assert_eq!(req.len(), 72);
        assert_eq!(u32::from_ne_bytes(req[0..4].try_into().unwrap()), 72, "length");
        assert_eq!(u16::from_ne_bytes(req[4..6].try_into().unwrap()), 20, "SOCK_DIAG_BY_FAMILY");
        assert_eq!(u16::from_ne_bytes(req[6..8].try_into().unwrap()), 0x301, "NLM_F_REQUEST | NLM_F_DUMP");
        assert_eq!(&req[16..20], &[10, 17, 0, 0], "family, protocol");
        assert_eq!(&req[20..24], &[0xFF; 4], "every state");
        assert!(req[24..].iter().all(|&b| b == 0), "no socket filter");
    }

    /// On this PC: the interface and the text tables list about as many
    /// sockets (sockets open and close between the two reads).
    #[test]
    #[ignore = "reads this PC's sockets twice; run by hand"]
    fn on_this_pc_the_interface_reads_about_the_rows_of_the_text_tables() {
        let root = FsRoot::system();
        let text = read_at(&root);
        let mut answered = 0;
        let diag = read_with(&root, &Owners::new(), &mut |family, protocol| {
            let reply = ask_sock_diag(family, protocol);
            answered += usize::from(reply.is_some());
            reply
        });
        eprintln!("interface answered {answered} of 4 tables; rows: interface {}, text {}", diag.rows.len(), text.rows.len());
        assert_eq!(answered, 4, "the interface answers every table on this kernel");
        assert!(diag.rows.len().abs_diff(text.rows.len()) <= 5, "interface {} vs text {}", diag.rows.len(), text.rows.len());
    }

    #[test]
    fn lists_this_pc() {
        // The live system: whatever is there reads without failing every table.
        let inv = read();
        assert_ne!(inv.status, super::super::Status::Unavailable);
    }
}
