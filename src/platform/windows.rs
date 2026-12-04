//! Windows: the generic run, start-and-wait, elevation and the common
//! file dialogs.

use super::*;
use std::collections::{HashMap, HashSet};
use std::mem::zeroed;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, GetProcessId, WaitForSingleObject, INFINITE};
use windows_sys::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, GetSaveFileNameW, OPENFILENAMEW};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};

use crate::win_ffi::wide;
use crate::availability::SystemFacility;

/// The system facilities the platform implements on Windows.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::ProgramLaunch, SystemFacility::Elevation];

/// No reason to name: no facility the platform owns is missing on Windows.
pub const REASONS: &[(SystemFacility, &str)] = &[];

/// The text of a NUL-terminated UTF-16 buffer.
fn from_wide(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

// --------------------------------------------------- PowerShell

/// Where scripts and their results are written while they run.
pub(super) fn jobs_dir() -> Result<std::path::PathBuf, String> {
    let app = crate::app_folders::cache().unwrap_or_else(|| std::env::temp_dir().join(crate::settings::DATA_FOLDER));
    let dir = app.join("jobs");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// The full path of Windows PowerShell, from the system call (not an
/// environment variable), so a program planted earlier on the search path
/// is never the one that gets administrator rights.
pub(super) fn system_powershell() -> Result<String, String> {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut dir = [0u16; 260];
    // SAFETY: `dir` is a writable buffer of the length passed.
    let n = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
    if n == 0 || n >= dir.len() {
        return Err("Could not find the Windows system folder.".into());
    }
    Ok(format!("{}\\WindowsPowerShell\\v1.0\\powershell.exe", String::from_utf16_lossy(&dir[..n])))
}

/// Runs `program` with `args` (each one passed as is) as administrator
/// (UAC asks) and waits: its exit code.
pub fn run_program_elevated(program: &str, args: &[&str]) -> Result<i32, String> {
    runas_and_wait(program, &command_line(args)).map_err(|error| match error {
        None => ELEVATION_CANCELLED.into(),
        Some(code) => format!("Could not start {program} as administrator (error {code})."),
    })
}

/// `args` as one Windows command line that splits back into exactly these
/// arguments (each one through [`quote_arg`]).
pub(super) fn command_line(args: &[&str]) -> String {
    args.iter().map(|a| quote_arg(a)).collect::<Vec<_>>().join(" ")
}

/// One argument of a Windows command line, as the C runtime splits it back
/// into exactly this argument: as it is unless it is empty or holds a
/// space, tab, line break or quote; then quoted, with its quotes and the
/// backslashes before a quote or the closing quote escaped. The one quoting
/// both the elevated run and start-and-wait use.
pub(super) fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\x0B', '"']) {
        return arg.to_string();
    }
    let mut quoted = String::from('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                quoted.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                quoted.push('"');
                backslashes = 0;
            }
            _ => {
                quoted.extend(std::iter::repeat_n('\\', backslashes));
                quoted.push(c);
                backslashes = 0;
            }
        }
    }
    // Backslashes before the closing quote are doubled so they do not escape it.
    quoted.extend(std::iter::repeat_n('\\', backslashes * 2));
    quoted.push('"');
    quoted
}

/// Starts `file` with `params` as administrator (UAC asks), without a
/// window, and waits: its exit code, or the error (`None` when the prompt
/// was dismissed, else the system's error code).
fn runas_and_wait(file: &str, params: &str) -> Result<i32, Option<u32>> {
    // SAFETY: SHELLEXECUTEINFOW is zeroed (valid: all-null pointers) with
    // cbSize set; the verb, file and parameter strings are NUL-terminated
    // and live until ShellExecuteExW returns; the process handle asked for
    // (SEE_MASK_NOCLOSEPROCESS) is waited on and closed here.
    unsafe {
        let verb = wide("runas");
        let file = wide(file);
        let p = wide(params);
        let mut info: SHELLEXECUTEINFOW = zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = p.as_ptr();
        info.nShow = 0;
        if ShellExecuteExW(&mut info) == 0 {
            let error = GetLastError();
            return Err(if error == 1223 { None } else { Some(error) });
        }
        let mut code = 0u32;
        if !info.hProcess.is_null() {
            WaitForSingleObject(info.hProcess, INFINITE);
            GetExitCodeProcess(info.hProcess, &mut code);
            CloseHandle(info.hProcess);
        }
        Ok(code as i32)
    }
}

/// Opens `target` (a program, folder, document or web page) without waiting.
pub fn open(target: &str) -> Result<(), String> {
    crate::run_open::run_new_task(target)
}

/// Starts this executable again as administrator (UAC asks) with
/// `args`, without waiting.
pub fn restart_elevated(args: &[&str]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let params: Vec<String> = args.iter().map(|a| format!("\"{}\"", a.replace('"', ""))).collect();
    // SAFETY: SHELLEXECUTEINFOW is zeroed (valid: all-null pointers)
    // with cbSize set; the verb, file and parameter strings are
    // NUL-terminated and live until ShellExecuteExW returns; no process
    // handle is asked for (no SEE_MASK_NOCLOSEPROCESS), so none leaks.
    unsafe {
        let verb = wide("runas");
        let file = wide(&exe.to_string_lossy());
        let p = wide(&params.join(" "));
        let mut info: SHELLEXECUTEINFOW = zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = p.as_ptr();
        info.nShow = 1; // SW_SHOWNORMAL
        if ShellExecuteExW(&mut info) == 0 {
            return Err(if GetLastError() == 1223 {
                ELEVATION_CANCELLED.into()
            } else {
                format!("Could not restart as administrator (error {}).", GetLastError())
            });
        }
    }
    Ok(())
}

// ------------------------------------------------- generic run

/// Runs `program` without a window, its stdout and stderr written to
/// the file `output`; passes each new line to `on_line` while it runs
/// (and the last unfinished one at the end); a set `stop` ends it.
pub fn run(program: &str, args: &[&str], output: &std::path::Path, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
    use std::os::windows::process::CommandExt;
    if stop.load(Ordering::SeqCst) {
        return Ran::Stopped;
    }
    let (out, err) = match std::fs::File::create(output).and_then(|f| f.try_clone().map(|g| (f, g))) {
        Ok(files) => files,
        Err(e) => return Ran::NotStarted(format!("Could not create the output file: {e}")),
    };
    let mut child = match std::process::Command::new(program)
        .args(args)
        .creation_flags(0x0800_0000)
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
    {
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

// ---------------------------------------------- start and wait

/// Every running process id with its parent's.
fn process_parents() -> HashMap<u32, u32> {
    let mut map = HashMap::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return map;
        }
        let mut e: PROCESSENTRY32W = zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut e) != 0 {
            loop {
                map.insert(e.th32ProcessID, e.th32ParentProcessID);
                if Process32NextW(snap, &mut e) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    map
}

/// Starts a program (Windows asks for permission when it needs it) and
/// waits for it and every process it starts: uninstallers often copy
/// themselves to a temporary folder and exit at once. Errors may hold
/// "%1" for the caller to replace with the app's name.
fn run_and_wait(file: &str, params: &str, stop: &AtomicBool) -> Result<Waited, String> {
    let before: HashSet<u32> = process_parents().keys().copied().collect();
    let (wfile, wparams) = (wide(file), wide(params));
    unsafe {
        let mut info: SHELLEXECUTEINFOW = zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        info.lpFile = wfile.as_ptr();
        info.lpParameters = wparams.as_ptr();
        info.nShow = 1;
        if ShellExecuteExW(&mut info) == 0 {
            return Err(if GetLastError() == 1223 {
                "%1 was not uninstalled: the administrator prompt was dismissed.".into()
            } else {
                format!("Windows could not start the uninstaller for %1 (error {}).", GetLastError())
            });
        }
        if info.hProcess.is_null() {
            return Ok(Waited::Finished(None));
        }
        let pid = GetProcessId(info.hProcess);
        // The handle keeps the pid from being reused while we watch.
        let h = info.hProcess;
        let started = Instant::now();
        let mut tracked: HashSet<u32> = HashSet::from([pid]);
        let mut root_done = false;
        loop {
            if stop.load(Ordering::Relaxed) {
                CloseHandle(h);
                return Ok(Waited::Stopped);
            }
            if started.elapsed() > Duration::from_secs(3600) {
                CloseHandle(h);
                return Ok(Waited::TimedOut);
            }
            if !root_done && WaitForSingleObject(h, 0) == WAIT_OBJECT_0 {
                root_done = true;
            }
            let parents = process_parents();
            // Adopt new children of what we watch.
            let mut grew = true;
            while grew {
                grew = false;
                for (&p, &parent) in &parents {
                    if !tracked.contains(&p) && !before.contains(&p) && tracked.contains(&parent) {
                        tracked.insert(p);
                        grew = true;
                    }
                }
            }
            tracked.retain(|p| parents.contains_key(p) && !(root_done && *p == pid));
            if root_done && tracked.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        let mut code = 0u32;
        let read = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        Ok(Waited::Finished(read.then_some(code as i32)))
    }
}

/// Starts `program` with `args` through the shell (Windows asks for
/// permission when it needs it) and waits for it and every process it
/// starts, like [`run_and_wait`]: each argument reaches the program as one;
/// one that already is command-line text (a token of a registered uninstall
/// string) reaches it exactly as written (see [`shell_execute_params`]).
pub fn start_and_wait(program: &str, args: &[&str], stop: &AtomicBool) -> Result<Waited, String> {
    run_and_wait(program, &shell_execute_params(args), stop)
}

/// The ShellExecute parameter string that hands `args` to a program, one
/// space between two arguments. An argument that already is command-line
/// text passes exactly as written (see [`is_command_line_text`]): a
/// registered uninstall string split into its tokens reaches the program
/// byte for byte (`/D="C:\Program Files\Tool"`, `"x.dll",Entry`, runs of
/// spaces). Any other argument goes through [`quote_arg`].
pub(super) fn shell_execute_params(args: &[&str]) -> String {
    let mut params = String::new();
    for (i, arg) in args.iter().enumerate() {
        if is_command_line_text(arg) {
            // A token that starts with spaces or tabs carries its own separator.
            if i > 0 && !arg.starts_with([' ', '\t']) {
                params.push(' ');
            }
            params.push_str(arg);
        } else {
            if i > 0 {
                params.push(' ');
            }
            params.push_str(&quote_arg(arg));
        }
    }
    params
}

/// Whether `arg` already is one token of a Windows command line, written
/// the way the C runtime reads it, so it must not be quoted again: after
/// the spaces or tabs it may start with (the separator it carries), it is
/// not empty, has no space or tab outside double quotes, and either uses
/// quotes as quoting (`/D="C:\Program Files"`, `"a.dll",Entry`), starts
/// with that separator, or holds a line break (the C runtime does not split
/// on one). A plain word is not command-line text: [`quote_arg`] leaves it
/// as it is anyway.
pub(super) fn is_command_line_text(arg: &str) -> bool {
    let body = arg.trim_start_matches([' ', '\t']);
    if body.is_empty() {
        return false;
    }
    let mut quoted = false;
    let mut quoting = false;
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let mut n = 1;
                while chars.peek() == Some(&'\\') {
                    chars.next();
                    n += 1;
                }
                if chars.peek() == Some(&'"') {
                    chars.next();
                    if n % 2 == 0 {
                        // An even run: the quote that follows quotes.
                        quoting = true;
                        if quoted && chars.peek() == Some(&'"') {
                            chars.next();
                        } else {
                            quoted = !quoted;
                        }
                    }
                }
            }
            '"' => {
                quoting = true;
                if quoted && chars.peek() == Some(&'"') {
                    chars.next();
                } else {
                    quoted = !quoted;
                }
            }
            ' ' | '\t' if !quoted => return false,
            _ => {}
        }
    }
    quoting || body.len() != arg.len() || body.contains(['\n', '\x0B'])
}

// ------------------------------------------------------ dialogs

/// The Win32 filter listing `kinds` ("CSV (*.csv)\0*.csv\0\0"); "All
/// files" ("*") lists as `*.*`.
fn win32_filter(kinds: &[FileType]) -> String {
    let mut filter: String = kinds.iter().map(|k| format!("{} (*.{1})\0*.{1}\0", k.name, k.extension)).collect();
    filter.push('\0');
    filter
}

/// A Save (or Open) dialog listing the file types `kinds`, the extension
/// a saved name gets when it has none, a suggested name (or path) and the
/// folder it starts in ("" for Windows' choice); the chosen path, or
/// None when cancelled.
pub fn file_dialog(save: bool, kinds: &[FileType], extension: &str, default_name: &str, folder: &str) -> Option<String> {
    unsafe {
        let filter: Vec<u16> = win32_filter(kinds).encode_utf16().collect();
        let mut file = vec![0u16; 1024];
        for (i, c) in default_name.encode_utf16().take(1000).enumerate() {
            file[i] = c;
        }
        let ext = wide(extension);
        let folder = wide(folder);
        let mut ofn: OPENFILENAMEW = zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = file.as_mut_ptr();
        ofn.nMaxFile = file.len() as u32;
        if folder.len() > 1 {
            ofn.lpstrInitialDir = folder.as_ptr();
        }
        // OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST, plus FILEMUSTEXIST or OVERWRITEPROMPT
        ofn.Flags = 0x8 | 0x800 | if save { 0x2 } else { 0x1000 };
        if save {
            ofn.lpstrDefExt = ext.as_ptr();
        }
        let ok = if save { GetSaveFileNameW(&mut ofn) } else { GetOpenFileNameW(&mut ofn) };
        (ok != 0).then(|| from_wide(&file))
    }
}

/// The shell's folder picker titled `title`, its OK button saying `ok`;
/// the chosen folder, or None when cancelled.
pub fn folder_dialog(title: &str, ok: &str) -> Option<String> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::Shell::{
        ILFree, SHBrowseForFolderW, SHGetPathFromIDListW, BFFM_INITIALIZED, BFFM_SETOKTEXT, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

    /// Sets the OK button's text once the dialog is up.
    unsafe extern "system" fn on_event(hwnd: HWND, msg: u32, _: LPARAM, data: LPARAM) -> i32 {
        if msg == BFFM_INITIALIZED {
            // SAFETY: `hwnd` is the live dialog calling us; `data` is the
            // NUL-terminated `ok` text, alive until the dialog returns.
            unsafe { SendMessageW(hwnd, BFFM_SETOKTEXT, 0, data) };
        }
        0
    }

    let title = wide(title);
    let ok = wide(ok);
    let mut name = vec![0u16; 260];
    // SAFETY: every pointer in `bi` (title, OK text, the 260-unit name
    // buffer MAX_PATH asks for) outlives the modal call; the item list
    // returned is freed once; `path` is far larger than the MAX_PATH
    // units SHGetPathFromIDListW may write.
    unsafe {
        let mut bi: BROWSEINFOW = zeroed();
        bi.pszDisplayName = name.as_mut_ptr();
        bi.lpszTitle = title.as_ptr();
        bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
        bi.lpfn = Some(on_event);
        bi.lParam = ok.as_ptr() as LPARAM;
        let pidl = SHBrowseForFolderW(&bi);
        if pidl.is_null() {
            return None;
        }
        let mut path = vec![0u16; 32_768];
        let got = SHGetPathFromIDListW(pidl, path.as_mut_ptr());
        ILFree(pidl);
        (got != 0).then(|| from_wide(&path)).filter(|p| !p.is_empty())
    }
}

/// An Open dialog titled `title` listing the file types `kinds`, opened
/// in `initial_dir` (Windows' choice when empty): the chosen file, None
/// when cancelled, Err when the dialog itself failed.
pub fn open_dialog(title: &str, kinds: &[FileType], initial_dir: &str) -> Result<Option<String>, ()> {
    use windows_sys::Win32::UI::Controls::Dialogs::CommDlgExtendedError;
    let filter: Vec<u16> = win32_filter(kinds).encode_utf16().collect();
    let title = wide(title);
    let dir = wide(initial_dir);
    let mut file = vec![0u16; 1024];
    // SAFETY: the filter, title, folder and file buffer outlive the
    // modal call, and nMaxFile is the buffer's length.
    unsafe {
        let mut ofn: OPENFILENAMEW = zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrTitle = title.as_ptr();
        if !initial_dir.is_empty() {
            ofn.lpstrInitialDir = dir.as_ptr();
        }
        ofn.lpstrFile = file.as_mut_ptr();
        ofn.nMaxFile = file.len() as u32;
        // OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST
        ofn.Flags = 0x8 | 0x800 | 0x1000;
        if GetOpenFileNameW(&mut ofn) != 0 {
            return Ok(Some(from_wide(&file)));
        }
        // Zero means the user cancelled; anything else is a failure.
        if CommDlgExtendedError() == 0 {
            Ok(None)
        } else {
            Err(())
        }
    }
}

/// The local time's offset from UTC in seconds.
pub fn local_offset_secs() -> i64 {
    // SAFETY: GetTimeZoneInformation fills the plain-data struct it is given.
    unsafe {
        use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
        let mut tz: TIME_ZONE_INFORMATION = std::mem::zeroed();
        let r = GetTimeZoneInformation(&mut tz);
        let mut bias = tz.Bias;
        if r == 2 {
            bias += tz.DaylightBias;
        } else if r == 1 {
            bias += tz.StandardBias;
        }
        -(bias as i64) * 60
    }
}

/// Whether this process runs with administrator rights.
pub fn is_admin() -> bool {
    // SAFETY: IsUserAnAdmin takes no argument and only reads this
    // process's token.
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_arguments_are_passed_as_they_are() {
        assert_eq!(shell_execute_params(&["/S", "/norestart", r"C:\Tools\x.log"]), r"/S /norestart C:\Tools\x.log");
        assert_eq!(shell_execute_params(&[]), "");
    }

    #[test]
    fn an_argument_with_a_space_is_quoted_as_one() {
        assert_eq!(shell_execute_params(&["/D", r"C:\Program Files\Foo"]), r#"/D "C:\Program Files\Foo""#);
        assert_eq!(shell_execute_params(&[r"C:\Program Files\"]), r#""C:\Program Files\\""#, "a trailing backslash does not escape the closing quote");
        assert_eq!(shell_execute_params(&[""]), r#""""#, "an empty argument stays an argument");
    }

    #[test]
    fn an_argument_with_quotes_has_them_escaped() {
        assert_eq!(shell_execute_params(&[r#"say "hi""#]), r#""say \"hi\"""#);
        assert_eq!(shell_execute_params(&[r#"a\"b"#]), r#""a\\\"b""#, "backslashes before a quote are doubled");
    }

    #[test]
    fn the_elevated_command_line_and_start_and_wait_share_one_quoting() {
        let values = ["-File", r"C:\Program Files\x.ps1", "", r#"say "hi""#, r"C:\dir\", "v\x0Bt"];
        assert_eq!(command_line(&values), values.iter().map(|v| quote_arg(v)).collect::<Vec<_>>().join(" "));
        assert_eq!(quote_arg("v\x0Bt"), "\"v\x0Bt\"", "a vertical tab is quoted by both");
        for value in values.iter().filter(|v| !is_command_line_text(v)) {
            assert_eq!(shell_execute_params(&[value]), quote_arg(value), "{value:?}");
        }
    }

    #[test]
    fn command_line_text_passes_exactly_as_written() {
        assert_eq!(shell_execute_params(&["/S", r#"/D="C:\Program Files\Tool""#]), r#"/S /D="C:\Program Files\Tool""#);
        assert_eq!(shell_execute_params(&[r#""C:\x y\a.dll",Entry"#, "/q"]), r#""C:\x y\a.dll",Entry /q"#);
        assert_eq!(shell_execute_params(&["/S", "  /D=x", "\t/q"]), "/S  /D=x\t/q", "a token that carries its separator gets no other");
        assert_eq!(shell_execute_params(&["a", r#""""#]), r#"a """#);
    }

    #[test]
    fn a_value_with_unquoted_spaces_or_only_escaped_quotes_is_not_command_line_text() {
        for value in [r"C:\Program Files\Foo", r#"say "hi""#, r#"a\"b"#, "", "  ", "plain"] {
            assert!(!is_command_line_text(value), "{value:?}");
        }
    }

    #[test]
    fn the_win32_filter_lists_one_file_type_by_extension() {
        assert_eq!(win32_filter(&[CSV_FILE]), "CSV (*.csv)\0*.csv\0\0");
    }

    #[test]
    fn the_win32_filter_lists_several_file_types_and_all_files() {
        assert_eq!(win32_filter(&[JSON_FILE, ANY_FILE]), "JSON (*.json)\0*.json\0All files (*.*)\0*.*\0\0");
    }
}
