//! macOS: programs are started and followed directly, the app restarts as
//! administrator through the authorisation prompt, the open, save and folder
//! panels are AppKit's, and the local time offset and the administrator
//! check come from the C library. PowerShell and winget are stand-ins until
//! this system has its own.

use super::*;
use crate::availability::{not_read_on_this_system, unavailable_error, SystemFacility};

/// The system facilities the platform implements on macOS: programs are
/// started directly and the app restarts as administrator through the
/// authorisation prompt; PowerShell and winget are stand-ins.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::ProgramLaunch, SystemFacility::Elevation];

/// No reason to name: winget is a Windows facility.
pub const REASONS: &[(SystemFacility, &str)] = &[];
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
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
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    start_and_wait(file, &args, stop)
}

/// Starts `program` with `args`, each passed as one argument as given, and
/// waits for it to end, at most an hour, until `stop` is set (the program
/// then keeps running). Errors may hold "%1" for the caller to replace with
/// the app's name.
pub fn start_and_wait(program: &str, args: &[&str], stop: &AtomicBool) -> Result<Waited, String> {
    let mut child = std::process::Command::new(program)
        .args(args)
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

/// Opens `target` (a program, folder, document or web page) without waiting.
pub fn open(target: &str) -> Result<(), String> {
    crate::run_open::run_new_task(target)
}

/// Starts this app again with `args` through the administrator
/// authorisation prompt, without waiting for it; a dismissed prompt is
/// [`ELEVATION_CANCELLED`].
pub fn restart_elevated(args: &[&str]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("Could not find this app's program file: {e}"))?;
    crate::action_elevation::restart(&exe.to_string_lossy(), args, &crate::action_elevation::spawn_and_wait)
}
/// The extensions a Win32 filter ("CSV (*.csv)\0*.csv\0\0") lets the panel
/// pick, in order; None when it allows any file (`*` or `*.*`, or no filter).
fn allowed_extensions(filter: &str) -> Option<Vec<String>> {
    let mut extensions = Vec::new();
    // Name, patterns, name, patterns...: the patterns are every second part.
    for patterns in filter.split('\0').skip(1).step_by(2) {
        for pattern in patterns.split(';').map(str::trim).filter(|p| !p.is_empty()) {
            match pattern.strip_prefix("*.") {
                Some(ext) if ext != "*" && !ext.is_empty() => extensions.push(ext.to_string()),
                _ => return None,
            }
        }
    }
    (!extensions.is_empty()).then_some(extensions)
}

/// The folder a save panel opens in and the name it suggests, from a
/// suggested name or a whole path.
fn save_start(default_path: &str) -> (Option<String>, String) {
    let path = std::path::Path::new(default_path);
    match (path.parent(), path.file_name()) {
        (Some(folder), Some(name)) if !folder.as_os_str().is_empty() => (Some(folder.display().to_string()), name.to_string_lossy().into_owned()),
        _ => (None, default_path.to_string()),
    }
}

/// `path` with `.ext` added when its name has no extension (`*` or empty:
/// nothing to add).
fn with_extension(path: String, ext: &str) -> String {
    if ext.is_empty() || ext == "*" || std::path::Path::new(&path).extension().is_some() {
        return path;
    }
    format!("{path}.{ext}")
}

/// The path of a file URL.
fn url_path(url: &objc2_foundation::NSURL) -> Option<String> {
    url.path().map(|p| p.to_string())
}

/// A file URL for the folder `path`.
fn folder_url(path: &str) -> objc2::rc::Retained<objc2_foundation::NSURL> {
    objc2_foundation::NSURL::fileURLWithPath_isDirectory(&objc2_foundation::NSString::from_str(path), true)
}

/// Limits the panel to `filter`'s extensions (any file when it allows any).
#[allow(deprecated)] // allowedContentTypes needs UniformTypeIdentifiers, not in the lock file.
fn allow_types(panel: &objc2_app_kit::NSSavePanel, filter: &str) {
    if let Some(extensions) = allowed_extensions(filter) {
        let names: Vec<_> = extensions.iter().map(|e| objc2_foundation::NSString::from_str(e)).collect();
        panel.setAllowedFileTypes(Some(&objc2_foundation::NSArray::from_retained_slice(&names)));
    }
}

/// The native save panel (`save`) or open panel, on the UI thread: the
/// chosen path, or None when cancelled (or off the UI thread). `extension`
/// is added to a saved name typed without one; `default_name` may be a
/// whole path, whose folder the save panel opens in; the open panel opens
/// in `folder` when given.
pub fn file_dialog(save: bool, filter: &str, extension: &str, default_name: &str, folder: &str) -> Option<String> {
    let mtm = objc2::MainThreadMarker::new()?;
    if save {
        let panel = objc2_app_kit::NSSavePanel::savePanel(mtm);
        allow_types(&panel, filter);
        panel.setCanCreateDirectories(true);
        let (start, name) = save_start(default_name);
        if let Some(start) = start {
            panel.setDirectoryURL(Some(&folder_url(&start)));
        }
        panel.setNameFieldStringValue(&objc2_foundation::NSString::from_str(&name));
        if panel.runModal() != objc2_app_kit::NSModalResponseOK {
            return None;
        }
        panel.URL().and_then(|u| url_path(&u)).map(|p| with_extension(p, extension))
    } else {
        open_panel(mtm, "", "", filter, folder, false)
    }
}

/// The native open panel titled `title`, its button saying `prompt` (the
/// system's word when empty), listing `filter`'s files (or, with `folders`,
/// folders only) and opened in `folder` when given.
fn open_panel(mtm: objc2::MainThreadMarker, title: &str, prompt: &str, filter: &str, folder: &str, folders: bool) -> Option<String> {
    let panel = objc2_app_kit::NSOpenPanel::openPanel(mtm);
    if !prompt.is_empty() {
        panel.setPrompt(Some(&objc2_foundation::NSString::from_str(prompt)));
    }
    panel.setAllowsMultipleSelection(false);
    panel.setCanChooseFiles(!folders);
    panel.setCanChooseDirectories(folders);
    if folders {
        panel.setCanCreateDirectories(true);
    } else {
        allow_types(&panel, filter);
    }
    if !title.is_empty() {
        let title = objc2_foundation::NSString::from_str(title);
        panel.setTitle(Some(&title));
        panel.setMessage(Some(&title));
    }
    if !folder.is_empty() {
        panel.setDirectoryURL(Some(&folder_url(folder)));
    }
    if panel.runModal() != objc2_app_kit::NSModalResponseOK {
        return None;
    }
    panel.URLs().firstObject().and_then(|u| url_path(&u))
}

/// The native folder panel, its message `title` and its button `ok`: the
/// chosen folder, or None when cancelled (or off the UI thread).
pub fn folder_dialog(title: &str, ok: &str) -> Option<String> {
    let mtm = objc2::MainThreadMarker::new()?;
    open_panel(mtm, title, ok, "", "", true)
}

/// The native open panel titled `title`, listing `filter`'s files, opened
/// in `initial_dir` when given: Ok(None) when cancelled, Err off the UI
/// thread (it cannot be shown there).
pub fn open_dialog(title: &str, filter: &str, initial_dir: &str) -> Result<Option<String>, ()> {
    let mtm = objc2::MainThreadMarker::new().ok_or(())?;
    Ok(open_panel(mtm, title, "", filter, initial_dir, false))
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
    fn real_mac_start_and_wait_passes_an_argument_with_a_space_as_one_argument() {
        let script = r#"[ "$#" = 2 ] && [ "$1" = "a b" ] && [ "$2" = "it's \"q\"" ]"#;
        let waited = start_and_wait("/bin/sh", &["-c", script, "sh", "a b", "it's \"q\""], &AtomicBool::new(false));
        assert!(matches!(waited, Ok(Waited::Finished(Some(0)))), "{waited:?}");
    }

    #[test]
    fn real_mac_start_and_wait_returns_the_programs_exit_code() {
        let waited = start_and_wait("/bin/sh", &["-c", "exit 3"], &AtomicBool::new(false));
        assert!(matches!(waited, Ok(Waited::Finished(Some(3)))), "{waited:?}");
    }

    #[test]
    fn real_mac_start_and_wait_of_a_missing_program_names_the_app() {
        let e = start_and_wait("/no/such/uninstaller", &[], &AtomicBool::new(false)).err().unwrap();
        assert!(e.contains("%1"), "{e}");
    }

    #[test]
    fn real_mac_start_and_wait_stops_waiting_once_stop_is_set() {
        assert!(matches!(start_and_wait("/bin/sleep", &["30"], &AtomicBool::new(true)), Ok(Waited::Stopped)));
    }

    #[test]
    fn real_mac_admin_is_the_effective_user_being_root() {
        let id = std::process::Command::new("id").arg("-u").output().unwrap();
        let root = String::from_utf8_lossy(&id.stdout).trim() == "0";
        assert_eq!(is_admin(), root);
    }

    #[test]
    fn a_win32_filter_lists_the_extensions_the_panel_allows() {
        assert_eq!(allowed_extensions("CSV (*.csv)\0*.csv\0\0"), Some(vec!["csv".to_string()]));
        assert_eq!(allowed_extensions("Bundle (*.upmbundle)\0*.upmbundle\0JSON (*.json)\0*.json\0\0"), Some(vec!["upmbundle".to_string(), "json".to_string()]));
        assert_eq!(allowed_extensions("Logs\0*.log;*.txt\0\0"), Some(vec!["log".to_string(), "txt".to_string()]));
    }

    #[test]
    fn any_file_or_no_filter_allows_every_file() {
        assert_eq!(allowed_extensions("INF (*.inf)\0*.inf\0All files (*.*)\0*.*\0\0"), None);
        assert_eq!(allowed_extensions("All files (*.*)\0*\0\0"), None);
        assert_eq!(allowed_extensions(""), None);
    }

    #[test]
    fn a_suggested_full_path_opens_its_folder_with_its_name() {
        assert_eq!(save_start("/Users/a/Documents/trace.upmtrace"), (Some("/Users/a/Documents".to_string()), "trace.upmtrace".to_string()));
        assert_eq!(save_start("drivers.csv"), (None, "drivers.csv".to_string()));
        assert_eq!(save_start(""), (None, String::new()));
    }

    #[test]
    fn a_name_typed_without_an_extension_gets_the_default_one() {
        assert_eq!(with_extension("/Users/a/report".into(), "csv"), "/Users/a/report.csv");
        assert_eq!(with_extension("/Users/a/report.csv".into(), "csv"), "/Users/a/report.csv");
        assert_eq!(with_extension("/Users/a/report.txt".into(), "csv"), "/Users/a/report.txt", "a name with its own extension keeps it");
        assert_eq!(with_extension("/Users/a.b/report".into(), "csv"), "/Users/a.b/report.csv", "a dot in a folder is no extension");
        assert_eq!(with_extension("/Users/a/report".into(), ""), "/Users/a/report");
        assert_eq!(with_extension("/Users/a/report".into(), "*"), "/Users/a/report");
    }

    #[test]
    fn off_the_ui_thread_no_panel_opens() {
        let answers = std::thread::spawn(|| (file_dialog(true, "CSV (*.csv)\0*.csv\0\0", "csv", "a.csv", ""), folder_dialog("Choose", "Choose"), open_dialog("Open", "", "")))
            .join()
            .unwrap();
        assert_eq!(answers, (None, None, Err(())), "AppKit panels live on the main thread only");
    }
}
