//! Tests for `crate::addons::connections::page`.

use super::*;
use crate::addons::connections::inventory::{Proto, TcpState};

#[test]
fn the_page_subtitle_is_connection_management() {
    assert_eq!(tr(SUBTITLE), "Connection Management");
}

fn procs() -> Vec<ProcRow> {
    vec![
        ProcRow { pid: 1868, name: "svchost.exe".into(), exe: r"C:\Windows\System32\svchost.exe".into(), user: "NETWORK SERVICE".into(), ..Default::default() },
        ProcRow { pid: 777, name: "locked.exe".into(), ..Default::default() },
    ]
}

fn by_pid(p: &[ProcRow]) -> HashMap<u32, &ProcRow> {
    p.iter().map(|r| (r.pid, r)).collect()
}

#[test]
fn the_owner_comes_from_the_samples_and_unknown_fills_the_gaps() {
    let p = procs();
    let m = by_pid(&p);
    assert_eq!(
        owner(1868, &m),
        Owner { name: "svchost.exe".into(), exe: r"C:\Windows\System32\svchost.exe".into(), user: "NETWORK SERVICE".into() }
    );
    assert_eq!(owner(777, &m), Owner { name: "locked.exe".into(), exe: String::new(), user: tr(UNKNOWN).into() });
    assert_eq!(owner(4242, &m), Owner { name: tr(UNKNOWN).into(), exe: String::new(), user: tr(UNKNOWN).into() });
    assert_eq!(owner(4, &m).name, "System");
    assert_eq!(owner(0, &m).name, "System Idle Process");
}

fn local_sockets() -> Vec<IpcSocket> {
    use crate::addons::connections::inventory::{IpcKind, IpcName, IpcState};
    vec![
        IpcSocket { kind: IpcKind::Stream, state: IpcState::Listening, name: IpcName::Path(b"/run/dbus/system_bus_socket".to_vec()), pid: 640 },
        IpcSocket { kind: IpcKind::Datagram, state: IpcState::Unconnected, name: IpcName::Abstract(b"evil\nname\xff".to_vec()), pid: inventory::UNKNOWN_PID },
        IpcSocket { kind: IpcKind::SeqPacket, state: IpcState::Connected, name: IpcName::Unnamed, pid: 1868 },
    ]
}

#[test]
fn a_local_socket_fills_application_type_state_and_its_escaped_name() {
    let p = procs();
    let [dbus, odd, unnamed] = <[IpcSocket; 3]>::try_from(local_sockets()).unwrap();
    let c = ipc_cells(&dbus, &owner(640, &by_pid(&p)), "dbus-daemon (dbus.service)");
    assert_eq!(
        c,
        Cells {
            application: "dbus-daemon (dbus.service)".into(),
            detail: "PID 640".into(),
            protocol: "Stream",
            state: "Listening",
            local: "/run/dbus/system_bus_socket".into(),
            remote: "\u{2014}".into(),
            exposure: "Local IPC",
        }
    );
    let c = ipc_cells(&odd, &owner(odd.pid, &by_pid(&p)), tr(UNKNOWN));
    assert_eq!((c.protocol, c.state, c.local.as_str(), c.detail.as_str()), ("Datagram", "Unconnected", "@evil\\nname\\xff", ""));
    let c = ipc_cells(&unnamed, &owner(1868, &by_pid(&p)), "Service Host");
    assert_eq!((c.protocol, c.state, c.local.as_str()), ("Seq packet", "Connected", "(unnamed)"));
}

#[test]
fn find_looks_through_the_local_sockets_by_application_then_name() {
    let p = procs();
    let all: Vec<Cells> = local_sockets()
        .iter()
        .map(|s| ipc_cells(s, &owner(s.pid, &by_pid(&p)), if s.pid == 640 { "dbus-daemon" } else { "svchost.exe" }))
        .collect();
    assert_eq!(scope::shown_ipc(&all, ""), [0, 2, 1], "dbus-daemon, then svchost.exe by name: (unnamed) before @evil");
    assert_eq!(scope::shown_ipc(&all, "system_bus"), [0]);
    assert_eq!(scope::shown_ipc(&all, "pid 1868"), [2]);
    assert!(scope::shown_ipc(&all, "nothing").is_empty());
}

#[test]
fn the_local_ipc_scope_draws_the_local_sockets_not_the_connections() {
    let conn = Row { proto: Proto::Tcp, local: "0.0.0.0:22".parse().unwrap(), remote: None, state: Some(TcpState::Listening), pid: 700 };
    let mut inv = inventory::assemble([Ok(vec![conn.clone()]), Ok(vec![]), Ok(vec![]), Ok(vec![])]);
    inv.ipc = local_sockets();
    let (settings, sample) = (crate::settings::Settings::default(), crate::sampler::Snapshot::default());
    let mut prefs = Prefs { scope: Scope::LocalIpc, ..Prefs::default() };
    let mut state = TableState { selected: Some(groups::key(&conn)), ..Default::default() };
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    for find in ["", "dbus", "no such socket"] {
        let mut find = find.to_string();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                draw_scopes(ui, &inv, &mut prefs.scope, &mut find);
                draw(ui, &mut PageContext::new(&settings, &sample), Some(&inv), &mut state, &mut prefs, &mut find)
            });
        });
    }
    assert_eq!(prefs.scope, Scope::LocalIpc);
}

/// Draws the page once over `rows`.
fn draw_over(rows: Vec<Row>, state: &mut TableState) {
    let inv = inventory::assemble([Ok(rows), Ok(vec![]), Ok(vec![]), Ok(vec![])]);
    let (settings, sample) = (crate::settings::Settings::default(), crate::sampler::Snapshot::default());
    let (mut prefs, mut find) = (Prefs::default(), String::new());
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            draw(ui, &mut PageContext::new(&settings, &sample), Some(&inv), state, &mut prefs, &mut find)
        });
    });
}

#[test]
fn the_selected_connection_stays_selected_while_it_exists() {
    let conn = Row {
        proto: Proto::Tcp,
        local: "192.168.1.5:50000".parse().unwrap(),
        remote: Some("160.79.104.10:443".parse().unwrap()),
        state: Some(TcpState::Established),
        pid: 20,
    };
    let other = Row { proto: Proto::Udp, local: "0.0.0.0:5353".parse().unwrap(), remote: None, state: None, pid: 4 };
    let mut state = TableState { selected: Some(groups::key(&conn)), ..Default::default() };
    // A new reading: another row first, the connection now closing.
    draw_over(vec![other.clone(), Row { state: Some(TcpState::CloseWait), ..conn.clone() }], &mut state);
    assert_eq!(state.selected, Some(groups::key(&conn)));
    // The connection is gone.
    draw_over(vec![other], &mut state);
    assert_eq!(state.selected, None);
}

/// Names read from a fixed set of descriptions, counting the reads.
fn names_from(descriptions: &[(&'static str, &'static str)]) -> (AppNames, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    let reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = reads.clone();
    let table: HashMap<&str, &str> = descriptions.iter().copied().collect();
    let names = AppNames::new(move |exe| {
        counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        table.get(exe).map(|d| d.to_string())
    });
    (names, reads)
}

#[test]
fn the_application_is_the_file_description_read_once_per_path() {
    let (mut names, reads) = names_from(&[(r"C:\Windows\System32\svchost.exe", "Host Process for Windows Services")]);
    let p = procs();
    let svchost = owner(1868, &by_pid(&p));
    assert_eq!(names.name(&svchost), "Host Process for Windows Services");
    assert_eq!(names.name(&svchost), "Host Process for Windows Services");
    assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn the_executable_name_stands_in_for_a_missing_description() {
    let (mut names, reads) = names_from(&[(r"C:\Tools\blank.exe", "  ")]);
    let blank = Owner { name: "blank.exe".into(), exe: r"C:\Tools\blank.exe".into(), user: tr(UNKNOWN).into() };
    let pathless = Owner { name: "locked.exe".into(), exe: String::new(), user: tr(UNKNOWN).into() };
    assert_eq!(names.name(&blank), "blank.exe");
    assert_eq!(names.name(&blank), "blank.exe");
    assert_eq!(names.name(&pathless), "locked.exe");
    assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 1, "a path is read once, an empty one never");
}

#[test]
fn a_service_host_names_the_services_it_runs() {
    let svchost = Owner { name: "svchost.exe".into(), exe: r"C:\Windows\System32\svchost.exe".into(), user: tr(UNKNOWN).into() };
    let services = vec!["RpcEptMapper".to_string(), "RpcSs".to_string()];
    assert_eq!(application_text("Service Host", &svchost, Some(&services), true), "Service Host (RpcEptMapper, RpcSs)");
    assert_eq!(application_text("Service Host", &svchost, None, true), "Service Host");
    let vmms = Owner { name: "vmms.exe".into(), exe: r"C:\Windows\System32\vmms.exe".into(), user: tr(UNKNOWN).into() };
    assert_eq!(
        application_text("Virtual Machine Management Service", &vmms, Some(&vec!["vmms".to_string()]), true),
        "Virtual Machine Management Service"
    );
}

#[test]
fn a_process_in_a_systemd_unit_is_named_with_and_grouped_by_its_unit() {
    use super::super::groups::arrange;
    use super::super::inventory::{Proto, Row, TcpState};
    let sshd = Owner { name: "sshd".into(), exe: "/usr/bin/sshd".into(), user: tr(UNKNOWN).into() };
    let unit = vec!["sshd.service".to_string()];
    assert_eq!(application_text("sshd", &sshd, Some(&unit), false), "sshd (sshd.service)");
    assert_eq!(application_text("sshd", &sshd, None, false), "sshd", "outside a unit: the program alone");
    // Rows of the unit's processes sort together under its text; a
    // session process of the same program stands apart.
    let row = |port: u16, pid: u32| Row {
        proto: Proto::Tcp,
        local: format!("0.0.0.0:{port}").parse().unwrap(),
        remote: None,
        state: Some(TcpState::Listening),
        pid,
    };
    let rows = [row(22, 700), row(2222, 5000), row(23, 701)];
    let services: std::collections::HashMap<u32, Vec<String>> = [(700, unit.clone()), (701, unit.clone())].into();
    let groups = arrange(&rows, 0..3, SortColumn::Application, false, false, |r| {
        application_text("sshd", &sshd, services.get(&r.pid), false)
    });
    assert_eq!(groups[0].rows, [1, 0, 2]);
}

#[cfg(target_os = "linux")]
#[test]
fn on_linux_every_process_is_named_with_its_unit() {
    let sshd = Owner { name: "sshd".into(), exe: "/usr/bin/sshd".into(), user: tr(UNKNOWN).into() };
    assert_eq!(application("sshd", &sshd, Some(&vec!["sshd.service".to_string()])), "sshd (sshd.service)");
}

#[test]
fn the_columns_leave_room_for_exposure() {
    for width in [700.0, 760.0, 1200.0] {
        let w = column_widths(width);
        let used: f32 = w.iter().sum::<f32>() + 6.0 * 8.0;
        assert!(used + EXPOSURE_WIDTH <= width + 0.5, "width {width}: {used} used");
    }
}

#[test]
fn a_tcp_row_fills_the_six_columns() {
    let p = procs();
    let row = Row {
        proto: Proto::Tcp,
        local: "[2a02::5]:50123".parse().unwrap(),
        remote: Some("[2a00:1450::200e]:443".parse().unwrap()),
        state: Some(TcpState::Established),
        pid: 1868,
    };
    let c = cells(&row, &owner(1868, &by_pid(&p)), "Service Host (CryptSvc)");
    assert_eq!(
        c,
        Cells {
            application: "Service Host (CryptSvc)".into(),
            detail: "C:\\Windows\\System32\\svchost.exe \u{b7} PID 1868".into(),
            protocol: "TCP6",
            state: "Established",
            local: "[2a02::5]:50123".into(),
            remote: "[2a00:1450::200e]:443 \u{b7} HTTPS".into(),
            exposure: "Internet",
        }
    );
}

#[test]
fn a_listener_row_shows_its_port_and_service() {
    let p = procs();
    let row = Row { proto: Proto::Tcp, local: "[::]:445".parse().unwrap(), remote: None, state: Some(TcpState::Listening), pid: 4 };
    assert_eq!(cells(&row, &owner(4, &by_pid(&p)), "System").remote, "445 \u{b7} SMB");
}

#[test]
fn a_udp_row_is_a_datagram_with_a_dash_for_remote() {
    let p = procs();
    let row = Row { proto: Proto::Udp, local: "0.0.0.0:5353".parse().unwrap(), remote: None, state: None, pid: 4242 };
    let c = cells(&row, &owner(4242, &by_pid(&p)), tr(UNKNOWN));
    assert_eq!((c.protocol, c.state, c.remote.as_str()), ("UDP4", "Datagram", "\u{2014}"));
    assert_eq!((c.application.as_str(), c.detail.as_str()), (tr(UNKNOWN), "PID 4242"));
    assert_eq!(c.exposure, "All interfaces");
}

#[test]
fn a_row_whose_owner_the_system_does_not_tell_shows_unknown_and_no_pid() {
    let row = Row { proto: Proto::Tcp, local: "10.0.0.2:22".parse().unwrap(), remote: None, state: Some(TcpState::Listening), pid: inventory::UNKNOWN_PID };
    let own = owner(row.pid, &HashMap::new());
    let c = cells(&row, &own, &own.name);
    assert_eq!((c.application.as_str(), c.detail.as_str(), own.user.as_str()), (tr(UNKNOWN), "", tr(UNKNOWN)));
}
