//! What the macOS and Linux runners share: waiting for a program started
//! with the standard process API (both systems start and follow programs
//! the same way; each words its own errors).

use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::Waited;

/// Waits for `child` to end, at most `limit`, until `stop` is set. When the
/// wait ends early the program keeps running (the start-and-wait contract),
/// and a thread of its own reaps it once it ends, so it never stays behind
/// as a zombie.
pub(super) fn wait_for(mut child: Child, stop: &AtomicBool, limit: Duration) -> Waited {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Waited::Finished(status.code()),
            // It can no longer be watched: no exit code to tell.
            Err(_) => {
                reap_later(child);
                return Waited::Finished(None);
            }
            Ok(None) => {}
        }
        if stop.load(Ordering::Relaxed) {
            reap_later(child);
            return Waited::Stopped;
        }
        if started.elapsed() > limit {
            reap_later(child);
            return Waited::TimedOut;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Reaps `child` on a thread of its own once it ends (it keeps running).
fn reap_later(mut child: Child) {
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether the process `pid` still exists, a zombie included (kill with
    /// signal 0 only checks; it fails with ESRCH once the process is reaped).
    fn exists(pid: i32) -> bool {
        // SAFETY: signal 0 sends nothing; it only checks that `pid` exists.
        unsafe { libc::kill(pid, 0) == 0 }
    }

    /// Starts `sh` running `script` with `$1` naming a file it writes its pid to.
    fn start(script: &str, pid_file: &std::path::Path) -> Child {
        std::process::Command::new("sh").args(["-c", script, "sh", &pid_file.to_string_lossy()]).spawn().unwrap()
    }

    /// The pid written to `file`, once it is there.
    fn pid_in(file: &std::path::Path) -> i32 {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(pid) = std::fs::read_to_string(file).ok().and_then(|t| t.trim().parse().ok()) {
                return pid;
            }
            assert!(Instant::now() < until, "the program never wrote its pid");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Waits until the process `pid` is gone (reaped), at most ten seconds.
    fn gone(pid: i32) -> bool {
        let until = Instant::now() + Duration::from_secs(10);
        while exists(pid) {
            if Instant::now() > until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    fn pid_file(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("upm-unix-wait-{}-{name}.pid", std::process::id()))
    }

    #[test]
    fn a_stopped_wait_leaves_the_program_running_and_reaps_it_once_it_ends() {
        let file = pid_file("stop");
        let child = start(r#"echo $$ > "$1"; sleep 0.5"#, &file);
        let pid = pid_in(&file);
        assert_eq!(wait_for(child, &AtomicBool::new(true), Duration::from_secs(3600)), Waited::Stopped);
        assert!(exists(pid), "the program keeps running after the wait stopped");
        assert!(gone(pid), "it is reaped once it ends: no zombie");
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn a_timed_out_wait_reaps_the_program_once_it_ends() {
        let file = pid_file("timeout");
        let child = start(r#"echo $$ > "$1"; sleep 0.5"#, &file);
        let pid = pid_in(&file);
        assert_eq!(wait_for(child, &AtomicBool::new(false), Duration::ZERO), Waited::TimedOut);
        assert!(gone(pid), "it is reaped once it ends: no zombie");
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn a_finished_program_gives_its_exit_code() {
        let child = std::process::Command::new("sh").args(["-c", "exit 5"]).spawn().unwrap();
        assert_eq!(wait_for(child, &AtomicBool::new(false), Duration::from_secs(10)), Waited::Finished(Some(5)));
    }
}
