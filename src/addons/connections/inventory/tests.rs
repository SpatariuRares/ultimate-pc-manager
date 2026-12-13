//! Tests for `crate::addons::connections::inventory`.

use super::*;

fn v4(s: &str) -> IpAddr {
    IpAddr::V4(s.parse().unwrap())
}
fn v6(s: &str) -> IpAddr {
    IpAddr::V6(s.parse().unwrap())
}

#[test]
fn well_known_ports_have_a_service_name() {
    assert_eq!(service_name(80), Some("HTTP"));
    assert_eq!(service_name(443), Some("HTTPS"));
    assert_eq!(service_name(445), Some("SMB"));
    assert_eq!(service_name(135), Some("RPC"));
    assert_eq!(service_name(993), Some("IMAPS"));
    assert_eq!(service_name(631), Some("IPP"));
    assert_eq!(service_name(5353), Some("mDNS"));
    assert_eq!(service_name(5355), Some("LLMNR"));
    assert_eq!(service_name(2179), Some("Hyper-V"));
    assert_eq!(service_name(7680), Some("Delivery Optimization"));
    assert_eq!(service_name(3389), Some("RDP"));
    assert_eq!(service_name(8443), None);
    assert_eq!(service_name(0), None);
}

#[test]
fn a_connection_shows_its_remote_end_and_the_service() {
    let tcp = |local: &str, remote: &str| Row {
        proto: Proto::Tcp,
        local: local.parse().unwrap(),
        remote: Some(remote.parse().unwrap()),
        state: Some(TcpState::Established),
        pid: 1,
    };
    assert_eq!(remote_service_text(&tcp("10.0.0.2:50123", "160.79.104.10:443")), "160.79.104.10:443 \u{b7} HTTPS");
    assert_eq!(remote_service_text(&tcp("[::1]:50123", "[2a00:1450::200e]:993")), "[2a00:1450::200e]:993 \u{b7} IMAPS");
    // Unknown remote port: the local port names the service (an incoming SMB session).
    assert_eq!(remote_service_text(&tcp("192.168.1.5:445", "192.168.1.9:51000")), "192.168.1.9:51000 \u{b7} SMB");
    assert_eq!(remote_service_text(&tcp("10.0.0.2:50123", "10.0.0.3:8009")), "10.0.0.3:8009");
}

#[test]
fn a_listener_shows_its_port_and_the_service() {
    let listener = |local: &str| Row {
        proto: Proto::Tcp,
        local: local.parse().unwrap(),
        remote: None,
        state: Some(TcpState::Listening),
        pid: 4,
    };
    assert_eq!(remote_service_text(&listener("[::]:445")), "445 \u{b7} SMB");
    assert_eq!(remote_service_text(&listener("0.0.0.0:631")), "631 \u{b7} IPP");
    assert_eq!(remote_service_text(&listener("0.0.0.0:8443")), "8443");
}

#[test]
fn a_socket_name_shows_its_path_its_abstract_name_or_unnamed() {
    assert_eq!(ipc_name_text(&IpcName::Path(b"/run/user/1000/bus".to_vec())), "/run/user/1000/bus");
    assert_eq!(ipc_name_text(&IpcName::Abstract(b"/tmp/.X11-unix/X0".to_vec())), "@/tmp/.X11-unix/X0");
    assert_eq!(ipc_name_text(&IpcName::Unnamed), "(unnamed)");
}

#[test]
fn a_socket_name_is_untrusted_text_escaped_and_cut() {
    // Not UTF-8, a control character, a line break: shown escaped.
    assert_eq!(ipc_name_text(&IpcName::Path(b"/tmp/\xff\xfeok".to_vec())), "/tmp/\\xff\\xfeok");
    assert_eq!(ipc_name_text(&IpcName::Path(b"/tmp/a\x1b[31mb\nc".to_vec())), "/tmp/a\\u{1b}[31mb\\nc");
    assert_eq!(ipc_name_text(&IpcName::Abstract("caf\u{e9}".as_bytes().to_vec())), "@caf\u{e9}");
    // A long name is cut at the limit, with an ellipsis.
    let long = ipc_name_text(&IpcName::Path(vec![b'a'; 500]));
    assert_eq!(long.chars().count(), IPC_NAME_LIMIT + 1);
    assert!(long.ends_with('\u{2026}'));
    let exact = ipc_name_text(&IpcName::Path(vec![b'a'; IPC_NAME_LIMIT]));
    assert_eq!(exact, "a".repeat(IPC_NAME_LIMIT), "a name at the limit is whole");
}

#[test]
fn running_services_are_grouped_by_process() {
    let by_pid = services_by_pid([
        (1868, "RpcSs".to_string()),
        (4740, "DoSvc".to_string()),
        (1868, "RpcEptMapper".to_string()),
        (0, "Stopped".to_string()),
    ]);
    assert_eq!(by_pid.get(&1868), Some(&vec!["RpcEptMapper".to_string(), "RpcSs".to_string()]));
    assert_eq!(by_pid.get(&4740), Some(&vec!["DoSvc".to_string()]));
    assert_eq!(by_pid.get(&0), None);
}

#[test]
fn an_assembled_inventory_starts_without_services() {
    assert!(assemble([Ok(vec![]), Ok(vec![]), Ok(vec![]), Ok(vec![])]).services.is_empty());
}

#[test]
fn a_udp_endpoint_keeps_the_dash() {
    let udp = Row { proto: Proto::Udp, local: "0.0.0.0:5353".parse().unwrap(), remote: None, state: None, pid: 2976 };
    assert_eq!(remote_service_text(&udp), "\u{2014}");
}

#[test]
fn ipv4_addresses_are_classified() {
    assert_eq!(classify(v4("127.0.0.1"), false), Exposure::Loopback);
    assert_eq!(classify(v4("127.255.0.9"), false), Exposure::Loopback);
    assert_eq!(classify(v4("10.1.2.3"), false), Exposure::LocalNetwork);
    assert_eq!(classify(v4("172.16.0.1"), false), Exposure::LocalNetwork);
    assert_eq!(classify(v4("172.31.255.255"), false), Exposure::LocalNetwork);
    assert_eq!(classify(v4("172.15.255.255"), false), Exposure::Internet);
    assert_eq!(classify(v4("172.32.0.0"), false), Exposure::Internet);
    assert_eq!(classify(v4("192.168.178.51"), false), Exposure::LocalNetwork);
    assert_eq!(classify(v4("169.254.10.1"), false), Exposure::LocalNetwork);
    assert_eq!(classify(v4("169.253.10.1"), false), Exposure::Internet);
    assert_eq!(classify(v4("160.79.104.10"), false), Exposure::Internet);
}

#[test]
fn ipv6_addresses_are_classified() {
    assert_eq!(classify(v6("::1"), false), Exposure::Loopback);
    assert_eq!(classify(v6("fe80::1"), false), Exposure::LocalNetwork);
    assert_eq!(classify(v6("febf::1"), false), Exposure::LocalNetwork);
    assert_eq!(classify(v6("fec0::1"), false), Exposure::Internet);
    assert_eq!(classify(v6("fc00::1"), false), Exposure::LocalNetwork);
    assert_eq!(classify(v6("fd12:3456::1"), false), Exposure::LocalNetwork);
    assert_eq!(classify(v6("fe00::1"), false), Exposure::Internet);
    assert_eq!(classify(v6("2a00:1450::200e"), false), Exposure::Internet);
    assert_eq!(classify(v6("::ffff:192.168.1.5"), false), Exposure::LocalNetwork, "IPv4-mapped");
    assert_eq!(classify(v6("::ffff:127.0.0.1"), false), Exposure::Loopback, "IPv4-mapped");
}

#[test]
fn the_wildcard_is_all_interfaces_on_a_local_end_and_unspecified_on_a_remote_end() {
    assert_eq!(classify(v4("0.0.0.0"), true), Exposure::AllInterfaces);
    assert_eq!(classify(v6("::"), true), Exposure::AllInterfaces);
    assert_eq!(classify(v4("0.0.0.0"), false), Exposure::Unspecified);
    assert_eq!(classify(v6("::"), false), Exposure::Unspecified);
}

fn row(proto: Proto, local: &str, remote: Option<&str>, state: Option<TcpState>) -> Row {
    Row { proto, local: local.parse().unwrap(), remote: remote.map(|r| r.parse().unwrap()), state, pid: 4 }
}

#[test]
fn a_connection_counts_its_remote_end_and_a_listener_its_local_end() {
    let conn = row(Proto::Tcp, "192.168.178.20:50000", Some("160.79.104.10:443"), Some(TcpState::Established));
    assert_eq!(exposure(&conn), Exposure::Internet);
    let lan = row(Proto::Tcp, "[::]:50000", Some("[fe80::5]:8009"), Some(TcpState::TimeWait));
    assert_eq!(exposure(&lan), Exposure::LocalNetwork);
    let listener = row(Proto::Tcp, "[::]:445", None, Some(TcpState::Listening));
    assert_eq!(exposure(&listener), Exposure::AllInterfaces);
    let local_listener = row(Proto::Tcp, "127.0.0.1:631", None, Some(TcpState::Listening));
    assert_eq!(exposure(&local_listener), Exposure::Loopback);
    let udp = row(Proto::Udp, "0.0.0.0:5353", None, None);
    assert_eq!(exposure(&udp), Exposure::AllInterfaces);
    let udp_lan = row(Proto::Udp, "192.168.178.20:137", None, None);
    assert_eq!(exposure(&udp_lan), Exposure::LocalNetwork);
    let closed = row(Proto::Tcp, "10.0.0.2:5000", None, Some(TcpState::Closed));
    assert_eq!(exposure(&closed), Exposure::Unspecified, "a connection with no remote end");
}

#[test]
fn a_public_listener_is_a_tcp_listener_on_all_interfaces() {
    let cases = [
        (row(Proto::Tcp, "0.0.0.0:135", None, Some(TcpState::Listening)), true, true),
        (row(Proto::Tcp, "[::]:445", None, Some(TcpState::Listening)), true, true),
        (row(Proto::Tcp, "127.0.0.1:631", None, Some(TcpState::Listening)), true, false),
        (row(Proto::Tcp, "192.168.1.5:3389", None, Some(TcpState::Listening)), true, false),
        (row(Proto::Udp, "0.0.0.0:5353", None, None), false, false),
        (row(Proto::Tcp, "0.0.0.0:50000", Some("1.2.3.4:443"), Some(TcpState::Established)), false, false),
    ];
    for (r, listener, public) in cases {
        assert_eq!((r.is_tcp_listener(), r.is_public_listener()), (listener, public), "{r:?}");
    }
}

#[test]
fn the_twelve_tcp_states_read_as_windows_reports_them_and_bound_is_dropped() {
    let texts: Vec<&str> = (1..=12).map(|n| TcpState::from_mib(n).expect("a TCP state").label()).collect();
    assert_eq!(
        texts,
        [
            "Closed",
            "Listening",
            "SYN sent",
            "SYN received",
            "Established",
            "FIN wait 1",
            "FIN wait 2",
            "Close wait",
            "Closing",
            "Last ACK",
            "Time wait",
            "Delete TCB"
        ]
    );
    assert_eq!(TcpState::from_mib(0), None);
    assert_eq!(TcpState::from_mib(100), None, "Bound");
}

#[test]
fn a_udp_row_is_a_datagram_with_no_remote_end() {
    let udp = row(Proto::Udp, "[::]:5355", None, None);
    assert_eq!(state_text(&udp), "Datagram");
    assert_eq!(remote_text(&udp), "\u{2014}");
    let tcp = row(Proto::Tcp, "10.0.0.2:50000", Some("1.2.3.4:443"), Some(TcpState::CloseWait));
    assert_eq!(state_text(&tcp), "Close wait");
    assert_eq!(remote_text(&tcp), "1.2.3.4:443");
}

#[test]
fn the_protocol_names_transport_and_ip_family() {
    assert_eq!(protocol_text(&row(Proto::Tcp, "1.2.3.4:1", None, Some(TcpState::Listening))), "TCP4");
    assert_eq!(protocol_text(&row(Proto::Tcp, "[::1]:1", None, Some(TcpState::Listening))), "TCP6");
    assert_eq!(protocol_text(&row(Proto::Udp, "0.0.0.0:1", None, None)), "UDP4");
    assert_eq!(protocol_text(&row(Proto::Udp, "[::]:1", None, None)), "UDP6");
}

#[test]
fn endpoints_put_ipv6_in_brackets() {
    assert_eq!(endpoint_text(&"127.0.0.1:631".parse().unwrap()), "127.0.0.1:631");
    assert_eq!(endpoint_text(&"0.0.0.0:8443".parse().unwrap()), "0.0.0.0:8443");
    assert_eq!(endpoint_text(&"[::1]:7000".parse().unwrap()), "[::1]:7000");
    assert_eq!(endpoint_text(&"[::]:5353".parse().unwrap()), "[::]:5353");
    assert_eq!(endpoint_text(&"[fe80::1%7]:80".parse().unwrap()), "[fe80::1]:80", "no scope id");
}

#[test]
fn exposures_have_their_shown_names() {
    let names: Vec<&str> =
        [Exposure::Internet, Exposure::AllInterfaces, Exposure::LocalNetwork, Exposure::Loopback, Exposure::Unspecified]
            .iter()
            .map(|e| e.label())
            .collect();
    assert_eq!(names, ["Internet", "All interfaces", "Local network", "Loopback", "Unspecified"]);
}

fn tcp4() -> Row {
    row(Proto::Tcp, "0.0.0.0:135", None, Some(TcpState::Listening))
}
fn tcp6() -> Row {
    row(Proto::Tcp, "[::]:445", None, Some(TcpState::Listening))
}
fn udp4() -> Row {
    row(Proto::Udp, "0.0.0.0:5353", None, None)
}
fn udp6() -> Row {
    row(Proto::Udp, "[::]:5355", None, None)
}

#[test]
fn four_tables_read_make_a_full_inventory_in_table_order() {
    let inv = assemble([Ok(vec![tcp4()]), Ok(vec![tcp6()]), Ok(vec![udp4()]), Ok(vec![udp6()])]);
    assert_eq!(inv.status, Status::Full);
    assert_eq!(inv.rows, vec![tcp4(), tcp6(), udp4(), udp6()]);
    assert_eq!(inv.total, 4);
}

#[test]
fn one_failed_table_leaves_the_others_and_makes_it_partial() {
    let inv = assemble([Ok(vec![tcp4()]), Err(TableError), Ok(vec![udp4()]), Ok(vec![udp6()])]);
    assert_eq!(inv.status, Status::Partial);
    assert_eq!(inv.rows, vec![tcp4(), udp4(), udp6()]);
}

#[test]
fn no_table_read_makes_it_unavailable() {
    let inv = assemble([Err(TableError), Err(TableError), Err(TableError), Err(TableError)]);
    assert_eq!(inv.status, Status::Unavailable);
    assert!(inv.rows.is_empty());
}

#[test]
fn rows_beyond_twenty_thousand_are_cut_and_make_it_partial() {
    let inv = assemble([Ok(vec![tcp4(); 15_000]), Ok(vec![tcp6(); 5_000]), Ok(vec![]), Ok(vec![])]);
    assert_eq!((inv.status, inv.rows.len()), (Status::Full, 20_000), "exactly the limit is full");
    let inv = assemble([Ok(vec![tcp4(); 15_000]), Ok(vec![tcp6(); 5_000]), Ok(vec![udp4(); 1]), Ok(vec![udp6(); 2])]);
    assert_eq!(inv.status, Status::Partial);
    assert_eq!(inv.rows.len(), 20_000);
    assert_eq!(inv.total, 20_003);
}

#[test]
fn in_italian_the_row_counts_use_italian_separators() {
    let big = assemble([Ok(vec![tcp4(); 12_345]), Ok(vec![]), Ok(vec![]), Ok(vec![])]);
    crate::i18n::apply_choice("it");
    let (line, tiles) = (status_line(Some(&big)), super::super::band::tiles(&big, None));
    crate::i18n::apply_choice("");
    assert_eq!(line, "Inventario completo: 12.345 su un massimo di 20.000 righe");
    assert_eq!(tiles[0].1, "12.345", "the Connections tile");
}

#[test]
fn the_status_line_names_each_inventory_state() {
    assert_eq!(status_line(None), "Collecting connection inventory.");
    let full = assemble([Ok(vec![tcp4(); 254]), Ok(vec![]), Ok(vec![]), Ok(vec![])]);
    assert_eq!(status_line(Some(&full)), "Full inventory: 254 of up to 20,000 rows");
    let big = assemble([Ok(vec![tcp4(); 12_345]), Ok(vec![]), Ok(vec![]), Ok(vec![])]);
    assert_eq!(status_line(Some(&big)), "Full inventory: 12,345 of up to 20,000 rows");
    // A failed table: the neutral wording, not the row limit.
    let partial = assemble([Ok(vec![tcp4()]), Err(TableError), Ok(vec![]), Ok(vec![])]);
    assert_eq!(status_line(Some(&partial)), "Connection inventory is partial or limited to 20,000 rows.");
    // Rows cut at the limit: the chip naming the limit.
    let cut = assemble([Ok(vec![tcp4(); 20_001]), Ok(vec![]), Ok(vec![]), Ok(vec![])]);
    assert_eq!(status_line(Some(&cut)), "Partial inventory \u{b7} limited to 20,000 rows");
    let none = assemble([Err(TableError), Err(TableError), Err(TableError), Err(TableError)]);
    assert_eq!(status_line(Some(&none)), "Connection inventory is currently unavailable.");
}

#[test]
fn mib_ports_are_in_network_byte_order() {
    // Port 80 is stored as the bytes 00 50: 0x5000 read little-endian.
    assert_eq!(port_from_mib(0x5000), 80);
    assert_eq!(port_from_mib(0xbd01), 445);
    assert_eq!(port_from_mib(0xffff_bd01), 445, "the upper bytes are ignored");
}

#[test]
fn mib_tcp_rows_become_rows() {
    let local = IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0));
    let any = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
    let listener = tcp_row(local, 0xbd01, any, 0, 2, 4).unwrap();
    assert_eq!(listener, row(Proto::Tcp, "0.0.0.0:445", None, Some(TcpState::Listening)), "a listener has no remote end");
    let remote = IpAddr::V6("2a00::1".parse().unwrap());
    let conn = tcp_row(IpAddr::V6(Ipv6Addr::LOCALHOST), 0x5000, remote, 0xbb01, 5, 9).unwrap();
    assert_eq!(conn.remote, Some("[2a00::1]:443".parse().unwrap()));
    assert_eq!((conn.state, conn.pid), (Some(TcpState::Established), 9));
    assert_eq!(tcp_row(local, 1, any, 0, 100, 4), None, "Bound rows are left out");
}

#[test]
fn a_socket_age_comes_from_its_creation_filetime() {
    // FILETIME counts 100 ns steps.
    let now = 134_394_060_060_000_000i64;
    assert_eq!(socket_age(now - 3_250_000_000, now), Some(std::time::Duration::from_secs(325)));
    assert_eq!(socket_age(0, now), None, "Windows gives no time (e.g. Time wait rows of PID 0)");
    assert_eq!(socket_age(now + 10_000_000, now), Some(std::time::Duration::ZERO), "a clock step back");
}

/// Reads this PC's tables (run with `cargo test -- --ignored`).
#[test]
#[ignore]
fn lists_this_pc() {
    let inv = read();
    assert_eq!(inv.status, Status::Full);
    for proto in ["TCP4", "TCP6", "UDP4", "UDP6"] {
        assert!(inv.rows.iter().any(|r| protocol_text(r) == proto), "no {proto} row");
    }
    assert!(
        inv.rows.iter().any(|r| r.pid == 4 && r.local.port() == 445 && r.state == Some(TcpState::Listening)),
        "System listens on 445"
    );
    for r in &inv.rows {
        let e = exposure(r);
        if r.state == Some(TcpState::Listening) || r.proto == Proto::Udp {
            assert_ne!(e, Exposure::Unspecified, "{r:?}");
        }
    }
    assert!(inv.ages.len() * 2 > inv.rows.len(), "most sockets carry Windows' creation time");
    println!("{} rows, {} with a creation time; {}", inv.rows.len(), inv.ages.len(), status_line(Some(&inv)));
}

/// Reads this PC's running services and a system file's description
/// (run with `cargo test -- --ignored`).
#[test]
#[ignore]
fn names_services_and_descriptions_on_this_pc() {
    let inv = read();
    assert!(inv.services.values().flatten().any(|s| s == "RpcSs"), "RpcSs runs in a svchost");
    let svchost = r"C:\Windows\System32\svchost.exe";
    let description = crate::file_description::file_description(svchost).expect("svchost.exe has a description");
    println!("{svchost}: {description}; {} processes run services", inv.services.len());
}
