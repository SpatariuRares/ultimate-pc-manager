//! macOS: programs are started and followed directly, the app restarts as
//! administrator through the authorisation prompt, and the local time offset
//! and the administrator check come from the C library. PowerShell, winget
//! and the dialogs are stand-ins until this system has its own.

use super::*;
use crate::availability::{unavailable_error, Feature};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
/// PowerShell is not available on this system yet.
pub fn run_script(_: &str, _: &[(&str, &str)], _: bool) -> Result<serde_json::Value, String> {
    Err(unavailable_error(Feature::PowerShell))
}
/// PowerShell is not available on this system yet.
pub fn run_script_until(_: &str, _: &[(&str, &str)], _: &AtomicBool) -> Result<serde_json::Value, String> {
    Err(unavailable_error(Feature::PowerShell))
}
/// winget is not available on this system yet.
pub fn winget(_: &[&str]) -> Result<(i32, String), String> {
    Err(unavailable_error(Feature::Winget))
}
/// Runs `program` with its stdout and stderr written to the file `output`;
/// passes each new line to `on_line` while it runs (and the last unfinished
/// one at the end); a set `stop` ends it.
pub fn run(program: &str, args: &[&str], output: &std::path::Path, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
    if stop.load(Ordering::SeqCst) {
        return Ran::Stopped;
    }
    let (out, err) = match std::fs::File::create(output).and_then(|f| f.try_clone().map(|g| (f, g))) {
        Ok(files) => files,
        Err(e) => return Ran::NotStarted(format!("Could not create the output file: {e}")),
    };
    let mut child = match std::process::Command::new(program).args(args).stdin(std::process::Stdio::null()).stdout(out).stderr(err).spawn() {
        Ok(c) => c,
        Err(e) => return Ran::NotStarted(format!("Could not start {program}: {e}")),
    };
    let mut lines = NewLines::new(output);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                lines.follow(on_line);
                lines.finish(on_line);
                return Ran::Exited(status.code().unwrap_or(-1));
            }
            Ok(None) => {}
            Err(e) => return Ran::NotStarted(e.to_string()),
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

/// Starts `file` with `params` (split into words as the shell would, without
/// expanding anything) and waits for it to end, at most an hour, until `stop`
/// is set (the program then keeps running). Errors may hold "%1" for the
/// caller to replace with the app's name.
pub fn run_and_wait(file: &str, params: &str, stop: &AtomicBool) -> Result<Waited, String> {
    let args = crate::action_elevation::split_words(params).map_err(|e| format!("macOS could not start the uninstaller for %1: {e}"))?;
    let mut child = std::process::Command::new(file)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("macOS could not start the uninstaller for %1 ({e})."))?;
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

/// Starts this app again with `args` through the administrator
/// authorisation prompt, without waiting for it; a dismissed prompt is
/// [`ELEVATION_CANCELLED`].
pub fn restart_elevated(args: &[&str]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("Could not find this app's program file: {e}"))?;
    crate::action_elevation::restart(&exe.to_string_lossy(), args, &crate::action_elevation::spawn_and_wait)
}
/// No file dialog: always cancelled.
pub fn file_dialog(_: bool, _: &str, _: &str, _: &str, _: &str) -> Option<String> {
    None
}
/// No folder dialog: always cancelled.
pub fn folder_dialog(_: &str, _: &str) -> Option<String> {
    None
}
/// No open dialog: it cannot be shown.
pub fn open_dialog(_: &str, _: &str, _: &str) -> Result<Option<String>, ()> {
    Err(())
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
        tm.tm_gmtoff as i64
    }
}

/// Whether this process runs with administrator rights: the effective user is root.
pub fn is_admin() -> bool {
    // SAFETY: geteuid takes nothing and cannot fail.
    unsafe { libc::geteuid() == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file name in the temporary folder no other test uses.
    fn scratch(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("pcm-{name}-{}.txt", unique_stamp()))
    }

    #[test]
    fn real_mac_run_passes_each_output_line_and_the_exit_code() {
        let output = scratch("run");
        let mut lines = Vec::new();
        let ran = run("/bin/sh", &["-c", "echo one; echo two >&2; printf three; exit 4"], &output, &AtomicBool::new(false), &mut |l| lines.push(l.to_string()));
        assert_eq!(ran, Ran::Exited(4));
        assert_eq!(lines, ["one", "two", "three"]);
        assert_eq!(std::fs::read_to_string(&output).unwrap(), "one\ntwo\nthree");
        let _ = std::fs::remove_file(output);
    }

    #[test]
    fn real_mac_run_of_a_missing_program_is_not_started() {
        let output = scratch("missing");
        let ran = run("/no/such/program", &[], &output, &AtomicBool::new(false), &mut |_| {});
        assert!(matches!(&ran, Ran::NotStarted(e) if e.contains("/no/such/program")), "{ran:?}");
        let _ = std::fs::remove_file(output);
    }

    #[test]
    fn real_mac_a_set_stop_ends_the_running_program() {
        let output = scratch("stop");
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let setter = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            setter.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        let started = std::time::Instant::now();
        assert_eq!(run("/bin/sleep", &["30"], &output, &stop, &mut |_| {}), Ran::Stopped);
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        let _ = std::fs::remove_file(output);
    }

    #[test]
    fn real_mac_run_and_wait_returns_the_programs_exit_code() {
        let waited = run_and_wait("/bin/sh", "-c 'exit 3'", &AtomicBool::new(false));
        assert!(matches!(waited, Ok(Waited::Finished(Some(3)))));
    }

    #[test]
    fn real_mac_run_and_wait_of_a_missing_program_names_the_app() {
        let e = run_and_wait("/no/such/uninstaller", "", &AtomicBool::new(false)).err().unwrap();
        assert!(e.contains("%1"), "{e}");
    }

    #[test]
    fn real_mac_run_and_wait_stops_waiting_once_stop_is_set() {
        let stop = AtomicBool::new(true);
        assert!(matches!(run_and_wait("/bin/sleep", "30", &stop), Ok(Waited::Stopped)));
    }

    #[test]
    fn real_mac_admin_is_the_effective_user_being_root() {
        let id = std::process::Command::new("id").arg("-u").output().unwrap();
        let root = String::from_utf8_lossy(&id.stdout).trim() == "0";
        assert_eq!(is_admin(), root);
    }
}
