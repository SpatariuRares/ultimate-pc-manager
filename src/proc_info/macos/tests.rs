//! Tests for `crate::proc_info::macos`.

use super::*;

/// A `KERN_PROCARGS2` buffer as the kernel gives it: argc, the
/// executable path padded with NULs, the arguments, the environment,
/// then the loader's own strings after an empty one.
fn procargs(argc: i32, exec: &str, words: &[&str], apple: &[&str]) -> Vec<u8> {
    let mut buf = argc.to_ne_bytes().to_vec();
    buf.extend_from_slice(exec.as_bytes());
    buf.extend_from_slice(&[0, 0, 0, 0]);
    for w in words {
        buf.extend_from_slice(w.as_bytes());
        buf.push(0);
    }
    buf.push(0);
    for w in apple {
        buf.extend_from_slice(w.as_bytes());
        buf.push(0);
    }
    buf
}

#[test]
fn the_arguments_and_the_environment_are_read_from_a_captured_argument_buffer() {
    let buf = procargs(
        3,
        "/usr/bin/grep",
        &["grep", "-r", "two words", "PATH=/usr/bin:/bin", "LANG=en_US.UTF-8", "EMPTY="],
        &["executable_path=/usr/bin/grep", "ptr_munge="],
    );
    let (args, env) = parse_procargs(&buf).unwrap();
    assert_eq!(args, ["grep", "-r", "two words"]);
    assert_eq!(
        env,
        [("PATH".into(), "/usr/bin:/bin".into()), ("LANG".into(), "en_US.UTF-8".into()), ("EMPTY".into(), String::new())]
    );
}

#[test]
fn a_process_without_environment_has_only_its_arguments() {
    let (args, env) = parse_procargs(&procargs(1, "/sbin/launchd", &["/sbin/launchd"], &[])).unwrap();
    assert_eq!(args, ["/sbin/launchd"]);
    assert!(env.is_empty());
}

#[test]
fn a_short_or_empty_buffer_is_not_a_command_line() {
    assert_eq!(parse_procargs(&[]), None);
    assert_eq!(parse_procargs(&[1, 0]), None);
    assert_eq!(parse_procargs(&0i32.to_ne_bytes()), None);
}

/// The first bytes of a thin 64-bit Mach-O file for `cputype`.
fn thin(cputype: u32) -> Vec<u8> {
    let mut h = 0xfeed_facf_u32.to_le_bytes().to_vec();
    h.extend_from_slice(&cputype.to_le_bytes());
    h.extend_from_slice(&[0; 24]);
    h
}

/// The first bytes of a universal file holding the `cputypes`.
fn fat(cputypes: &[u32]) -> Vec<u8> {
    let mut h = 0xcafe_babe_u32.to_be_bytes().to_vec();
    h.extend_from_slice(&(cputypes.len() as u32).to_be_bytes());
    for &c in cputypes {
        h.extend_from_slice(&c.to_be_bytes());
        h.extend_from_slice(&[0; 16]);
    }
    h
}

const ARM64: u32 = 0x0100_000c;
const X86_64: u32 = 0x0100_0007;

#[test]
fn the_architecture_comes_from_the_mach_o_header() {
    assert_eq!(architecture_of(&thin(ARM64), false, "ARM64"), "ARM64");
    assert_eq!(architecture_of(&thin(X86_64), false, "x64"), "x64");
    assert_eq!(architecture_of(b"#!/bin/sh\n", false, "ARM64"), "");
    assert_eq!(architecture_of(&[], false, "ARM64"), "");
}

#[test]
fn a_universal_program_runs_as_the_machine_unless_it_is_translated() {
    let both = fat(&[X86_64, ARM64]);
    assert_eq!(architecture_of(&both, false, "ARM64"), "ARM64");
    assert_eq!(architecture_of(&both, false, "x64"), "x64");
    assert_eq!(architecture_of(&fat(&[X86_64]), false, "ARM64"), "x64", "only Intel inside");
}

#[test]
fn a_translated_process_shows_as_intel() {
    assert_eq!(architecture_of(&fat(&[X86_64, ARM64]), true, "ARM64"), "x64");
    assert_eq!(architecture_of(&thin(X86_64), true, "ARM64"), "x64");
}

#[test]
fn the_name_comes_from_the_executable_path_when_the_short_name_is_missing_or_stale() {
    let helper = "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper (Renderer)";
    assert_eq!(display_name("Google Chrome He", helper), "Google Chrome Helper (Renderer)", "cut short");
    assert_eq!(display_name("", "/usr/sbin/syslogd"), "syslogd", "missing");
    assert_eq!(display_name("deleted", "/usr/libexec/trustd"), "trustd", "stale");
    assert_eq!(display_name("kernel_task", ""), "kernel_task", "no path: kept");
    assert_eq!(display_name("zsh", "/bin/zsh"), "zsh");
}

/// A `socket_fdinfo` as the kernel lays it out (792 bytes): the family
/// at 184, the kind at 256 and the protocol's own facts from 264.
fn socket(family: i32, kind: i32, fill: impl Fn(&mut [u8])) -> Vec<u8> {
    let mut b = vec![0u8; 792];
    b[184..188].copy_from_slice(&family.to_ne_bytes());
    b[256..260].copy_from_slice(&kind.to_ne_bytes());
    fill(&mut b[264..]);
    b
}

/// An IPv4 `in_sockinfo` (ports in network order in their words).
fn inet4(p: &mut [u8], local: [u8; 4], lport: u16, remote: [u8; 4], fport: u16) {
    p[0..2].copy_from_slice(&fport.to_be_bytes());
    p[4..6].copy_from_slice(&lport.to_be_bytes());
    p[24] = 1;
    p[44..48].copy_from_slice(&remote);
    p[60..64].copy_from_slice(&local);
}

#[test]
fn a_tcp_socket_is_named_with_its_addresses_and_state() {
    let listening = socket(2, 2, |p| {
        inet4(p, [127, 0, 0, 1], 8080, [0; 4], 0);
        p[80..84].copy_from_slice(&1i32.to_ne_bytes());
    });
    assert_eq!(socket_name(&listening).as_deref(), Some("TCP 127.0.0.1:8080 listening"));
    let connected = socket(2, 2, |p| {
        inet4(p, [192, 168, 1, 5], 50123, [1, 1, 1, 1], 443);
        p[80..84].copy_from_slice(&4i32.to_ne_bytes());
    });
    assert_eq!(socket_name(&connected).as_deref(), Some("TCP 192.168.1.5:50123 -> 1.1.1.1:443 (established)"));
}

#[test]
fn udp_ipv6_and_unix_sockets_are_named() {
    let udp = socket(2, 1, |p| inet4(p, [0, 0, 0, 0], 5353, [0; 4], 0));
    assert_eq!(socket_name(&udp).as_deref(), Some("UDP 0.0.0.0:5353"));
    let v6 = socket(30, 1, |p| {
        p[4..6].copy_from_slice(&53u16.to_be_bytes());
        p[24] = 2;
        p[63] = 1;
    });
    assert_eq!(socket_name(&v6).as_deref(), Some("UDP [::1]:53"));
    let unix = socket(1, 3, |p| p[18..34].copy_from_slice(b"/var/run/syslog\0"));
    assert_eq!(socket_name(&unix).as_deref(), Some("Unix socket /var/run/syslog"));
    let nameless = socket(1, 3, |_| {});
    assert_eq!(socket_name(&nameless).as_deref(), Some("Unix socket"));
    assert_eq!(socket_name(&[0; 10]), None, "too short");
}

#[test]
fn the_priority_class_comes_from_the_nice_value() {
    let classes: Vec<&str> = [-20, -10, -5, 0, 5, 10, 19].into_iter().map(class_of_nice).collect();
    assert_eq!(classes, ["High", "High", "Above normal", "Normal", "Below normal", "Low", "Low"]);
}

#[test]
fn the_translated_flag_marks_a_rosetta_process() {
    assert!(is_translated(0x0002_0000 | 0x4));
    assert!(!is_translated(0x4));
}

/// The tests' own process, a process of root's, and the reads of both.
fn me() -> u32 {
    std::process::id()
}

#[test]
fn real_mac_this_test_process_is_found_with_a_path_and_arm64() {
    // Spend CPU so the process has a time to show, in real seconds.
    let start = std::time::Instant::now();
    let mut x = 0u64;
    while start.elapsed() < std::time::Duration::from_millis(200) {
        x = std::hint::black_box(x.wrapping_add(1));
    }
    let all = counts(&mut Vec::new());
    let c = all.get(&me()).expect("this process is listed");
    assert!(c.threads >= 1, "{c:?}");
    assert!(c.working_set > 0 && c.cpu_time >= std::time::Duration::from_millis(150), "{c:?}");
    // The loop above runs in user mode, but the times are the whole process's:
    // tests running in parallel threads add kernel time of their own.
    assert!(c.cpu_time >= c.user_time && c.user_time >= std::time::Duration::from_millis(150), "{c:?}");
    assert!(c.handles >= 3, "stdin, stdout, stderr: {c:?}");
    assert!(!c.suspended);
    assert!(!exe_path(me()).unwrap_or_default().is_empty());
    #[cfg(target_arch = "aarch64")]
    assert_eq!(identity(me()), ("ARM64", 0));
    // A CI runner may start the tests at another nice value, so the class is the
    // one of the nice value the OS itself reports for this process.
    let nice = unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) };
    assert_eq!(priority_class(me()), Some(class_of_nice(nice)));
}

#[test]
fn real_mac_the_command_line_environment_and_working_folder_of_this_process_are_read() {
    let (cmd, env) = command_line_and_environment(me());
    let cmd = cmd.unwrap();
    let program = std::env::current_exe().unwrap();
    let program = program.file_name().unwrap().to_string_lossy();
    assert!(cmd.split(' ').next().unwrap().ends_with(&*program), "{cmd}");
    assert!(env.unwrap().iter().any(|(k, _)| k == "PATH"));
    let here = std::env::current_dir().unwrap();
    assert_eq!(working_folder(me()).map(std::path::PathBuf::from), Some(here));
}

#[test]
fn real_mac_the_open_files_and_sockets_of_this_process_are_listed() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let dir = std::env::temp_dir().join(format!("upm-open-{}", me()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("held.txt");
    let file = std::fs::File::create(&path).unwrap();
    let list = open_resources(me(), std::time::Duration::from_millis(100)).unwrap();
    let held = std::fs::canonicalize(&path).unwrap().to_string_lossy().into_owned();
    assert!(list.iter().any(|r| r.kind == super::super::ResourceKind::File && r.name == held), "{list:?}");
    let name = format!("TCP 127.0.0.1:{port} listening");
    assert!(list.iter().any(|r| r.kind == super::super::ResourceKind::Socket && r.name == name), "{list:?}");
    drop((file, listener));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn real_mac_another_users_process_is_refused_not_empty() {
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let (cmd, env) = command_line_and_environment(1);
    assert_eq!(cmd, Err(super::super::Missing::Denied));
    assert_eq!(env, Err(super::super::Missing::Denied));
    assert_eq!(open_resources(1, std::time::Duration::from_millis(100)), Err(super::super::Missing::Denied));
}

#[test]
fn real_mac_a_process_that_has_gone_reads_as_exited() {
    let mut child = std::process::Command::new("/usr/bin/true").spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    let (cmd, _) = command_line_and_environment(pid);
    assert_eq!(cmd, Err(super::super::Missing::Exited));
}
