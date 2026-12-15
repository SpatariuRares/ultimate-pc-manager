//! Scheduled tasks: what the system runs on a schedule, as the Scheduled tab
//! of Startup apps lists them.
//!
//! Tasks come from sources shaped like the startup sources
//! ([`crate::startup_entries::StartupSource`]): an id, a list that can fail
//! on its own, and a change sent back to the source that read the task; a
//! scheduled source can also run a task now, and says per task whether it
//! can be changed and run. The lists of every source are shown together
//! through the same rules as the startup entries
//! ([`crate::startup_entries::gather`]).
//!
//! Linux reads the user's and the system's systemd timers and, read-only,
//! the cron jobs; Windows reads Task Scheduler's tasks; macOS reads the
//! launchd jobs that run on a calendar or an interval; the other systems
//! have no source yet and do not offer the system facility.

use crate::availability::SystemFacility;
use crate::i18n::{t as tr, tf};
use crate::startup_entries::{gather, source_named};

// The user's systemd timers (Linux; tested on every system).
#[cfg(any(target_os = "linux", test))]
mod systemd_timers;
// Cron jobs, read-only (Linux; tested on every system).
#[cfg(any(target_os = "linux", test))]
mod cron;
// Task Scheduler's tasks (Windows; tested on every system).
#[cfg(any(windows, test))]
mod task_scheduler;
// The launchd jobs that run on a calendar or an interval (macOS; tested on
// every system).
#[cfg(any(target_os = "macos", test))]
mod launchd_jobs;

/// The system facilities the scheduled tasks implement: the systemd timers
/// and cron jobs on Linux, the calendar and interval launchd jobs on macOS,
/// Task Scheduler on Windows, nothing yet elsewhere.
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::ScheduledTasks];
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub const FACILITIES: &[SystemFacility] = &[];
/// The reasons it names for a missing system facility: none, on any system.
pub const REASONS: &[(SystemFacility, &str)] = &[];

/// Said when a change names a task no source knows.
pub const GONE: &str = "startup.scheduled.errors.gone";

/// One task as a source reads it. A field the system does not give stays
/// empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScheduledTask {
    /// The task's name (a systemd timer: its unit).
    pub name: String,
    /// What the task starts (a systemd timer: the unit it activates; a
    /// cron job: its command).
    pub program: String,
    /// When it runs, as the system gives it (a cron job: its schedule).
    pub trigger: String,
    /// When it last ran, as shown ("2026-12-13 00:00").
    pub last_run: String,
    /// When it runs next, as shown.
    pub next_run: String,
    /// What its last run returned, as shown (a Task Scheduler task).
    pub last_result: String,
    /// The program file whose publisher is shown: the path, its folders
    /// spelled out; empty when the task names no file to check.
    pub program_file: String,
    /// Whether it is a system task (Windows: under `\Microsoft\`), hidden
    /// unless the tab is asked to show system tasks.
    pub system: bool,
    /// Whether it is on; `None` when the system did not say.
    pub enabled: Option<bool>,
    /// The source that read this task, so a change goes back to it.
    pub source: String,
    /// Whether its source can turn it off and on.
    pub can_change: bool,
    /// Whether its source can run it now.
    pub can_run: bool,
}

/// One way the system runs tasks on a schedule.
#[cfg_attr(not(any(target_os = "linux", target_os = "macos", windows)), allow(dead_code))]
pub trait ScheduledSource {
    /// Names this source in [`ScheduledTask::source`].
    fn id(&self) -> &'static str;
    /// The source's tasks, or why it could not be read.
    fn list(&self) -> Result<Vec<ScheduledTask>, String>;
    /// Turns one of this source's tasks off or on.
    fn set_enabled(&self, task: &ScheduledTask, enable: bool) -> Result<(), String>;
    /// Runs one of this source's tasks now.
    fn run_now(&self, task: &ScheduledTask) -> Result<(), String>;
    /// How many tasks the last [`ScheduledSource::list`] could not read with
    /// this account's rights (they are not listed).
    fn not_shown(&self) -> usize {
        0
    }
    /// What the last [`ScheduledSource::list`] could not read although it
    /// listed the rest (Task Scheduler: the folders it could not open), said
    /// in the tab's notice for this source; `None` when it read everything.
    fn notice(&self) -> Option<String> {
        None
    }
}

/// The tasks of every source, in the sources' order, and the sources that
/// could not be read with why (they contribute nothing).
pub fn list_all(sources: &[Box<dyn ScheduledSource>]) -> (Vec<ScheduledTask>, Vec<(&'static str, String)>) {
    gather(sources, |s| s.id(), |s| s.list(), |t, id| t.source = id.to_string())
}

/// Gives the change to the source that read `task`, unless that source said
/// the task cannot be changed.
pub fn set_enabled_in(sources: &[Box<dyn ScheduledSource>], task: &ScheduledTask, enable: bool) -> Result<(), String> {
    let source = source_named(sources, |s| s.id(), &task.source).ok_or_else(|| tr(GONE).to_string())?;
    if !task.can_change {
        return Err(tf("startup.scheduled.errors.cannotChange", &[("name", &task.name)]));
    }
    source.set_enabled(task, enable)
}

/// Asks the source that read `task` to run it now, unless that source said
/// it cannot.
pub fn run_now_in(sources: &[Box<dyn ScheduledSource>], task: &ScheduledTask) -> Result<(), String> {
    let source = source_named(sources, |s| s.id(), &task.source).ok_or_else(|| tr(GONE).to_string())?;
    if !task.can_run {
        return Err(tf("startup.scheduled.errors.cannotRun", &[("name", &task.name)]));
    }
    source.run_now(task)
}

/// What names `task` for as long as it exists: its source with its name there.
pub fn task_id(task: &ScheduledTask) -> String {
    format!("{}|{}", task.source, task.name)
}

/// Turns the task named `id` off or on, read again from its source.
fn set_enabled_by_id(sources: &[Box<dyn ScheduledSource>], id: &str, enable: bool) -> Result<(), String> {
    set_enabled_in(sources, &task_named(sources, id)?, enable)
}

/// Runs the task named `id` now, read again from its source.
fn run_now_by_id(sources: &[Box<dyn ScheduledSource>], id: &str) -> Result<(), String> {
    run_now_in(sources, &task_named(sources, id)?)
}

/// The task named `id` as its source reads it now: where it lives is the
/// source's business, not the page's. Only the source the id names (the
/// part before its first `|`) is read again; the others are not asked.
fn task_named(sources: &[Box<dyn ScheduledSource>], id: &str) -> Result<ScheduledTask, String> {
    let gone = || tr(GONE).to_string();
    let (source_id, name) = id.split_once('|').ok_or_else(gone)?;
    let source = source_named(sources, |s| s.id(), source_id).ok_or_else(gone)?;
    let tasks = source.list().map_err(|_| gone())?;
    let mut task = tasks.into_iter().find(|t| t.name == name).ok_or_else(gone)?;
    task.source = source.id().to_string();
    Ok(task)
}

/// Turns the task named `id` (a [`task_id`]) off or on, on this system.
pub fn set_scheduled_enabled(id: &str, enable: bool) -> Result<(), String> {
    set_enabled_by_id(&sources(), id, enable)
}

/// Runs the task named `id` (a [`task_id`]) now, on this system.
pub fn run_scheduled(id: &str) -> Result<(), String> {
    run_now_by_id(&sources(), id)
}

/// The sources of this system, in the order their tasks are shown.
fn sources() -> Vec<Box<dyn ScheduledSource>> {
    #[cfg(target_os = "linux")]
    let sources: Vec<Box<dyn ScheduledSource>> = vec![
        Box::new(systemd_timers::SystemdTimers::system()),
        Box::new(systemd_timers::SystemdTimers::system_wide()),
        Box::new(cron::Cron::system()),
    ];
    #[cfg(windows)]
    let sources: Vec<Box<dyn ScheduledSource>> = vec![Box::new(task_scheduler::TaskScheduler::system())];
    #[cfg(target_os = "macos")]
    let sources: Vec<Box<dyn ScheduledSource>> = {
        use crate::startup_entries::launch_jobs::{Kind, LaunchJobs};
        let home = std::env::var("HOME").unwrap_or_default();
        // SAFETY: getuid cannot fail and touches no memory.
        let uid = unsafe { libc::getuid() };
        [Kind::UserAgents, Kind::Agents, Kind::Daemons]
            .into_iter()
            .map(|kind| {
                let jobs = LaunchJobs { kind, root: crate::fs_root::FsRoot::system(), home: home.clone(), uid, runner: std::sync::Arc::new(crate::platform::SystemRunner) };
                Box::new(launchd_jobs::LaunchdJobs(jobs)) as Box<dyn ScheduledSource>
            })
            .collect()
    };
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    let sources = Vec::new();
    sources
}

/// Where the list comes from, as the tab's band says it.
#[cfg(not(windows))]
pub fn sources_note() -> &'static str {
    if cfg!(target_os = "macos") {
        tr("startup.scheduled.sources.macos")
    } else {
        tr("startup.scheduled.sources.linux")
    }
}
#[cfg(windows)]
pub fn sources_note() -> &'static str {
    tr("startup.scheduled.sources.windows")
}

/// What the tab calls what a task starts: the unit a systemd timer starts,
/// the program of a Task Scheduler task or a launchd job.
#[cfg(not(any(windows, target_os = "macos")))]
pub const PROGRAM_LABEL: &str = "startup.scheduled.columns.unitStarted";
#[cfg(any(windows, target_os = "macos"))]
pub const PROGRAM_LABEL: &str = "startup.scheduled.columns.program";

/// Why `task` can only be viewed here, as its side panel says it (a cron
/// job); empty for a task its source could change or run.
pub fn view_only(task: &ScheduledTask) -> &'static str {
    match task.source.as_str() {
        #[cfg(any(target_os = "linux", test))]
        cron::ID => tr(cron::VIEW_ONLY),
        _ => "",
    }
}

/// What a source is called in a notice.
fn label(id: &str) -> &str {
    match id {
        #[cfg(any(target_os = "linux", test))]
        systemd_timers::ID => tr("startup.scheduled.notice.systemdUserTimers"),
        #[cfg(any(target_os = "linux", test))]
        systemd_timers::SYSTEM_ID => tr("startup.scheduled.notice.systemdSystemTimers"),
        #[cfg(any(target_os = "linux", test))]
        cron::ID => tr("startup.scheduled.notice.cronTables"),
        #[cfg(any(windows, test))]
        task_scheduler::ID => tr("startup.scheduled.notice.taskScheduler"),
        #[cfg(any(target_os = "macos", test))]
        crate::startup_entries::launch_jobs::USER_AGENTS => tr("startup.notice.yourLaunchAgents"),
        #[cfg(any(target_os = "macos", test))]
        crate::startup_entries::launch_jobs::AGENTS => tr("startup.notice.macLaunchAgents"),
        #[cfg(any(target_os = "macos", test))]
        crate::startup_entries::launch_jobs::DAEMONS => tr("startup.notice.launchDaemons"),
        other => other,
    }
}

/// What the tab reads: the tasks of every source that can be read, a
/// notice ("source: why") for each one that cannot (it lists nothing; the
/// others still show), and how many tasks could not be read with this
/// account's rights.
#[derive(Debug, Default)]
pub struct Read {
    pub tasks: Vec<ScheduledTask>,
    pub notices: Vec<String>,
    pub not_shown: usize,
}

/// [`Read`] on this system.
pub fn list_scheduled_noticed() -> Read {
    noticed(&sources())
}

fn noticed(sources: &[Box<dyn ScheduledSource>]) -> Read {
    let (tasks, failures) = list_all(sources);
    let partly = sources.iter().filter_map(|s| s.notice().map(|why| (s.id(), why)));
    let notices = failures.into_iter().chain(partly).map(|(id, why)| format!("{}: {why}", label(id))).collect();
    Read { tasks, notices, not_shown: sources.iter().map(|s| s.not_shown()).sum() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_root::FsRoot;
    use crate::platform::{RecordingRunner, When};
    use std::sync::Arc;

    struct Fake {
        id: &'static str,
        result: Result<Vec<&'static str>, &'static str>,
    }

    fn boxed(id: &'static str, result: Result<Vec<&'static str>, &'static str>) -> Box<dyn ScheduledSource> {
        Box::new(Fake { id, result })
    }

    impl ScheduledSource for Fake {
        fn id(&self) -> &'static str {
            self.id
        }
        fn list(&self) -> Result<Vec<ScheduledTask>, String> {
            match &self.result {
                Ok(names) => Ok(names.iter().map(|n| ScheduledTask { name: n.to_string(), can_change: true, can_run: true, ..Default::default() }).collect()),
                Err(why) => Err(why.to_string()),
            }
        }
        fn set_enabled(&self, task: &ScheduledTask, enable: bool) -> Result<(), String> {
            Err(format!("{} set {} {enable}", self.id, task.name))
        }
        fn run_now(&self, task: &ScheduledTask) -> Result<(), String> {
            Err(format!("{} ran {}", self.id, task.name))
        }
    }

    #[test]
    fn every_task_carries_its_source_and_a_failing_source_does_not_hide_the_others() {
        let sources = vec![boxed("a", Err("no bus")), boxed("b", Ok(vec!["one", "two"]))];
        let Read { tasks, notices, .. } = noticed(&sources);
        let seen: Vec<_> = tasks.iter().map(|t| (t.source.as_str(), t.name.as_str())).collect();
        assert_eq!(seen, [("b", "one"), ("b", "two")]);
        assert_eq!(notices, ["a: no bus"]);
    }

    #[test]
    fn a_change_or_a_run_goes_to_the_source_that_read_the_task_only_when_it_can() {
        let sources = vec![boxed("a", Ok(vec![])), boxed("b", Ok(vec![]))];
        let able = ScheduledTask { name: "x".into(), source: "b".into(), can_change: true, can_run: true, ..Default::default() };
        assert_eq!(set_enabled_in(&sources, &able, false), Err("b set x false".to_string()));
        assert_eq!(run_now_in(&sources, &able), Err("b ran x".to_string()));
        let fixed = ScheduledTask { name: "x".into(), source: "b".into(), ..Default::default() };
        assert_eq!(set_enabled_in(&sources, &fixed, true), Err("x cannot be turned off or on".to_string()));
        assert_eq!(run_now_in(&sources, &fixed), Err("x cannot be run now".to_string()));
        let gone = ScheduledTask { source: "c".into(), can_change: true, can_run: true, ..Default::default() };
        assert_eq!(set_enabled_in(&sources, &gone, true), Err(tr(GONE).to_string()));
        assert_eq!(run_now_in(&sources, &gone), Err(tr(GONE).to_string()));
    }

    #[test]
    fn a_change_or_a_run_by_id_reads_the_task_again_and_goes_to_its_source() {
        let sources = vec![boxed("a", Err("no bus")), boxed("b", Ok(vec!["one", "two"]))];
        let (tasks, _) = list_all(&sources);
        assert_eq!(tasks.iter().map(task_id).collect::<Vec<_>>(), ["b|one", "b|two"]);
        assert_eq!(set_enabled_by_id(&sources, "b|two", true), Err("b set two true".to_string()));
        assert_eq!(run_now_by_id(&sources, "b|one"), Err("b ran one".to_string()));
        assert_eq!(set_enabled_by_id(&sources, "b|gone", false), Err(tr(GONE).to_string()));
        assert_eq!(run_now_by_id(&sources, "a|one"), Err(tr(GONE).to_string()));
    }

    /// A source that must not be read.
    struct Untouched(&'static str);

    impl ScheduledSource for Untouched {
        fn id(&self) -> &'static str {
            self.0
        }
        fn list(&self) -> Result<Vec<ScheduledTask>, String> {
            panic!("{} was read", self.0)
        }
        fn set_enabled(&self, _: &ScheduledTask, _: bool) -> Result<(), String> {
            panic!("{} was changed", self.0)
        }
        fn run_now(&self, _: &ScheduledTask) -> Result<(), String> {
            panic!("{} was run", self.0)
        }
    }

    #[test]
    fn a_change_or_a_run_by_id_reads_only_the_source_the_id_names() {
        let sources: Vec<Box<dyn ScheduledSource>> = vec![Box::new(Untouched("a")), boxed("b", Ok(vec!["one", "x|y"])), Box::new(Untouched("c"))];
        assert_eq!(set_enabled_by_id(&sources, "b|one", true), Err("b set one true".to_string()));
        assert_eq!(run_now_by_id(&sources, "b|one"), Err("b ran one".to_string()));
        assert_eq!(run_now_by_id(&sources, "b|x|y"), Err("b ran x|y".to_string()), "a name may hold the separator");
        assert_eq!(run_now_by_id(&sources, "d|one"), Err(tr(GONE).to_string()), "a source no longer there");
        assert_eq!(run_now_by_id(&sources, "no separator"), Err(tr(GONE).to_string()));
    }

    #[test]
    fn the_tasks_task_scheduler_could_not_read_are_counted_and_the_readable_ones_listed() {
        use task_scheduler::{fake::FakeReader, RawTask, TaskScheduler};
        let reader = FakeReader::with(vec![RawTask { path: r"\Updater".into(), ..Default::default() }], 2);
        let sources: Vec<Box<dyn ScheduledSource>> = vec![boxed("a", Ok(vec!["one"])), Box::new(TaskScheduler::over(reader, |_| None))];
        let read = noticed(&sources);
        assert_eq!(read.tasks.iter().map(task_id).collect::<Vec<_>>(), ["a|one", r"task-scheduler|\Updater"]);
        assert_eq!(read.notices, Vec::<String>::new());
        assert_eq!(read.not_shown, 2);
    }

    #[test]
    fn the_folders_task_scheduler_could_not_open_are_named_in_its_notice_while_its_tasks_still_show() {
        use task_scheduler::{fake::FakeReader, Listing, RawTask, TaskScheduler};
        let reader = FakeReader::with(vec![], 0);
        *reader.listing.lock().unwrap() = Ok(Listing { tasks: vec![RawTask { path: r"\Updater".into(), ..Default::default() }], not_shown: 0, folders_not_read: 1 });
        let sources: Vec<Box<dyn ScheduledSource>> = vec![boxed("a", Err("no bus")), Box::new(TaskScheduler::over(reader, |_| None))];
        let read = noticed(&sources);
        assert_eq!(read.tasks.iter().map(task_id).collect::<Vec<_>>(), [r"task-scheduler|\Updater"]);
        assert_eq!(read.notices, ["a: no bus", "Task Scheduler: 1 task folder this account cannot open"]);
    }

    #[test]
    fn a_timer_source_that_cannot_be_read_is_named_in_its_notice() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 1, "boom");
        runner.prepare(When::Nth(1), 1, "boom");
        let sources: Vec<Box<dyn ScheduledSource>> = vec![Box::new(systemd_timers::SystemdTimers::over(runner, |_| 0))];
        let Read { tasks, notices, .. } = noticed(&sources);
        assert!(tasks.is_empty());
        assert_eq!(notices, ["systemd user timers: boom"]);
    }

    #[test]
    fn a_launchd_folder_that_cannot_be_read_is_named_while_the_others_still_show() {
        use crate::startup_entries::launch_jobs::{Kind, LaunchJobs};
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 113, "Could not find domain for port identifier: gui/501\n");
        runner.prepare(When::Nth(1), 0, "\n\tdisabled services = {\n\t}\n");
        let root = FsRoot::at(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/macos/scheduled"));
        let source = |kind| {
            let jobs = LaunchJobs { kind, root: root.clone(), home: "/Users/me".into(), uid: 501, runner: runner.clone() };
            Box::new(launchd_jobs::LaunchdJobs(jobs)) as Box<dyn ScheduledSource>
        };
        let Read { tasks, notices, .. } = noticed(&[source(Kind::UserAgents), source(Kind::Daemons)]);
        assert_eq!(tasks.iter().map(task_id).collect::<Vec<_>>(), ["launch-daemons|com.vendor.cleanup"]);
        assert_eq!(notices, ["your LaunchAgents: Could not find domain for port identifier: gui/501"]);
        assert_eq!(view_only(&tasks[0]), "", "a launchd job has its switch and Run now");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_scheduled_tasks_are_offered_on_macos() {
        assert_eq!(FACILITIES, [SystemFacility::ScheduledTasks]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_column_names_the_program_a_job_starts() {
        assert_eq!(tr(PROGRAM_LABEL), "Program");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_the_column_names_the_unit_a_timer_starts() {
        assert_eq!(tr(PROGRAM_LABEL), "Unit started");
    }

    #[test]
    fn the_user_and_system_timer_sources_fail_apart_and_each_is_named() {
        let timers = r#"[{"next":0,"last":0,"unit":"backup.timer","activates":"backup.service"}]"#;
        let failing = || {
            let runner = Arc::new(RecordingRunner::default());
            runner.prepare(When::Nth(0), 1, "boom");
            runner.prepare(When::Nth(1), 1, "boom");
            runner
        };
        let listing = || {
            let runner = Arc::new(RecordingRunner::default());
            runner.prepare(When::Nth(0), 0, timers);
            runner
        };
        let sources: Vec<Box<dyn ScheduledSource>> = vec![Box::new(systemd_timers::SystemdTimers::over(failing(), |_| 0)), Box::new(systemd_timers::SystemdTimers::over_system(listing(), |_| 0))];
        let Read { tasks, notices, .. } = noticed(&sources);
        assert_eq!(tasks.iter().map(task_id).collect::<Vec<_>>(), [format!("{}|backup.timer", systemd_timers::SYSTEM_ID)]);
        assert_eq!(notices, ["systemd user timers: boom"]);
        let sources: Vec<Box<dyn ScheduledSource>> = vec![Box::new(systemd_timers::SystemdTimers::over(listing(), |_| 0)), Box::new(systemd_timers::SystemdTimers::over_system(failing(), |_| 0))];
        let Read { tasks, notices, .. } = noticed(&sources);
        assert_eq!(tasks.iter().map(task_id).collect::<Vec<_>>(), [format!("{}|backup.timer", systemd_timers::ID)]);
        assert_eq!(notices, ["systemd system timers: boom"]);
    }

    #[test]
    fn without_systemd_the_cron_jobs_still_show_and_the_timers_source_is_named_unreadable() {
        let no_systemctl = Arc::new(RecordingRunner::default());
        no_systemctl.answer("No such file or directory");
        let crontab = Arc::new(RecordingRunner::default());
        crontab.prepare(When::Nth(0), 0, "0 9 * * * backup-notes\n");
        let sources: Vec<Box<dyn ScheduledSource>> = vec![
            Box::new(systemd_timers::SystemdTimers::over(no_systemctl, |_| 0)),
            Box::new(cron::Cron::over(crontab, crate::fs_root::fixture("cron-none"))),
        ];
        let Read { tasks, notices, .. } = noticed(&sources);
        let seen: Vec<_> = tasks.iter().map(|t| (t.source.as_str(), t.trigger.as_str(), t.program.as_str())).collect();
        assert_eq!(seen, [(cron::ID, "0 9 * * *", "backup-notes")]);
        assert_eq!(notices, ["systemd user timers: systemd is not running here"]);
        assert_eq!(view_only(&tasks[0]), tr(cron::VIEW_ONLY), "its panel says why it has no switch and no Run now");
    }
}
