//! Tests of reading sockets through the socket-diagnostics (netlink) interface.

use super::*;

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
    assert_eq!(inv.status, super::super::super::Status::Full);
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
    assert_eq!(inv.status, super::super::super::Status::Full);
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
