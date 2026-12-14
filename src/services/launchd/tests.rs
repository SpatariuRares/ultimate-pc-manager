//! Tests for `crate::services::launchd`.

use super::*;
use crate::action_elevation::Spawned;
use crate::platform::{Launch, RecordingRunner, When};
use crate::system::System;

const SYSTEM: &str = "system = {\n\ttype = system\n\tsubdomains = {\n\t\tpid/22405\n\t}\n\n\tservices = {\n\
        \t\t     812      - \tcom.apple.mDNSResponder.reloaded\n\
        \t\t       0      - \tcom.example.helper\n\
        \t\t    4410      - \tcom.example.idle\n\
        \t\t       0   (pe) \tcom.apple.lskdd\n\
        \t}\n\n\tdisabled services = {\n\
        \t\t\"com.example.off\" => disabled\n\
        \t\t\"com.example.idle\" => enabled\n\
        \t\t\"com.apple.ftpd\" => disabled\n\
        \t}\n\n\tproperties = uncorked\n}\n";

const USER: &str = "gui/501 = {\n\ttype = login\n\tservices = {\n\
        \t\t   38766      - \tapplication.org.localsend.localsendApp.22288811.22294127\n\
        \t\t       0      0 \tcom.me.sync\n\
        \t\t     749      - \tcom.apple.Siri.agent\n\
        \t}\n\n\tdisabled services = {\n\
        \t}\n}\n";

fn launchd(runner: &Arc<RecordingRunner>) -> Launchd {
    let root = FsRoot::at(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/macos/launchd"));
    Launchd { root, home: "/Users/me".into(), uid: 501, runner: runner.clone() }
}

/// The program and arguments of each request, in order.
fn asked(runner: &RecordingRunner) -> Vec<String> {
    runner
        .launches()
        .into_iter()
        .map(|l| match l {
            Launch::Run { program, args, .. } => format!("{program} {}", args.join(" ")),
            Launch::ElevatedProgram(argv) => format!("elevated {}", argv.last().cloned().unwrap_or_default()),
            other => panic!("unexpected {other:?}"),
        })
        .collect()
}

fn by_name<'a>(rows: &'a [ServiceRow], scope: &str, name: &str) -> &'a ServiceRow {
    rows.iter().find(|r| r.scope == scope && r.name == name).unwrap_or_else(|| panic!("{scope} {name} in {rows:?}"))
}

fn listed() -> (Vec<ServiceRow>, Vec<String>) {
    let runner = Arc::new(RecordingRunner::default());
    runner.prepare(When::Nth(0), 0, SYSTEM);
    runner.prepare(When::Nth(1), 0, USER);
    let rows = launchd(&runner).list(runner.as_ref()).unwrap();
    (rows, asked(&runner))
}

#[test]
fn the_system_and_the_users_gui_domain_are_listed_with_state_pid_and_scope() {
    let (rows, asked) = listed();
    assert_eq!(asked, ["launchctl print system", "launchctl print gui/501"]);
    let helper = by_name(&rows, "System", "com.example.helper");
    assert_eq!((helper.status.as_str(), helper.pid, helper.source.as_str()), ("Stopped", 0, "launchd"));
    let idle = by_name(&rows, "System", "com.example.idle");
    assert_eq!((idle.status.as_str(), idle.pid), ("Running", 4410));
    let app = by_name(&rows, "User", "application.org.localsend.localsendApp.22288811.22294127");
    assert_eq!((app.status.as_str(), app.pid, app.start_type.as_str(), app.display.as_str()), ("Running", 38766, "On demand", ""), "a job without a file");
}

#[test]
fn the_description_is_the_program_or_its_bundle_from_the_job_file() {
    let (rows, _) = listed();
    assert_eq!(by_name(&rows, "System", "com.apple.mDNSResponder.reloaded").display, "mDNSResponder", "a binary job file, named after another label");
    assert_eq!(by_name(&rows, "System", "com.example.helper").display, "Example & Co", "the app the program is in");
    assert_eq!(by_name(&rows, "User", "com.apple.Siri.agent").display, "Siri", "the innermost app");
    assert_eq!(by_name(&rows, "User", "com.me.sync").display, "SyncAgent", "a file named apart from its label, with a bundle program");
}

#[test]
fn a_job_loads_at_boot_or_at_login_unless_an_override_or_its_file_turns_it_off() {
    let (rows, _) = listed();
    assert_eq!(by_name(&rows, "System", "com.example.helper").start_type, "At boot");
    assert_eq!(by_name(&rows, "User", "com.me.sync").start_type, "At login");
    assert_eq!(by_name(&rows, "System", "com.example.idle").start_type, "At boot", "an override that turns it on");
    let off = by_name(&rows, "System", "com.example.off");
    assert_eq!((off.status.as_str(), off.start_type.as_str()), ("Stopped", "Disabled at boot"), "turned off, so not loaded: listed from its file");
    assert!(off.can("enable") && !off.can("start"), "an unloaded job can only be turned on or off: {off:?}");
    let agent = by_name(&rows, "User", "com.example.agent");
    assert_eq!(agent.start_type, "Disabled at login", "its file says Disabled");
    assert!(rows.iter().all(|r| r.name != "com.apple.ftpd"), "an override without a job file is not a job");
}

#[test]
fn protected_jobs_offer_no_action_and_say_why() {
    let (rows, _) = listed();
    for (scope, name) in [("System", "com.apple.mDNSResponder.reloaded"), ("User", "com.apple.Siri.agent"), ("System", "com.apple.lskdd")] {
        let row = by_name(&rows, scope, name);
        assert_eq!(row.actions, Some(&[][..]), "{name}");
        assert_eq!(row.read_only, PROTECTED, "{name}");
    }
    let helper = by_name(&rows, "System", "com.example.helper");
    assert_eq!((helper.actions, helper.read_only), (None, ""), "the others get every action of the source");
}

#[test]
fn without_a_gui_session_the_system_jobs_are_still_listed() {
    let runner = Arc::new(RecordingRunner::default());
    runner.prepare(When::Nth(0), 0, SYSTEM);
    runner.prepare(When::Nth(1), 113, "Could not find domain for port identifier: gui/501\n");
    let rows = launchd(&runner).list(runner.as_ref()).unwrap();
    assert!(rows.iter().all(|r| r.scope == "System") && !rows.is_empty());
}

#[test]
fn a_user_domain_that_fails_for_another_reason_says_why() {
    let runner = Arc::new(RecordingRunner::default());
    runner.prepare(When::Nth(0), 0, SYSTEM);
    runner.prepare(When::Nth(1), 112, "Bad request.\nCould not find domain for user gui: 501\n");
    assert!(launchd(&runner).list(runner.as_ref()).is_ok(), "no GUI session, as launchctl words it today");
    let runner = Arc::new(RecordingRunner::default());
    runner.prepare(When::Nth(0), 0, SYSTEM);
    runner.prepare(When::Nth(1), 5, "Operation not permitted\n");
    let sources: Vec<Box<dyn ServiceSource>> = vec![Box::new(launchd(&runner))];
    let (rows, notices) = crate::services::sources::list_all(&sources, runner.as_ref()).expect("the system's jobs are still listed");
    assert!(!rows.is_empty() && rows.iter().all(|r| r.scope == "System"), "{rows:?}");
    assert_eq!(notices, ["launchd (User): Operation not permitted"], "the user domain's failure is told, not dropped");
}

#[test]
fn no_launchctl_is_absent_and_a_failing_one_says_why() {
    let runner = Arc::new(RecordingRunner::default());
    assert_eq!(launchd(&runner).list(runner.as_ref()).err(), Some(SourceError::Absent));
    let runner = Arc::new(RecordingRunner::default());
    runner.prepare(When::Nth(0), 5, "\nBad request.\nmore");
    assert_eq!(launchd(&runner).list(runner.as_ref()).err(), Some(SourceError::Failed("Bad request.".into())));
}

#[test]
fn the_running_jobs_are_the_hosts_the_processes_page_names() {
    let runner = Arc::new(RecordingRunner::default());
    runner.prepare(When::Nth(0), 0, SYSTEM);
    runner.prepare(When::Nth(1), 0, USER);
    let running = launchd(&runner).running(runner.as_ref());
    let pids: Vec<_> = running.iter().map(|s| (s.pid, s.name.as_str())).collect();
    assert_eq!(pids, [(812, "com.apple.mDNSResponder.reloaded"), (4410, "com.example.idle"), (38766, "application.org.localsend.localsendApp.22288811.22294127"), (749, "com.apple.Siri.agent")]);
}

#[test]
fn a_running_jobs_description_is_read_from_the_file_named_after_it() {
    let runner = Arc::new(RecordingRunner::default());
    let l = launchd(&runner);
    assert_eq!(l.description("com.example.helper"), "Example & Co");
    assert_eq!(l.description("com.apple.Siri.agent"), "Siri");
    assert_eq!(l.description("nothing.here"), "");
    assert_eq!(l.description("../../etc/passwd"), "", "a label is not a path");
    assert!(runner.launches().is_empty());
}

/// Runs `control` on a recording runner whose elevated launches end as `elevated`.
fn controlled(scope: &str, name: &str, action: &str, prepare: impl FnOnce(&RecordingRunner)) -> (Result<(), String>, Vec<String>) {
    let runner = Arc::new(RecordingRunner::default());
    prepare(&runner);
    let env = |_: &str| None;
    let host = ControlHost { launch: &|_| panic!("launchd goes through the runner"), env: &env };
    let result = launchd(&runner).control(&host, scope, name, action);
    (result, asked(&runner))
}

fn granted(runner: &RecordingRunner) {
    runner.elevate_as(System::MacOs, Spawned::Exited { code: 0, stderr: String::new() });
}

#[test]
fn a_system_job_is_controlled_with_the_administrator_prompt() {
    for (action, line) in [
        ("start", "'launchctl' 'kickstart' 'system/com.example.helper'"),
        ("stop", "'launchctl' 'kill' 'SIGTERM' 'system/com.example.helper'"),
        ("restart", "'launchctl' 'kickstart' '-k' 'system/com.example.helper'"),
        ("enable", "'launchctl' 'enable' 'system/com.example.helper'"),
        ("disable", "'launchctl' 'disable' 'system/com.example.helper'"),
    ] {
        let (result, asked) = controlled("System", "com.example.helper", action, granted);
        assert_eq!(result, Ok(()), "{action}");
        assert_eq!(asked, [format!("elevated {line}")], "{action}");
    }
}

#[test]
fn a_user_job_is_controlled_without_a_prompt() {
    for (action, line) in [
        ("start", "launchctl kickstart gui/501/com.me.sync"),
        ("stop", "launchctl kill SIGTERM gui/501/com.me.sync"),
        ("restart", "launchctl kickstart -k gui/501/com.me.sync"),
        ("enable", "launchctl enable gui/501/com.me.sync"),
        ("disable", "launchctl disable gui/501/com.me.sync"),
    ] {
        let (result, asked) = controlled("User", "com.me.sync", action, |r| r.prepare(When::Nth(0), 0, ""));
        assert_eq!(result, Ok(()), "{action}");
        assert_eq!(asked, [line], "{action}");
    }
}

#[test]
fn stopping_a_job_launchd_keeps_alive_says_it_would_start_again_and_runs_nothing() {
    let (result, asked) = controlled("System", "com.example.keeper", "stop", granted);
    assert_eq!(result, Err(tr(KEPT_ALIVE).to_string()));
    assert!(asked.is_empty(), "{asked:?}");
    let (restart, asked) = controlled("System", "com.example.keeper", "restart", granted);
    assert_eq!((restart, asked.len()), (Ok(()), 1), "the other actions still run");
}

#[test]
fn a_dismissed_prompt_is_worded_and_changes_nothing() {
    let (result, _) = controlled("System", "com.example.helper", "stop", |r| {
        r.elevate_as(System::MacOs, Spawned::Exited { code: 1, stderr: "0:62: execution error: User canceled. (-128)\n".into() })
    });
    assert_eq!(result, Err(crate::action_elevation::PERMISSION_DISMISSED.to_string()));
}

#[test]
fn a_refusal_of_system_integrity_protection_is_worded() {
    let (system, _) = controlled("System", "com.example.helper", "disable", |r| {
        r.elevate_as(System::MacOs, Spawned::Exited { code: 1, stderr: "0:80: execution error: Operation not permitted while System Integrity Protection is engaged (150)\n".into() })
    });
    assert_eq!(system, Err(tr(SIP_REFUSED).to_string()));
    let (user, _) = controlled("User", "com.apple.Siri.agent", "stop", |r| r.prepare(When::Nth(0), 150, "Could not kill service: 150: Operation not permitted while System Integrity Protection is engaged\n"));
    assert_eq!(user, Err(tr(SIP_REFUSED).to_string()));
}

#[test]
fn what_launchctl_says_is_the_error() {
    let (said, _) = controlled("User", "com.me.sync", "start", |r| r.prepare(When::Nth(0), 113, "Could not find service \"com.me.sync\" in domain for user gui: 501\n"));
    assert_eq!(said, Err("Could not find service \"com.me.sync\" in domain for user gui: 501".to_string()));
    let (elevated, _) = controlled("System", "com.example.helper", "stop", |r| {
        r.elevate_as(System::MacOs, Spawned::Exited { code: 1, stderr: "0:62: execution error: Could not kill service: 3: No such process (3)\n".into() })
    });
    assert_eq!(elevated, Err("Could not kill service: 3: No such process".to_string()), "osascript's message of the command");
    let (silent, _) = controlled("User", "com.me.sync", "start", |r| r.prepare(When::Nth(0), 3, ""));
    assert_eq!(silent, Err("launchctl failed (exit code 3).".to_string()));
}

#[test]
fn an_unknown_action_or_a_name_that_is_not_a_label_starts_nothing() {
    for (name, action) in [("com.example.helper", "mask"), ("-k", "start"), ("a b", "start"), ("", "start"), ("x/../y", "stop"), ("it's", "stop")] {
        let (result, asked) = controlled("System", name, action, granted);
        assert!(result.is_err(), "{name} {action}");
        assert!(asked.is_empty(), "nothing is launched for {name} {action}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn real_mac_launchd_lists_at_least_one_job() {
    let runner: Arc<dyn ProcessRunner> = Arc::new(crate::platform::SystemRunner);
    let home = std::env::var("HOME").unwrap_or_default();
    let source = Launchd { root: FsRoot::system(), home, uid: unsafe { libc::getuid() }, runner: runner.clone() };
    let rows = source.list(runner.as_ref()).expect("launchctl print system");
    assert!(rows.iter().any(|r| r.scope == "System"), "{} rows", rows.len());
    assert!(rows.iter().any(|r| r.status == "Running" && r.pid > 0));
}
