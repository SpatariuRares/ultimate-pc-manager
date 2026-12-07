//! Linux: the four tables from the kernel's socket tables
//! (`/proc/net/{tcp,tcp6,udp,udp6}`), each socket's owner found by its
//! inode among the processes' open files (`/proc/<pid>/fd`, a link
//! `socket:[inode]`). A socket whose owner cannot be read (another user's
//! process, or a socket no process holds) keeps [`UNKNOWN_PID`]. Each owner
//! is linked to the systemd service unit it runs in, from its control group
//! (`/proc/<pid>/cgroup`).
//!
//! Reading is independent steps, so another source can stand in for any:
//! where the rows come from ([`socket_tables`]), who owns each socket
//! ([`Owners`]) and which unit each owner runs in ([`service_unit`]).

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use super::{assemble, services_by_pid, Inventory, Proto, Row, TableError, TcpState, UNKNOWN_PID};
use crate::fs_root::FsRoot;

/// Why the Local IPC scope is disabled, shown beside it.
pub const LOCAL_IPC_NOTE: &str = "not available on this system";
/// The last sentence of the screen-reader summary, on the same gap.
pub const LOCAL_IPC_SUMMARY: &str = "Local IPC inventory is not available on this system.";
/// Every process in a systemd service unit is named with its unit.
pub const SERVICES_OF_HOSTS_ONLY: bool = false;

/// A reading of the four tables (TCP4, TCP6, UDP4, UDP6).
type Tables = [Result<Vec<Row>, TableError>; 4];

/// The owning PID of each socket, by inode.
type Owners = HashMap<u64, u32>;

/// The kernel's socket tables, in table order: (file under `proc/net`, transport).
const TABLES: [(&str, Proto); 4] = [("tcp", Proto::Tcp), ("tcp6", Proto::Tcp), ("udp", Proto::Udp), ("udp6", Proto::Udp)];

/// Reads the four tables of this PC.
pub fn read() -> Inventory {
    read_at(&FsRoot::system())
}

/// Reads the four tables under `root` (`/` on this PC, a fake tree in tests),
/// and the systemd service unit of each owning process.
pub fn read_at(root: &FsRoot) -> Inventory {
    let owners = socket_owners(root);
    let services = services_by_pid(owners.values().filter_map(|&pid| service_unit(root, pid).map(|unit| (pid, unit))));
    Inventory { services, ..assemble(socket_tables(root, &owners)) }
}

/// The four tables under `root`, each row owned through `owners`. A table
/// whose file cannot be read fails alone; an IPv6 table that does not exist
/// beside its IPv4 table (IPv6 disabled in the kernel) is empty.
fn socket_tables(root: &FsRoot, owners: &Owners) -> Tables {
    let read = TABLES.map(|(file, _)| std::fs::read_to_string(root.path(&format!("proc/net/{file}"))));
    std::array::from_fn(|i| {
        let (file, proto) = TABLES[i];
        match &read[i] {
            Ok(text) => Ok(text.lines().skip(1).filter_map(|line| parse_line(line, proto, owners)).collect()),
            Err(e) if file.ends_with('6') && e.kind() == std::io::ErrorKind::NotFound && read[i - 1].is_ok() => Ok(Vec::new()),
            Err(_) => Err(TableError),
        }
    })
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
/// timeout inode ...`. None for a malformed line or a TCP state outside the
/// inventory's.
fn parse_line(line: &str, proto: Proto, owners: &Owners) -> Option<Row> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    let local = endpoint(fields.get(1)?)?;
    let remote = endpoint(fields.get(2)?)?;
    let st = u8::from_str_radix(fields.get(3)?, 16).ok()?;
    let inode: u64 = fields.get(9)?.parse().ok()?;
    let pid = owners.get(&inode).copied().filter(|_| inode != 0).unwrap_or(UNKNOWN_PID);
    let (remote, state) = match proto {
        Proto::Udp => (None, None),
        Proto::Tcp => {
            let state = tcp_state(st)?;
            ((state != TcpState::Listening).then_some(remote), Some(state))
        }
    };
    Some(Row { proto, local, remote, state, pid })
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

    #[test]
    fn lists_this_pc() {
        // The live system: whatever is there reads without failing every table.
        let inv = read();
        assert_ne!(inv.status, super::super::Status::Unavailable);
    }
}
