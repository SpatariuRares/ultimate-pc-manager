use super::*;
use crate::fs_root::fixture;

fn counts_of_fixture(pid: u32) -> Counts {
    counts_in(&fixture("desktop")).remove(&pid).unwrap_or_else(|| panic!("no process {pid}"))
}

#[test]
fn the_facts_of_the_users_process_are_filled() {
    let c = counts_of_fixture(1000);
    assert_eq!(c.threads, 5);
    assert_eq!(c.handles, 3, "the open files");
    assert_eq!(c.session, 1000);
    assert_eq!(c.page_faults, 1230, "minor and major faults");
    assert_eq!((c.user_time, c.kernel_time, c.cpu_time), (Duration::from_millis(1500), Duration::from_millis(500), Duration::from_secs(2)));
    assert_eq!((c.working_set, c.peak_mem), (160_000 * 1024, 200_000 * 1024));
    assert_eq!((c.private_ws, c.commit), (90_000 * 1024, 300_000 * 1024));
    assert_eq!((c.io_read, c.io_write, c.io_read_ops, c.io_write_ops), (5000, 3000, 40, 20), "the I/O counters");
    assert_eq!(c.created, 123_456 * 100_000, "the start time, in 100 ns units");
    assert!(!c.suspended);
}

#[test]
fn the_memory_column_shows_each_processs_private_memory() {
    // Not the resident set: it counts the shared libraries and memory in
    // every process that maps them, so a tree's sum passes the RAM in use.
    let root = fixture("desktop");
    assert_eq!(memory_in(&root, 1000), Some(90_000 * 1024), "RssAnon, not VmRSS");
    assert_eq!(memory_in(&root, 1003), Some(2_000 * 1024), "status is public, so another user's process has it too");
}

#[test]
fn the_facts_that_need_permission_are_hidden_for_another_users_process() {
    let c = counts_of_fixture(1003);
    // Public facts are still there...
    assert_eq!((c.threads, c.working_set), (1, 5000 * 1024));
    // ...the ones the kernel keeps for the owner are not.
    assert_eq!(c.handles, 0);
    assert_eq!((c.io_read, c.io_write, c.io_read_ops, c.io_write_ops), (0, 0, 0, 0));
    assert_eq!(ProcFiles::new(&fixture("desktop"), 1003).architecture(), "");
    assert_eq!(ProcFiles::new(&fixture("desktop"), 1003).open_files(), None);
}

#[test]
fn the_architecture_comes_from_the_executables_elf_header() {
    let root = fixture("desktop");
    assert_eq!(identity_in(&root, 1000), ("x64", 0));
    assert_eq!(identity_in(&root, 1001), ("ARM", 0), "a 32-bit ARM program");
    assert_eq!(identity_in(&root, 1002), ("ARM64", 0));
    assert_eq!(identity_in(&root, 4_000_000), ("", 0), "a process that is not there");
    let mut header = [0u8; 20];
    assert_eq!(architecture_of(&header), "", "not an ELF file");
    header[..4].copy_from_slice(b"\x7fELF");
    header[5] = 1;
    header[18] = 3;
    assert_eq!(architecture_of(&header), "x86");
    header[5] = 2;
    (header[18], header[19]) = (0, 62);
    assert_eq!(architecture_of(&header), "x64", "a big-endian header is read big-endian");
}

fn identity_in(root: &FsRoot, pid: u32) -> (&'static str, u16) {
    (ProcFiles::new(root, pid).architecture(), 0)
}

#[test]
fn a_process_in_a_desktop_app_scope_is_an_app_and_a_service_is_background() {
    let w = windows_in(&fixture("desktop"));
    assert!(w.apps.contains(&1000), "app-*.scope");
    for background in [1001, 1002, 1003] {
        assert!(!w.apps.contains(&background), "{background}");
    }
    assert!(w.hung.is_empty(), "no hung-window check on Linux: Not responding stays hidden");
}

#[test]
fn an_apps_desktop_id_is_read_from_its_scope_or_service() {
    let id = |cgroup: &str| app_id_of(cgroup);
    let user = "/user.slice/user-1000.slice/user@1000.service/app.slice/";
    assert_eq!(id(&format!("{user}app-com.microsoft.VSCode-53221.scope")).as_deref(), Some("com.microsoft.VSCode"));
    assert_eq!(id(&format!("{user}app-google\\x2dchrome@3f2a.service")).as_deref(), Some("google-chrome"), "systemd's escaped dash");
    assert_eq!(id(&format!("{user}app-gnome-firefox-4242.scope")).as_deref(), Some("firefox"), "the launcher before the id");
    assert_eq!(id(&format!("{user}app-flatpak-org.mozilla.firefox-77.scope")).as_deref(), Some("org.mozilla.firefox"));
    assert_eq!(id(&format!("{user}app-limine\\x2dsnapper\\x2dnotify@autostart.service")).as_deref(), Some("limine-snapper-notify"));
    assert_eq!(id(&format!("{user}app-org.kde.dolphin@0a1b.service")).as_deref(), Some("org.kde.dolphin"));
    assert_eq!(id("/user.slice/user-1000.slice/user@1000.service/session.slice/pipewire.service"), None, "a service is no app");
    assert_eq!(id("/system.slice/sshd.service"), None);
    assert_eq!(id(&format!("{user}app-\\x2fhome\\x2fme\\x2forca\\x2dlinux.appimage@1a2b.service")), None, "an AppImage's path is no desktop id");
}

#[test]
fn an_app_carries_its_desktop_id_and_a_background_process_none() {
    let w = windows_in(&fixture("desktop"));
    assert_eq!(w.app_ids.get(&1000).map(String::as_str), Some("firefox"));
    assert!(!w.app_ids.contains_key(&1001), "a service has no desktop id");
    assert!(!w.app_ids.contains_key(&1004), "an app found without a scope has no id from it");
}

#[test]
fn without_a_user_session_in_the_cgroups_a_display_without_a_terminal_makes_an_app() {
    let w = windows_in(&fixture("desktop"));
    assert!(w.apps.contains(&1004), "a user, no terminal, a display");
    assert!(!w.apps.contains(&1005), "a terminal makes it a command, not an app");
}

#[test]
fn the_cgroup_of_either_hierarchy_is_found() {
    assert_eq!(cgroup_path("0::/a/b.slice/c.scope\n").as_deref(), Some("/a/b.slice/c.scope"));
    let v1 = "12:cpu,cpuacct:/user\n1:name=systemd:/user.slice/app-x-1.scope\n";
    assert_eq!(cgroup_path(v1).as_deref(), Some("/user.slice/app-x-1.scope"));
    assert_eq!(cgroup_path("12:cpu:/user\n"), None);
}

#[test]
fn a_daemon_hosts_the_systemd_unit_of_its_cgroup() {
    assert_eq!(service_unit_of("/system.slice/ssh.service"), Some("ssh.service"));
    assert_eq!(service_unit_of("/user.slice/user-1000.slice/user@1000.service/session.slice/pipewire.service"), Some("pipewire.service"));
    assert_eq!(service_unit_of("/user.slice/user-1000.slice/user@1000.service/app.slice/app-gnome-x-1.service"), None, "a desktop application is an app");
    assert_eq!(service_unit_of("/user.slice/user-1000.slice/session-3.scope"), None);
    assert_eq!(service_unit_of("/system.slice/docker.service/kubepods"), None, "only the unit itself");
    let hosted = hosted_units_in(&fixture("desktop"));
    assert_eq!(hosted, [(1001, "pipewire.service".to_string()), (1003, "ssh.service".to_string())]);
}

#[test]
fn the_host_of_a_unit_is_the_lowest_pid_of_its_processes() {
    let hosted = hosted_units_in(&fixture("units"));
    assert_eq!(hosted, [(100, "pipewire.service".to_string()), (300, "nginx.service".to_string())]);
}

#[test]
fn a_stopped_process_is_suspended_and_others_are_not() {
    assert!(counts_of_fixture(1002).suspended, "state T");
    assert!(!counts_of_fixture(1000).suspended);
    let mut rows = [crate::sampler::ProcRow { pid: 1002, ..Default::default() }, crate::sampler::ProcRow { pid: 1000, ..Default::default() }];
    let counts = counts_in(&fixture("desktop"));
    let windows = windows_in(&fixture("desktop"));
    for row in rows.iter_mut() {
        let stopped = counts.get(&row.pid).is_some_and(|c| c.suspended);
        row.status = super::super::status_of(stopped, windows.hung.contains(&row.pid)).into();
    }
    assert_eq!((rows[0].status.as_str(), rows[1].status.as_str()), ("Suspended", "Running"));
}

#[test]
fn the_priority_class_comes_from_the_nice_value_and_policy() {
    let root = fixture("desktop");
    assert_eq!(priority_class_in(&root, 1000), Some("Normal"));
    assert_eq!(priority_class_in(&root, 1007), Some("High"), "nice -12");
    assert_eq!(priority_class_in(&root, 1008), Some("Below normal"), "nice 5");
    assert_eq!(priority_class_in(&root, 1002), Some("Low"), "nice 19");
    assert_eq!(priority_class_in(&root, 1001), Some("Above normal"), "nice -5");
    assert_eq!(priority_class_in(&root, 1006), Some("Realtime"), "a real-time policy, whatever the name");
    assert_eq!(priority_class_in(&root, 4_000_000), None);
    assert_eq!(counts_of_fixture(1000).base_priority, 8);
}

#[test]
fn a_name_with_a_parenthesis_does_not_shift_the_fields() {
    let c = counts_of_fixture(1006);
    assert_eq!((c.session, c.threads), (1006, 1));
}

#[test]
fn the_command_line_and_the_environment_are_read_from_proc() {
    let root = fixture("desktop");
    let (cmd, env) = command_line_and_environment_in(&root, 1000);
    assert_eq!(cmd.as_deref(), Ok("/usr/lib/firefox/firefox --new-window https://example.org"));
    assert_eq!(env.unwrap()[1], ("WAYLAND_DISPLAY".to_string(), "wayland-0".to_string()));
    let (cmd, env) = command_line_and_environment_in(&root, 1003);
    assert_eq!(cmd.as_deref(), Ok("sshd: /usr/sbin/sshd -D"), "the command line is public");
    assert_eq!(env, Err(Missing::Unavailable), "the environment is not there to read");
    assert_eq!(command_line_and_environment_in(&root, 4_000_000), (Err(Missing::Exited), Err(Missing::Exited)));
}

#[test]
fn only_numbered_folders_are_processes() {
    let counts = counts_in(&fixture("desktop"));
    let mut pids: Vec<u32> = counts.keys().copied().collect();
    pids.sort();
    assert_eq!(pids, [1000, 1001, 1002, 1003, 1004, 1005, 1006, 1007, 1008]);
}

#[test]
fn the_working_folder_and_the_program_are_read_through_their_links() {
    use std::os::unix::fs::symlink;
    let dir = std::env::temp_dir().join(format!("upm-proc-links-{}", std::process::id()));
    let process = dir.join("proc/42");
    std::fs::create_dir_all(&process).unwrap();
    symlink("/home/user/project", process.join("cwd")).unwrap();
    symlink("/usr/bin/tool", process.join("exe")).unwrap();
    let root = FsRoot::at(&dir);
    let files = ProcFiles::new(&root, 42);
    assert_eq!(files.cwd(), Some(PathBuf::from("/home/user/project")));
    assert_eq!(files.exe(), Some(PathBuf::from("/usr/bin/tool")));
    assert_eq!(ProcFiles::new(&root, 43).cwd(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A `/proc` of process 42 with descriptors and the socket tables.
fn resources_root(name: &str) -> PathBuf {
    use std::os::unix::fs::symlink;
    let dir = std::env::temp_dir().join(format!("upm-proc-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let fd = dir.join("proc/42/fd");
    std::fs::create_dir_all(&fd).unwrap();
    std::fs::create_dir_all(dir.join("proc/net")).unwrap();
    for (n, target) in [
        ("0", "/dev/null"),
        ("1", "/home/user/notes.txt"),
        ("2", "socket:[111]"),
        ("3", "socket:[222]"),
        ("4", "pipe:[333]"),
        ("5", "anon_inode:[eventpoll]"),
        ("6", "socket:[999]"),
        ("7", "socket:[444]"),
        ("10", "/var/log/app.log"),
    ] {
        symlink(target, fd.join(n)).unwrap();
    }
    let tcp = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 111 1 0000 100 0 0 10 0\n   1: 0100007F:D2A4 0100007F:0050 01 00000000:00000000 00:00000000 00000000  1000        0 222 1 0000 100 0 0 10 0\n";
    std::fs::write(dir.join("proc/net/tcp"), tcp).unwrap();
    std::fs::write(dir.join("proc/net/udp"), "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref pointer drops\n").unwrap();
    let tcp6 = "  sl  local_address rem_address st tx_queue rx_queue tr tm->when retrnsmt uid timeout inode\n   0: 00000000000000000000000001000000:0016 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000 0 0 555 1 0 100 0 0 10 0\n";
    std::fs::write(dir.join("proc/net/tcp6"), tcp6).unwrap();
    let unix = "Num       RefCount Protocol Flags    Type St Inode Path\n0000000000000000: 00000002 00000000 00010000 0001 01 444 /run/user/1000/bus\n";
    std::fs::write(dir.join("proc/net/unix"), unix).unwrap();
    dir
}

#[test]
fn the_open_files_sockets_and_pipes_are_listed_with_sockets_named_from_the_tables() {
    let dir = resources_root("resources");
    let list = open_resources_in(&FsRoot::at(&dir), 42).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let shown: Vec<(ResourceKind, &str)> = list.iter().map(|r| (r.kind, r.name.as_str())).collect();
    assert_eq!(
        shown,
        [
            (ResourceKind::File, "/dev/null"),
            (ResourceKind::File, "/home/user/notes.txt"),
            (ResourceKind::File, "/var/log/app.log"),
            (ResourceKind::Socket, "TCP 127.0.0.1:53924 -> 127.0.0.1:80 (established)"),
            (ResourceKind::Socket, "TCP 127.0.0.1:8080 listening"),
            (ResourceKind::Socket, "Unix socket /run/user/1000/bus"),
            (ResourceKind::Socket, "pipe:[333]"),
            (ResourceKind::Socket, "socket:[999]"),
        ],
        "sorted by kind and name; anonymous kernel objects left out; an unknown socket keeps the kernel's name"
    );
}

#[test]
fn a_process_in_another_network_namespace_names_its_sockets_from_its_own_tables() {
    let dir = resources_root("namespace");
    std::fs::create_dir_all(dir.join("proc/42/net")).unwrap();
    let own = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:0035 00000000:0000 0A 00000000:00000000 00:00000000 00000000  0        0 222 1 0000 100 0 0 10 0
";
    std::fs::write(dir.join("proc/42/net/tcp"), own).unwrap();
    let list = open_resources_in(&FsRoot::at(&dir), 42).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let names: Vec<&str> = list.iter().filter(|r| r.kind == ResourceKind::Socket).map(|r| r.name.as_str()).collect();
    assert!(names.contains(&"TCP 127.0.0.1:53 listening"), "inode 222 is in the process's own table: {names:?}");
    assert!(names.contains(&"socket:[111]"), "the host's table is not read for a file the namespace has: {names:?}");
    assert!(names.contains(&"Unix socket /run/user/1000/bus"), "a table it does not have falls back to /proc/net: {names:?}");
}

#[test]
fn an_ipv6_socket_is_named_with_its_address_and_port() {
    let mut names = HashMap::new();
    parse_inet_sockets(
        "h\n   0: 00000000000000000000000001000000:0016 00000000000000000000000000000000:0000 0A 0:0 0:0 0 0 0 555 1\n",
        "TCP",
        &mut names,
    );
    assert_eq!(names["555"], "TCP [::1]:22 listening");
}

#[test]
fn the_open_resources_of_a_gone_process_say_exited() {
    assert_eq!(open_resources_in(&fixture("desktop"), 4_000_000), Err(Missing::Exited));
}

#[test]
#[ignore = "reads the running system's /proc"]
fn the_view_fills_its_rows_from_the_system_read() {
    // On the running system: the test's own process is listed, its facts
    // are filled and its program is a known architecture.
    let mut rows = [crate::sampler::ProcRow { pid: std::process::id(), ..Default::default() }];
    super::super::Reader::default().fill(&mut rows);
    assert!(rows[0].threads >= 1 && rows[0].working_set > 0, "{:?}", rows[0].threads);
    assert_eq!(rows[0].status, "Running");
    assert!(!rows[0].arch.is_empty());
    assert!(!rows[0].priority.is_empty());
}
