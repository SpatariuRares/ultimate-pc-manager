//! Linux: programs are run, started and followed with the standard process
//! API, and targets are opened with the desktop's opener (`xdg-open`).
//! Elevation, the file dialogs, PowerShell and winget are not implemented
//! yet and say so through availability.

use super::*;
use crate::availability::{not_read_on_this_system, unavailable_error, SystemFacility};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The system facilities the platform implements on Linux: programs are
/// run, started and opened directly; elevation is not implemented yet.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::ProgramLaunch];

/// No reason to name: no package source is implemented yet.
pub const REASONS: &[(SystemFacility, &str)] = &[];
/// PowerShell is not available on this system yet.
pub fn run_script(_: &str, _: &[(&str, &str)], _: bool) -> Result<serde_json::Value, String> {
    Err(not_read_on_this_system())
}
/// PowerShell is not available on this system yet.
pub fn run_script_until(_: &str, _: &[(&str, &str)], _: &AtomicBool) -> Result<serde_json::Value, String> {
    Err(not_read_on_this_system())
}
/// winget is not available on this system yet.
pub fn winget(_: &[&str]) -> Result<(i32, String), String> {
    Err(unavailable_error(SystemFacility::Winget))
}
/// A winget that could not be started: why, as the runner said it.
pub fn winget_not_started(why: String) -> String {
    why
}
/// Runs `program` with `args`, each passed as one argument as given, its
/// stdout and stderr written to the file `output`; passes each new line to
/// `on_line` while it runs (and the last unfinished one at the end); a set
/// `stop` ends it.
pub fn run(program: &str, args: &[&str], output: &std::path::Path, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
    if stop.load(Ordering::SeqCst) {
        return Ran::Stopped;
    }
    let (out, err) = match std::fs::File::create(output).and_then(|f| f.try_clone().map(|g| (f, g))) {
        Ok(files) => files,
        Err(e) => return Ran::NotStarted(format!("Linux could not create the output file {} ({e}).", output.display())),
    };
    let mut child = match std::process::Command::new(program).args(args).stdin(std::process::Stdio::null()).stdout(out).stderr(err).spawn() {
        Ok(c) => c,
        Err(e) => return Ran::NotStarted(not_started(program, &e)),
    };
    let mut lines = NewLines::new(output);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                lines.follow(on_line);
                lines.finish(on_line);
                return Ran::Exited(exit_code(status));
            }
            Ok(None) => {}
            Err(e) => return Ran::NotStarted(format!("Linux lost track of {program} ({e}).")),
        }
        if stop.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            return Ran::Stopped;
        }
        lines.follow(on_line);
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Why `program` could not be started, in this system's words.
fn not_started(program: &str, e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => format!("Linux could not start {program}: it is not installed or not on the PATH."),
        std::io::ErrorKind::PermissionDenied => format!("Linux could not start {program}: it is not executable, or permission was denied."),
        _ => format!("Linux could not start {program} ({e})."),
    }
}

/// The exit code of a program that ended; one ended by a signal gives 128
/// plus the signal's number, as the shell reports it.
fn exit_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.code().or_else(|| status.signal().map(|s| 128 + s)).unwrap_or(-1)
}
/// Starting programs this way is not available on this system yet.
pub fn run_and_wait(_: &str, _: &str, _: &AtomicBool) -> Result<Waited, String> {
    Err(unavailable_error(SystemFacility::ProgramLaunch))
}
/// Starts `program` with `args`, each passed as one argument as given, and
/// waits for it to end, at most an hour, until `stop` is set (the program
/// then keeps running).
pub fn start_and_wait(program: &str, args: &[&str], stop: &AtomicBool) -> Result<Waited, String> {
    let mut child = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| not_started(program, &e))?;
    let started = Instant::now();
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            return Ok(Waited::Finished(status.code()));
        }
        if stop.load(Ordering::Relaxed) {
            return Ok(Waited::Stopped);
        }
        if started.elapsed() > Duration::from_secs(3600) {
            return Ok(Waited::TimedOut);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Opens `target` (a folder, a file or a web page) with the desktop's
/// opener, `xdg-open`, without waiting for it.
pub fn open(target: &str) -> Result<(), String> {
    let target = target.trim();
    if target.is_empty() {
        return Err("Linux was given nothing to open.".into());
    }
    crate::run_open::spawn(&["xdg-open".to_string(), target.to_string()])
        .map_err(|e| format!("Linux could not open {target}: xdg-open could not be started ({e})."))
}
/// Elevation is not available on this system yet.
pub fn restart_elevated(_: &[&str]) -> Result<(), String> {
    Err(unavailable_error(SystemFacility::Elevation))
}
/// No file dialog: always cancelled.
pub fn file_dialog(_: bool, _: &[FileType], _: &str, _: &str, _: &str) -> Option<String> {
    None
}
/// No folder dialog: always cancelled.
pub fn folder_dialog(_: &str, _: &str) -> Option<String> {
    None
}
/// No open dialog: it cannot be shown.
pub fn open_dialog(_: &str, _: &[FileType], _: &str) -> Result<Option<String>, ()> {
    Err(())
}

/// The local time's offset from UTC in seconds: UTC until this system reads its zone.
pub fn local_offset_secs() -> i64 {
    0
}

/// Whether this process runs with administrator rights: not known on this system yet.
pub fn is_admin() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A file in a fresh folder outside the repository, for run output.
    fn scratch_output(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("upm-linux-run-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("output.txt")
    }

    #[test]
    fn a_real_program_runs_with_its_arguments_and_reports_its_output_and_exit_code() {
        let output = scratch_output("real");
        let mut lines = Vec::new();
        let script = "printf '%s\\n' \"$1\" \"$2\"; printf 'no newline'; exit 3";
        let ran = SystemRunner.run("sh", &["-c", script, "sh", "one two", "three"], &output, &AtomicBool::new(false), &mut |l| lines.push(l.to_string()));
        assert_eq!(ran, Ran::Exited(3), "its own exit code: not a stand-in");
        assert_eq!(lines, ["one two", "three", "no newline"], "each argument as given, each line passed on");
        assert_eq!(std::fs::read_to_string(&output).unwrap(), "one two\nthree\nno newline");
        let _ = std::fs::remove_dir_all(output.parent().unwrap());
    }

    #[test]
    fn a_missing_program_is_not_started_and_says_why_in_linux_words() {
        let output = scratch_output("missing");
        let why = "Linux could not start upm-no-such-program: it is not installed or not on the PATH.";
        let ran = SystemRunner.run("upm-no-such-program", &[], &output, &AtomicBool::new(false), &mut |_| {});
        assert_eq!(ran, Ran::NotStarted(why.into()));
        let waited = SystemRunner.start_and_wait("upm-no-such-program", &[], &AtomicBool::new(false));
        assert_eq!(waited, Err(why.into()));
        let _ = std::fs::remove_dir_all(output.parent().unwrap());
    }

    #[test]
    fn a_set_stop_ends_a_running_program_and_a_stop_set_before_launches_nothing() {
        let output = scratch_output("stop");
        let stop = Arc::new(AtomicBool::new(false));
        let setter = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                stop.store(true, Ordering::SeqCst);
            })
        };
        let started = Instant::now();
        let ran = SystemRunner.run("sleep", &["30"], &output, &stop, &mut |_| {});
        setter.join().unwrap();
        assert_eq!(ran, Ran::Stopped);
        assert!(started.elapsed() < Duration::from_secs(10), "ended at once, not after 30 s");
        let _ = std::fs::remove_file(&output);
        let ran = SystemRunner.run("sleep", &["30"], &output, &stop, &mut |_| {});
        assert_eq!(ran, Ran::Stopped);
        assert!(!output.exists(), "nothing launched, no output file");
        let _ = std::fs::remove_dir_all(output.parent().unwrap());
    }

    #[test]
    fn start_and_wait_runs_a_real_program_and_returns_its_exit_code() {
        let waited = SystemRunner.start_and_wait("sh", &["-c", "exit 4"], &AtomicBool::new(false));
        assert_eq!(waited, Ok(Waited::Finished(Some(4))));
    }

    #[test]
    fn open_asks_the_desktop_opener_for_the_target_as_one_argument() {
        let (opened, launches) = crate::run_open::recorded::launches(|| SystemRunner.open("https://example.com/a b"));
        assert_eq!(opened, Ok(()));
        assert_eq!(launches, [vec!["xdg-open".to_string(), "https://example.com/a b".to_string()]]);
        let (empty, launches) = crate::run_open::recorded::launches(|| SystemRunner.open("  "));
        assert_eq!(empty, Err("Linux was given nothing to open.".to_string()));
        assert!(launches.is_empty());
    }

    #[test]
    fn program_launch_is_declared_and_elevation_and_dialogs_still_answer_not_available() {
        assert!(FACILITIES.contains(&SystemFacility::ProgramLaunch));
        assert!(!FACILITIES.contains(&SystemFacility::Elevation));
        assert_eq!(restart_elevated(&[]), Err(unavailable_error(SystemFacility::Elevation)));
        assert_eq!(file_dialog(true, &[], "", "", ""), None, "no file dialog yet");
    }
}
