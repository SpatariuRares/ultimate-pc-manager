//! launchd jobs that start with the Mac (macOS): the user's LaunchAgents,
//! the Mac-wide LaunchAgents and the LaunchDaemons, each a
//! [`StartupSource`] of its own.
//!
//! A job is listed when its property list (read with [`crate::plist`]) says
//! it runs at load or is kept alive. Whether it is on comes from launchd's
//! persistent override (`launchctl print-disabled <domain>`), else from the
//! file's `Disabled` key. Turning one off or on sets that override with
//! `launchctl disable|enable <domain>/<label>`; the property list is never
//! edited or removed. The Mac-wide folders ask for administrator permission
//! through [`ProcessRunner::run_elevated_and_wait`]. Apple's own jobs in
//! `/System` are not startup apps of the user and are not listed.

use std::collections::HashMap;
use std::sync::Arc;

use super::{StartupEntry, StartupSource};
use crate::fs_root::FsRoot;
use crate::i18n::{t as tr, tf};
use crate::platform::ProcessRunner;
use crate::plist::{self, Value};
use crate::services::launchd::{first_line, overrides};
use crate::services::sources::{check_name, run_text, Output};

pub const USER_AGENTS: &str = "user-launch-agents";
pub const AGENTS: &str = "launch-agents";
pub const DAEMONS: &str = "launch-daemons";
const NO_LAUNCHCTL: &str = "startup.errors.launchctlNotStarted";

/// Which job folder a source reads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// `~/Library/LaunchAgents`: loaded at the user's login.
    UserAgents,
    /// `/Library/LaunchAgents`: loaded at every user's login.
    Agents,
    /// `/Library/LaunchDaemons`: loaded at boot.
    Daemons,
}

/// The launchd jobs of one folder.
pub struct LaunchJobs {
    pub kind: Kind,
    pub root: FsRoot,
    pub home: String,
    pub uid: u32,
    pub runner: Arc<dyn ProcessRunner>,
}

impl LaunchJobs {
    /// `launchctl`'s domain the jobs load in: the machine's for daemons, the
    /// user's GUI domain for agents.
    fn domain(&self) -> String {
        match self.kind {
            Kind::Daemons => "system".into(),
            Kind::UserAgents | Kind::Agents => format!("gui/{}", self.uid),
        }
    }

    /// The folder of job files, relative to the root.
    fn folder(&self) -> String {
        match self.kind {
            Kind::UserAgents => format!("{}/Library/LaunchAgents", self.home.trim_matches('/')),
            Kind::Agents => "Library/LaunchAgents".into(),
            Kind::Daemons => "Library/LaunchDaemons".into(),
        }
    }

    fn location(&self) -> &'static str {
        match self.kind {
            Kind::UserAgents => "User LaunchAgent",
            Kind::Agents => "Mac-wide LaunchAgent",
            Kind::Daemons => "LaunchDaemon",
        }
    }

    /// The job file `rel` as an entry, when it is a job that starts by itself.
    fn entry(&self, rel: &str, overrides: &HashMap<String, bool>) -> Option<StartupEntry> {
        let job = plist::parse(&std::fs::read(self.root.path(rel)).ok()?)?;
        let label = job.get("Label")?.as_str()?.to_string();
        let run_at_load = job.get("RunAtLoad").and_then(Value::as_bool).unwrap_or(false);
        // KeepAlive is true, or a dictionary of conditions to keep it alive on.
        let kept_alive = match job.get("KeepAlive") {
            Some(Value::Bool(on)) => *on,
            Some(Value::Dict(conditions)) => !conditions.is_empty(),
            _ => false,
        };
        if !run_at_load && !kept_alive {
            return None;
        }
        let disabled = overrides.get(&label).copied().unwrap_or_else(|| job.get("Disabled").and_then(Value::as_bool).unwrap_or(false));
        Some(StartupEntry {
            name: label.clone(),
            command: command(&job),
            location: self.location().into(),
            enabled: !disabled,
            key: label,
            file: self.root.path(rel).to_string_lossy().into_owned(),
            ..Default::default()
        })
    }
}

/// The program and its arguments, as one line.
fn command(job: &Value) -> String {
    let args: Vec<&str> = job.get("ProgramArguments").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    match job.get("Program").and_then(Value::as_str) {
        // With both, Program is what runs and the arguments begin with argv[0].
        Some(program) if args.len() > 1 => std::iter::once(program).chain(args[1..].iter().copied()).collect::<Vec<_>>().join(" "),
        Some(program) => program.to_string(),
        None => args.join(" "),
    }
}

impl StartupSource for LaunchJobs {
    fn id(&self) -> &'static str {
        match self.kind {
            Kind::UserAgents => USER_AGENTS,
            Kind::Agents => AGENTS,
            Kind::Daemons => DAEMONS,
        }
    }

    fn list(&self) -> Result<Vec<StartupEntry>, String> {
        let overrides = match run_text(self.runner.as_ref(), "launchctl", &["print-disabled", &self.domain()]) {
            Output::NotStarted => return Err(tr(NO_LAUNCHCTL).into()),
            Output::Exited(0, text) => overrides(&text),
            Output::Exited(code, text) => return Err(first_line(&text).unwrap_or_else(|| tf("startup.errors.programEnded", &[("program", &"launchctl"), ("code", &code)]))),
        };
        let folder = self.folder();
        let mut rows: Vec<StartupEntry> =
            self.root.list_dir(&folder).into_iter().filter(|n| n.ends_with(".plist")).filter_map(|n| self.entry(&format!("{folder}/{n}"), &overrides)).collect();
        rows.sort_by_key(|r| r.name.to_lowercase());
        Ok(rows)
    }

    /// Sets launchd's persistent override; the property list is never touched.
    fn set_enabled(&self, entry: &StartupEntry, enable: bool) -> Result<(), String> {
        let label = entry.key.as_str();
        check_name(label)?;
        if label.contains('/') {
            return Err(tf("startup.errors.notAnEntry", &[("label", &label)]));
        }
        let service = format!("{}/{label}", self.domain());
        let args = [if enable { "enable" } else { "disable" }, service.as_str()];
        let (code, said) = match self.kind {
            Kind::UserAgents => match run_text(self.runner.as_ref(), "launchctl", &args) {
                Output::NotStarted => return Err(tr(NO_LAUNCHCTL).into()),
                Output::Exited(code, text) => (code, text),
            },
            // Mac-wide: the administrator prompt.
            Kind::Agents | Kind::Daemons => {
                let exit = self.runner.run_elevated_and_wait("launchctl", &args)?;
                (exit.code, exit.stderr)
            }
        };
        match code {
            0 => Ok(()),
            _ => Err(first_line(&said).unwrap_or_else(|| tf("startup.errors.programFailed", &[("program", &"launchctl"), ("code", &code)]))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action_elevation::Spawned;
    use crate::platform::{Launch, RecordingRunner, When};
    use crate::system::System;

    const USER_OVERRIDES: &str = "\n\tdisabled services = {\n\t\t\"com.vendor.watch\" => disabled\n\t\t\"com.me.off\" => enabled\n\t}\n\n\tlogin item associations = {\n\t}\n";
    const SYSTEM_OVERRIDES: &str = "\n\tdisabled services = {\n\t\t\"com.vendor.daemon\" => disabled\n\t\t\"com.apple.thing\" => disabled\n\t}\n";

    fn root() -> FsRoot {
        FsRoot::at(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/macos/startup"))
    }

    fn source(kind: Kind, runner: &Arc<RecordingRunner>) -> LaunchJobs {
        LaunchJobs { kind, root: root(), home: "/Users/me".into(), uid: 501, runner: runner.clone() }
    }

    /// Lists `kind` with launchctl reporting `overrides`; the rows and what was asked.
    fn listed(kind: Kind, overrides: &str) -> (Vec<StartupEntry>, Vec<String>) {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 0, overrides);
        let rows = source(kind, &runner).list().unwrap();
        (rows, asked(&runner))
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

    fn seen(rows: &[StartupEntry]) -> Vec<(&str, bool, &str, &str)> {
        rows.iter().map(|r| (r.name.as_str(), r.enabled, r.command.as_str(), r.location.as_str())).collect()
    }

    fn file(rel: &str) -> String {
        root().path(rel).to_string_lossy().into_owned()
    }

    #[test]
    fn the_users_agents_that_run_at_load_are_listed_and_malformed_or_on_demand_ones_are_not() {
        let (rows, asked) = listed(Kind::UserAgents, USER_OVERRIDES);
        assert_eq!(asked, ["launchctl print-disabled gui/501"]);
        assert_eq!(
            seen(&rows),
            [
                ("com.me.atload", true, "/usr/local/bin/tool --quiet", "User LaunchAgent"),
                ("com.me.off", true, "/Applications/Off.app/Contents/MacOS/Off", "User LaunchAgent"),
            ],
            "an override that turns it on beats the file's Disabled; a job without RunAtLoad or KeepAlive, a broken file and a non-plist are left out"
        );
        assert_eq!(rows[0].key, "com.me.atload");
        assert_eq!(rows[0].file, file("Users/me/Library/LaunchAgents/com.me.atload.plist"), "Open file location reveals the property list");
    }

    #[test]
    fn a_job_file_that_says_disabled_is_listed_off_without_an_override() {
        let (rows, _) = listed(Kind::UserAgents, "\n\tdisabled services = {\n\t}\n");
        let off = rows.iter().find(|r| r.name == "com.me.off").unwrap();
        assert!(!off.enabled);
    }

    #[test]
    fn mac_wide_agents_kept_alive_are_listed_with_the_users_overrides() {
        let (rows, asked) = listed(Kind::Agents, USER_OVERRIDES);
        assert_eq!(asked, ["launchctl print-disabled gui/501"], "agents load in the user's GUI domain");
        assert_eq!(
            seen(&rows),
            [("com.vendor.agent", true, "/Library/Vendor/agent", "Mac-wide LaunchAgent"), ("com.vendor.watch", false, "/Library/Vendor/watch", "Mac-wide LaunchAgent")],
            "KeepAlive true or a KeepAlive condition keeps it alive; both false is on demand"
        );
    }

    #[test]
    fn launch_daemons_are_listed_with_the_system_overrides_and_never_the_systems_own() {
        let (rows, asked) = listed(Kind::Daemons, SYSTEM_OVERRIDES);
        assert_eq!(asked, ["launchctl print-disabled system"]);
        assert_eq!(seen(&rows), [("com.vendor.daemon", false, "/Library/PrivilegedHelperTools/com.vendor.daemon --serve", "LaunchDaemon")]);
        assert_eq!(rows[0].file, file("Library/LaunchDaemons/com.vendor.daemon.plist"));
    }

    #[test]
    fn every_kind_is_a_source_of_its_own() {
        let runner = Arc::new(RecordingRunner::default());
        let ids: Vec<_> = [Kind::UserAgents, Kind::Agents, Kind::Daemons].map(|k| source(k, &runner).id()).into();
        assert_eq!(ids, [USER_AGENTS, AGENTS, DAEMONS]);
    }

    #[test]
    fn a_launchctl_that_fails_says_why_and_a_missing_one_is_told() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 113, "\nCould not find domain for port identifier: gui/501\n");
        assert_eq!(source(Kind::UserAgents, &runner).list().unwrap_err(), "Could not find domain for port identifier: gui/501");
        let runner = Arc::new(RecordingRunner::default());
        assert_eq!(source(Kind::Agents, &runner).list().unwrap_err(), tr(NO_LAUNCHCTL));
    }

    fn entry(kind: &str, label: &str) -> StartupEntry {
        StartupEntry { key: label.into(), source: kind.into(), ..Default::default() }
    }

    fn granted(runner: &RecordingRunner) {
        runner.elevate_as(System::MacOs, Spawned::Exited { code: 0, stderr: String::new() });
    }

    #[test]
    fn a_users_agent_is_turned_off_and_on_through_the_override_without_a_prompt() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 0, "");
        runner.prepare(When::Nth(1), 0, "");
        let s = source(Kind::UserAgents, &runner);
        s.set_enabled(&entry(USER_AGENTS, "com.me.atload"), false).unwrap();
        s.set_enabled(&entry(USER_AGENTS, "com.me.atload"), true).unwrap();
        assert_eq!(asked(&runner), ["launchctl disable gui/501/com.me.atload", "launchctl enable gui/501/com.me.atload"]);
    }

    #[test]
    fn mac_wide_entries_are_changed_through_the_administrator_prompt() {
        for (kind, label, line) in [
            (Kind::Agents, "com.vendor.agent", "'launchctl' 'disable' 'gui/501/com.vendor.agent'"),
            (Kind::Daemons, "com.vendor.daemon", "'launchctl' 'disable' 'system/com.vendor.daemon'"),
        ] {
            let runner = Arc::new(RecordingRunner::default());
            granted(&runner);
            let s = source(kind, &runner);
            s.set_enabled(&entry(s.id(), label), false).unwrap();
            assert_eq!(asked(&runner), [format!("elevated {line}")], "{kind:?}");
        }
        let runner = Arc::new(RecordingRunner::default());
        granted(&runner);
        let s = source(Kind::Daemons, &runner);
        s.set_enabled(&entry(DAEMONS, "com.vendor.daemon"), true).unwrap();
        assert_eq!(asked(&runner), ["elevated 'launchctl' 'enable' 'system/com.vendor.daemon'"]);
    }

    #[test]
    fn a_dismissed_prompt_is_worded_and_a_refusal_says_why() {
        let runner = Arc::new(RecordingRunner::default());
        runner.elevate_as(System::MacOs, Spawned::Exited { code: 1, stderr: "0:62: execution error: User canceled. (-128)\n".into() });
        let s = source(Kind::Daemons, &runner);
        assert_eq!(s.set_enabled(&entry(DAEMONS, "com.vendor.daemon"), false), Err(crate::action_elevation::PERMISSION_DISMISSED.to_string()));
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 5, "Bad request.\n");
        let s = source(Kind::UserAgents, &runner);
        assert_eq!(s.set_enabled(&entry(USER_AGENTS, "com.me.atload"), false), Err("Bad request.".to_string()));
    }

    #[test]
    fn a_name_that_is_not_a_label_changes_nothing() {
        for bad in ["", "-k", "a b", "x/../y", "it's"] {
            let runner = Arc::new(RecordingRunner::default());
            granted(&runner);
            let s = source(Kind::Daemons, &runner);
            assert!(s.set_enabled(&entry(DAEMONS, bad), false).is_err(), "{bad:?}");
            assert!(runner.launches().is_empty(), "{bad:?}");
        }
    }

    #[test]
    fn the_property_lists_are_never_edited() {
        let before: Vec<_> = walk(&root().path(""));
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 0, "");
        source(Kind::UserAgents, &runner).set_enabled(&entry(USER_AGENTS, "com.me.atload"), false).unwrap();
        assert_eq!(walk(&root().path("")), before);
    }

    fn walk(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push((p.clone(), std::fs::read(&p).unwrap()));
            }
        }
        out.sort();
        out
    }

    #[test]
    fn a_failing_source_does_not_hide_the_other() {
        use super::super::list_all;
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 113, "Could not find domain\n");
        runner.prepare(When::Nth(1), 0, SYSTEM_OVERRIDES);
        let sources: Vec<Box<dyn StartupSource>> = vec![Box::new(source(Kind::UserAgents, &runner)), Box::new(source(Kind::Daemons, &runner))];
        let (entries, failures) = list_all(&sources);
        assert_eq!(entries.iter().map(|e| (e.source.as_str(), e.name.as_str())).collect::<Vec<_>>(), [(DAEMONS, "com.vendor.daemon")]);
        assert_eq!(failures, [(USER_AGENTS, "Could not find domain".to_string())]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn real_mac_startup_jobs_are_read_without_changing_anything() {
        let runner: Arc<dyn ProcessRunner> = Arc::new(crate::platform::SystemRunner);
        let home = std::env::var("HOME").unwrap_or_default();
        for kind in [Kind::UserAgents, Kind::Agents, Kind::Daemons] {
            let source = LaunchJobs { kind, root: FsRoot::system(), home: home.clone(), uid: unsafe { libc::getuid() }, runner: runner.clone() };
            let rows = source.list().unwrap_or_else(|e| panic!("{kind:?}: {e}"));
            assert!(rows.iter().all(|r| !r.key.is_empty() && std::path::Path::new(&r.file).is_file()), "{kind:?}: {rows:?}");
        }
    }
}
