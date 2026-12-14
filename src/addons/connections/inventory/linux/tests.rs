//! Tests for `crate::addons::connections::inventory::linux`.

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
    assert_eq!(read_owners_elevated(&without_pkexec), Err(crate::platform::uninstaller::PKEXEC_MISSING.to_string()));
    let without_find = ctx.with_programs(programs(&no_find, &["/usr/bin/pkexec"]));
    let folders = crate::platform::uninstaller::ROOT_BIN_DIRS.join(", ");
    assert_eq!(read_owners_elevated(&without_find), Err(format!("find was not found in {folders}")));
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

#[test]
fn lists_this_pc() {
    // The live system: whatever is there reads without failing every table.
    let inv = read();
    assert_ne!(inv.status, super::super::Status::Unavailable);
}

mod socket_diag;
