//! Tests for `crate::scheduled_tasks::systemd_timers`.

use super::*;
use crate::action_elevation::{Spawned, PERMISSION_DISMISSED, PERMISSION_REFUSED, PKEXEC_MISSING};
use crate::platform::{Launch, RecordingRunner, When};
use crate::system::System;

/// systemd 262's answer: one timer that ran and runs again, one that
/// never ran, one inactive with neither time.
const TIMERS_JSON: &str = r#"[
      {"next":1765670400000000,"left":1765652400000000,"last":1765584001000000,"passed":1765584001000000,"unit":"backup.timer","activates":"backup.service"},
      {"next":1765699200000000,"left":null,"last":null,"passed":null,"unit":"mail-sync.timer","activates":"mail-sync.service"},
      {"next":0,"left":null,"last":0,"passed":null,"unit":"stale.timer","activates":"stale.service"}
    ]"#;

/// The same timers as an older systemd prints them (UTC here).
const TIMERS_TEXT: &str = "\
NEXT                        LEFT LAST                        PASSED UNIT            ACTIVATES
Sun 2025-12-14 00:00:00 UTC   5h Sat 2025-12-13 00:00:01 UTC 18h ago backup.timer    backup.service
Sun 2025-12-14 08:00:00 UTC  13h n/a                            n/a mail-sync.timer mail-sync.service
-                              - -                                - stale.timer     stale.service

3 timers listed.
";

const STATES: &str = "Id=backup.timer\nUnitFileState=enabled\n\nId=mail-sync.timer\nUnitFileState=disabled\n\nId=stale.timer\nUnitFileState=enabled\n";

fn source() -> (Arc<RecordingRunner>, SystemdTimers) {
    let runner = Arc::new(RecordingRunner::default());
    (runner.clone(), SystemdTimers::over(runner, utc))
}

/// Times shown as UTC.
fn utc(_: i64) -> i64 {
    0
}

fn asked(runner: &RecordingRunner) -> Vec<String> {
    runner
        .launches()
        .into_iter()
        .map(|l| match l {
            Launch::Run { program, args, .. } => format!("{program} {}", args.join(" ")),
            Launch::ElevatedProgram(argv) => format!("elevated {}", argv.join(" ")),
            other => panic!("unexpected {other:?}"),
        })
        .collect()
}

fn seen(tasks: &[ScheduledTask]) -> Vec<(&str, &str, &str, &str, Option<bool>)> {
    tasks.iter().map(|t| (t.name.as_str(), t.program.as_str(), t.last_run.as_str(), t.next_run.as_str(), t.enabled)).collect()
}

const EXPECTED: [(&str, &str, &str, &str, Option<bool>); 3] = [
    ("backup.timer", "backup.service", "2025-12-13 00:00", "2025-12-14 00:00", Some(true)),
    ("mail-sync.timer", "mail-sync.service", "", "2025-12-14 08:00", Some(false)),
    ("stale.timer", "stale.service", "", "", Some(true)),
];

#[test]
fn the_user_timers_are_read_as_json_with_the_unit_each_starts_and_its_runs_as_dates() {
    let (runner, source) = source();
    runner.prepare(When::Nth(0), 0, TIMERS_JSON);
    runner.prepare(When::Nth(1), 0, STATES);
    let tasks = source.list().unwrap();
    assert_eq!(seen(&tasks), EXPECTED, "a missing time stays empty");
    assert_eq!(
        asked(&runner),
        [
            "systemctl --user list-timers --all --no-pager --output=json",
            "systemctl --user show --no-pager --property=Id,UnitFileState backup.timer mail-sync.timer stale.timer",
        ]
    );
}

#[test]
fn a_systemd_without_json_output_is_read_as_plain_text_and_reads_the_same() {
    let (runner, source) = source();
    runner.prepare(When::Nth(0), 1, "unknown option --output");
    runner.prepare(When::Nth(1), 0, TIMERS_TEXT);
    runner.prepare(When::Nth(2), 0, STATES);
    let tasks = source.list().unwrap();
    assert_eq!(seen(&tasks), EXPECTED);
    assert_eq!(asked(&runner)[1], "systemctl --user list-timers --all --no-pager");
}

#[test]
fn a_json_time_is_shown_in_local_time() {
    let runner = Arc::new(RecordingRunner::default());
    runner.prepare(When::Nth(0), 0, TIMERS_JSON);
    let tasks = SystemdTimers::over(runner, |_| 3600).list().unwrap();
    assert_eq!(tasks[0].next_run, "2025-12-14 01:00");
}

#[test]
fn each_json_time_is_shown_with_the_offset_of_its_own_moment_so_a_dst_change_between_them_is_kept() {
    // A zone one hour ahead of UTC before 2025-12-13 12:00 UTC and two after.
    fn zone(utc: i64) -> i64 {
        if utc < 1_765_627_200 {
            3600
        } else {
            7200
        }
    }
    let runner = Arc::new(RecordingRunner::default());
    runner.prepare(When::Nth(0), 0, TIMERS_JSON);
    let tasks = SystemdTimers::over(runner, zone).list().unwrap();
    assert_eq!((tasks[0].last_run.as_str(), tasks[0].next_run.as_str()), ("2025-12-13 01:00", "2025-12-14 02:00"));
}

#[test]
fn a_timer_whose_unit_file_is_neither_enabled_nor_disabled_has_no_state_and_no_switch() {
    let (runner, source) = source();
    runner.prepare(When::Nth(0), 0, TIMERS_JSON);
    runner.prepare(When::Nth(1), 0, "Id=backup.timer\nUnitFileState=static\n\nId=mail-sync.timer\nUnitFileState=\n\nId=stale.timer\nUnitFileState=disabled\n");
    let seen: Vec<_> = source.list().unwrap().iter().map(|t| (t.name.clone(), t.enabled, t.can_change)).collect();
    assert_eq!(
        seen,
        [("backup.timer".to_string(), None, false), ("mail-sync.timer".to_string(), None, false), ("stale.timer".to_string(), Some(false), true)],
        "a static or transient timer is not shown off, and enable or disable is not offered"
    );
    for state in ["indirect", "generated", "transient", "masked"] {
        assert_eq!(parse_states(&format!("Id=x.timer\nUnitFileState={state}\n"))["x.timer"], State { on: None, can_change: false }, "{state}");
    }
    assert_eq!(parse_states("Id=x.timer\nUnitFileState=enabled\n")["x.timer"], State { on: Some(true), can_change: true });
}

#[test]
fn a_timer_whose_state_the_manager_does_not_tell_is_neither_on_nor_off() {
    let (runner, source) = source();
    runner.prepare(When::Nth(0), 0, TIMERS_JSON);
    runner.prepare(When::Nth(1), 1, "Failed to get properties");
    assert!(source.list().unwrap().iter().all(|t| t.enabled.is_none()));
}

#[test]
fn no_user_manager_or_no_systemctl_is_a_source_that_cannot_be_read() {
    let (runner, no_bus) = source();
    runner.prepare(When::Nth(0), 1, "Failed to connect to bus: No medium found");
    runner.prepare(When::Nth(1), 1, "Failed to connect to bus: No medium found");
    assert_eq!(no_bus.list(), Err(tr(NO_SYSTEMD).to_string()));
    let (missing, no_systemctl) = source();
    missing.answer("No such file or directory");
    assert_eq!(no_systemctl.list(), Err(tr(NO_SYSTEMD).to_string()));
}

#[test]
fn a_manager_that_cannot_list_the_timers_is_a_failure_with_what_it_said() {
    let (runner, source) = source();
    runner.prepare(When::Nth(0), 1, "boom");
    runner.prepare(When::Nth(1), 1, "boom");
    assert_eq!(source.list(), Err("boom".to_string()));
}

fn timer(name: &str, unit: &str) -> ScheduledTask {
    ScheduledTask { name: name.into(), program: unit.into(), source: ID.into(), can_change: true, can_run: true, ..Default::default() }
}

#[test]
fn every_listed_timer_can_be_turned_off_or_on_and_run_now() {
    let (runner, source) = source();
    runner.prepare(When::Nth(0), 0, TIMERS_JSON);
    runner.prepare(When::Nth(1), 0, STATES);
    assert!(source.list().unwrap().iter().all(|t| t.can_change && t.can_run));
}

#[test]
fn turning_a_timer_off_and_on_stops_or_starts_it_through_the_user_manager() {
    let (runner, source) = source();
    runner.prepare(When::Nth(0), 0, "");
    runner.prepare(When::Nth(1), 0, "");
    let task = timer("backup.timer", "backup.service");
    source.set_enabled(&task, false).unwrap();
    source.set_enabled(&task, true).unwrap();
    assert_eq!(asked(&runner), ["systemctl --user disable --now backup.timer", "systemctl --user enable --now backup.timer"]);
}

#[test]
fn run_now_starts_the_unit_the_timer_activates() {
    let (runner, source) = source();
    runner.prepare(When::Nth(0), 0, "");
    source.run_now(&timer("backup.timer", "backup.service")).unwrap();
    assert_eq!(asked(&runner), ["systemctl --user start --no-block backup.service"], "the app does not wait for a oneshot service to finish");
}

#[test]
fn a_refused_change_or_run_says_why() {
    let (runner, source) = source();
    runner.prepare(When::Nth(0), 1, "Failed to disable unit: Unit file backup.timer does not exist.\n");
    runner.prepare(When::Nth(1), 1, "Job for backup.service failed because the control process exited with error code.\n");
    let task = timer("backup.timer", "backup.service");
    assert_eq!(source.set_enabled(&task, false), Err("Failed to disable unit: Unit file backup.timer does not exist.".to_string()));
    assert_eq!(source.run_now(&task), Err("Job for backup.service failed because the control process exited with error code.".to_string()));
}

#[test]
fn a_key_that_is_not_a_timer_or_reads_as_an_option_is_refused_without_running_anything() {
    let (runner, source) = source();
    for bad in ["", "--now", "-x.timer", "../x.timer", "a b.timer", "x.service"] {
        assert_eq!(source.set_enabled(&timer(bad, "x.service"), true), Err(tr(NOT_A_TIMER).to_string()), "{bad:?}");
        assert_eq!(source.run_now(&timer(bad, "x.service")), Err(tr(NOT_A_TIMER).to_string()), "{bad:?}");
    }
    for bad in ["", "--now", "-x.service", "../x.service", "a b.service"] {
        assert_eq!(source.run_now(&timer("x.timer", bad)), Err(tr(NOT_A_TIMER).to_string()), "{bad:?}");
    }
    assert!(runner.launches().is_empty());
}

// The system's timers.

const SYSTEM_JSON: &str = r#"[{"next":1765670400000000,"left":null,"last":1765584001000000,"passed":null,"unit":"apt-daily.timer","activates":"apt-daily.service"}]"#;
const SYSTEM_TEXT: &str = "\
NEXT                        LEFT LAST                        PASSED UNIT            ACTIVATES
Sun 2025-12-14 00:00:00 UTC   5h Sat 2025-12-13 00:00:01 UTC 18h ago apt-daily.timer apt-daily.service

1 timers listed.
";
const SYSTEM_STATES: &str = "Id=apt-daily.timer\nUnitFileState=enabled\n";
const SYSTEM_EXPECTED: [(&str, &str, &str, &str, Option<bool>); 1] = [("apt-daily.timer", "apt-daily.service", "2025-12-13 00:00", "2025-12-14 00:00", Some(true))];

fn system_source() -> (Arc<RecordingRunner>, SystemdTimers) {
    let runner = Arc::new(RecordingRunner::default());
    (runner.clone(), SystemdTimers::over_system(runner, utc))
}

fn system_timer() -> ScheduledTask {
    ScheduledTask { source: SYSTEM_ID.into(), ..timer("apt-daily.timer", "apt-daily.service") }
}

#[test]
fn the_system_timers_are_read_as_json_from_the_system_manager_under_their_own_source() {
    let (runner, source) = system_source();
    runner.prepare(When::Nth(0), 0, SYSTEM_JSON);
    runner.prepare(When::Nth(1), 0, SYSTEM_STATES);
    assert_eq!(source.id(), SYSTEM_ID);
    assert_ne!(SYSTEM_ID, ID, "a system timer is told apart from a user timer by its source");
    assert_eq!(seen(&source.list().unwrap()), SYSTEM_EXPECTED);
    assert_eq!(
        asked(&runner),
        ["systemctl list-timers --all --no-pager --output=json", "systemctl show --no-pager --property=Id,UnitFileState apt-daily.timer"],
        "listing asks for no password"
    );
}

#[test]
fn the_system_timers_fall_back_to_plain_text_and_read_the_same() {
    let (runner, source) = system_source();
    runner.prepare(When::Nth(0), 1, "unknown option --output");
    runner.prepare(When::Nth(1), 0, SYSTEM_TEXT);
    runner.prepare(When::Nth(2), 0, SYSTEM_STATES);
    assert_eq!(seen(&source.list().unwrap()), SYSTEM_EXPECTED);
    assert_eq!(asked(&runner)[1], "systemctl list-timers --all --no-pager");
}

#[test]
fn turning_a_system_timer_off_or_on_and_running_it_now_go_through_pkexec() {
    let (runner, source) = system_source();
    runner.elevate_as(System::Linux, Spawned::Exited { code: 0, stderr: String::new() });
    source.set_enabled(&system_timer(), false).unwrap();
    source.set_enabled(&system_timer(), true).unwrap();
    source.run_now(&system_timer()).unwrap();
    assert_eq!(
        asked(&runner),
        [
            "elevated pkexec systemctl disable --now apt-daily.timer",
            "elevated pkexec systemctl enable --now apt-daily.timer",
            "elevated pkexec systemctl start --no-block apt-daily.service",
        ]
    );
}

#[test]
fn a_refused_or_cancelled_pkexec_says_why() {
    for (spawned, why) in [
        (Spawned::Exited { code: 127, stderr: String::new() }, PERMISSION_REFUSED),
        (Spawned::Exited { code: 126, stderr: String::new() }, PERMISSION_DISMISSED),
        (Spawned::NotFound, PKEXEC_MISSING),
    ] {
        let (runner, source) = system_source();
        runner.elevate_as(System::Linux, spawned);
        assert_eq!(source.set_enabled(&system_timer(), false), Err(why.to_string()));
        assert_eq!(source.run_now(&system_timer()), Err(why.to_string()));
    }
}

#[test]
fn what_systemctl_says_through_pkexec_is_the_error() {
    let (runner, source) = system_source();
    runner.elevate_as(System::Linux, Spawned::Exited { code: 1, stderr: "Failed to start apt-daily.service: Unit apt-daily.service is masked.\n".into() });
    assert_eq!(source.run_now(&system_timer()), Err("Failed to start apt-daily.service: Unit apt-daily.service is masked.".to_string()));
}

#[test]
fn a_system_key_that_is_not_a_timer_or_would_break_its_quoting_is_refused_without_running_anything() {
    let (runner, source) = system_source();
    for bad in ["--now", "x.service", "../x.timer", "it's.timer", "a\tb.timer"] {
        let task = ScheduledTask { name: bad.into(), ..system_timer() };
        assert_eq!(source.set_enabled(&task, true), Err(tr(NOT_A_TIMER).to_string()), "{bad:?}");
        assert_eq!(source.run_now(&task), Err(tr(NOT_A_TIMER).to_string()), "{bad:?}");
    }
    let task = ScheduledTask { program: "it's.service".into(), ..system_timer() };
    assert_eq!(source.run_now(&task), Err(tr(NOT_A_TIMER).to_string()));
    assert!(runner.launches().is_empty());
}
