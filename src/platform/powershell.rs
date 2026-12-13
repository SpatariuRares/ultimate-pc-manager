//! The Windows adapter's PowerShell helper: a script runs as the PowerShell
//! program through the runner's neutral requests, never as a request of its
//! own.
//!
//! The helper writes the script into the jobs folder and runs PowerShell
//! with it through [`ProcessRunner::run`] (stopped when the caller's stop
//! signal is set); the script writes its JSON result to the file named by
//! `-Out`, which the helper reads. Both files are deleted however the run
//! ended. An elevated script goes through [`ProcessRunner::run_elevated`]
//! (the administrator prompt) with the protections of the `elevated`
//! module: the script and its result never pass through a place a normal
//! process could swap.
//!
//! Only Windows code calls it; it is also built for tests so that every
//! system's test run checks the program and arguments it asks for.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::{unique_stamp, ProcessRunner, Ran, STOPPED};

/// The program a plain (not elevated) script runs with.
pub const PROGRAM: &str = "powershell.exe";

/// The arguments every script run starts with: no profile, no prompts, no
/// window, and the script allowed to run.
const OPTIONS: [&str; 6] = ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden"];

/// Runs `script` with PowerShell through `runner` and reads the JSON it
/// writes to `-Out`; its files are written to the jobs folder.
#[cfg(windows)]
pub fn run_script(runner: &dyn ProcessRunner, script: &str, args: &[(&str, &str)]) -> Result<serde_json::Value, String> {
    run_script_in(runner, &super::windows::jobs_dir()?, script, args, &AtomicBool::new(false))
}

/// Like [`run_script`]; a set `stop` ends PowerShell at once (its files are
/// deleted all the same) and the run returns [`STOPPED`].
#[cfg(windows)]
pub fn run_script_until(runner: &dyn ProcessRunner, script: &str, args: &[(&str, &str)], stop: &AtomicBool) -> Result<serde_json::Value, String> {
    run_script_in(runner, &super::windows::jobs_dir()?, script, args, stop)
}

/// Runs `script` as administrator (the administrator prompt asks) through
/// `runner`'s elevated run, and reads its result back from the protected
/// folder (see the `elevated` module).
#[cfg(windows)]
pub fn run_script_elevated(runner: &dyn ProcessRunner, script: &str, args: &[(&str, &str)]) -> Result<serde_json::Value, String> {
    let results = std::env::var_os("windir").map(std::path::PathBuf::from).unwrap_or_else(|| "C:\\Windows".into()).join("Temp");
    run_script_elevated_in(runner, &super::windows::jobs_dir()?, &results, &super::windows::system_powershell()?, script, args, false)
}

/// [`run_script_elevated`] with the script written to `jobs`, the protected
/// result folder created in `results` and PowerShell started from
/// `program` (its full path, so a program planted on the search path never
/// gets administrator rights). `caller_full_control` is for tests only.
#[cfg(windows)]
pub(super) fn run_script_elevated_in(runner: &dyn ProcessRunner, jobs: &Path, results: &Path, program: &str, script: &str, args: &[(&str, &str)], caller_full_control: bool) -> Result<serde_json::Value, String> {
    super::elevated::run_with_args(jobs, results, script, args, caller_full_control, |argv| {
        let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
        runner.run_elevated(program, &argv)
    })
}

/// Writes `script` into `dir`, runs PowerShell with it through `runner`
/// (ended when `stop` is set), reads the JSON result and deletes the
/// script, its result and PowerShell's output, however the run ended.
pub(super) fn run_script_in(runner: &dyn ProcessRunner, dir: &Path, script: &str, args: &[(&str, &str)], stop: &AtomicBool) -> Result<serde_json::Value, String> {
    run_script_with(dir, script, args, |argv, log| runner.run(PROGRAM, argv, log, stop, &mut |_| {}))
}

/// [`run_script_in`] with PowerShell started by `launch`, which gets its
/// arguments and the file its output goes to.
fn run_script_with(dir: &Path, script: &str, args: &[(&str, &str)], launch: impl FnOnce(&[&str], &Path) -> Ran) -> Result<serde_json::Value, String> {
    let stamp = unique_stamp();
    let ps1 = dir.join(format!("job-{stamp}.ps1"));
    let out = dir.join(format!("job-{stamp}.json"));
    let log = dir.join(format!("job-{stamp}.txt"));
    // A BOM so Windows PowerShell reads the file as UTF-8.
    std::fs::write(&ps1, format!("\u{feff}{script}")).map_err(|e| e.to_string())?;
    let (ps1_text, out_text) = (ps1.to_string_lossy().into_owned(), out.to_string_lossy().into_owned());
    let mut argv: Vec<String> = OPTIONS.iter().map(|s| s.to_string()).collect();
    argv.extend(["-File".into(), ps1_text, "-Out".into(), out_text]);
    for (k, v) in args {
        // As before the helper: a double quote never reaches the script.
        argv.extend([format!("-{k}"), v.replace('"', "")]);
    }
    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
    let ran = launch(&argv, &log);
    let result = match ran {
        Ran::Exited(_) => std::fs::read_to_string(&out)
            .map_err(|_| "PowerShell finished without a result.".to_string())
            .and_then(|text| serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("Unreadable result: {e}"))),
        Ran::Stopped => Err(STOPPED.into()),
        Ran::NotStarted(why) => Err(why),
    };
    for file in [&ps1, &out, &log] {
        let _ = std::fs::remove_file(file);
    }
    result
}

/// What add-on code built for tests calls in place of [`run_script_until`]
/// and [`run_script_elevated`], on every system: the same PowerShell
/// program and arguments through the same runner requests, the jobs folder
/// in the temporary folder. An elevated script runs through the runner's
/// elevated run with the plain arguments and its result is read from
/// `-Out`, so a test can prepare it with a prepared-file reply; the
/// protected bootstrap and result folder are Windows-only and are tested
/// in this module's Windows tests.
#[cfg(test)]
pub mod stand_in {
    use super::*;

    /// Runs `job` with a jobs folder of its own (tests run in parallel and
    /// file names alone may repeat within one clock tick), deleted after.
    fn in_own_folder(job: impl FnOnce(&Path) -> Result<serde_json::Value, String>) -> Result<serde_json::Value, String> {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("upm-ps-stand-in-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let result = job(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        result
    }

    /// See `run_script_until` (Windows only).
    pub fn run_script_until(runner: &dyn ProcessRunner, script: &str, args: &[(&str, &str)], stop: &AtomicBool) -> Result<serde_json::Value, String> {
        in_own_folder(|dir| run_script_in(runner, dir, script, args, stop))
    }

    /// See `run_script_elevated` (Windows only).
    pub fn run_script_elevated(runner: &dyn ProcessRunner, script: &str, args: &[(&str, &str)]) -> Result<serde_json::Value, String> {
        in_own_folder(|dir| {
            run_script_with(dir, script, args, |argv, _| match runner.run_elevated(PROGRAM, argv) {
                Ok(code) => Ran::Exited(code),
                Err(why) => Ran::NotStarted(why),
            })
        })
    }
}

#[cfg(test)]
mod stand_in_tests {
    use super::*;
    use crate::platform::{elevation_cancelled, Launch, RecordingRunner, When};

    #[test]
    fn the_stand_in_runs_an_elevated_script_as_the_powershell_program_through_the_elevated_run_and_reads_its_prepared_result() {
        let runner = RecordingRunner::default();
        runner.prepare_file(When::Arg("-Out".into()), "-Out", 0, "{\"ok\":true}");
        let result = stand_in::run_script_elevated(&runner, "param([string]$Out, [string]$Mode)", &[("Mode", "scan")]);
        assert_eq!(result, Ok(serde_json::json!({ "ok": true })));
        let launches = runner.launches();
        let [Launch::RunElevated { program, args }] = &launches[..] else { panic!("one elevated run expected, got {launches:?}") };
        assert_eq!(program, "powershell.exe");
        assert_eq!(args[..7], ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"]);
        assert_eq!(args[8], "-Out");
        assert_eq!(args[10..], ["-Mode", "scan"]);
        assert!(!Path::new(&args[7]).exists(), "the script is deleted");
    }

    #[test]
    fn the_stand_in_passes_a_dismissed_administrator_prompt_on() {
        let runner = RecordingRunner::default();
        runner.answer(elevation_cancelled());
        assert_eq!(stand_in::run_script_elevated(&runner, "exit", &[]), Err(elevation_cancelled().into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Launch, RecordingRunner, When};
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    /// A fresh jobs folder outside the repository.
    fn jobs(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("upm-ps-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn left_in(dir: &Path) -> usize {
        std::fs::read_dir(dir).unwrap().count()
    }

    #[test]
    fn a_script_runs_as_the_powershell_program_and_returns_its_json_result() {
        let runner = RecordingRunner::default();
        let dir = jobs("plain");
        runner.prepare_file(When::Arg("-Out".into()), "-Out", 0, "\u{feff}{\"mode\":\"scan\"}");
        let result = run_script_in(&runner, &dir, "param([string]$Out, [string]$Mode)", &[("Mode", "scan \"all\"")], &AtomicBool::new(false));
        let left = left_in(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(result, Ok(serde_json::json!({ "mode": "scan" })));
        let launches = runner.launches();
        let [Launch::Run { program, args, .. }] = &launches[..] else { panic!("one run expected, got {launches:?}") };
        assert_eq!(program, "powershell.exe");
        assert_eq!(args[..7], ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"]);
        let script = Path::new(&args[7]);
        assert!(script.starts_with(&dir) && args[7].ends_with(".ps1"), "the script is written to the jobs folder: {}", args[7]);
        assert_eq!(args[8..], ["-Out", &script.with_extension("json").to_string_lossy(), "-Mode", "scan all"], "the named arguments follow, without double quotes");
        assert_eq!(left, 0, "the script, its result and the output are deleted");
    }

    #[test]
    fn a_script_without_a_result_says_so_and_leaves_no_files() {
        let runner = RecordingRunner::default();
        let dir = jobs("noresult");
        runner.prepare(When::Arg("-Out".into()), 0, "");
        let result = run_script_in(&runner, &dir, "exit", &[], &AtomicBool::new(false));
        let left = left_in(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(result, Err("PowerShell finished without a result.".into()));
        assert_eq!(left, 0);
    }

    #[test]
    fn powershell_that_cannot_start_says_why() {
        let runner = RecordingRunner::default();
        let dir = jobs("notstarted");
        let result = run_script_in(&runner, &dir, "exit", &[], &AtomicBool::new(false));
        let left = left_in(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(result, Err("Not launched: test executor.".into()));
        assert_eq!(left, 0);
    }

    #[test]
    fn a_stopped_script_ends_powershell_and_leaves_no_files() {
        let runner = Arc::new(RecordingRunner::default());
        runner.hold();
        let dir = jobs("stop");
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (runner, dir, stop) = (runner.clone(), dir.clone(), stop.clone());
            std::thread::spawn(move || run_script_in(&*runner, &dir, "Start-Sleep 60", &[], &stop))
        };
        runner.wait_for(1);
        let while_running = left_in(&dir);
        stop.store(true, Ordering::SeqCst);
        let result = worker.join().unwrap();
        runner.release();
        let left = left_in(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(while_running, 1, "the script was written while PowerShell ran");
        assert_eq!(result, Err(STOPPED.into()));
        assert_eq!(runner.stopped(), 1, "PowerShell was ended");
        assert_eq!(left, 0, "the script and its result are deleted");
        assert!(matches!(&runner.launches()[..], [Launch::Run { program, .. }] if program == PROGRAM));
    }
}

/// The elevated helper needs the Windows random generator and the protected
/// result folder: Windows only.
#[cfg(all(test, windows))]
mod elevated_tests {
    use super::*;
    use crate::platform::{elevation_cancelled, Launch, RecordingRunner, When};

    fn jobs(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("upm-ps-elev-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn an_elevated_script_runs_the_given_powershell_through_the_elevated_run_with_an_encoded_bootstrap() {
        let runner = RecordingRunner::default();
        let dir = jobs("args");
        runner.prepare(When::Arg("-EncodedCommand".into()), 0, "");
        let result = run_script_elevated_in(&runner, &dir, &dir, "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe", "param([string]$Out)", &[("Mode", "x")], true);
        let left = std::fs::read_dir(&dir).unwrap().count();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(result, Err("PowerShell finished without a result.".into()), "nothing ran, so no envelope came back");
        let launches = runner.launches();
        let [Launch::RunElevated { program, args }] = &launches[..] else { panic!("one elevated run expected, got {launches:?}") };
        assert_eq!(program, "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe");
        assert_eq!(args[..7], ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-EncodedCommand"]);
        assert_eq!(args.len(), 8, "the script travels only inside the encoded bootstrap");
        assert_eq!(left, 0, "the script file is deleted");
    }

    #[test]
    fn a_dismissed_administrator_prompt_says_it_was_cancelled() {
        let runner = RecordingRunner::default();
        runner.answer(elevation_cancelled());
        let dir = jobs("cancel");
        let result = run_script_elevated_in(&runner, &dir, &dir, "powershell.exe", "param([string]$Out)", &[], true);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(result, Err(elevation_cancelled().into()));
    }
}
