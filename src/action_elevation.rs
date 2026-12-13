//! Starting ONE program with administrator rights, the way each system asks
//! for them. The app itself never runs elevated for this.
//!
//! | System  | How the one action is elevated                                   |
//! |---------|------------------------------------------------------------------|
//! | Windows | not offered here: UAC is asked through the elevated PowerShell   |
//! |         | path of `platform` (unchanged)                                   |
//! | Linux   | `pkexec` (polkit), the program and its arguments as separate     |
//! |         | argv entries                                                     |
//! | macOS   | the administrator authorisation prompt, through `osascript`      |
//!
//! # How arguments are passed (injection safety)
//!
//! * The text the user typed is split into words by [`split_words`] (quotes
//!   and backslashes only; no variable, glob or command substitution).
//! * Linux: every word is one argv entry of the `pkexec` process
//!   (`pkexec [env NAME=value ...] program arg ...`). No shell string is
//!   ever built. A program name that starts with `-` or contains `=` is
//!   refused, because `pkexec` or `env` would read it as an option or an
//!   assignment instead of a program, and an empty program name is refused.
//!   A word holding a NUL character is refused on every system (it cannot be
//!   passed to a process).
//! * macOS: AppleScript cannot take an argv without a script, so the script
//!   is fixed text (`on run argv` / `do shell script (item 1 of argv) with
//!   administrator privileges` / `end run`) and the command is passed as the
//!   one argument of `osascript`, never spliced into the script. That one
//!   argument is the only shell string: every word is wrapped in single
//!   quotes with each embedded `'` written as `'\''`, so the shell sees
//!   exactly the words typed. The shell runs the command in the background
//!   (`... &`), so a program that does not exist is never reported here: the
//!   launch only fails when the authorisation is refused.
//! * macOS, waiting for the command ([`run_and_wait`]): the same fixed
//!   script and quoting, but the command is neither backgrounded nor
//!   redirected, so its exit code and error output come back. Actions that
//!   must know whether the command worked use this one.
//! * macOS, restarting the app ([`restart`]): the same fixed script, the
//!   app's own path and arguments quoted the same way, run in the background.
//!
//! The pure parts here take the system and the environment as values and
//! the launch as a closure, so the tests cover every system on any host.

use crate::system::System;

/// How an elevated launch ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spawned {
    /// The launcher itself could not be found (no `pkexec`, no `osascript`).
    NotFound,
    /// The launcher could not be started for another reason.
    Failed(String),
    /// The launcher ended with this exit code and this error output.
    Exited { code: i32, stderr: String },
}

/// What the Linux dialog says when `pkexec` is not installed.
pub const PKEXEC_MISSING: &str = "Running as administrator needs pkexec, which is not installed. Install polkit (the \"policykit-1\" or \"polkit\" package) and try again.";
/// What it says when the authentication prompt was dismissed.
pub const PERMISSION_DISMISSED: &str = "Administrator permission was not granted: the prompt was dismissed.";
/// What it says when permission was refused or could not be asked for.
pub const PERMISSION_REFUSED: &str = "Administrator permission was refused. You are not allowed to run programs as administrator, the password was wrong, no authentication agent is running, or the program was not found.";

/// pkexec's exit code when its password prompt was dismissed.
pub const PKEXEC_PROMPT_CLOSED: i32 = 126;
/// pkexec's exit code when permission was not granted, or no
/// authentication agent could ask for it.
pub const PKEXEC_NOT_AUTHORISED: i32 = 127;

/// Why pkexec did not run the program it was given, as its exit code and
/// what it said tell. Any other exit code is the program's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PkexecRefusal {
    /// The password prompt was dismissed (126).
    PromptClosed,
    /// No authentication agent could ask for the password (127, pkexec's
    /// own words saying so).
    NoAgent,
    /// Permission was not granted (127).
    NotGranted,
}

impl PkexecRefusal {
    /// The refusal pkexec's exit `code` and its output `said` tell; None
    /// for any other exit code (the program's own).
    pub fn of(code: i32, said: &str) -> Option<Self> {
        match code {
            PKEXEC_PROMPT_CLOSED => Some(PkexecRefusal::PromptClosed),
            PKEXEC_NOT_AUTHORISED if no_authentication_agent(said) => Some(PkexecRefusal::NoAgent),
            PKEXEC_NOT_AUTHORISED => Some(PkexecRefusal::NotGranted),
            _ => None,
        }
    }

    /// What a message says of it: lowercase, without a full stop.
    pub fn words(self) -> &'static str {
        match self {
            PkexecRefusal::PromptClosed => "the password prompt was closed",
            PkexecRefusal::NoAgent => "no authentication agent could ask for the password",
            PkexecRefusal::NotGranted => "permission was not granted",
        }
    }
}

/// Whether pkexec's exit code 127 came from no authentication agent able
/// to ask for the password (none in the session, and no terminal for its
/// own text agent) rather than from a refusal. pkexec prints these lines
/// untranslated (polkit's src/programs/pkexec.c).
pub fn no_authentication_agent(said: &str) -> bool {
    const NO_AGENT: [&str; 3] = [
        "Error executing command as another user: No authentication agent found.",
        "Error creating textual authentication agent:",
        "Error registering local authentication agent:",
    ];
    said.lines().any(|line| NO_AGENT.iter().any(|words| line.trim_start().starts_with(words)))
}

/// Environment variables a graphical program needs to show its window
/// again once `pkexec` has cleaned the environment.
const DISPLAY_VARIABLES: [&str; 3] = ["DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY"];

/// Splits what the user typed into words: spaces separate, `'...'` and
/// `"..."` group (spaces included), a backslash outside single quotes
/// escapes the next character. Nothing else is interpreted.
pub fn split_words(text: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            '\'' => {
                started = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => word.push(c),
                        None => return Err("A quote is not closed.".into()),
                    }
                }
            }
            '"' => {
                started = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c) => word.push(c),
                            None => return Err("A quote is not closed.".into()),
                        },
                        Some(c) => word.push(c),
                        None => return Err("A quote is not closed.".into()),
                    }
                }
            }
            '\\' => {
                started = true;
                match chars.next() {
                    Some(c) => word.push(c),
                    None => word.push('\\'),
                }
            }
            c => {
                started = true;
                word.push(c);
            }
        }
    }
    if started {
        words.push(word);
    }
    Ok(words)
}

/// Wraps `word` in single quotes for a POSIX shell.
fn shell_quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

/// The launcher and its arguments that start `cmdline` elevated on
/// `system`. `env` answers environment variables.
pub fn elevated_argv(system: System, cmdline: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<Vec<String>, String> {
    let words = split_words(cmdline)?;
    let Some(program) = words.first() else {
        return Err("Type the name of a program, folder or document.".into());
    };
    if words.iter().any(|w| w.contains('\0')) {
        return Err("A program name or argument can't contain a NUL character.".into());
    }
    match system {
        System::Windows => Err("Windows asks for administrator permission (UAC) when an action needs it.".into()),
        System::Linux => {
            if program.is_empty() || program.starts_with('-') || program.contains('=') {
                return Err(format!("\"{program}\" can't be started as administrator: type the name or path of a program."));
            }
            let mut argv = vec!["pkexec".to_string()];
            let shown: Vec<String> = DISPLAY_VARIABLES.iter().filter_map(|name| env(name).filter(|v| !v.is_empty()).map(|v| format!("{name}={v}"))).collect();
            if !shown.is_empty() {
                argv.push("env".into());
                argv.extend(shown);
            }
            argv.extend(words);
            Ok(argv)
        }
        System::MacOs => Ok(macos_prompt(format!("{} >/dev/null 2>&1 &", quoted(&words)))),
    }
}

/// The words, each single-quoted for a POSIX shell, joined by spaces.
fn quoted<S: AsRef<str>>(words: &[S]) -> String {
    words.iter().map(|w| shell_quote(w.as_ref())).collect::<Vec<_>>().join(" ")
}

/// `osascript` with the fixed script that runs its one argument, the shell
/// `command`, through the administrator authorisation prompt.
fn macos_prompt(command: String) -> Vec<String> {
    ["osascript", "-e", "on run argv", "-e", "do shell script (item 1 of argv) with administrator privileges", "-e", "end run"]
        .iter()
        .map(|s| s.to_string())
        .chain([command])
        .collect()
}

/// The text to say for how the launcher ended (`Ok` when the program
/// started or ran to its end without the system refusing).
pub fn interpret(system: System, spawned: Spawned) -> Result<(), String> {
    match (system, spawned) {
        (System::Linux, Spawned::NotFound) => Err(PKEXEC_MISSING.into()),
        (System::MacOs, Spawned::NotFound) => Err("Running as administrator needs osascript, which was not found on this system.".into()),
        (_, Spawned::NotFound) => Err("The program that asks for administrator permission was not found.".into()),
        (_, Spawned::Failed(e)) => Err(format!("Could not ask for administrator permission: {e}")),
        // pkexec: 126 = the prompt was dismissed, 127 = not authorised, the
        // authentication failed or pkexec could not run the program. Any
        // other code is the program's own exit code.
        (System::Linux, Spawned::Exited { code: 126, .. }) => Err(PERMISSION_DISMISSED.into()),
        (System::Linux, Spawned::Exited { code: 127, .. }) => Err(PERMISSION_REFUSED.into()),
        (System::MacOs, Spawned::Exited { code, stderr }) if code != 0 => {
            if stderr.contains("-128") {
                Err(PERMISSION_DISMISSED.into())
            } else {
                Err(format!("Administrator permission was refused or the program could not start. {}", stderr.trim()).trim().to_string())
            }
        }
        _ => Ok(()),
    }
}

/// Starts `cmdline` elevated on `system`: builds the launch, hands its argv
/// to `launch` (which waits for the launcher to end) and words the result.
pub fn run(system: System, cmdline: &str, env: &dyn Fn(&str) -> Option<String>, launch: &dyn Fn(&[String]) -> Spawned) -> Result<(), String> {
    let argv = elevated_argv(system, cmdline.trim(), env)?;
    interpret(system, launch(&argv))
}

/// How a command run elevated in the foreground ended, once the permission
/// was granted: its own exit code and error output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElevatedExit {
    pub code: i32,
    pub stderr: String,
}

/// Runs `program` with `args` (each passed as one word, never split again)
/// with administrator rights on `system` and waits for it to end: the
/// foreground counterpart of [`run`], for actions that must know whether the
/// command worked (`kill`, `renice`, `launchctl`). `launch` runs the
/// launcher's argv and waits for it. `Err` says that permission was not
/// granted or could not be asked for; a command that ran is `Ok` with its
/// exit code, whatever it is.
///
/// macOS only: the authorisation prompt through `osascript`, the command
/// neither backgrounded nor redirected. When the command fails, `do shell
/// script` raises its error output as the message and its exit code as the
/// error number (`... execution error: <stderr> (<code>)`), which is read
/// back here; `-128` is a dismissed prompt and other negative numbers are
/// authorisation errors.
pub fn run_and_wait(system: System, program: &str, args: &[&str], launch: &dyn Fn(&[String]) -> Spawned) -> Result<ElevatedExit, String> {
    if system != System::MacOs {
        return Err("Waiting for a command run as administrator is not available on this system.".into());
    }
    if program.is_empty() {
        return Err("Type the name of a program, folder or document.".into());
    }
    let words: Vec<&str> = std::iter::once(program).chain(args.iter().copied()).collect();
    if words.iter().any(|w| w.contains('\0')) {
        return Err("A program name or argument can't contain a NUL character.".into());
    }
    match launch(&macos_prompt(quoted(&words))) {
        Spawned::Exited { code: 0, .. } => Ok(ElevatedExit { code: 0, stderr: String::new() }),
        Spawned::Exited { code, stderr } => match script_error(&stderr) {
            Some((n, message)) if n > 0 => Ok(ElevatedExit { code: n, stderr: message }),
            _ => interpret(System::MacOs, Spawned::Exited { code, stderr }).map(|()| ElevatedExit { code, stderr: String::new() }),
        },
        other => interpret(System::MacOs, other).map(|()| ElevatedExit { code: 0, stderr: String::new() }),
    }
}

/// The error number and message of an `osascript` "execution error"
/// (`0:62: execution error: <message> (<number>)`); `do shell script` writes
/// the command's line ends as carriage returns, which become new lines.
pub(crate) fn script_error(stderr: &str) -> Option<(i32, String)> {
    let body = stderr.trim_end().strip_suffix(')')?;
    let open = body.rfind('(')?;
    let number = body[open + 1..].parse().ok()?;
    let message = body[..open].trim_end();
    let message = message.split_once("execution error: ").map_or(message, |(_, m)| m);
    Some((number, message.replace("\r\n", "\n").replace('\r', "\n")))
}

/// Starts the app at `exe` again with `args` through the macOS administrator
/// authorisation prompt, without waiting for it (`launch` returns once the
/// permission is answered). A dismissed prompt is
/// [`crate::platform::elevation_cancelled`], as on Windows.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub fn restart(exe: &str, args: &[&str], launch: &dyn Fn(&[String]) -> Spawned) -> Result<(), String> {
    let words: Vec<&str> = std::iter::once(exe).chain(args.iter().copied()).collect();
    match launch(&macos_prompt(format!("{} >/dev/null 2>&1 &", quoted(&words)))) {
        Spawned::Exited { code, stderr } if code != 0 && script_error(&stderr).is_some_and(|(n, _)| n == -128) => Err(crate::platform::elevation_cancelled().into()),
        other => interpret(System::MacOs, other),
    }
}

/// The real launch: runs `argv` and waits for it to end.
pub fn spawn_and_wait(argv: &[String]) -> Spawned {
    let Some((program, args)) = argv.split_first() else {
        return Spawned::Failed("nothing to run".into());
    };
    match std::process::Command::new(program).args(args).stdin(std::process::Stdio::null()).output() {
        Ok(out) => Spawned::Exited { code: out.status.code().unwrap_or(-1), stderr: String::from_utf8_lossy(&out.stderr).into_owned() },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Spawned::NotFound,
        Err(e) => Spawned::Failed(e.to_string()),
    }
}

pub mod words;

#[cfg(test)]
mod tests {
    use super::*;

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn words_split_at_spaces_and_group_in_quotes() {
        assert_eq!(split_words(r#"gedit "my file.txt" 'a b' c\ d"#).unwrap(), ["gedit", "my file.txt", "a b", "c d"]);
        assert_eq!(split_words("  ").unwrap(), Vec::<String>::new());
        assert!(split_words("gedit 'open").is_err());
    }

    #[test]
    fn linux_passes_each_word_as_its_own_argument_to_pkexec() {
        let argv = elevated_argv(System::Linux, "gedit \"/etc/my file\"; rm -rf ~ $(id)", &no_env).unwrap();
        assert_eq!(argv, ["pkexec", "gedit", "/etc/my file;", "rm", "-rf", "~", "$(id)"], "no shell: metacharacters stay plain text");
    }

    #[test]
    fn linux_keeps_the_window_of_a_graphical_program() {
        let env = |n: &str| (n == "DISPLAY").then(|| ":0".to_string());
        assert_eq!(elevated_argv(System::Linux, "gparted", &env).unwrap(), ["pkexec", "env", "DISPLAY=:0", "gparted"]);
    }

    #[test]
    fn linux_refuses_a_program_that_pkexec_or_env_would_read_as_an_option_or_assignment() {
        for bad in ["-i foo", "--version", "LD_PRELOAD=x gedit"] {
            assert!(elevated_argv(System::Linux, bad, &no_env).is_err(), "{bad}");
        }
    }

    #[test]
    fn macos_passes_a_fixed_script_and_one_quoted_command() {
        let argv = elevated_argv(System::MacOs, r#"open "it's here" $(id)"#, &no_env).unwrap();
        assert_eq!(&argv[..7], ["osascript", "-e", "on run argv", "-e", "do shell script (item 1 of argv) with administrator privileges", "-e", "end run"]);
        assert_eq!(argv.len(), 8);
        assert_eq!(argv[7], r#"'open' 'it'\''s here' '$(id)' >/dev/null 2>&1 &"#);
    }

    #[test]
    fn an_empty_command_is_refused_on_every_system() {
        for s in [System::Linux, System::MacOs] {
            assert_eq!(elevated_argv(s, "   ", &no_env), Err("Type the name of a program, folder or document.".into()));
        }
    }

    #[test]
    fn hostile_environment_values_stay_one_assignment_each() {
        let env = |n: &str| match n {
            "DISPLAY" => Some("-i\nX=1".to_string()),
            "XAUTHORITY" => Some("a=b".to_string()),
            _ => None,
        };
        assert_eq!(elevated_argv(System::Linux, "gedit", &env).unwrap(), ["pkexec", "env", "DISPLAY=-i\nX=1", "XAUTHORITY=a=b", "gedit"]);
    }

    #[test]
    fn later_words_may_start_with_a_dash_but_the_program_may_not() {
        assert_eq!(elevated_argv(System::Linux, "ls -- -l", &no_env).unwrap(), ["pkexec", "ls", "--", "-l"]);
        for bad in ["-", "--", "'-x'", "\\-x", "A=b"] {
            assert!(elevated_argv(System::Linux, bad, &no_env).is_err(), "{bad}");
        }
    }

    #[test]
    fn linux_refuses_an_empty_program_name() {
        for bad in ["''", "\"\" gedit", "'' ls"] {
            assert!(elevated_argv(System::Linux, bad, &no_env).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_word_with_a_nul_byte_is_an_error_on_every_system_and_never_a_launch() {
        for s in [System::Linux, System::MacOs] {
            assert!(elevated_argv(s, "echo a\0b", &no_env).is_err(), "{s:?}");
            assert!(run(s, "echo a\0b", &no_env, &|_| panic!("launched")).is_err(), "{s:?}");
        }
    }

    #[test]
    fn macos_quotes_a_newline_a_backslash_and_an_empty_word() {
        let a = elevated_argv(System::MacOs, "echo 'a\nb' c\\\\d ''", &no_env).unwrap();
        assert_eq!(a[7], "'echo' 'a\nb' 'c\\d' '' >/dev/null 2>&1 &");
    }

    #[test]
    fn a_macos_quote_cannot_be_closed_by_a_word() {
        let a = elevated_argv(System::MacOs, r#"x "'; rm -rf ~ #""#, &no_env).unwrap();
        assert_eq!(a[7], r#"'x' ''\''; rm -rf ~ #' >/dev/null 2>&1 &"#);
    }

    #[test]
    fn pkexec_exit_codes_are_worded() {
        let exit = |code| Spawned::Exited { code, stderr: String::new() };
        assert_eq!(interpret(System::Linux, exit(0)), Ok(()));
        assert_eq!(interpret(System::Linux, exit(3)), Ok(()), "the program's own exit code is not a refusal");
        assert_eq!(interpret(System::Linux, exit(126)), Err(PERMISSION_DISMISSED.into()));
        assert_eq!(interpret(System::Linux, exit(127)), Err(PERMISSION_REFUSED.into()));
        assert_eq!(interpret(System::Linux, Spawned::NotFound), Err(PKEXEC_MISSING.into()));
    }

    #[test]
    fn pkexec_refusals_are_told_apart_by_code_and_by_what_pkexec_said() {
        let no_agent = "Error executing command as another user: No authentication agent found.\n";
        assert_eq!(PkexecRefusal::of(126, ""), Some(PkexecRefusal::PromptClosed));
        assert_eq!(PkexecRefusal::of(127, no_agent), Some(PkexecRefusal::NoAgent));
        assert_eq!(PkexecRefusal::of(127, "Error executing command as another user: Not authorized\n"), Some(PkexecRefusal::NotGranted));
        assert_eq!(PkexecRefusal::of(1, no_agent), None, "the program's own exit code");
        assert_eq!(PkexecRefusal::NoAgent.words(), "no authentication agent could ask for the password");
    }

    #[test]
    fn macos_cancel_and_failure_are_worded() {
        let exit = |code, e: &str| Spawned::Exited { code, stderr: e.into() };
        assert_eq!(interpret(System::MacOs, exit(0, "")), Ok(()));
        assert_eq!(interpret(System::MacOs, exit(1, "execution error: User canceled. (-128)")), Err(PERMISSION_DISMISSED.into()));
        assert!(interpret(System::MacOs, exit(1, "bad")).unwrap_err().contains("refused"));
    }
}
