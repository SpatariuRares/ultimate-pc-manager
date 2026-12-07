//! macOS: the four tables from `netstat` with its process column, run
//! through the process runner; a table netstat cannot give comes from each
//! process's socket info (libproc) instead.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::AtomicBool;

use super::{assemble, Inventory, Proto, Row, TableError, TcpState, UNKNOWN_PID};
use crate::platform::{ProcessRunner, Ran};

/// Why the Local IPC scope is disabled, shown beside it.
pub const LOCAL_IPC_NOTE: &str = "not available on this system";
/// The last sentence of the screen-reader summary, on the same gap.
pub const LOCAL_IPC_SUMMARY: &str = "Local IPC inventory is not available on this system.";
/// No services are read here; the rule is Windows's.
pub const SERVICES_OF_HOSTS_ONLY: bool = true;

/// A reading of the four tables (TCP4, TCP6, UDP4, UDP6).
pub type Tables = [Result<Vec<Row>, TableError>; 4];

/// The netstat runs of the four tables, in table order: (protocol, family).
const NETSTAT_TABLES: [(&str, &str); 4] = [("tcp", "inet"), ("tcp", "inet6"), ("udp", "inet"), ("udp", "inet6")];

/// Reads the four tables of this Mac.
pub fn read() -> Inventory {
    read_with(&crate::platform::SystemRunner, &socket_tables)
}

/// Every owner is read here: owners granted elsewhere add nothing.
pub fn read_granted(_: &super::GrantedOwners) -> Inventory {
    read()
}

/// Nothing is read with administrator permission on this system.
pub fn read_owners_elevated(_: &crate::platform::AddonContext) -> Result<super::GrantedOwners, String> {
    Err(crate::availability::not_read_on_this_system())
}

/// Reads the four tables through `runner`; a table netstat does not give
/// is taken from `fallback`, read at most once.
pub fn read_with(runner: &dyn ProcessRunner, fallback: &dyn Fn() -> Tables) -> Inventory {
    let mut from_fallback: Option<Tables> = None;
    let tables: Tables = std::array::from_fn(|i| {
        let (proto, family) = NETSTAT_TABLES[i];
        match netstat(runner, proto, family).and_then(|text| parse_netstat(&text, family == "inet6")) {
            Some(rows) => Ok(rows),
            None => std::mem::replace(&mut from_fallback.get_or_insert_with(fallback)[i], Err(TableError)),
        }
    });
    assemble(tables)
}

/// The output of `netstat -anv -p <proto> -f <family>`; None when it could
/// not run or failed.
fn netstat(runner: &dyn ProcessRunner, proto: &str, family: &str) -> Option<String> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("upcm-netstat-{}-{n}.txt", std::process::id()));
    let ran = runner.run("netstat", &["-anv", "-p", proto, "-f", family], &file, &AtomicBool::new(false), &mut |_| {});
    let text = std::fs::read(&file).map(|b| String::from_utf8_lossy(&b).into_owned());
    let _ = std::fs::remove_file(&file);
    match ran {
        Ran::Exited(0) => text.ok(),
        _ => None,
    }
}

/// The rows of one netstat table (`v6`: the IPv6 one, which holds the
/// dual-stack `tcp46`/`udp46` sockets; the IPv4 one leaves them out, as
/// Windows lists a dual-stack socket once). None when the header has no
/// process column. A row whose process netstat does not tell gets
/// [`UNKNOWN_PID`].
pub fn parse_netstat(text: &str, v6: bool) -> Option<Vec<Row>> {
    let mut lines = text.lines();
    let header: Vec<&str> = lines.find(|l| l.starts_with("Proto"))?.split_whitespace().collect();
    // Columns after the process one never hold spaces, and a process name
    // may: count the process column from the end of the line.
    let from_end = header.len() - header.iter().position(|c| *c == "process:pid" || *c == "pid")?;
    let mut rows = Vec::new();
    for line in lines {
        let cols: Vec<&str> = line.split_whitespace().collect();
        let Some(kind) = cols.first() else { continue };
        let tcp = kind.starts_with("tcp");
        if !(tcp || kind.starts_with("udp")) || kind.ends_with('6') != v6 || cols.len() < 6 + from_end {
            continue;
        }
        let pid = cols[cols.len() - from_end].rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or(UNKNOWN_PID);
        let (Some(local), Some(remote)) = (endpoint(cols[3], v6), endpoint(cols[4], v6)) else { continue };
        let row = if tcp {
            let Some(state) = netstat_state(cols[5]) else { continue };
            Row { proto: Proto::Tcp, local, remote: (state != TcpState::Listening).then_some(remote), state: Some(state), pid }
        } else {
            Row { proto: Proto::Udp, local, remote: None, state: None, pid }
        };
        rows.push(row);
    }
    Some(rows)
}

/// A netstat endpoint: `address.port`, `*` for every address or no port,
/// an IPv6 scope (`%en0`) dropped.
fn endpoint(text: &str, v6: bool) -> Option<SocketAddr> {
    let (host, port) = text.rsplit_once('.')?;
    let port = if port == "*" { 0 } else { port.parse().ok()? };
    let ip = match host.split('%').next()? {
        "*" if v6 => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        "*" => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        h => h.parse().ok()?,
    };
    Some(SocketAddr::new(ip, port))
}

/// A TCP state as netstat names it; None for anything else.
fn netstat_state(text: &str) -> Option<TcpState> {
    use TcpState::*;
    Some(match text {
        "CLOSED" => Closed,
        "LISTEN" => Listening,
        "SYN_SENT" => SynSent,
        "SYN_RECEIVED" => SynReceived,
        "ESTABLISHED" => Established,
        "CLOSE_WAIT" => CloseWait,
        "FIN_WAIT_1" => FinWait1,
        "CLOSING" => Closing,
        "LAST_ACK" => LastAck,
        "FIN_WAIT_2" => FinWait2,
        "TIME_WAIT" => TimeWait,
        _ => return None,
    })
}

/// A TCP state as libproc names it (TSI_S_*); None for anything else.
fn libproc_state(n: i32) -> Option<TcpState> {
    use TcpState::*;
    Some(match n {
        0 => Closed,
        1 => Listening,
        2 => SynSent,
        3 => SynReceived,
        4 => Established,
        5 => CloseWait,
        6 => FinWait1,
        7 => Closing,
        8 => LastAck,
        9 => FinWait2,
        10 => TimeWait,
        _ => return None,
    })
}

// The leading part of `struct socket_fdinfo` (sys/proc_info.h), up to the
// TCP member of its protocol union; the buffer handed to the kernel is
// larger than the whole struct.
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // the kernel's layout; only some fields are read
struct ProcFileinfo {
    openflags: u32,
    status: u32,
    offset: i64,
    kind: i32,
    guardflags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // the kernel's layout; only some fields are read
struct VinfoStat {
    dev: u32,
    mode: u16,
    nlink: u16,
    ino: u64,
    uid: u32,
    gid: u32,
    times: [i64; 8],
    size: i64,
    blocks: i64,
    blksize: i32,
    flags: u32,
    gen: u32,
    rdev: u32,
    qspare: [i64; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // the kernel's layout; only some fields are read
struct SockbufInfo {
    cc: u32,
    hiwat: u32,
    mbcnt: u32,
    mbmax: u32,
    lowat: u32,
    flags: i16,
    timeo: i16,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // the kernel's layout; only some fields are read
struct InSockinfoV6 {
    hlim: u8,
    cksum: i32,
    ifindex: u16,
    hops: i16,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // the kernel's layout; only some fields are read
struct InSockinfo {
    fport: i32,
    lport: i32,
    gencnt: u64,
    flags: u32,
    flow: u32,
    vflag: u8,
    ip_ttl: u8,
    rfu_1: u32,
    faddr: [u8; 16],
    laddr: [u8; 16],
    v4_tos: u8,
    v6: InSockinfoV6,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // the kernel's layout; only some fields are read
struct TcpSockinfo {
    ini: InSockinfo,
    state: i32,
    timer: [i32; 4],
    mss: i32,
    flags: u32,
    rfu_1: u32,
    tp: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // the kernel's layout; only some fields are read
struct SocketInfo {
    stat: VinfoStat,
    so: u64,
    pcb: u64,
    kind: i32,
    protocol: i32,
    family: i32,
    options: i16,
    linger: i16,
    state: i16,
    qlen: i16,
    incqlen: i16,
    qlimit: i16,
    timeo: i16,
    error: u16,
    oobmark: u32,
    rcv: SockbufInfo,
    snd: SockbufInfo,
    info_kind: i32,
    rfu_1: u32,
    proto: TcpSockinfo,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // the kernel's layout; only some fields are read
struct SocketFdinfo {
    pfi: ProcFileinfo,
    psi: SocketInfo,
}

const PROC_PIDFDSOCKETINFO: libc::c_int = 3;
const SOCKINFO_IN: i32 = 1;
const SOCKINFO_TCP: i32 = 2;
const INI_IPV6: u8 = 0x2;

/// The four tables from each process's open sockets (libproc). Processes
/// this app may not inspect are left out; None of the tables can be read
/// when the process list cannot.
pub fn socket_tables() -> Tables {
    let Some(pids) = all_pids() else {
        return [Err(TableError), Err(TableError), Err(TableError), Err(TableError)];
    };
    let mut tables: [Vec<Row>; 4] = Default::default();
    let mut seen = HashSet::new();
    for pid in pids {
        for fd in socket_fds(pid) {
            let Some(info) = socket_info(pid, fd) else { continue };
            if !seen.insert((info.psi.pcb, pid)) {
                continue;
            }
            if let Some((table, row)) = socket_row(&info.psi, pid as u32) {
                tables[table].push(row);
            }
        }
    }
    tables.map(Ok)
}

/// Every process id, or None when the list cannot be read.
fn all_pids() -> Option<Vec<libc::pid_t>> {
    // SAFETY: a null buffer asks for the count only.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if count <= 0 {
        return None;
    }
    let mut pids = vec![0 as libc::pid_t; count as usize + 64];
    let bytes = (pids.len() * std::mem::size_of::<libc::pid_t>()) as libc::c_int;
    // SAFETY: the buffer holds `bytes` bytes.
    let n = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    if n <= 0 {
        return None;
    }
    pids.truncate(n as usize);
    Some(pids.into_iter().filter(|p| *p > 0).collect())
}

/// The file descriptors of `pid` that are sockets (none when it cannot be
/// inspected).
fn socket_fds(pid: libc::pid_t) -> Vec<i32> {
    let size = std::mem::size_of::<libc::proc_fdinfo>() as libc::c_int;
    // SAFETY: a null buffer asks for the size only.
    let bytes = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    if bytes <= 0 {
        return Vec::new();
    }
    let mut fds = vec![libc::proc_fdinfo { proc_fd: 0, proc_fdtype: 0 }; (bytes / size) as usize + 16];
    let room = fds.len() as libc::c_int * size;
    // SAFETY: the buffer holds `room` bytes.
    let got = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, fds.as_mut_ptr().cast(), room) };
    if got <= 0 {
        return Vec::new();
    }
    fds.truncate((got / size) as usize);
    fds.into_iter().filter(|f| f.proc_fdtype == libc::PROX_FDTYPE_SOCKET as u32).map(|f| f.proc_fd).collect()
}

/// The socket info of `fd` in `pid`.
fn socket_info(pid: libc::pid_t, fd: i32) -> Option<SocketFdinfo> {
    // Larger than the kernel's struct socket_fdinfo, and u64-aligned.
    let mut buf = [0u64; 256];
    let room = std::mem::size_of_val(&buf) as libc::c_int;
    // SAFETY: the buffer holds `room` bytes.
    let got = unsafe { libc::proc_pidfdinfo(pid, fd, PROC_PIDFDSOCKETINFO, buf.as_mut_ptr().cast(), room) };
    if got < std::mem::size_of::<SocketFdinfo>() as libc::c_int {
        return None;
    }
    // SAFETY: the kernel filled at least size_of::<SocketFdinfo>() bytes,
    // and every bit pattern is a valid SocketFdinfo.
    Some(unsafe { std::ptr::read_unaligned(buf.as_ptr().cast::<SocketFdinfo>()) })
}

/// The table (TCP4, TCP6, UDP4, UDP6) and row of an Internet socket; None
/// for any other socket.
fn socket_row(si: &SocketInfo, pid: u32) -> Option<(usize, Row)> {
    let tcp = si.protocol == libc::IPPROTO_TCP;
    if !(tcp || si.protocol == libc::IPPROTO_UDP) || !(si.info_kind == SOCKINFO_IN || si.info_kind == SOCKINFO_TCP) {
        return None;
    }
    let ini = &si.proto.ini;
    let v6 = ini.vflag & INI_IPV6 != 0;
    let addr = |bytes: [u8; 16], port: i32| {
        let ip = if v6 {
            IpAddr::V6(Ipv6Addr::from(bytes))
        } else {
            IpAddr::V4(Ipv4Addr::new(bytes[12], bytes[13], bytes[14], bytes[15]))
        };
        SocketAddr::new(ip, u16::from_be(port as u16))
    };
    let local = addr(ini.laddr, ini.lport);
    let table = usize::from(v6) + if tcp { 0 } else { 2 };
    let row = if tcp {
        if si.info_kind != SOCKINFO_TCP {
            return None;
        }
        let state = libproc_state(si.proto.state)?;
        let remote = (state != TcpState::Listening).then(|| addr(ini.faddr, ini.fport));
        Row { proto: Proto::Tcp, local, remote, state: Some(state), pid }
    } else {
        Row { proto: Proto::Udp, local, remote: None, state: None, pid }
    };
    Some((table, row))
}

#[cfg(test)]
mod tests {
    use super::super::{Proto, Row, Status, TcpState};
    use super::*;
    use crate::platform::{Launch, RecordingRunner, When};

    const HEADER: &str = "Active Internet connections (including servers)\n\
Proto Recv-Q Send-Q  Local Address                                 Foreign Address                               (state)          rxbytes      txbytes  rhiwat  shiwat          process:pid    state  options           gencnt    flags   flags1 usecnt rtncnt fltrs\n";

    const TCP4: &str = "\
tcp4       0      0  100.66.15.147.59307    160.79.104.10.443      ESTABLISHED        14124         6090  131072  131072           claude:58284  00102 00000008 0000000001871360 00000001 04000900      2      0 000000
tcp4       0      0  127.0.0.1.52706        *.*                    LISTEN                 0            0  131072  131072 Code Helper (Plu:48148  00100 00000106 000000000184e8ed 00000001 00000800      1      0 000000
tcp4     182      0  100.66.15.147.59377    108.130.187.204.443    CLOSE_WAIT         10300         1625  131072  131328 com.nordvpn.maco:28053  001a2 00000000 000000000187350b 00000001 04000900      2      0 000000
tcp46      0      0  *.53                   *.*                    LISTEN                 0            0  131072  131072          limactl:4805   00100 00000006 000000000000599e 00000000 00000800      1      0 000000
";

    const TCP6: &str = "\
tcp6       0      0  ::1.7679               *.*                    LISTEN                 0            0  131072  131072     Google Drive:99753  00100 00000006 00000000002df477 00000001 00000800      1      0 000000
tcp46      0      0  *.53                   *.*                    LISTEN                 0            0  131072  131072          limactl:4805   00100 00000006 000000000000599e 00000000 00000800      1      0 000000
tcp6       0      0  fe80::1%lo0.59400      fe80::1%lo0.8021       SYN_SENT               0            0  131072  131072         rapportd:711    00100 00000006 00000000017d8111 00000001 00000800      1      0 000000
";

    const UDP4: &str = "\
udp4       0      0  100.66.15.147.56824    185.125.190.57.123                          128           48  786896    9216          limactl:4802   00102 00000020 0000000001873e88 00000000 04200900      1      0 000002
udp46      0      0  *.5353                 *.*                                       89726        33175  786896    9216 Google Chrome He:37867  00100 00000204 0000000000382968 00000000 00000800      1      0 000002
";

    const UDP6: &str = "\
udp6       0      0  *.5353                 *.*                                  4638709222     15741529  786896    9216    mDNSResponder:536    00100 00050200 00000000000014de 10000000 00000800      1      0 000002
udp46      0      0  *.5353                 *.*                                       89726        33175  786896    9216 Google Chrome He:37867  00100 00000204 0000000000382968 00000000 00000800      1      0 000002
";

    fn tcp(local: &str, remote: Option<&str>, state: TcpState, pid: u32) -> Row {
        Row { proto: Proto::Tcp, local: local.parse().unwrap(), remote: remote.map(|r| r.parse().unwrap()), state: Some(state), pid }
    }

    fn udp(local: &str, pid: u32) -> Row {
        Row { proto: Proto::Udp, local: local.parse().unwrap(), remote: None, state: None, pid }
    }

    /// A runner whose four netstat runs print the four captured tables.
    fn netstat(tables: [&str; 4]) -> RecordingRunner {
        let runner = RecordingRunner::default();
        for (i, table) in tables.iter().enumerate() {
            runner.prepare(When::Nth(i), 0, &format!("{HEADER}{table}"));
        }
        runner
    }

    fn no_fallback() -> Tables {
        panic!("netstat gave every table")
    }

    fn failing_fallback() -> Tables {
        [Err(TableError), Err(TableError), Err(TableError), Err(TableError)]
    }

    #[test]
    fn the_four_tables_come_from_netstat_with_its_process_column() {
        let runner = netstat([TCP4, TCP6, UDP4, UDP6]);
        let inv = read_with(&runner, &no_fallback);
        let runs: Vec<(String, Vec<String>)> = runner
            .launches()
            .into_iter()
            .filter_map(|l| match l {
                Launch::Run { program, args, .. } => Some((program, args)),
                _ => None,
            })
            .collect();
        let args = |p: &str, f: &str| ("netstat".to_string(), ["-anv", "-p", p, "-f", f].map(String::from).to_vec());
        assert_eq!(runs, vec![args("tcp", "inet"), args("tcp", "inet6"), args("udp", "inet"), args("udp", "inet6")]);
        assert_eq!(inv.status, Status::Full);
        assert_eq!(
            inv.rows,
            vec![
                tcp("100.66.15.147:59307", Some("160.79.104.10:443"), TcpState::Established, 58284),
                tcp("127.0.0.1:52706", None, TcpState::Listening, 48148),
                tcp("100.66.15.147:59377", Some("108.130.187.204:443"), TcpState::CloseWait, 28053),
                tcp("[::1]:7679", None, TcpState::Listening, 99753),
                tcp("[::]:53", None, TcpState::Listening, 4805),
                tcp("[fe80::1]:59400", Some("[fe80::1]:8021"), TcpState::SynSent, 711),
                udp("100.66.15.147:56824", 4802),
                udp("[::]:5353", 536),
                udp("[::]:5353", 37867),
            ]
        );
    }

    #[test]
    fn a_dual_stack_socket_is_listed_once_in_the_ipv6_table() {
        let inv = read_with(&netstat([TCP4, TCP6, UDP4, UDP6]), &no_fallback);
        let limactl: Vec<&Row> = inv.rows.iter().filter(|r| r.pid == 4805).collect();
        assert_eq!(limactl, vec![&tcp("[::]:53", None, TcpState::Listening, 4805)]);
    }

    #[test]
    fn a_socket_whose_process_netstat_cannot_name_is_listed_with_the_owner_unknown() {
        let unknown = "\
tcp4       0      0  10.0.0.2.22            10.0.0.9.50000         ESTABLISHED        14124         6090  131072  131072                  -     00102 00000008 0000000001871360 00000001 04000900      2      0 000000
";
        let inv = read_with(&netstat([unknown, "", "", ""]), &no_fallback);
        assert_eq!(inv.rows.len(), 1);
        let row = &inv.rows[0];
        assert_eq!((row.local, row.remote, row.state), ("10.0.0.2:22".parse().unwrap(), Some("10.0.0.9:50000".parse().unwrap()), Some(TcpState::Established)));
        let owner = super::super::super::page::owner(row.pid, &Default::default());
        assert_eq!((owner.name.as_str(), owner.user.as_str()), ("unknown", "unknown"));
    }

    #[test]
    fn without_netstat_the_tables_come_from_each_processes_socket_info() {
        let runner = RecordingRunner::default(); // nothing prepared: netstat does not start
        let fallback = || [Ok(vec![tcp("127.0.0.1:631", None, TcpState::Listening, 9)]), Err(TableError), Ok(vec![]), Ok(vec![udp("[::]:5353", 536)])];
        let inv = read_with(&runner, &fallback);
        assert_eq!(inv.rows, vec![tcp("127.0.0.1:631", None, TcpState::Listening, 9), udp("[::]:5353", 536)]);
        assert_eq!(inv.status, Status::Partial);
    }

    #[test]
    fn a_netstat_without_the_process_column_or_that_fails_leaves_that_table_to_the_fallback() {
        let runner = RecordingRunner::default();
        let old = "Active Internet connections (including servers)\n\
Proto Recv-Q Send-Q  Local Address          Foreign Address        (state)\n\
tcp4       0      0  127.0.0.1.631          *.*                    LISTEN\n";
        runner.prepare(When::Nth(0), 0, old);
        runner.prepare(When::Nth(1), 1, "netstat: sysctl: net.inet6.tcp6.pcblist_n: No such file or directory\n");
        runner.prepare(When::Nth(2), 0, &format!("{HEADER}{UDP4}"));
        runner.prepare(When::Nth(3), 0, &format!("{HEADER}{UDP6}"));
        let reads = std::cell::Cell::new(0);
        let fallback = || {
            reads.set(reads.get() + 1);
            [Ok(vec![tcp("127.0.0.1:631", None, TcpState::Listening, 9)]), Ok(vec![tcp("[::1]:7679", None, TcpState::Listening, 99753)]), Err(TableError), Err(TableError)]
        };
        let inv = read_with(&runner, &fallback);
        assert_eq!(reads.get(), 1, "the socket info is read once for both tables");
        assert_eq!(inv.status, Status::Full);
        assert_eq!(&inv.rows[..2], &[tcp("127.0.0.1:631", None, TcpState::Listening, 9), tcp("[::1]:7679", None, TcpState::Listening, 99753)]);
        assert_eq!(inv.rows.len(), 5);
    }

    /// Reads this Mac's sockets through libproc: a listener and a UDP
    /// socket this test opens are listed with this process as the owner.
    #[test]
    fn real_mac_socket_info_lists_this_processes_sockets() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let datagram = std::net::UdpSocket::bind("[::1]:0").unwrap();
        let me = std::process::id();
        let [tcp4, _, _, udp6] = socket_tables().map(|t| t.expect("table read"));
        assert!(tcp4.contains(&tcp(&listener.local_addr().unwrap().to_string(), None, TcpState::Listening, me)), "{tcp4:?}");
        assert!(udp6.contains(&udp(&datagram.local_addr().unwrap().to_string(), me)), "{udp6:?}");
    }

    /// Runs this Mac's netstat: its tables have the process column, and a
    /// listener this test opens is listed with this process as the owner.
    #[test]
    fn real_mac_netstat_lists_this_processes_listener() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let out = std::process::Command::new("netstat").args(["-anv", "-p", "tcp", "-f", "inet"]).output().unwrap();
        let rows = parse_netstat(&String::from_utf8_lossy(&out.stdout), false).expect("netstat has a process column");
        let mine = tcp(&listener.local_addr().unwrap().to_string(), None, TcpState::Listening, std::process::id());
        assert!(rows.contains(&mine), "{rows:?}");
    }

    #[test]
    fn no_table_from_netstat_or_the_fallback_makes_it_unavailable() {
        let inv = read_with(&RecordingRunner::default(), &failing_fallback);
        assert_eq!(inv.status, Status::Unavailable);
        assert!(inv.rows.is_empty());
    }
}
