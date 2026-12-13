//! launchd jobs that run on a calendar or an interval (macOS): the user's
//! LaunchAgents, the Mac-wide LaunchAgents and the LaunchDaemons, each a
//! [`ScheduledSource`] of its own.
//!
//! The folders are read by the Startup list's job reader
//! ([`LaunchJobs::jobs`]); a job is listed here when its property list has
//! `StartCalendarInterval` or `StartInterval` and it neither runs at load
//! nor is kept alive (such a job stays only in the Startup list). Apple's
//! own jobs in `/System` are not read. Turning a job off or on is the same
//! `launchctl disable|enable <domain>/<label>` override the Startup list
//! sets, so the property list is never edited; Run now is `launchctl
//! kickstart <domain>/<label>`. The Mac-wide folders ask for administrator
//! permission through the prompt the app already uses.

use super::{ScheduledSource, ScheduledTask};
use crate::i18n::{t as tr, tf, tn};
use crate::plist::Value;
use crate::startup_entries::launch_jobs::LaunchJobs;
use crate::startup_entries::StartupSource;

/// The launchd jobs of one folder that run on a schedule.
pub struct LaunchdJobs(pub LaunchJobs);

impl ScheduledSource for LaunchdJobs {
    fn id(&self) -> &'static str {
        self.0.id()
    }

    /// The jobs with a calendar or an interval that neither run at load nor
    /// are kept alive. launchd keeps no last or next run: they stay empty.
    fn list(&self) -> Result<Vec<ScheduledTask>, String> {
        Ok(self
            .0
            .jobs()?
            .into_iter()
            .filter(|j| !j.starts_by_itself)
            .filter_map(|j| {
                Some(ScheduledTask { trigger: trigger(&j.plist)?, name: j.label, program: j.command, enabled: Some(j.enabled), can_change: true, can_run: true, ..Default::default() })
            })
            .collect())
    }

    /// Sets launchd's persistent override; the property list is never touched.
    fn set_enabled(&self, task: &ScheduledTask, enable: bool) -> Result<(), String> {
        self.0.launchctl(if enable { "enable" } else { "disable" }, &task.name)
    }

    fn run_now(&self, task: &ScheduledTask) -> Result<(), String> {
        self.0.launchctl("kickstart", &task.name)
    }
}

/// When the job runs, as the tab shows it; `None` for a job without a
/// calendar or an interval.
fn trigger(job: &Value) -> Option<String> {
    if let Some(Value::Integer(secs)) = job.get("StartInterval") {
        return Some(interval(*secs));
    }
    let entries: Vec<String> = match job.get("StartCalendarInterval")? {
        Value::Array(items) => items.iter().filter_map(calendar).collect(),
        one => calendar(one).into_iter().collect(),
    };
    (!entries.is_empty()).then(|| entries.join("; "))
}

/// `StartInterval` seconds as "Every 30 minutes".
fn interval(secs: i64) -> String {
    let (n, key) = match secs {
        s if s > 0 && s % 86_400 == 0 => (s / 86_400, "startup.scheduled.interval.day"),
        s if s > 0 && s % 3_600 == 0 => (s / 3_600, "startup.scheduled.interval.hour"),
        s if s > 0 && s % 60 == 0 => (s / 60, "startup.scheduled.interval.minute"),
        s => (s, "startup.scheduled.interval.second"),
    };
    tn(key, n.unsigned_abs(), &[])
}

/// One `StartCalendarInterval` dictionary as text; a key it leaves out
/// means every value of it, as launchd reads it.
fn calendar(entry: &Value) -> Option<String> {
    let Value::Dict(_) = entry else { return None };
    let num = |key: &str| match entry.get(key) {
        Some(Value::Integer(n)) => Some(*n),
        _ => None,
    };
    const DAYS: [&str; 7] = [
        "startup.scheduled.calendar.weekdays.sunday",
        "startup.scheduled.calendar.weekdays.monday",
        "startup.scheduled.calendar.weekdays.tuesday",
        "startup.scheduled.calendar.weekdays.wednesday",
        "startup.scheduled.calendar.weekdays.thursday",
        "startup.scheduled.calendar.weekdays.friday",
        "startup.scheduled.calendar.weekdays.saturday",
    ];
    const MONTHS: [&str; 12] = [
        "startup.scheduled.calendar.months.january",
        "startup.scheduled.calendar.months.february",
        "startup.scheduled.calendar.months.march",
        "startup.scheduled.calendar.months.april",
        "startup.scheduled.calendar.months.may",
        "startup.scheduled.calendar.months.june",
        "startup.scheduled.calendar.months.july",
        "startup.scheduled.calendar.months.august",
        "startup.scheduled.calendar.months.september",
        "startup.scheduled.calendar.months.october",
        "startup.scheduled.calendar.months.november",
        "startup.scheduled.calendar.months.december",
    ];
    let mut when = Vec::new();
    if let Some(d) = num("Weekday") {
        when.push(tr(DAYS.get(d.rem_euclid(7) as usize)?).to_string());
    }
    if let Some(d) = num("Day") {
        when.push(tf("startup.scheduled.calendar.dayOfMonth", &[("day", &d)]));
    }
    if let Some(m) = num("Month") {
        when.push(tf("startup.scheduled.calendar.inMonth", &[("month", &tr(MONTHS.get(usize::try_from(m - 1).ok()?)?))]));
    }
    // A time of day follows the days directly; a repetition after a comma.
    let (time, at_a_time) = match (num("Hour"), num("Minute")) {
        (Some(h), Some(m)) => (tf("startup.scheduled.calendar.atTime", &[("time", &format!("{h:02}:{m:02}"))]), true),
        (Some(h), None) => (tf("startup.scheduled.calendar.everyMinuteOfHour", &[("from", &format!("{h:02}:00")), ("to", &format!("{h:02}:59"))]), false),
        (None, Some(m)) => (tf("startup.scheduled.calendar.everyHourAt", &[("minute", &format!("{m:02}"))]), false),
        (None, None) => (tr("startup.scheduled.calendar.everyMinute").to_string(), false),
    };
    if when.is_empty() && num("Hour").is_some() {
        when.push(tr("startup.scheduled.calendar.everyDay").to_string());
    }
    if when.is_empty() {
        let mut chars = time.chars();
        return Some(chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default());
    }
    let joined = if at_a_time { "startup.scheduled.calendar.whenAtTime" } else { "startup.scheduled.calendar.whenThenTime" };
    Some(tf(joined, &[("when", &when.join(" ")), ("time", &time)]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action_elevation::Spawned;
    use crate::fs_root::FsRoot;
    use crate::platform::{Launch, RecordingRunner, When};
    use crate::startup_entries::launch_jobs::{Kind, AGENTS, DAEMONS, USER_AGENTS};
    use crate::system::System;
    use std::sync::Arc;

    const NO_OVERRIDES: &str = "\n\tdisabled services = {\n\t}\n";

    fn root() -> FsRoot {
        FsRoot::at(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/macos/scheduled"))
    }

    fn jobs(kind: Kind, runner: &Arc<RecordingRunner>) -> LaunchJobs {
        LaunchJobs { kind, root: root(), home: "/Users/me".into(), uid: 501, runner: runner.clone() }
    }

    fn source(kind: Kind, runner: &Arc<RecordingRunner>) -> LaunchdJobs {
        LaunchdJobs(jobs(kind, runner))
    }

    fn listed(kind: Kind, overrides: &str) -> (Vec<ScheduledTask>, Vec<String>) {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 0, overrides);
        let tasks = source(kind, &runner).list().unwrap();
        (tasks, asked(&runner))
    }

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

    fn seen(tasks: &[ScheduledTask]) -> Vec<(&str, &str, &str, Option<bool>)> {
        tasks.iter().map(|t| (t.name.as_str(), t.program.as_str(), t.trigger.as_str(), t.enabled)).collect()
    }

    #[test]
    fn the_users_calendar_and_interval_agents_are_listed_with_their_trigger_as_text() {
        let (tasks, asked) = listed(Kind::UserAgents, "\n\tdisabled services = {\n\t\t\"com.me.poll\" => disabled\n\t}\n");
        assert_eq!(asked, ["launchctl print-disabled gui/501"]);
        assert_eq!(
            seen(&tasks),
            [("com.me.backup", "/usr/local/bin/backup --all", "Every day at 03:15", Some(true)), ("com.me.poll", "/usr/local/bin/poll", "Every 30 minutes", Some(false))],
            "a job with no schedule is left out, and the override says whether it is on"
        );
        assert!(tasks.iter().all(|t| t.can_change && t.can_run && t.last_run.is_empty() && t.next_run.is_empty()), "launchd gives no last or next run: they stay empty");
    }

    #[test]
    fn a_job_that_also_runs_at_load_is_only_in_the_startup_list() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 0, NO_OVERRIDES);
        runner.prepare(When::Nth(1), 0, NO_OVERRIDES);
        let startup: Vec<String> = jobs(Kind::UserAgents, &runner).list().unwrap().into_iter().map(|e| e.name).collect();
        let scheduled: Vec<String> = source(Kind::UserAgents, &runner).list().unwrap().into_iter().map(|t| t.name).collect();
        assert_eq!(startup, ["com.me.both"]);
        assert!(!scheduled.contains(&"com.me.both".to_string()), "{scheduled:?}");
        let (daemons, _) = listed(Kind::Daemons, NO_OVERRIDES);
        assert!(!daemons.iter().any(|t| t.name == "com.vendor.alive"), "a kept-alive job with an interval is a startup entry too");
    }

    #[test]
    fn mac_wide_jobs_are_listed_and_apples_own_are_not() {
        let (agents, _) = listed(Kind::Agents, NO_OVERRIDES);
        assert_eq!(seen(&agents), [("com.vendor.weekly", "/Library/Vendor/report", "Mondays at 09:00; Day 1 of the month at 00:00", Some(true))]);
        let (daemons, asked) = listed(Kind::Daemons, NO_OVERRIDES);
        assert_eq!(asked, ["launchctl print-disabled system"]);
        assert_eq!(seen(&daemons), [("com.vendor.cleanup", "/Library/Vendor/cleanup", "Every hour at :30", Some(false))], "the file's Disabled holds without an override; /System is never read");
    }

    #[test]
    fn calendar_and_interval_triggers_read_as_text() {
        let dict = |pairs: &[(&str, i64)]| Value::Dict(pairs.iter().map(|(k, v)| (k.to_string(), Value::Integer(*v))).collect());
        let job = |key: &str, v: Value| Value::Dict(vec![(key.to_string(), v)]);
        let cases = [
            (job("StartInterval", Value::Integer(45)), "Every 45 seconds"),
            (job("StartInterval", Value::Integer(60)), "Every minute"),
            (job("StartInterval", Value::Integer(7200)), "Every 2 hours"),
            (job("StartInterval", Value::Integer(86400)), "Every day"),
            (job("StartCalendarInterval", dict(&[])), "Every minute"),
            (job("StartCalendarInterval", dict(&[("Hour", 3)])), "Every day, every minute from 03:00 to 03:59"),
            (job("StartCalendarInterval", dict(&[("Weekday", 0), ("Hour", 22), ("Minute", 5)])), "Sundays at 22:05"),
            (job("StartCalendarInterval", dict(&[("Weekday", 7), ("Minute", 0)])), "Sundays, every hour at :00"),
            (job("StartCalendarInterval", dict(&[("Month", 3), ("Day", 15), ("Hour", 12), ("Minute", 0)])), "Day 15 of the month in March at 12:00"),
        ];
        for (plist, text) in cases {
            assert_eq!(trigger(&plist).as_deref(), Some(text), "{plist:?}");
        }
        assert_eq!(trigger(&Value::Dict(vec![])), None);
    }

    fn task(source: &str, name: &str) -> ScheduledTask {
        ScheduledTask { name: name.into(), source: source.into(), can_change: true, can_run: true, ..Default::default() }
    }

    fn granted(runner: &RecordingRunner) {
        runner.elevate_as(System::MacOs, Spawned::Exited { code: 0, stderr: String::new() });
    }

    #[test]
    fn a_users_job_is_turned_off_on_and_run_now_without_a_prompt() {
        let runner = Arc::new(RecordingRunner::default());
        for n in 0..3 {
            runner.prepare(When::Nth(n), 0, "");
        }
        let s = source(Kind::UserAgents, &runner);
        s.set_enabled(&task(USER_AGENTS, "com.me.backup"), false).unwrap();
        s.set_enabled(&task(USER_AGENTS, "com.me.backup"), true).unwrap();
        s.run_now(&task(USER_AGENTS, "com.me.backup")).unwrap();
        assert_eq!(asked(&runner), ["launchctl disable gui/501/com.me.backup", "launchctl enable gui/501/com.me.backup", "launchctl kickstart gui/501/com.me.backup"]);
    }

    #[test]
    fn mac_wide_jobs_go_through_the_administrator_prompt() {
        for (kind, id, label, domain) in [(Kind::Agents, AGENTS, "com.vendor.weekly", "gui/501"), (Kind::Daemons, DAEMONS, "com.vendor.cleanup", "system")] {
            let runner = Arc::new(RecordingRunner::default());
            granted(&runner);
            let s = source(kind, &runner);
            s.set_enabled(&task(id, label), true).unwrap();
            s.set_enabled(&task(id, label), false).unwrap();
            s.run_now(&task(id, label)).unwrap();
            assert_eq!(
                asked(&runner),
                [
                    format!("elevated 'launchctl' 'enable' '{domain}/{label}'"),
                    format!("elevated 'launchctl' 'disable' '{domain}/{label}'"),
                    format!("elevated 'launchctl' 'kickstart' '{domain}/{label}'"),
                ],
                "{kind:?}"
            );
        }
    }

    #[test]
    fn a_refused_run_says_why() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 113, "Could not find service \"com.me.backup\" in domain for user gui: 501\n");
        assert_eq!(source(Kind::UserAgents, &runner).run_now(&task(USER_AGENTS, "com.me.backup")), Err("Could not find service \"com.me.backup\" in domain for user gui: 501".to_string()));
        let runner = Arc::new(RecordingRunner::default());
        runner.elevate_as(System::MacOs, Spawned::Exited { code: 1, stderr: "0:62: execution error: User canceled. (-128)\n".into() });
        assert_eq!(source(Kind::Daemons, &runner).run_now(&task(DAEMONS, "com.vendor.cleanup")), Err(crate::action_elevation::PERMISSION_DISMISSED.to_string()));
    }

    #[test]
    fn a_key_that_is_not_a_job_label_runs_nothing() {
        for bad in ["", "-k", "a b", "x/../y", "it's"] {
            let runner = Arc::new(RecordingRunner::default());
            granted(&runner);
            let s = source(Kind::Daemons, &runner);
            assert!(s.set_enabled(&task(DAEMONS, bad), false).is_err(), "{bad:?}");
            assert!(s.run_now(&task(DAEMONS, bad)).is_err(), "{bad:?}");
            assert!(runner.launches().is_empty(), "{bad:?}");
        }
    }
}
