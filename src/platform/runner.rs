//! The program runner: the one place add-ons launch processes from. It holds
//! how a run ended, the launch requests, the runner every add-on asks to
//! start a program and the system runner that really starts it, the
//! elevated open and restart, winget run through the generic run, and the
//! following of a program's output file.

use std::sync::atomic::AtomicBool;

use super::{system, toast, Waited, STOPPED};
#[cfg(all(test, windows))]
use super::windows;
#[cfg(all(test, target_os = "macos"))]
use super::local_secs;

/// How a program started by [`ProcessRunner::run`] ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ran {
    /// It could not be started; why.
    NotStarted(String),
    /// It ended by itself with this exit code.
    Exited(i32),
    /// It was ended because `stop` was set.
    Stopped,
}

/// One request to launch an external program.
#[cfg_attr(not(test), allow(dead_code))] // read by the recording executor
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launch {
    /// A PowerShell script (elevated through UAC when asked).
    PowerShell { script: String, args: Vec<(String, String)>, elevated: bool },
    /// winget with these arguments.
    Winget(Vec<String>),
    /// A program run without a window through [`ProcessRunner::run`],
    /// its output written to `output`.
    Run { program: String, args: Vec<String>, output: std::path::PathBuf },
    /// A program started through the shell and waited for.
    Program { file: String, params: String },
    /// A program started with this argument list and waited for, with
    /// every process it starts (see [`ProcessRunner::start_and_wait`]).
    StartAndWait { program: String, args: Vec<String> },
    /// A program, document or console opened without waiting ("Run new task").
    Open(String),
    /// This app started again as administrator (UAC asks) with these arguments.
    Elevated(Vec<String>),
    /// A Windows notification (toast) with this title and text.
    Notify { title: String, body: String },
    /// One program started with administrator rights for this one action
    /// (the launcher and its arguments: `pkexec ...` on Linux, `osascript ...`
    /// on macOS).
    ElevatedProgram(Vec<String>),
    /// A program run as administrator through [`ProcessRunner::run_elevated`],
    /// each argument passed as is.
    RunElevated { program: String, args: Vec<String> },
}

/// The error an elevated launch returns when the administrator prompt was
/// dismissed (callers compare with it to tell "nothing was changed" from a
/// failure), in the running system's words.
pub use crate::action_elevation::words::ELEVATION_CANCELLED;

/// Launches external programs. The real one runs them; the test one records.
pub trait ProcessRunner: Send + Sync {
    /// Runs a PowerShell script that writes its JSON result to `-Out`.
    fn powershell(&self, script: &str, args: &[(&str, &str)], elevated: bool) -> Result<serde_json::Value, String>;
    /// Runs a PowerShell script without elevation, like [`ProcessRunner::powershell`],
    /// ending its process (and deleting its script and result files) as soon
    /// as `stop` is set; it then returns an error.
    // Only Windows code (and tests) end a PowerShell job early.
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    fn powershell_until(&self, script: &str, args: &[(&str, &str)], stop: &AtomicBool) -> Result<serde_json::Value, String>;
    /// Runs winget without a window: (exit code, output).
    fn winget(&self, args: &[&str]) -> Result<(i32, String), String>;
    /// Runs `program` without a window, each argument passed as is (never
    /// joined into one string). Its output (stdout and stderr) goes to the
    /// file `output`, not to a pipe, so closing this app does not cut the
    /// program's output short. Each new line is passed to `on_line` while
    /// it runs; a set `stop` ends the program.
    fn run(&self, program: &str, args: &[&str], output: &std::path::Path, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran;
    /// Starts a program (Windows asks for permission when it needs it) and
    /// waits for it and every process it starts, until `stop` is set.
    fn run_and_wait(&self, file: &str, params: &str, stop: &AtomicBool) -> Result<Waited, String>;
    /// Starts `program` with `args` (each passed as one argument; Windows
    /// asks for permission when it needs it) and waits for it and every
    /// process it starts, at most an hour, until `stop` is set. Errors may
    /// hold "%1" for the caller to replace with the app's name.
    // Callers move to it from `run_and_wait` in later changes.
    #[cfg_attr(not(test), allow(dead_code))]
    fn start_and_wait(&self, program: &str, args: &[&str], stop: &AtomicBool) -> Result<Waited, String>;
    /// Opens a program, document or console (e.g. `devmgmt.msc`) without waiting.
    fn open(&self, target: &str) -> Result<(), String>;
    /// Starts this app again as administrator (UAC asks) with `args`,
    /// without waiting. The caller then closes this instance.
    fn restart_elevated(&self, args: &[&str]) -> Result<(), String>;
    /// Runs the launcher `argv` (an elevated start of one program, see
    /// [`crate::action_elevation`]) and waits for it to end.
    fn run_elevated_launcher(&self, argv: &[String]) -> crate::action_elevation::Spawned {
        crate::action_elevation::spawn_and_wait(argv)
    }
    /// The system whose way of asking for administrator rights is used.
    fn elevation_system(&self) -> crate::system::System {
        crate::system::System::current()
    }
    /// The value of an environment variable, if set.
    fn env_var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }
    /// Starts the one program in `cmdline` with administrator rights for
    /// this action only (the app itself stays as it is): through `pkexec`
    /// on Linux, the administrator authorisation prompt on macOS. Waits until
    /// the permission is answered and, for a program that runs in the
    /// foreground, until it ends, so call it from a worker thread.
    fn open_elevated(&self, cmdline: &str) -> Result<(), String> {
        crate::action_elevation::run(self.elevation_system(), cmdline, &|name| self.env_var(name), &|argv| self.run_elevated_launcher(argv))
    }
    /// Runs `program` with `args` with administrator rights and waits for it
    /// to end (see [`crate::action_elevation::run_and_wait`]): the exit code
    /// and error output of the command, or why permission was not granted.
    /// macOS only so far. Call it from a worker thread.
    fn run_elevated_and_wait(&self, program: &str, args: &[&str]) -> Result<crate::action_elevation::ElevatedExit, String> {
        crate::action_elevation::run_and_wait(self.elevation_system(), program, args, &|argv| self.run_elevated_launcher(argv))
    }
    /// Shows a Windows notification (toast) without waiting for it.
    fn notify(&self, title: &str, body: &str) -> Result<(), String>;
    /// Runs `program` with `args` (each passed as is) as administrator, the
    /// system's administrator prompt asking first, and waits for it to end:
    /// its exit code, or [`ELEVATION_CANCELLED`] when the prompt was
    /// dismissed. Call it from a worker thread.
    // Only the Windows PowerShell helper, which no caller uses yet, and
    // tests run elevated this way.
    #[cfg_attr(not(test), allow(dead_code))]
    fn run_elevated(&self, program: &str, args: &[&str]) -> Result<i32, String>;
}

/// The executor that really launches programs.
pub struct SystemRunner;

impl ProcessRunner for SystemRunner {
    fn powershell(&self, script: &str, args: &[(&str, &str)], elevated: bool) -> Result<serde_json::Value, String> {
        system::run_script(script, args, elevated)
    }
    fn powershell_until(&self, script: &str, args: &[(&str, &str)], stop: &AtomicBool) -> Result<serde_json::Value, String> {
        system::run_script_until(script, args, stop)
    }
    fn winget(&self, args: &[&str]) -> Result<(i32, String), String> {
        system::winget(args)
    }
    fn run(&self, program: &str, args: &[&str], output: &std::path::Path, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        system::run(program, args, output, stop, on_line)
    }
    fn run_and_wait(&self, file: &str, params: &str, stop: &AtomicBool) -> Result<Waited, String> {
        system::run_and_wait(file, params, stop)
    }
    fn start_and_wait(&self, program: &str, args: &[&str], stop: &AtomicBool) -> Result<Waited, String> {
        system::start_and_wait(program, args, stop)
    }
    fn open(&self, target: &str) -> Result<(), String> {
        crate::run_open::run_new_task(target)
    }
    fn restart_elevated(&self, args: &[&str]) -> Result<(), String> {
        system::restart_elevated(args)
    }
    fn notify(&self, title: &str, body: &str) -> Result<(), String> {
        toast::show(title, body)
    }
    #[cfg(windows)]
    fn run_elevated(&self, program: &str, args: &[&str]) -> Result<i32, String> {
        system::run_program_elevated(program, args)
    }
    #[cfg(not(windows))]
    fn run_elevated(&self, program: &str, args: &[&str]) -> Result<i32, String> {
        self.run_elevated_and_wait(program, args).map(|exit| exit.code)
    }
}

/// Starts the program in `cmdline` with administrator rights for this one
/// action (see [`ProcessRunner::open_elevated`]).
pub fn open_elevated(cmdline: &str) -> Result<(), String> {
    SystemRunner.open_elevated(cmdline)
}

/// Starts this app again as administrator (UAC asks) on the page `page` (a
/// `--page` value), without waiting: the executor
/// [`AddonContext::restart_elevated`](super::AddonContext::restart_elevated)
/// uses, for core pages that have no add-on context.
pub fn restart_elevated(page: &str) -> Result<(), String> {
    SystemRunner.restart_elevated(&["--page", page])
}

/// Said when winget cannot be started.
pub const WINGET_MISSING: &str = "winget is not installed. Install \u{201c}App Installer\u{201d} from the Microsoft Store to check for newer versions.";

/// Runs winget through `runner`'s [`ProcessRunner::run`] with its output
/// in a file of `dir` (deleted afterwards): (exit code, output).
#[allow(dead_code)]
pub(super) fn winget_via_run(runner: &dyn ProcessRunner, dir: &std::path::Path, args: &[&str]) -> Result<(i32, String), String> {
    let output = dir.join(format!("winget-{}.txt", unique_stamp()));
    let ran = runner.run("winget", args, &output, &AtomicBool::new(false), &mut |_| {});
    let text = std::fs::read(&output).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let _ = std::fs::remove_file(&output);
    match ran {
        Ran::Exited(code) => Ok((code, text)),
        Ran::NotStarted(_) => Err(WINGET_MISSING.into()),
        Ran::Stopped => Err(STOPPED.into()),
    }
}

/// A name part no other temporary file of this app shares: the process id
/// and the time in nanoseconds.
#[allow(dead_code)]
pub(super) fn unique_stamp() -> String {
    format!("{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0))
}

/// Reads the lines a running program adds to its output file (the runners
/// of Windows and macOS follow a program's output with it).
#[cfg(any(windows, target_os = "macos"))]
pub(super) struct NewLines {
    file: Option<std::fs::File>,
    /// Bytes read so far.
    read: u64,
    /// The start of a line not finished yet.
    pending: Vec<u8>,
}

#[cfg(any(windows, target_os = "macos"))]
impl NewLines {
    pub(super) fn new(path: &std::path::Path) -> Self {
        NewLines { file: std::fs::File::open(path).ok(), read: 0, pending: Vec::new() }
    }

    /// Passes every line finished since the last call to `on_line`.
    pub(super) fn follow(&mut self, on_line: &mut dyn FnMut(&str)) {
        use std::io::{Read, Seek, SeekFrom};
        let Some(file) = self.file.as_mut() else { return };
        let mut buf = Vec::new();
        if file.seek(SeekFrom::Start(self.read)).is_err() || file.read_to_end(&mut buf).is_err() {
            return;
        }
        self.read += buf.len() as u64;
        self.pending.extend_from_slice(&buf);
        while let Some(at) = self.pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=at).collect();
            on_line(String::from_utf8_lossy(&line).trim_end_matches(['\n', '\r']));
        }
    }

    /// Passes the last line, when the output does not end with one.
    pub(super) fn finish(&mut self, on_line: &mut dyn FnMut(&str)) {
        if !self.pending.is_empty() {
            on_line(String::from_utf8_lossy(&self.pending).trim_end_matches('\r'));
            self.pending.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{AddonContext, RecordingRunner, When};
    use crate::action_elevation::{Spawned, PERMISSION_DISMISSED, PERMISSION_REFUSED, PKEXEC_MISSING};
    use crate::system::System;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    // ---- Per-action elevation ----

    #[test]
    fn linux_starts_one_program_through_pkexec_with_separate_arguments() {
        let (_, runner) = AddonContext::recording();
        runner.elevate_as(System::Linux, Spawned::Exited { code: 0, stderr: String::new() });
        runner.set_env("DISPLAY", ":1");
        assert_eq!(runner.open_elevated("gparted \"/dev/sda 1\" ; id"), Ok(()));
        let expected: Vec<String> = ["pkexec", "env", "DISPLAY=:1", "gparted", "/dev/sda 1", ";", "id"].iter().map(|s| s.to_string()).collect();
        assert_eq!(runner.launches(), vec![Launch::ElevatedProgram(expected)]);
    }

    #[test]
    fn linux_without_pkexec_says_what_is_needed() {
        let (_, runner) = AddonContext::recording();
        runner.elevate_as(System::Linux, Spawned::NotFound);
        assert_eq!(runner.open_elevated("gparted"), Err(PKEXEC_MISSING.to_string()));
        assert!(PKEXEC_MISSING.contains("polkit"));
    }

    #[test]
    fn linux_refused_or_dismissed_permission_says_so() {
        let (_, runner) = AddonContext::recording();
        runner.elevate_as(System::Linux, Spawned::Exited { code: 126, stderr: String::new() });
        assert_eq!(runner.open_elevated("gparted"), Err(PERMISSION_DISMISSED.to_string()));
        runner.elevate_as(System::Linux, Spawned::Exited { code: 127, stderr: String::new() });
        assert_eq!(runner.open_elevated("gparted"), Err(PERMISSION_REFUSED.to_string()));
    }

    #[test]
    fn macos_asks_through_the_authorisation_prompt_and_launches_nothing_without_a_command() {
        let (_, runner) = AddonContext::recording();
        runner.elevate_as(System::MacOs, Spawned::Exited { code: 1, stderr: "User canceled. (-128)".into() });
        assert_eq!(runner.open_elevated("open -a Console"), Err(PERMISSION_DISMISSED.to_string()));
        assert!(matches!(&runner.launches()[..], [Launch::ElevatedProgram(argv)] if argv[0] == "osascript" && argv[7] == "'open' '-a' 'Console' >/dev/null 2>&1 &"));
        assert_eq!(runner.open_elevated("  "), Err("Type the name of a program, folder or document.".to_string()));
        assert_eq!(runner.launches().len(), 1, "an empty command asks for nothing");
    }

    #[test]
    fn windows_never_goes_through_the_per_action_launchers() {
        let (_, runner) = AddonContext::recording();
        runner.elevate_as(System::Windows, Spawned::Exited { code: 0, stderr: String::new() });
        assert!(runner.open_elevated("notepad").is_err(), "Windows asks through UAC where an action needs it");
        assert!(runner.launches().is_empty(), "no pkexec or osascript launch on Windows");
        assert_eq!(SystemRunner.elevation_system(), System::current());
    }

    // ---- macOS: restart as administrator and the foreground elevated run ----

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn macos_restarts_the_app_through_the_administrator_prompt() {
        let (_, runner) = AddonContext::recording();
        runner.elevate_as(System::MacOs, Spawned::Exited { code: 0, stderr: String::new() });
        let restarted = crate::action_elevation::restart("/Apps/My PC's Manager", &["--page", "Processes"], &|argv| runner.run_elevated_launcher(argv));
        assert_eq!(restarted, Ok(()));
        let expected = strings(&[
            "osascript",
            "-e",
            "on run argv",
            "-e",
            "do shell script (item 1 of argv) with administrator privileges",
            "-e",
            "end run",
            r#"'/Apps/My PC'\''s Manager' '--page' 'Processes' >/dev/null 2>&1 &"#,
        ]);
        assert_eq!(runner.launches(), vec![Launch::ElevatedProgram(expected)]);
    }

    #[test]
    fn macos_a_cancelled_restart_prompt_is_worded_as_a_cancel() {
        let (_, runner) = AddonContext::recording();
        runner.elevate_as(System::MacOs, Spawned::Exited { code: 1, stderr: "0:62: execution error: User canceled. (-128)\n".into() });
        let restarted = crate::action_elevation::restart("/Apps/pcm", &["--page", "Processes"], &|argv| runner.run_elevated_launcher(argv));
        assert_eq!(restarted, Err(ELEVATION_CANCELLED.to_string()));
    }

    #[test]
    fn macos_runs_a_command_elevated_in_the_foreground_and_reports_its_exit() {
        let (_, runner) = AddonContext::recording();
        runner.elevate_as(System::MacOs, Spawned::Exited { code: 1, stderr: "0:62: execution error: kill: 99: No such process\rsecond line (1)\n".into() });
        let ran = runner.run_elevated_and_wait("kill", &["-TERM", "99"]);
        assert_eq!(ran, Ok(crate::action_elevation::ElevatedExit { code: 1, stderr: "kill: 99: No such process\nsecond line".into() }));
        let expected = strings(&[
            "osascript",
            "-e",
            "on run argv",
            "-e",
            "do shell script (item 1 of argv) with administrator privileges",
            "-e",
            "end run",
            "'kill' '-TERM' '99'",
        ]);
        assert_eq!(runner.launches(), vec![Launch::ElevatedProgram(expected)], "no background, no redirection: it waits");
    }

    #[test]
    fn macos_a_foreground_elevated_command_that_succeeds_exits_zero() {
        let (_, runner) = AddonContext::recording();
        runner.elevate_as(System::MacOs, Spawned::Exited { code: 0, stderr: String::new() });
        assert_eq!(runner.run_elevated_and_wait("renice", &["10", "-p", "42"]), Ok(crate::action_elevation::ElevatedExit { code: 0, stderr: String::new() }));
    }

    #[test]
    fn macos_a_foreground_elevated_command_whose_prompt_is_cancelled_says_so() {
        let (_, runner) = AddonContext::recording();
        runner.elevate_as(System::MacOs, Spawned::Exited { code: 1, stderr: "0:62: execution error: User canceled. (-128)\n".into() });
        assert_eq!(runner.run_elevated_and_wait("launchctl", &["bootout", "system/x"]), Err(PERMISSION_DISMISSED.to_string()));
        runner.elevate_as(System::MacOs, Spawned::Exited { code: 1, stderr: "0:62: execution error: The administrator user name or password was incorrect. (-60007)\n".into() });
        assert!(runner.run_elevated_and_wait("launchctl", &["bootout", "system/x"]).unwrap_err().contains("refused"));
        runner.elevate_as(System::MacOs, Spawned::NotFound);
        assert!(runner.run_elevated_and_wait("kill", &["1"]).unwrap_err().contains("osascript"));
    }

    #[test]
    fn a_foreground_elevated_command_with_a_nul_or_no_program_launches_nothing() {
        let (_, runner) = AddonContext::recording();
        runner.elevate_as(System::MacOs, Spawned::Exited { code: 0, stderr: String::new() });
        assert!(runner.run_elevated_and_wait("kill", &["a\0b"]).is_err());
        assert!(runner.run_elevated_and_wait("", &[]).is_err());
        assert!(runner.launches().is_empty());
    }

    #[test]
    fn windows_and_linux_do_not_run_foreground_elevated_commands_this_way_yet() {
        for system in [System::Windows, System::Linux] {
            let (_, runner) = AddonContext::recording();
            runner.elevate_as(system, Spawned::Exited { code: 0, stderr: String::new() });
            assert!(runner.run_elevated_and_wait("kill", &["1"]).is_err(), "{system:?}");
            assert!(runner.launches().is_empty(), "{system:?}");
        }
    }

    /// A file in a fresh folder outside the repository, for run output.
    fn scratch_output(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("upm-run-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("output.txt")
    }

    #[test]
    fn a_run_with_a_prepared_reply_writes_its_output_and_reports_its_lines() {
        let (ctx, runner) = AddonContext::recording();
        let output = scratch_output("prepared");
        runner.prepare(When::Arg("install".into()), 0, "Found Git\nSuccessfully installed");
        let mut lines = Vec::new();
        let ran = ctx.run("winget", &["install", "--id", "Git.Git"], &output, &AtomicBool::new(false), &mut |l| lines.push(l.to_string()));
        let written = std::fs::read_to_string(&output).unwrap();
        let _ = std::fs::remove_dir_all(output.parent().unwrap());
        assert_eq!(ran, Ran::Exited(0));
        assert_eq!(lines, ["Found Git", "Successfully installed"]);
        assert_eq!(written, "Found Git\nSuccessfully installed");
        assert_eq!(
            runner.launches(),
            vec![Launch::Run { program: "winget".into(), args: vec!["install".into(), "--id".into(), "Git.Git".into()], output: output.clone() }]
        );
    }

    #[test]
    fn a_run_without_a_prepared_reply_is_not_started_with_the_usual_error() {
        let (ctx, _) = AddonContext::recording();
        let ran = ctx.run("winget", &["list"], &scratch_output("none"), &AtomicBool::new(false), &mut |_| {});
        assert_eq!(ran, Ran::NotStarted("Not launched: test executor.".into()));
    }

    #[test]
    fn stopping_a_held_run_ends_it_as_stopped() {
        let (ctx, runner) = AddonContext::recording();
        runner.hold();
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (ctx, stop) = (ctx.clone(), stop.clone());
            std::thread::spawn(move || ctx.run("winget", &["install", "--id", "A"], &scratch_output("held"), &stop, &mut |_| {}))
        };
        runner.wait_for(1);
        stop.store(true, Ordering::SeqCst);
        assert_eq!(worker.join().unwrap(), Ran::Stopped);
        assert_eq!(runner.stopped(), 1);
        runner.release();
    }

    #[test]
    fn winget_goes_through_the_generic_run_and_leaves_no_output_file() {
        let runner = RecordingRunner::default();
        let dir = scratch_output("winget").parent().unwrap().to_path_buf();
        runner.prepare(When::Arg("list".into()), 0, "Name  Id\nGit   Git.Git");
        let result = winget_via_run(&runner, &dir, &["list", "--disable-interactivity"]);
        let left = std::fs::read_dir(&dir).unwrap().count();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(result, Ok((0, "Name  Id\nGit   Git.Git".into())));
        assert!(matches!(&runner.launches()[..], [Launch::Run { program, args, .. }] if program == "winget" && args == &["list", "--disable-interactivity"]));
        assert_eq!(left, 0, "the output file is deleted");
    }

    #[test]
    fn winget_that_cannot_start_says_it_is_not_installed() {
        let runner = RecordingRunner::default();
        let dir = scratch_output("missing").parent().unwrap().to_path_buf();
        let result = winget_via_run(&runner, &dir, &["list"]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(result, Err(WINGET_MISSING.into()));
    }
}

#[cfg(all(test, windows))]
mod script_tests {
    use super::windows::{run_hidden, run_in};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[test]
    fn a_stopped_script_leaves_no_files_behind() {
        let dir = std::env::temp_dir().join(format!("upm-jobs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut seen = 0;
        let result = run_in(&dir, "Start-Sleep 60", &[("Mode", "x")], |params| {
            seen = std::fs::read_dir(&dir).unwrap().count();
            assert!(params.contains("-Mode \"x\""));
            Err(crate::platform::STOPPED.into())
        });
        let left = std::fs::read_dir(&dir).unwrap().count();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(seen, 1, "the script was written while it ran");
        assert_eq!(result.unwrap_err(), crate::platform::STOPPED);
        assert_eq!(left, 0, "the script and its result are deleted");
    }

    #[test]
    fn stopping_ends_a_running_powershell_at_once() {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            flag.store(true, Ordering::SeqCst);
        });
        let started = Instant::now();
        let result = run_hidden("-NoProfile -NonInteractive -Command Start-Sleep -Seconds 60", &stop);
        assert_eq!(result.unwrap_err(), crate::platform::STOPPED);
        assert!(started.elapsed() < Duration::from_secs(15), "PowerShell was ended, not waited for");
    }

    /// A fresh folder outside the repository for one run's output.
    fn run_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("upm-imp-run-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_run_writes_its_output_to_the_file_and_reports_each_line() {
        let dir = run_dir("lines");
        let output = dir.join("out.txt");
        let mut lines = Vec::new();
        let ran = super::windows::run("cmd.exe", &["/c", "echo first&& echo second&& exit 3"], &output, &AtomicBool::new(false), &mut |l| lines.push(l.trim_end().to_string()));
        let written = std::fs::read_to_string(&output).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(ran, super::Ran::Exited(3));
        assert_eq!(lines, ["first", "second"]);
        assert!(written.contains("first") && written.contains("second"));
    }

    #[test]
    fn a_run_passes_each_argument_as_is() {
        let dir = run_dir("args");
        let output = dir.join("out.txt");
        let script = dir.join("count.ps1");
        std::fs::write(&script, "Write-Output $args.Count").unwrap();
        let script = script.to_string_lossy().into_owned();
        let ran = super::windows::run("powershell.exe", &["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", &script, "a b", "c"], &output, &AtomicBool::new(false), &mut |_| {});
        let written = std::fs::read_to_string(&output).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(ran, super::Ran::Exited(0));
        assert_eq!(written.trim(), "2", "\"a b\" stays one argument");
    }

    #[test]
    fn an_elevated_run_s_command_line_keeps_each_argument_as_is() {
        use std::os::windows::process::CommandExt;
        let dir = run_dir("cmdline");
        let script = dir.join("each.ps1");
        std::fs::write(&script, "$args | ForEach-Object { Write-Output \"[$_]\" }").unwrap();
        let script = script.to_string_lossy().into_owned();
        let line = super::windows::command_line(&["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", &script, "a b", "c"]);
        let out = std::process::Command::new("powershell.exe").raw_arg(&line).output().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(String::from_utf8_lossy(&out.stdout).lines().collect::<Vec<_>>(), ["[a b]", "[c]"], "\"a b\" stays one argument");
    }

    #[test]
    fn stopping_ends_a_running_program_at_once() {
        let dir = run_dir("stop");
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            flag.store(true, Ordering::SeqCst);
        });
        let started = Instant::now();
        let ran = super::windows::run("powershell.exe", &["-NoProfile", "-Command", "Start-Sleep -Seconds 60"], &dir.join("out.txt"), &stop, &mut |_| {});
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(ran, super::Ran::Stopped);
        assert!(started.elapsed() < Duration::from_secs(15), "the program was ended, not waited for");
    }

    #[test]
    fn a_program_that_cannot_start_is_not_started_with_a_reason() {
        let dir = run_dir("missing");
        let ran = super::windows::run("no-such-program-upm.exe", &[], &dir.join("out.txt"), &AtomicBool::new(false), &mut |_| {});
        let _ = std::fs::remove_dir_all(&dir);
        assert!(matches!(ran, super::Ran::NotStarted(ref why) if why.contains("no-such-program-upm.exe")), "{ran:?}");
    }

    #[test]
    fn a_stop_set_before_starting_launches_nothing() {
        let result = run_hidden("-NoProfile -Command exit", &AtomicBool::new(true));
        assert_eq!(result.unwrap_err(), crate::platform::STOPPED);
    }
}

/// Real-Mac smoke tests: they read the real system and run (not ignored) on
/// `macos-latest` in CI. Each asserts only what holds on any Mac.
#[cfg(all(test, target_os = "macos"))]
mod real_mac {
    fn utc_now() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
    }

    /// The C library's offset of local time from UTC right now, in seconds.
    fn c_library_offset() -> i64 {
        let now = utc_now() as libc::time_t;
        // SAFETY: localtime_r only fills the plain-data struct it is given.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        assert!(!unsafe { libc::localtime_r(&now, &mut tm) }.is_null());
        tm.tm_gmtoff as i64
    }

    /// `date +%z` ("+0100", "-0530") in seconds: the Mac's clock as the shell shows it.
    fn date_offset() -> i64 {
        let out = std::process::Command::new("date").arg("+%z").output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let t = text.trim();
        let sign = if t.starts_with('-') { -1 } else { 1 };
        let (h, m): (i64, i64) = (t[1..3].parse().unwrap(), t[3..5].parse().unwrap());
        sign * (h * 3600 + m * 60)
    }

    #[test]
    fn the_local_offset_equals_what_the_c_library_reports() {
        let offset = super::local_secs() - utc_now();
        // A second may tick between the two reads.
        assert!((offset - c_library_offset()).abs() <= 1, "offset {offset}, C library {}", c_library_offset());
        assert!((offset - date_offset()).abs() <= 1, "offset {offset}, date {}", date_offset());
    }
}
