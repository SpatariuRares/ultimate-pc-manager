//! The connection inventory: the four IP Helper tables (TCP and UDP, IPv4
//! and IPv6, each with the owning PID) read into one list of rows, and the
//! pure rules over a row (exposure, protocol, state, endpoint and Remote /
//! service texts, the well-known port names). [`read`] also reads which
//! services each process runs. No UI here; the add-on's worker calls it.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};

use super::groups::Key;
use crate::i18n::{t as tr, tn};

/// The transport of a row.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Proto {
    Tcp,
    Udp,
}

/// A TCP state as Windows reports it (MIB_TCP_STATE 1..=12).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum TcpState {
    Closed,
    Listening,
    SynSent,
    SynReceived,
    Established,
    FinWait1,
    FinWait2,
    CloseWait,
    Closing,
    LastAck,
    TimeWait,
    #[cfg_attr(not(windows), allow(dead_code))] // only Windows' IP Helper reports it
    DeleteTcb,
}

/// How far a socket reaches.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Exposure {
    Internet,
    AllInterfaces,
    LocalNetwork,
    Loopback,
    Unspecified,
}

/// One socket of the inventory.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Row {
    pub proto: Proto,
    pub local: SocketAddr,
    /// The other end of a TCP connection; None for UDP and listeners.
    pub remote: Option<SocketAddr>,
    /// The TCP state; None for UDP (a datagram socket).
    pub state: Option<TcpState>,
    pub pid: u32,
}

/// The System Idle Process: Windows itself (Time wait rows are often its).
pub const SYSTEM_IDLE_PID: u32 = 0;
/// System: Windows itself (the kernel's sockets, e.g. SMB on 445).
pub const SYSTEM_PID: u32 = 4;
/// A socket whose owning process the system does not tell (macOS netstat
/// rows without a process, a Linux socket no readable process holds);
/// shown with the owner unknown.
pub const UNKNOWN_PID: u32 = u32::MAX;

impl Row {
    /// A TCP socket listening for connections.
    pub fn is_tcp_listener(&self) -> bool {
        self.proto == Proto::Tcp && self.state == Some(TcpState::Listening)
    }

    /// A TCP listener on all interfaces (`0.0.0.0` or `[::]`): what could
    /// be reachable from outside. UDP wildcards do not count.
    pub fn is_public_listener(&self) -> bool {
        self.is_tcp_listener() && classify(self.local.ip(), true) == Exposure::AllInterfaces
    }
}

/// Whether the inventory holds everything Windows reported.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    /// All four tables read, within the row limit.
    Full,
    /// A table failed, or the rows were cut at [`ROW_LIMIT`].
    Partial,
    /// No table could be read.
    Unavailable,
}

/// The most rows an inventory keeps.
pub const ROW_LIMIT: usize = 20_000;

/// One reading of the four tables.
#[derive(Clone, Debug)]
pub struct Inventory {
    /// At most [`ROW_LIMIT`] rows: TCP4, TCP6, UDP4, UDP6 in that order.
    pub rows: Vec<Row>,
    pub status: Status,
    /// The rows Windows reported, before the limit cut them.
    pub total: usize,
    /// When it was read.
    pub at: Instant,
    /// How old each socket was at `at`, by the creation time Windows
    /// reports (not every socket has one).
    pub ages: HashMap<Key, Duration>,
    /// The running services of each process, by PID (what a svchost runs).
    pub services: HashMap<u32, Vec<String>>,
    /// The sockets a process holds whose owner could not be read without
    /// administrator permission (another user's process, on Linux): the
    /// page offers to read them. Always 0 where every owner is read.
    pub unowned: usize,
    /// The local inter-process sockets (Unix-domain, on Linux), at most
    /// [`ROW_LIMIT`]; empty where the system does not read them
    /// ([`LOCAL_IPC_GAP`]).
    pub ipc: Vec<IpcSocket>,
}

/// The type of a local inter-process socket.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // only Linux reads local sockets
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum IpcKind {
    Stream,
    Datagram,
    SeqPacket,
}

/// The state of a local inter-process socket.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // only Linux reads local sockets
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum IpcState {
    Listening,
    Unconnected,
    Connecting,
    Connected,
    Disconnecting,
}

/// Where a local inter-process socket is bound: a file path, an abstract
/// name (no file; shown with a leading `@`), or nothing. The bytes are the
/// kernel's, untrusted: [`ipc_name_text`] makes them safe to show.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // only Linux reads local sockets
#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub enum IpcName {
    Path(Vec<u8>),
    Abstract(Vec<u8>),
    Unnamed,
}

/// One local inter-process socket of the inventory.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct IpcSocket {
    pub kind: IpcKind,
    pub state: IpcState,
    pub name: IpcName,
    /// The owning process; [`UNKNOWN_PID`] when no readable process holds it.
    pub pid: u32,
}

impl IpcKind {
    /// The shown name.
    pub fn label(self) -> &'static str {
        match self {
            IpcKind::Stream => tr("connections.ipc.stream"),
            IpcKind::Datagram => tr("connections.ipc.datagram"),
            IpcKind::SeqPacket => tr("connections.ipc.seqPacket"),
        }
    }
}

impl IpcState {
    /// The shown name (Listening is a TCP listener's word too).
    pub fn label(self) -> &'static str {
        match self {
            IpcState::Listening => tr("connections.states.listening"),
            IpcState::Unconnected => tr("connections.states.unconnected"),
            IpcState::Connecting => tr("connections.states.connecting"),
            IpcState::Connected => tr("connections.states.connected"),
            IpcState::Disconnecting => tr("connections.states.disconnecting"),
        }
    }
}

/// The most characters of a socket name shown; a longer one ends in "…".
pub const IPC_NAME_LIMIT: usize = 120;

/// The shown text of a socket name: a path as it is, an abstract name
/// after `@`, "(unnamed)" for none. Bytes that are not UTF-8 show as
/// `\xNN` and control characters escaped (`\n`, `\u{1b}`), so no name can
/// break or fake a line; cut at [`IPC_NAME_LIMIT`] characters.
pub fn ipc_name_text(name: &IpcName) -> String {
    let (prefix, bytes) = match name {
        IpcName::Path(b) => ("", b),
        IpcName::Abstract(b) => ("@", b),
        IpcName::Unnamed => return tr("connections.ipc.unnamed").into(),
    };
    let mut text = String::from(prefix);
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            if c.is_control() {
                text.extend(c.escape_debug());
            } else {
                text.push(c);
            }
        }
        for b in chunk.invalid() {
            text.push_str(&format!("\\x{b:02x}"));
        }
    }
    match text.char_indices().nth(IPC_NAME_LIMIT) {
        Some((end, _)) => format!("{}\u{2026}", &text[..end]),
        None => text,
    }
}

/// How old a socket created at `created` (a FILETIME) is at `now`; None
/// when Windows gives no creation time (0).
#[cfg(any(windows, test))]
pub fn socket_age(created: i64, now: i64) -> Option<Duration> {
    if created <= 0 {
        return None;
    }
    let steps = now.saturating_sub(created).max(0) as u64;
    Some(Duration::from_nanos(steps.saturating_mul(100)))
}

/// A table that could not be read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TableError;

/// The exposure of an address: `wildcard` says whether 0.0.0.0 / :: means
/// "every interface" (a listener's or UDP socket's local end) or "no data"
/// (a connection's remote end).
pub fn classify(ip: IpAddr, wildcard: bool) -> Exposure {
    match ip {
        IpAddr::V4(a) => classify_v4(a, wildcard),
        IpAddr::V6(a) => match a.to_ipv4_mapped() {
            Some(v4) => classify_v4(v4, wildcard),
            None => classify_v6(a, wildcard),
        },
    }
}

fn classify_v4(a: Ipv4Addr, wildcard: bool) -> Exposure {
    let [b0, b1, ..] = a.octets();
    if a.is_unspecified() {
        if wildcard {
            Exposure::AllInterfaces
        } else {
            Exposure::Unspecified
        }
    } else if b0 == 127 {
        Exposure::Loopback
    } else if b0 == 10 || (b0 == 172 && (16..=31).contains(&b1)) || (b0 == 192 && b1 == 168) || (b0 == 169 && b1 == 254) {
        Exposure::LocalNetwork
    } else {
        Exposure::Internet
    }
}

fn classify_v6(a: Ipv6Addr, wildcard: bool) -> Exposure {
    let first = a.segments()[0];
    if a.is_unspecified() {
        if wildcard {
            Exposure::AllInterfaces
        } else {
            Exposure::Unspecified
        }
    } else if a.is_loopback() {
        Exposure::Loopback
    } else if first & 0xffc0 == 0xfe80 || first & 0xfe00 == 0xfc00 {
        // fe80::/10 link-local, fc00::/7 unique local
        Exposure::LocalNetwork
    } else {
        Exposure::Internet
    }
}

/// The exposure of a row: a connection by its remote end, a listener or
/// UDP socket by its local end.
pub fn exposure(row: &Row) -> Exposure {
    match row.proto {
        Proto::Udp => classify(row.local.ip(), true),
        Proto::Tcp if row.is_tcp_listener() => classify(row.local.ip(), true),
        Proto::Tcp => match row.remote {
            Some(r) => classify(r.ip(), false),
            None => Exposure::Unspecified,
        },
    }
}

impl TcpState {
    /// The state of a MIB_TCP_STATE value; None for anything else (e.g.
    /// Bound), which the inventory leaves out.
    #[cfg(any(windows, test))]
    pub fn from_mib(n: u32) -> Option<TcpState> {
        use TcpState::*;
        Some(match n {
            1 => Closed,
            2 => Listening,
            3 => SynSent,
            4 => SynReceived,
            5 => Established,
            6 => FinWait1,
            7 => FinWait2,
            8 => CloseWait,
            9 => Closing,
            10 => LastAck,
            11 => TimeWait,
            12 => DeleteTcb,
            _ => return None,
        })
    }

    /// The state as Windows names it.
    pub fn label(self) -> &'static str {
        use TcpState::*;
        tr(match self {
            Closed => "connections.states.closed",
            Listening => "connections.states.listening",
            SynSent => "connections.states.synSent",
            SynReceived => "connections.states.synReceived",
            Established => "connections.states.established",
            FinWait1 => "connections.states.finWait1",
            FinWait2 => "connections.states.finWait2",
            CloseWait => "connections.states.closeWait",
            Closing => "connections.states.closing",
            LastAck => "connections.states.lastAck",
            TimeWait => "connections.states.timeWait",
            DeleteTcb => "connections.states.deleteTcb",
        })
    }
}

impl Exposure {
    /// The catalog key of its shown name.
    pub const fn key(self) -> &'static str {
        match self {
            Exposure::Internet => "connections.exposure.internet",
            Exposure::AllInterfaces => "connections.exposure.allInterfaces",
            Exposure::LocalNetwork => "connections.exposure.localNetwork",
            Exposure::Loopback => "connections.exposure.loopback",
            Exposure::Unspecified => "connections.exposure.unspecified",
        }
    }

    /// The shown name.
    pub fn label(self) -> &'static str {
        tr(self.key())
    }

    /// The catalog key of the explanation of the exposure.
    pub const fn note_key(self) -> &'static str {
        match self {
            Exposure::AllInterfaces => "connections.exposure.notes.allInterfaces",
            Exposure::Loopback => "connections.exposure.notes.loopback",
            Exposure::LocalNetwork => "connections.exposure.notes.localNetwork",
            Exposure::Internet => "connections.exposure.notes.internet",
            Exposure::Unspecified => "connections.exposure.notes.unspecified",
        }
    }

    /// The explanation of the exposure (the side panel's note).
    pub fn note(self) -> &'static str {
        tr(self.note_key())
    }
}

/// "TCP4", "TCP6", "UDP4" or "UDP6".
pub fn protocol_text(row: &Row) -> &'static str {
    match (row.proto, row.local.is_ipv6()) {
        (Proto::Tcp, false) => "TCP4",
        (Proto::Tcp, true) => "TCP6",
        (Proto::Udp, false) => "UDP4",
        (Proto::Udp, true) => "UDP6",
    }
}

/// The TCP state, or "Datagram" for UDP.
pub fn state_text(row: &Row) -> &'static str {
    match (row.proto, row.state) {
        (Proto::Tcp, Some(s)) => s.label(),
        _ => tr("connections.states.datagram"),
    }
}

/// An address and port, IPv6 in brackets.
pub fn endpoint_text(addr: &SocketAddr) -> String {
    match addr {
        SocketAddr::V4(a) => format!("{}:{}", a.ip(), a.port()),
        SocketAddr::V6(a) => format!("[{}]:{}", a.ip(), a.port()),
    }
}

/// The remote end, or a dash when there is none (UDP, listeners).
pub fn remote_text(row: &Row) -> String {
    row.remote.as_ref().map_or_else(|| "\u{2014}".to_string(), endpoint_text)
}

/// The well-known service of a port (our own table of common ports).
pub fn service_name(port: u16) -> Option<&'static str> {
    Some(match port {
        20 | 21 => "FTP",
        22 => "SSH",
        23 => "Telnet",
        25 | 587 => "SMTP",
        53 => "DNS",
        67 | 68 => "DHCP",
        80 => "HTTP",
        110 => "POP3",
        123 => "NTP",
        135 => "RPC",
        137..=139 => "NetBIOS",
        143 => "IMAP",
        389 => "LDAP",
        443 => "HTTPS",
        445 => "SMB",
        465 => "SMTPS",
        500 | 4500 => "IPsec",
        631 => "IPP",
        636 => "LDAPS",
        993 => "IMAPS",
        995 => "POP3S",
        1433 => "SQL Server",
        1900 => "SSDP",
        2179 => "Hyper-V",
        3306 => "MySQL",
        3389 => "RDP",
        3702 => "WS-Discovery",
        5353 => "mDNS",
        5355 => "LLMNR",
        5432 => "PostgreSQL",
        5985 | 5986 => "WinRM",
        7680 => "Delivery Optimization",
        8080 => "HTTP alternate",
        _ => return None,
    })
}

/// The "Remote / service" column: "address:port · service" for a
/// connection (the remote port's service, else the local one's), "port ·
/// service" (or the port alone) for a listener, a dash for UDP.
pub fn remote_service_text(row: &Row) -> String {
    let with = |text: String, service: Option<&str>| match service {
        Some(s) => format!("{text} \u{b7} {s}"),
        None => text,
    };
    match (row.proto, row.remote, row.state) {
        (Proto::Tcp, Some(remote), _) => {
            with(endpoint_text(&remote), service_name(remote.port()).or_else(|| service_name(row.local.port())))
        }
        (Proto::Tcp, None, Some(TcpState::Listening)) => with(row.local.port().to_string(), service_name(row.local.port())),
        _ => remote_text(row),
    }
}

/// The four tables (TCP4, TCP6, UDP4, UDP6) made into an inventory.
pub fn assemble(tables: [Result<Vec<Row>, TableError>; 4]) -> Inventory {
    let failed = tables.iter().filter(|t| t.is_err()).count();
    let mut rows: Vec<Row> = tables.into_iter().flatten().flatten().collect();
    let total = rows.len();
    rows.truncate(ROW_LIMIT);
    let status = if failed == 4 {
        Status::Unavailable
    } else if failed > 0 || total > ROW_LIMIT {
        Status::Partial
    } else {
        Status::Full
    };
    Inventory { rows, status, total, at: Instant::now(), ages: HashMap::new(), services: HashMap::new(), unowned: 0, ipc: Vec::new() }
}

/// The inventory line of the page (None: the first reading is running).
pub fn status_line(inventory: Option<&Inventory>) -> String {
    match inventory {
        None => tr("connections.status.collecting").into(),
        Some(inv) => match inv.status {
            Status::Unavailable => tr("connections.status.unavailable").into(),
            // Rows cut at the limit: the chip, which names the
            // limit; a table that failed: its neutral partial sentence.
            Status::Partial if inv.total > ROW_LIMIT => tr("connections.status.partialLimit").into(),
            Status::Partial => tr("connections.status.partial").into(),
            Status::Full => {
                tn("connections.status.full", inv.rows.len() as u64, &[])
            }
        },
    }
}

/// A port of an IP Helper row (network byte order in the low 16 bits).
#[cfg(any(windows, test))]
pub fn port_from_mib(raw: u32) -> u16 {
    u16::from_be((raw & 0xffff) as u16)
}

/// A row of a TCP table; None for a state outside the twelve (Bound).
#[cfg(any(windows, test))]
pub fn tcp_row(local: IpAddr, local_port: u32, remote: IpAddr, remote_port: u32, state: u32, pid: u32) -> Option<Row> {
    let state = TcpState::from_mib(state)?;
    let remote = (state != TcpState::Listening).then(|| SocketAddr::new(remote, port_from_mib(remote_port)));
    Some(Row { proto: Proto::Tcp, local: SocketAddr::new(local, port_from_mib(local_port)), remote, state: Some(state), pid })
}

/// A row of a UDP table.
#[cfg(any(windows, test))]
pub fn udp_row(local: IpAddr, local_port: u32, pid: u32) -> Row {
    Row { proto: Proto::Udp, local: SocketAddr::new(local, port_from_mib(local_port)), remote: None, state: None, pid }
}

/// (PID, service) pairs grouped by PID, names sorted; PID 0 (a service
/// that is not running) is left out.
#[cfg(any(windows, target_os = "linux", test))]
pub fn services_by_pid(pairs: impl IntoIterator<Item = (u32, String)>) -> HashMap<u32, Vec<String>> {
    let mut map: HashMap<u32, Vec<String>> = HashMap::new();
    for (pid, name) in pairs.into_iter().filter(|(pid, _)| *pid != 0) {
        map.entry(pid).or_default().push(name);
    }
    for names in map.values_mut() {
        names.sort_by_key(|n| n.to_lowercase());
    }
    map
}

/// Reads the four tables of this PC, and the services each process runs.
#[cfg_attr(not(test), allow(unused_imports))] // the app reads through `read_granted`
pub use system::read;
/// [`read`], the owners of the sockets read with administrator permission
/// (by socket inode) filling in those it cannot read itself.
pub use system::read_granted;
/// Reads the owner of every socket on the PC with administrator permission,
/// asked for this one read (Linux); the app itself stays unprivileged.
pub use system::read_owners_elevated;
/// The owning PID of each socket, by inode, read with administrator permission.
pub type GrantedOwners = HashMap<u64, u32>;
/// Why a system cannot fill the Local IPC scope: its words, as catalog keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IpcGap {
    /// The note beside the disabled scope.
    pub note: &'static str,
    /// The screen-reader summary's last sentence.
    pub summary: &'static str,
}

/// Why the running system cannot fill the Local IPC scope; None where it
/// reads the local sockets (Linux).
pub use system::LOCAL_IPC_GAP;
/// Whether the Application column names the services of a Service Host
/// alone (Windows) or of every process that runs one (Linux).
pub use system::SERVICES_OF_HOSTS_ONLY;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;

#[cfg(test)]
mod tests;
