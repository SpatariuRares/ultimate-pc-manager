//! Cron jobs, read-only: the user's own table and the system cron files the
//! user can read.
//!
//! The user's table is read with `crontab -l` (no `-u`: other users' tables
//! are never read); a missing `crontab` or "no crontab for user" is an empty
//! table. The system files are `/etc/crontab`, `/etc/cron.d/*` (lines with a
//! user field) and the scripts of `/etc/cron.{hourly,daily,weekly,monthly}`,
//! each read where it can be. As cron's run-parts does, a file there counts
//! only when its name is letters, digits, `_` and `-` (so `*.dpkg-old`,
//! `README.txt` or a backup `job~` are left out) and, in the periodic
//! folders, only when it is executable (checked on Unix; elsewhere only the
//! tests read these files). Each line becomes a task: its schedule is the
//! trigger, its command the program. Comments, blank lines and variable
//! assignments are skipped. The app never changes a crontab: a cron task can
//! be neither turned off or on nor run from here.

use super::{ScheduledSource, ScheduledTask};
use crate::fs_root::FsRoot;
use crate::i18n::{t as tr, tf};
use crate::platform::ProcessRunner;
use crate::services::sources::{run_text, Output};
use std::sync::Arc;

/// Names this source in [`ScheduledTask::source`].
pub const ID: &str = "cron";
/// Why a cron task has no switch and no Run now, as the side panel says it.
pub const VIEW_ONLY: &str = "startup.scheduled.viewOnly.cron";

/// The folders whose scripts cron runs on a fixed period, with that period.
const PERIODIC: [(&str, &str); 4] = [("hourly", "etc/cron.hourly"), ("daily", "etc/cron.daily"), ("weekly", "etc/cron.weekly"), ("monthly", "etc/cron.monthly")];

pub struct Cron {
    runner: Arc<dyn ProcessRunner>,
    root: FsRoot,
}

impl Cron {
    /// The user's table as `runner` lists it, and the system files under `root`.
    pub fn over(runner: Arc<dyn ProcessRunner>, root: FsRoot) -> Self {
        Cron { runner, root }
    }

    /// The running system's cron jobs.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn system() -> Self {
        Self::over(Arc::new(crate::platform::SystemRunner), FsRoot::system())
    }

    /// The user's own table; empty when there is none or no `crontab`.
    fn user_table(&self) -> Result<Vec<ScheduledTask>, String> {
        match run_text(&*self.runner, "crontab", &["-l"]) {
            Output::NotStarted => Ok(Vec::new()),
            Output::Exited(0, text) => Ok(table("crontab", &text, false)),
            Output::Exited(_, text) if text.to_lowercase().contains("no crontab for") => Ok(Vec::new()),
            Output::Exited(code, text) => {
                let said = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
                Err(if said.is_empty() { tf("startup.errors.programEnded", &[("program", &"crontab"), ("code", &code)]) } else { said.chars().take(200).collect() })
            }
        }
    }

    /// The system files that can be read.
    fn system_files(&self) -> Vec<ScheduledTask> {
        let mut tasks = Vec::new();
        if let Some(text) = self.root.read("etc/crontab") {
            tasks.extend(table("/etc/crontab", &text, true));
        }
        for name in self.root.list_dir("etc/cron.d").into_iter().filter(|n| runs_by_name(n)) {
            let rel = format!("etc/cron.d/{name}");
            if let Some(text) = self.root.read(&rel) {
                tasks.extend(table(&format!("/{rel}"), &text, true));
            }
        }
        for (period, folder) in PERIODIC {
            for name in self.root.list_dir(folder).into_iter().filter(|n| runs_by_name(n) && is_executable(&self.root.path(&format!("{folder}/{n}")))) {
                let path = format!("/{folder}/{name}");
                tasks.push(ScheduledTask { name: path.clone(), program: path, trigger: period.to_string(), ..Default::default() });
            }
        }
        tasks
    }
}

impl ScheduledSource for Cron {
    fn id(&self) -> &'static str {
        ID
    }

    fn list(&self) -> Result<Vec<ScheduledTask>, String> {
        let mut tasks = self.user_table()?;
        tasks.extend(self.system_files());
        Ok(tasks)
    }

    fn set_enabled(&self, _task: &ScheduledTask, _enable: bool) -> Result<(), String> {
        Err(tr(VIEW_ONLY).to_string())
    }

    fn run_now(&self, _task: &ScheduledTask) -> Result<(), String> {
        Err(tr(VIEW_ONLY).to_string())
    }
}

/// Whether run-parts runs a file of this name: `^[A-Za-z0-9_-]+$`.
fn runs_by_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Whether `path` is a file someone may execute (run-parts skips the rest).
#[cfg(unix)]
fn is_executable(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Without Unix modes (only the tests read cron files there): any file.
#[cfg(not(unix))]
fn is_executable(path: &std::path::Path) -> bool {
    path.is_file()
}

/// The jobs of one cron table named `name`; a system table (`with_user`)
/// has a user field between the schedule and the command.
fn table(name: &str, text: &str, with_user: bool) -> Vec<ScheduledTask> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            // A job's schedule starts with a minute (a digit or `*`) or a
            // nickname (`@daily`); anything else is a comment, a blank line
            // or a variable assignment.
            let fields = match line.chars().next()? {
                '@' => 1,
                c if c.is_ascii_digit() || c == '*' => 5,
                _ => return None,
            };
            let (schedule, rest) = split_words(line, fields)?;
            let command = if with_user { split_words(rest, 1)?.1 } else { rest };
            (!command.is_empty()).then(|| ScheduledTask { name: name.to_string(), program: command.to_string(), trigger: schedule.to_string(), ..Default::default() })
        })
        .collect()
}

/// `text` cut after its first `n` words: those words (as written, spaces
/// between them made single) and the rest, trimmed.
fn split_words(text: &str, n: usize) -> Option<(String, &str)> {
    let mut rest = text.trim_start();
    let mut words = Vec::new();
    for _ in 0..n {
        let end = rest.find(char::is_whitespace)?;
        words.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    Some((words.join(" "), rest.trim_end()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_root::fixture;
    use crate::platform::{Launch, RecordingRunner, When};

    const USER_TABLE: &str = "\
# Edit this file to introduce tasks to be run by cron.
MAILTO=\"\"
PATH = /usr/bin:/bin

*/15 * * * *   /home/me/bin/sync-notes --quiet
@reboot /home/me/bin/start-tunnel
   # an indented comment
0 9 * * 1-5 notify-send \"Stand-up\"
";

    fn asked(runner: &RecordingRunner) -> Vec<String> {
        runner
            .launches()
            .into_iter()
            .map(|l| match l {
                Launch::Run { program, args, .. } => format!("{program} {}", args.join(" ")),
                other => panic!("unexpected {other:?}"),
            })
            .collect()
    }

    fn seen(tasks: &[ScheduledTask]) -> Vec<(&str, &str, &str)> {
        tasks.iter().map(|t| (t.name.as_str(), t.trigger.as_str(), t.program.as_str())).collect()
    }

    /// A root with no system cron files.
    fn empty_root() -> FsRoot {
        fixture("cron-none")
    }

    #[test]
    fn each_line_of_the_users_crontab_is_a_task_with_its_schedule_as_trigger_and_its_command_as_program() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 0, USER_TABLE);
        let tasks = Cron::over(runner.clone(), empty_root()).list().unwrap();
        assert_eq!(
            seen(&tasks),
            [
                ("crontab", "*/15 * * * *", "/home/me/bin/sync-notes --quiet"),
                ("crontab", "@reboot", "/home/me/bin/start-tunnel"),
                ("crontab", "0 9 * * 1-5", "notify-send \"Stand-up\""),
            ],
            "comments, blank lines and variable assignments are skipped"
        );
        assert_eq!(asked(&runner), ["crontab -l"], "only the user's own table: no other user's is asked for");
    }

    #[test]
    fn the_system_cron_files_are_tasks_too_without_their_user_field() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 1, "no crontab for me");
        let tasks = Cron::over(runner, fixture("cron")).list().unwrap();
        assert_eq!(
            seen(&tasks),
            [
                ("/etc/crontab", "17 * * * *", "cd / && run-parts --report /etc/cron.hourly"),
                ("/etc/cron.d/e2scrub_all", "30 3 * * 0", "test -e /run/systemd/system || SERVICE_MODE=1 /usr/lib/e2fsprogs/e2scrub_all_cron"),
                ("/etc/cron.d/e2scrub_all", "@reboot", "/usr/local/bin/warm-cache"),
                ("/etc/cron.daily/logrotate", "daily", "/etc/cron.daily/logrotate"),
                ("/etc/cron.weekly/man-db", "weekly", "/etc/cron.weekly/man-db"),
            ],
            "a file whose name run-parts skips (e2scrub_all.dpkg-old, logrotate.dpkg-dist) is not a task"
        );
    }

    #[test]
    fn only_the_names_run_parts_runs_count() {
        for good in ["logrotate", "man-db", "e2scrub_all", "0anacron", "A-Z_09"] {
            assert!(runs_by_name(good), "{good}");
        }
        for bad in ["", "job.dpkg-old", "README.txt", "backup~", "has space", ".hidden", "café"] {
            assert!(!runs_by_name(bad), "{bad}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_periodic_script_that_is_not_executable_is_not_a_task() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 1, "no crontab for me");
        let tasks = Cron::over(runner, fixture("cron-modes")).list().unwrap();
        assert_eq!(seen(&tasks), [("/etc/cron.daily/runs", "daily", "/etc/cron.daily/runs")]);
    }

    #[test]
    fn no_crontab_for_the_user_or_no_crontab_program_is_an_empty_table_not_a_failure() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 1, "no crontab for me");
        assert_eq!(Cron::over(runner, empty_root()).list(), Ok(Vec::new()));
        let missing = Arc::new(RecordingRunner::default());
        missing.answer("No such file or directory");
        assert_eq!(Cron::over(missing, empty_root()).list(), Ok(Vec::new()));
    }

    #[test]
    fn a_crontab_that_fails_otherwise_is_a_failure_with_what_it_said() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 1, "crontab: cannot open /var/spool/cron: Permission denied");
        assert_eq!(Cron::over(runner, empty_root()).list(), Err("crontab: cannot open /var/spool/cron: Permission denied".to_string()));
    }

    #[test]
    fn cron_tasks_can_be_neither_changed_nor_run_and_asking_runs_nothing() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 0, USER_TABLE);
        let source = Cron::over(runner.clone(), fixture("cron"));
        let tasks = source.list().unwrap();
        assert!(!tasks.is_empty() && tasks.iter().all(|t| !t.can_change && !t.can_run), "{tasks:?}");
        let before = runner.launches().len();
        assert_eq!(source.set_enabled(&tasks[0], false), Err(tr(VIEW_ONLY).to_string()));
        assert_eq!(source.run_now(&tasks[0]), Err(tr(VIEW_ONLY).to_string()));
        assert_eq!(runner.launches().len(), before, "nothing ran");
    }
}
