//! The launchd source (macOS): the jobs of the system domain and of the
//! user's GUI domain, read with `launchctl print` through the process runner
//! and joined with their property lists for the program, and whether they
//! load at boot or login.
//!
//! Control is `launchctl`: Start is `kickstart`, Stop is `kill SIGTERM`,
//! Restart is `kickstart -k`, and Enable and Disable set launchd's persistent
//! override. Stop is refused on a job launchd keeps alive (`KeepAlive`),
//! since launchd would start it again at once. The system domain's jobs ask for administrator permission
//! through [`ProcessRunner::run_elevated_and_wait`]; the user's do not. Jobs
//! macOS protects with System Integrity Protection offer no action.

use std::collections::HashMap;
use std::sync::Arc;

use super::sources::{check_name, run_text, ControlHost, Output, ServiceSource, SourceError, ALL_ACTIONS};
use super::RunningService;
use crate::fs_root::FsRoot;
use crate::platform::ProcessRunner;
use crate::plist::{self, Value};
use crate::system_lists::ServiceRow;

/// The name this source puts on its rows.
pub const SOURCE: &str = "launchd";

/// Why a protected job offers no action.
pub const PROTECTED: &str = "Protected by System Integrity Protection: macOS does not let this job be changed.";

/// What a refused change of a protected job says.
pub const SIP_REFUSED: &str = "macOS refused: this job is protected by System Integrity Protection.";

/// Why Stop is refused on a job launchd keeps alive.
pub const KEPT_ALIVE: &str = "launchd keeps this job alive and would start it again at once. Disable it so it no longer starts at boot or login.";

/// A job that is not loaded can only be turned on or off.
const UNLOADED_ACTIONS: &[&str] = &["enable", "disable"];

/// The launchd source over a filesystem root (`/` on a Mac, a fixture tree
/// in tests), for the user `uid` whose home is `home` (relative to the root).
pub struct Launchd {
    pub root: FsRoot,
    pub home: String,
    pub uid: u32,
    /// Runs the control commands (and asks for permission).
    pub runner: Arc<dyn ProcessRunner>,
}

/// The two domains listed: the machine's, and the logged-in user's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Domain {
    System,
    User,
}

impl Domain {
    fn label(self) -> &'static str {
        match self {
            Domain::System => "System",
            Domain::User => "User",
        }
    }
}

impl Launchd {
    /// `launchctl`'s name of the domain: `system` or `gui/<uid>`.
    fn target(&self, domain: Domain) -> String {
        match domain {
            Domain::System => "system".into(),
            Domain::User => format!("gui/{}", self.uid),
        }
    }

    /// The folders the domain's job files are read from.
    fn folders(&self, domain: Domain) -> Vec<String> {
        match domain {
            Domain::System => vec!["System/Library/LaunchDaemons".into(), "Library/LaunchDaemons".into()],
            Domain::User => vec![
                "System/Library/LaunchAgents".into(),
                "Library/LaunchAgents".into(),
                format!("{}/Library/LaunchAgents", self.home.trim_matches('/')),
            ],
        }
    }

    /// The job files of the domain by label (a later folder wins).
    fn job_files(&self, domain: Domain) -> HashMap<String, JobFile> {
        let mut files = HashMap::new();
        for folder in self.folders(domain) {
            for name in self.root.list_dir(&folder).into_iter().filter(|n| n.ends_with(".plist")) {
                let rel = format!("{folder}/{name}");
                if let Some(file) = self.job_file(&rel) {
                    files.insert(file.label.clone(), file);
                }
            }
        }
        files
    }

    fn job_file(&self, rel: &str) -> Option<JobFile> {
        let job = plist::parse(&std::fs::read(self.root.path(rel)).ok()?)?;
        Some(JobFile {
            label: job.get("Label")?.as_str()?.to_string(),
            description: describe(&job),
            disabled: job.get("Disabled").and_then(Value::as_bool).unwrap_or(false),
            kept_alive: match job.get("KeepAlive") {
                Some(Value::Bool(on)) => *on,
                Some(Value::Dict(conditions)) => !conditions.is_empty(),
                _ => false,
            },
            protected: rel.starts_with("System/"),
        })
    }

    /// The program or bundle name of the job `label`, from its job file
    /// (named after the label); empty when there is none.
    pub fn description(&self, label: &str) -> String {
        if check_name(label).is_err() || label.contains('/') {
            return String::new();
        }
        [Domain::System, Domain::User]
            .into_iter()
            .flat_map(|d| self.folders(d))
            .find_map(|folder| self.job_file(&format!("{folder}/{label}.plist")))
            .map(|f| f.description)
            .unwrap_or_default()
    }

    /// `launchctl print <domain>`: its jobs and its overrides.
    fn print(&self, runner: &dyn ProcessRunner, domain: Domain) -> Result<Printed, SourceError> {
        match run_text(runner, "launchctl", &["print", &self.target(domain)]) {
            Output::NotStarted => Err(SourceError::Absent),
            Output::Exited(0, text) => Ok(parse_print(&text)),
            // The domain is not there (the user's, without a GUI session).
            Output::Exited(_, text) if text.contains("Could not find domain") => Err(SourceError::Absent),
            Output::Exited(code, text) => Err(SourceError::Failed(first_line(&text).unwrap_or_else(|| format!("launchctl ended with code {code}")))),
        }
    }

    fn domain_rows(&self, runner: &dyn ProcessRunner, domain: Domain) -> Result<Vec<ServiceRow>, SourceError> {
        let printed = self.print(runner, domain)?;
        let files = self.job_files(domain);
        let disabled = |label: &str| printed.overrides.get(label).copied().or_else(|| files.get(label).map(|f| f.disabled)).unwrap_or(false);
        let start_type = |label: &str| match (disabled(label), files.contains_key(label), domain) {
            (true, _, Domain::System) => "Disabled at boot",
            (true, _, Domain::User) => "Disabled at login",
            (false, true, Domain::System) => "At boot",
            (false, true, Domain::User) => "At login",
            (false, false, _) => "On demand",
        };
        let row = |label: &str, pid: u32, loaded: bool| {
            let file = files.get(label);
            // Jobs without a file of their own that Apple names are part of
            // the system, as are those whose file is in /System.
            let protected = file.map_or(label.starts_with("com.apple."), |f| f.protected);
            ServiceRow {
                name: label.to_string(),
                display: file.map(|f| f.description.clone()).unwrap_or_default(),
                pid,
                status: if pid > 0 { "Running" } else { "Stopped" }.into(),
                start_type: start_type(label).into(),
                source: SOURCE.into(),
                scope: domain.label().into(),
                actions: if protected {
                    Some(&[])
                } else if loaded {
                    None
                } else {
                    Some(UNLOADED_ACTIONS)
                },
                read_only: if protected { PROTECTED } else { "" },
            }
        };
        let mut rows: Vec<ServiceRow> = printed.jobs.iter().map(|job| row(&job.label, job.pid, true)).collect();
        // A job that is turned off is not loaded: listed from its file, so
        // it can be turned on again.
        let mut off: Vec<&JobFile> = files.values().filter(|f| disabled(&f.label) && !printed.jobs.iter().any(|j| j.label == f.label)).collect();
        off.sort_by(|a, b| a.label.cmp(&b.label));
        rows.extend(off.into_iter().map(|f| row(&f.label, 0, false)));
        Ok(rows)
    }

    /// The jobs that run, with their process, in both domains.
    pub fn running(&self, runner: &dyn ProcessRunner) -> Vec<RunningService> {
        [Domain::System, Domain::User]
            .into_iter()
            .filter_map(|d| self.print(runner, d).ok())
            .flat_map(|p| p.jobs)
            .filter(|j| j.pid > 0)
            .map(|j| RunningService { pid: j.pid, display: j.label.clone(), name: j.label, shared: false })
            .collect()
    }
}

impl ServiceSource for Launchd {
    fn name(&self) -> &'static str {
        SOURCE
    }

    /// The jobs of the domains that could be read (see [`Self::list_scoped`]).
    fn list(&self, runner: &dyn ProcessRunner) -> Result<Vec<ServiceRow>, SourceError> {
        self.list_scoped(runner).map(|(rows, _)| rows)
    }

    fn list_scoped(&self, runner: &dyn ProcessRunner) -> Result<(Vec<ServiceRow>, Vec<(&'static str, String)>), SourceError> {
        let mut rows = self.domain_rows(runner, Domain::System)?;
        let mut failed = Vec::new();
        // Without a GUI session (a remote login) the user's domain is not
        // there: the system's jobs are listed all the same. Any other
        // failure is said, and the system's jobs are still listed.
        match self.domain_rows(runner, Domain::User) {
            Ok(user) => rows.extend(user),
            Err(SourceError::Absent) => {}
            Err(SourceError::Failed(why)) => failed.push((Domain::User.label(), why)),
        }
        Ok((rows, failed))
    }

    fn control(&self, _host: &ControlHost, scope: &str, name: &str, action: &str) -> Result<(), String> {
        let words: &[&str] = match action {
            "start" => &["kickstart"],
            "stop" => &["kill", "SIGTERM"],
            "restart" => &["kickstart", "-k"],
            "enable" => &["enable"],
            "disable" => &["disable"],
            _ => return Err(format!("\"{action}\" is not something a service can be asked to do.")),
        };
        check_name(name)?;
        if name.contains('/') {
            return Err(format!("\"{name}\" is not a service name."));
        }
        let domain = if scope == Domain::User.label() { Domain::User } else { Domain::System };
        // Stopping a job launchd keeps alive would only restart it.
        if action == "stop" && self.job_files(domain).get(name).is_some_and(|f| f.kept_alive) {
            return Err(KEPT_ALIVE.into());
        }
        let service = format!("{}/{name}", self.target(domain));
        let args: Vec<&str> = words.iter().copied().chain([service.as_str()]).collect();
        let (code, said) = match domain {
            Domain::System => {
                let exit = self.runner.run_elevated_and_wait("launchctl", &args)?;
                (exit.code, exit.stderr)
            }
            Domain::User => match run_text(self.runner.as_ref(), "launchctl", &args) {
                Output::NotStarted => return Err("launchctl could not be started.".into()),
                Output::Exited(code, text) => (code, text),
            },
        };
        if code == 0 {
            return Ok(());
        }
        if code == 150 || said.contains("System Integrity Protection") {
            return Err(SIP_REFUSED.into());
        }
        Err(first_line(&said).unwrap_or_else(|| format!("launchctl failed (exit code {code}).")))
    }

    fn actions(&self, _scope: &str) -> &'static [&'static str] {
        ALL_ACTIONS
    }
}

/// What a job file tells.
struct JobFile {
    label: String,
    description: String,
    disabled: bool,
    /// launchd starts it again when it ends (`KeepAlive` is true or a
    /// dictionary of conditions).
    kept_alive: bool,
    /// It is in /System, which System Integrity Protection guards.
    protected: bool,
}

/// The program a job runs, as its bundle's name when it is inside an app
/// (the innermost one), else the program's file name.
fn describe(job: &Value) -> String {
    let program = job
        .get("Program")
        .and_then(Value::as_str)
        .or_else(|| job.get("ProgramArguments").and_then(Value::as_array).and_then(|a| a.first()).and_then(Value::as_str))
        .or_else(|| job.get("BundleProgram").and_then(Value::as_str))
        .unwrap_or("");
    let parts: Vec<&str> = program.split('/').filter(|p| !p.is_empty()).collect();
    match parts.iter().rev().find_map(|p| p.strip_suffix(".app")) {
        Some(bundle) => bundle.to_string(),
        None => parts.last().map(|p| p.to_string()).unwrap_or_default(),
    }
}

/// The first line with something on it, trimmed.
pub(crate) fn first_line(text: &str) -> Option<String> {
    text.lines().map(str::trim).find(|l| !l.is_empty()).map(|l| l.chars().take(200).collect())
}

/// A job `launchctl print` lists.
#[derive(Debug, PartialEq, Eq)]
struct Job {
    pid: u32,
    label: String,
}

/// What `launchctl print <domain>` tells: the jobs, and the persistent
/// overrides (label, disabled).
#[derive(Debug, Default)]
struct Printed {
    jobs: Vec<Job>,
    overrides: HashMap<String, bool>,
}

/// The persistent overrides (label, disabled) of `launchctl print <domain>`
/// or `launchctl print-disabled <domain>`.
pub(crate) fn overrides(text: &str) -> HashMap<String, bool> {
    parse_print(text).overrides
}

/// The `services` and `disabled services` blocks of the domain (one tab in).
fn parse_print(text: &str) -> Printed {
    let mut printed = Printed::default();
    let mut block = "";
    for line in text.lines() {
        if let Some(head) = line.strip_prefix('\t').filter(|l| !l.starts_with('\t')) {
            block = match head.trim() {
                "services = {" => "services",
                "disabled services = {" => "disabled",
                _ => "",
            };
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        match block {
            // PID (0 when not running), last exit status, label.
            "services" if words.len() >= 3 => {
                if let Ok(pid) = words[0].parse::<u32>() {
                    printed.jobs.push(Job { pid, label: words[2..].join(" ") });
                }
            }
            // "label" => disabled (or enabled; older systems: true / false).
            "disabled" => {
                if let Some((label, state)) = line.trim().split_once("=>") {
                    let off = matches!(state.trim(), "disabled" | "true");
                    printed.overrides.insert(label.trim().trim_matches('"').to_string(), off);
                }
            }
            _ => {}
        }
    }
    printed
}

#[cfg(test)]
mod tests {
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
        assert_eq!(result, Err(KEPT_ALIVE.to_string()));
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
        assert_eq!(system, Err(SIP_REFUSED.to_string()));
        let (user, _) = controlled("User", "com.apple.Siri.agent", "stop", |r| r.prepare(When::Nth(0), 150, "Could not kill service: 150: Operation not permitted while System Integrity Protection is engaged\n"));
        assert_eq!(user, Err(SIP_REFUSED.to_string()));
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
}
