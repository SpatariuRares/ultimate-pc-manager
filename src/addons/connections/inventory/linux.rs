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
use crate::action_elevation::{split_words, PkexecRefusal};
use crate::addons::package_manager::readiness::{run_reading, Locale};
use crate::fs_root::FsRoot;
use crate::platform::uninstaller::root_command;
use crate::platform::{AddonContext, Ran};

/// The Local IPC scope is filled: the Unix-domain sockets are read.
pub const LOCAL_IPC_GAP: Option<super::IpcGap> = None;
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
    // No environment is passed on: find shows no window.
    let mut argv = root_command(ctx, "find", &|_| None).map_err(|why| why.to_string())?;
    argv.extend(split_words(FIND_ARGS)?);
    let args: Vec<&str> = argv[1..].iter().map(String::as_str).collect();
    let (ran, said) = run_reading(ctx, &argv[0], &args, &std::sync::atomic::AtomicBool::new(false), Locale::Fixed);
    match ran {
        // find ends with 1 when a process ended while it was read: what it
        // printed still holds.
        Ran::Exited(0 | 1) => Ok(said.lines().filter_map(owner_line).collect()),
        // pkexec's own codes: the prompt was dismissed; no authentication
        // agent could ask, or permission was not granted.
        Ran::Exited(code) => Err(PkexecRefusal::of(code, &said).map_or_else(|| format!("find ended with code {code}"), |refusal| refusal.words().to_string())),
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
mod tests;
