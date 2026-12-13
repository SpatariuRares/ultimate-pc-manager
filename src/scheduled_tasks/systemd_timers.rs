//! The systemd timers: what the user's service manager, and the system's,
//! start on a schedule. Each manager is its own source, so one that cannot
//! be read does not hide the other's timers.
//!
//! Read with `systemctl [--user] list-timers --all`, JSON when this systemd
//! has it, plain text when not (the reader the Services page and the
//! startup sources use). Each JSON item carries `unit`, `activates`, `next`
//! and `last`, the times in microseconds since 1970 (UTC), shown as local
//! dates (each with the local offset of its own moment, so a daylight-saving
//! change between now and then is kept); the plain text gives the same times
//! as local dates already. Whether a timer is on comes from one batched
//! `systemctl [--user] show` of the timers' `UnitFileState`: `enabled` is on
//! and `disabled` off, and only those two can be switched; any other state
//! (static, indirect, generated, transient, masked) is neither. Turning a
//! timer off or on is `systemctl [--user] disable|enable --now <timer>`, and
//! Run now is `systemctl [--user] start --no-block <unit it activates>`, which
//! returns once the start is queued rather than when a oneshot service ends. The user's timers ask for no password; the
//! system's go through `pkexec`, as the Services page's system units do.

use super::{ScheduledSource, ScheduledTask};
use crate::i18n::t as tr;
use crate::platform::{iso_text, ProcessRunner};
use crate::services::sources::{check_name, run_elevated, run_text, ControlHost, Output, SourceError};
use crate::services::systemd::{ask, failure};
use std::collections::HashMap;
use std::sync::Arc;

/// Names the user timers' source in [`ScheduledTask::source`].
pub const ID: &str = "systemd-user-timers";
/// Names the system timers' source in [`ScheduledTask::source`].
pub const SYSTEM_ID: &str = "systemd-system-timers";
/// Said, without running anything, for a key that is not a timer's unit
/// (or a unit that could be read as an option or a path).
const NOT_A_TIMER: &str = "startup.scheduled.errors.notATimer";
/// Why no timer can be read without a systemd user manager.
const NO_SYSTEMD: &str = "startup.scheduled.errors.noSystemd";

pub struct SystemdTimers {
    runner: Arc<dyn ProcessRunner>,
    /// The system's manager (changes through `pkexec`) rather than the user's.
    system: bool,
    /// The local time's distance from UTC, in seconds, at a moment given in
    /// UTC seconds: what a JSON time is shifted by to be shown.
    offset: fn(i64) -> i64,
}

/// A time as `list-timers` gives it: microseconds since 1970 (JSON), or
/// the local date it prints (plain text).
#[derive(Debug, PartialEq)]
enum Time {
    None,
    Micros(i64),
    Shown(String),
}

/// One `list-timers` item.
#[derive(Debug, PartialEq)]
struct Timer {
    unit: String,
    activates: String,
    next: Time,
    last: Time,
}

impl SystemdTimers {
    /// The user timers `runner` lists, each time shown `offset(time)` seconds from UTC.
    pub fn over(runner: Arc<dyn ProcessRunner>, offset: fn(i64) -> i64) -> Self {
        SystemdTimers { runner, system: false, offset }
    }

    /// The system timers `runner` lists, each time shown `offset(time)` seconds from UTC.
    pub fn over_system(runner: Arc<dyn ProcessRunner>, offset: fn(i64) -> i64) -> Self {
        SystemdTimers { runner, system: true, offset }
    }

    /// The running system's user timers.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn system() -> Self {
        Self::over(Arc::new(crate::platform::SystemRunner), local_offset)
    }

    /// The running system's own timers.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn system_wide() -> Self {
        Self::over_system(Arc::new(crate::platform::SystemRunner), local_offset)
    }

    /// `words` for this source's manager: after `--user` for the user's.
    fn scoped<'a>(&self, words: &[&'a str]) -> Vec<&'a str> {
        (!self.system).then_some("--user").into_iter().chain(words.iter().copied()).collect()
    }

    /// A time as the tab shows it ("2026-12-13 00:00"); empty when missing.
    fn shown(&self, time: &Time) -> String {
        match time {
            Time::None => String::new(),
            Time::Micros(us) => {
                let utc = us.div_euclid(1_000_000);
                iso_text(utc + (self.offset)(utc))[..16].replacen('T', " ", 1)
            }
            Time::Shown(text) => text.clone(),
        }
    }

    /// Each of `units`' state, by its unit file state; empty when the
    /// manager could not tell.
    fn states(&self, units: &[&str]) -> HashMap<String, State> {
        if units.is_empty() {
            return HashMap::new();
        }
        let mut args = self.scoped(&["show", "--no-pager", "--property=Id,UnitFileState"]);
        args.extend(units.iter().copied());
        match run_text(&*self.runner, "systemctl", &args) {
            Output::Exited(0, text) => parse_states(&text),
            _ => HashMap::new(),
        }
    }
}

impl ScheduledSource for SystemdTimers {
    fn id(&self) -> &'static str {
        if self.system {
            SYSTEM_ID
        } else {
            ID
        }
    }

    fn list(&self) -> Result<Vec<ScheduledTask>, String> {
        let timers = match ask(
            &*self.runner,
            &self.scoped(&["list-timers", "--all", "--no-pager", "--output=json"]),
            &self.scoped(&["list-timers", "--all", "--no-pager"]),
            parse_json,
            parse_text,
        ) {
            Ok(timers) => timers,
            // No manager (a container, another init): the tab names
            // this source as unreadable while the others still show.
            Err(SourceError::Absent) => return Err(tr(NO_SYSTEMD).to_string()),
            Err(SourceError::Failed(why)) => return Err(why),
        };
        let states = self.states(&timers.iter().map(|t| t.unit.as_str()).collect::<Vec<_>>());
        Ok(timers
            .iter()
            .map(|t| ScheduledTask {
                name: t.unit.clone(),
                program: t.activates.clone(),
                last_run: self.shown(&t.last),
                next_run: self.shown(&t.next),
                enabled: states.get(&t.unit).and_then(|s| s.on),
                can_change: states.get(&t.unit).is_some_and(|s| s.can_change),
                can_run: !t.activates.is_empty(),
                ..Default::default()
            })
            .collect())
    }

    fn set_enabled(&self, task: &ScheduledTask, enable: bool) -> Result<(), String> {
        let timer = self.timer_key(task)?;
        self.ask_manager(&[if enable { "enable" } else { "disable" }, "--now", timer])
    }

    fn run_now(&self, task: &ScheduledTask) -> Result<(), String> {
        self.timer_key(task)?;
        let unit = task.program.as_str();
        if !self.is_unit_name(unit) {
            return Err(tr(NOT_A_TIMER).to_string());
        }
        self.ask_manager(&["start", "--no-block", unit])
    }
}

impl SystemdTimers {
    /// `systemctl [--user] <words>`: done, or what the manager said. The
    /// system's manager is asked through `pkexec`, the Services page's route,
    /// whose refusals keep their plain wording.
    fn ask_manager(&self, words: &[&str]) -> Result<(), String> {
        if self.system {
            let launch = |argv: &[String]| self.runner.run_elevated_launcher(argv);
            let env = |name: &str| self.runner.env_var(name);
            return run_elevated(&ControlHost { launch: &launch, env: &env }, "systemctl", words);
        }
        let args = self.scoped(words);
        match run_text(&*self.runner, "systemctl", &args) {
            Output::Exited(0, _) => Ok(()),
            Output::NotStarted => Err(tr("startup.errors.systemctlUnavailable").to_string()),
            Output::Exited(code, text) => match failure(code, &text) {
                SourceError::Failed(why) => Err(why),
                SourceError::Absent => Err(tr("startup.errors.userManagerNotRunning").to_string()),
            },
        }
    }

    /// The task's timer unit, when its key is one: it ends in `.timer` and
    /// cannot be read as an option or a path. Nothing is run otherwise.
    fn timer_key<'a>(&self, task: &'a ScheduledTask) -> Result<&'a str, String> {
        let name = task.name.as_str();
        if name.ends_with(".timer") && self.is_unit_name(name) {
            Ok(name)
        } else {
            Err(tr(NOT_A_TIMER).to_string())
        }
    }

    /// A unit name fit for this source's manager. The system's goes in
    /// single quotes on the `pkexec` command line, so it also holds no quote,
    /// space or control character (the Services page's name check).
    fn is_unit_name(&self, name: &str) -> bool {
        is_unit_name(name) && (!self.system || check_name(name).is_ok())
    }
}

/// The local time's distance from UTC, in seconds, at the moment `utc`
/// (seconds since 1970, UTC): the C library's zone rules for that moment.
#[cfg(target_os = "linux")]
fn local_offset(utc: i64) -> i64 {
    let at = utc as libc::time_t;
    // SAFETY: localtime_r only fills the plain-data struct it is given.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&at, &mut tm) }.is_null() {
        return 0;
    }
    tm.tm_gmtoff as i64
}

/// Elsewhere (only the tests build this source there): the offset now.
#[cfg(not(target_os = "linux"))]
#[allow(dead_code)]
fn local_offset(_utc: i64) -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    crate::platform::local_secs() - now
}

/// A unit name fit to go to systemctl as one argument: not empty, not an
/// option, no path or space.
fn is_unit_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('-') && !name.contains(['/', ' '])
}

fn parse_json(text: &str) -> Option<Vec<Timer>> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let field = |v: &serde_json::Value, key: &str| v.get(key).and_then(|s| s.as_str()).unwrap_or("").to_string();
    // A time the timer has not (never ran, not scheduled) is null or 0.
    let time = |v: &serde_json::Value, key: &str| match v.get(key).and_then(|t| t.as_i64()) {
        Some(us) if us > 0 => Time::Micros(us),
        _ => Time::None,
    };
    Some(
        value
            .as_array()?
            .iter()
            .map(|v| Timer { unit: field(v, "unit"), activates: field(v, "activates"), next: time(v, "next"), last: time(v, "last") })
            .filter(|t| t.unit.ends_with(".timer"))
            .collect(),
    )
}

/// The `NEXT LEFT LAST PASSED UNIT ACTIVATES` table. The dates hold spaces
/// and a missing one is "n/a" or "-", so a line is cut where the header puts
/// `LAST` (dates are left-aligned under their heading): a date before that
/// is the next run, one after it the last.
fn parse_text(text: &str) -> Vec<Timer> {
    let mut lines = text.lines();
    let Some(last_at) = lines.by_ref().find_map(|l| l.find("LAST").filter(|_| l.contains("UNIT"))) else { return Vec::new() };
    lines
        .filter_map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let at = words.iter().position(|w| w.ends_with(".timer"))?;
            let cut = line.char_indices().nth(last_at).map_or(line.len(), |(i, _)| i);
            let (before, after) = line.split_at(cut);
            Some(Timer {
                unit: words[at].to_string(),
                activates: words.get(at + 1).map(|w| w.to_string()).unwrap_or_default(),
                next: date_in(before),
                last: date_in(after),
            })
        })
        .collect()
}

/// The first "YYYY-MM-DD HH:MM" in `text`.
fn date_in(text: &str) -> Time {
    let b = text.as_bytes();
    let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    let shape = "dddd-dd-dd dd:dd";
    (0..b.len())
        .find(|&i| shape.bytes().enumerate().all(|(k, c)| if c == b'd' { digit(i + k) } else { b.get(i + k) == Some(&c) }))
        .map_or(Time::None, |i| Time::Shown(text[i..i + shape.len()].to_string()))
}

/// What a timer's unit file state says about it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct State {
    /// On (enabled), off (disabled), or neither (any other state).
    on: Option<bool>,
    /// Whether `enable`/`disable` apply: only to an enabled or disabled unit
    /// file (a static, generated or transient one has nothing to switch).
    can_change: bool,
}

/// `systemctl show` blocks of `Id=` and `UnitFileState=`.
fn parse_states(text: &str) -> HashMap<String, State> {
    let mut states = HashMap::new();
    let mut id = None;
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("Id=") {
            id = Some(name.trim().to_string());
        } else if let Some(state) = line.strip_prefix("UnitFileState=") {
            if let Some(name) = id.take() {
                let state = match state.trim() {
                    "enabled" => State { on: Some(true), can_change: true },
                    "disabled" => State { on: Some(false), can_change: true },
                    "enabled-runtime" => State { on: Some(true), can_change: false },
                    _ => State { on: None, can_change: false },
                };
                states.insert(name, state);
            }
        }
    }
    states
}

#[cfg(test)]
mod tests {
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
}
