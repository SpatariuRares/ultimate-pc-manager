//! Linux: programs are run, started and followed with the standard process
//! API, and targets are opened with the desktop's opener (`xdg-open`).
//! The file dialogs are the desktop's own, through xdg-desktop-portal.
//! Elevation is not implemented yet and says so through availability.

use super::*;
use crate::availability::{unavailable_error, SystemFacility};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

mod file_chooser;

/// The system facilities the platform implements on Linux: programs are
/// run, started and opened directly; elevation is not implemented yet.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::ProgramLaunch];

/// No reason to name: no package source is implemented yet.
pub const REASONS: &[(SystemFacility, &str)] = &[];
/// Runs `program` with `args`, each passed as one argument as given, its
/// stdout and stderr written to the file `output`; passes each new line to
/// `on_line` while it runs (and the last unfinished one at the end); a set
/// `stop` ends it.
pub fn run(program: &str, args: &[&str], output: &std::path::Path, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
    run_in(std::process::Command::new(program), program, args, output, stop, on_line)
}

/// The fixed locale of [`run_untranslated`]: untranslated, UTF-8 (built
/// into glibc since 2.35, shipped earlier by Debian and Fedora).
const UNTRANSLATED: &str = "C.UTF-8";

/// [`run`] in the fixed, untranslated locale whatever the user's: LC_ALL,
/// and LC_MESSAGES and LANG for the programs that read only those (snap),
/// all [`UNTRANSLATED`]; no LANGUAGE, which gettext honours over them
/// unless the locale is exactly "C". pkexec passes these variables on to the
/// program it runs (polkit's src/programs/pkexec.c keeps LANG, LANGUAGE and
/// the LC_ ones), so the program pkexec runs, and the polkit action it
/// asks for, stay the same.
pub fn run_untranslated(program: &str, args: &[&str], output: &std::path::Path, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
    let mut command = std::process::Command::new(program);
    command.env("LC_ALL", UNTRANSLATED).env("LC_MESSAGES", UNTRANSLATED).env("LANG", UNTRANSLATED).env_remove("LANGUAGE");
    run_in(command, program, args, output, stop, on_line)
}

/// [`run`] of `command`, the process of `program` with its environment.
fn run_in(mut command: std::process::Command, program: &str, args: &[&str], output: &std::path::Path, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
    if stop.load(Ordering::SeqCst) {
        return Ran::Stopped;
    }
    let (out, err) = match std::fs::File::create(output).and_then(|f| f.try_clone().map(|g| (f, g))) {
        Ok(files) => files,
        Err(e) => return Ran::NotStarted(format!("Linux could not create the output file {} ({e}).", output.display())),
    };
    let mut child = match command.args(args).stdin(std::process::Stdio::null()).stdout(out).stderr(err).spawn() {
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
            // It can no longer be watched: end it and reap it (none is left
            // behind), and say the run was lost, as no exit code tells how it went.
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Ran::NotStarted(lost_track(program, &e));
            }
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

/// Why a run of `program` that can no longer be watched ended, in this
/// system's words.
fn lost_track(program: &str, e: &std::io::Error) -> String {
    format!("Linux lost track of {program} ({e}).")
}

/// The exit code of a program that ended; one ended by a signal gives 128
/// plus the signal's number, as the shell reports it.
fn exit_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.code().or_else(|| status.signal().map(|s| 128 + s)).unwrap_or(-1)
}
/// Starts `program` with `args`, each passed as one argument as given, and
/// waits for it to end, at most an hour, until `stop` is set (the program
/// then keeps running, and is reaped once it ends).
pub fn start_and_wait(program: &str, args: &[&str], stop: &AtomicBool) -> Result<Waited, String> {
    let child = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| not_started(program, &e))?;
    Ok(super::unix::wait_for(child, stop, Duration::from_secs(3600)))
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
/// The desktop's Save (`save`) or Open dialog through xdg-desktop-portal,
/// listing the types `kinds`: the chosen path, or None when cancelled or
/// when no portal can show it (the platform's dialog contract keeps no
/// reason yet; [`file_chooser`] words it). `extension` is added to a saved
/// name typed without one; `default_name` may be a whole path, whose
/// folder the Save dialog opens in; otherwise the dialog opens in `folder`
/// when given.
pub fn file_dialog(save: bool, kinds: &[FileType], extension: &str, default_name: &str, folder: &str) -> Option<String> {
    let portal = file_chooser::DesktopPortal;
    let chosen = if save { file_chooser::save(&portal, kinds, extension, default_name, folder) } else { file_chooser::open(&portal, "", kinds, folder) };
    chosen.ok().flatten()
}
/// The desktop's folder dialog through xdg-desktop-portal, titled `title`,
/// its button saying `ok`: the chosen folder, or None when cancelled or
/// when no portal can show it.
pub fn folder_dialog(title: &str, ok: &str) -> Option<String> {
    file_chooser::folder(&file_chooser::DesktopPortal, title, ok).ok().flatten()
}
/// The desktop's Open dialog through xdg-desktop-portal, titled `title`,
/// listing files of the types `kinds`, opened in `initial_dir` when given:
/// Ok(None) when cancelled, Err when no portal could show it.
pub fn open_dialog(title: &str, kinds: &[FileType], initial_dir: &str) -> Result<Option<String>, ()> {
    file_chooser::open(&file_chooser::DesktopPortal, title, kinds, initial_dir).map_err(drop)
}

/// The local time's offset from UTC in seconds, from the C library's
/// local-time conversion of now (daylight saving included); UTC if it fails.
pub fn local_offset_secs() -> i64 {
    // SAFETY: time accepts a null pointer; localtime_r only fills the
    // plain-data struct it is given.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            return 0;
        }
        tm.tm_gmtoff
    }
}

/// Whether this process runs with administrator rights: not known on this system yet.
pub fn is_admin() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Instant;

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
    fn a_program_run_untranslated_gets_the_fixed_locale_whatever_the_users() {
        let output = scratch_output("untranslated");
        // snapd reads LC_MESSAGES then LANG, not LC_ALL; gettext honours
        // LANGUAGE unless the locale is exactly "C". pkexec passes on these.
        let script = "printf '%s|%s|%s|%s' \"$LC_ALL\" \"$LC_MESSAGES\" \"$LANG\" \"${LANGUAGE-unset}\"";
        let ran = SystemRunner.run_untranslated("sh", &["-c", script], &output, &AtomicBool::new(false), &mut |_| {});
        assert_eq!(ran, Ran::Exited(0));
        assert_eq!(std::fs::read_to_string(&output).unwrap(), "C.UTF-8|C.UTF-8|C.UTF-8|unset");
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
    fn the_local_offset_is_the_one_the_system_clock_uses() {
        // `date +%z` reads the same zone: "+0100" is one hour east of UTC.
        let out = std::process::Command::new("date").arg("+%z").output().expect("date runs");
        let z = String::from_utf8(out.stdout).unwrap();
        let z = z.trim();
        let sign = if z.starts_with('-') { -1 } else { 1 };
        let (h, m): (i64, i64) = (z[1..3].parse().unwrap(), z[3..5].parse().unwrap());
        assert_eq!(local_offset_secs(), sign * (h * 3600 + m * 60), "date says {z}");
    }

    #[test]
    fn program_launch_is_declared_and_elevation_still_answers_not_available() {
        assert!(FACILITIES.contains(&SystemFacility::ProgramLaunch));
        assert!(!FACILITIES.contains(&SystemFacility::Elevation));
        assert_eq!(restart_elevated(&[]), Err(unavailable_error(SystemFacility::Elevation)));
    }
}
