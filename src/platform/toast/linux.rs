//! Linux notifications: posted to the desktop's notification service
//! (`org.freedesktop.Notifications.Notify` on the session bus) by `gdbus`,
//! run through the process runner. Title and text are separate arguments,
//! each quoted as a GVariant string, never part of a shell line.

use crate::availability::SystemFacility;
use crate::platform::ProcessRunner;
use crate::services::sources::{run_text, Output};
use std::sync::Mutex;

/// The system facilities the notifications implement on Linux: they are
/// posted to the desktop's notification service.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::Notifications];

/// The app's name as the notification service shows it.
const APP_NAME: &str = "Ultimate PC Manager";

/// How long `gdbus` waits for the service's answer, in seconds: a service
/// that hangs costs one short-lived thread, never a pile of them.
const TIMEOUT_S: &str = "5";

/// Said when no program owns the notification service on the session bus
/// (its catalog key).
pub const NO_SERVICE: &str = "shell.errors.noNotificationService";

/// `s` as a GVariant text string: in single quotes, with backslashes,
/// quotes and control characters escaped. A GVariant string holds no NUL,
/// so one is left out. The leading quote also keeps a text that starts
/// with `-` from being read as an option.
fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        match c {
            '\0' => {}
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// The arguments of `gdbus` that post `title` and `body`: app name,
/// replaces-id 0, no icon, no actions, no hints, the default timeout.
fn args(title: &str, body: &str) -> Vec<String> {
    let call = ["call", "--session", "--timeout", TIMEOUT_S, "--dest", "org.freedesktop.Notifications", "--object-path", "/org/freedesktop/Notifications", "--method", "org.freedesktop.Notifications.Notify"];
    let mut args: Vec<String> = call.iter().map(|a| a.to_string()).collect();
    args.extend([quoted(APP_NAME), "uint32 0".into(), quoted(""), quoted(title), quoted(body), "@as []".into(), "@a{sv} {}".into(), "int32 -1".into()]);
    args
}

/// Posts the notification through `runner` and waits for `gdbus`.
fn post(runner: &dyn ProcessRunner, title: &str, body: &str) -> Result<(), String> {
    let args = args(title, body);
    match run_text(runner, "gdbus", &args.iter().map(String::as_str).collect::<Vec<_>>()) {
        Output::Exited(0, _) => Ok(()),
        Output::Exited(_, said) if said.contains("org.freedesktop.DBus.Error.ServiceUnknown") || said.contains("org.freedesktop.DBus.Error.NameHasNoOwner") => Err(crate::i18n::t(NO_SERVICE).into()),
        Output::Exited(code, said) => Err(crate::i18n::tf("shell.errors.notificationExit", &[("tool", &"gdbus"), ("code", &code), ("said", &said.trim())]).trim_end().to_string()),
        Output::NotStarted => Err(crate::i18n::tf("shell.errors.notificationNotStarted", &[("tool", &"gdbus")])),
    }
}

/// Why the last notification could not be shown; cleared by one that was.
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

/// Keeps the outcome of a post as the current problem.
fn remember(outcome: Result<(), String>) {
    *PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) = outcome.err();
}

/// Why the last notification could not be shown, if it could not.
pub fn problem() -> Option<String> {
    PROBLEM.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Shows a notification without waiting for it: a thread posts it through
/// the system's process runner and keeps the outcome ([`problem`]).
pub fn show(title: &str, body: &str) -> Result<(), String> {
    let (title, body) = (title.to_string(), body.to_string());
    let started = std::thread::Builder::new()
        .name("toast".into())
        .spawn(move || remember(post(&crate::platform::SystemRunner, &title, &body)))
        .map(|_| ())
        .map_err(|e| crate::i18n::tf("shell.errors.notificationThread", &[("error", &e)]));
    if started.is_err() {
        remember(started.clone());
    }
    started
}

/// Nothing to remove: the notification service keeps the notifications.
pub fn shutdown() {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Launch, RecordingRunner, When};

    #[test]
    fn a_notification_runs_gdbus_through_the_runner_with_the_title_and_text_as_their_own_arguments() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Arg("org.freedesktop.Notifications.Notify".into()), 0, "(uint32 4,)\n");
        assert_eq!(post(&runner, "Alert: Package (CPU)", "Above 90 °C for 10 s (now 92 °C)."), Ok(()));
        let launches = runner.launches();
        let [Launch::Run { program, args, .. }] = launches.as_slice() else { panic!("{launches:?}") };
        assert_eq!(program, "gdbus");
        assert_eq!(
            args,
            &[
                "call",
                "--session",
                "--timeout",
                "5",
                "--dest",
                "org.freedesktop.Notifications",
                "--object-path",
                "/org/freedesktop/Notifications",
                "--method",
                "org.freedesktop.Notifications.Notify",
                "'Ultimate PC Manager'",
                "uint32 0",
                "''",
                "'Alert: Package (CPU)'",
                "'Above 90 °C for 10 s (now 92 °C).'",
                "@as []",
                "@a{sv} {}",
                "int32 -1",
            ]
        );
    }

    #[test]
    fn quotes_apostrophes_newlines_and_non_ascii_survive_the_quoting() {
        assert_eq!(quoted(r#"CPU "Package" l'été 😀"#), r#"'CPU "Package" l\'été 😀'"#);
        assert_eq!(quoted("one\ntwo\tthree\\four"), r"'one\ntwo\tthree\\four'");
        assert_eq!(quoted("bell\u{7}nul\0"), r"'bell\u0007nul'", "a control character is escaped, a NUL left out");
        assert_eq!(quoted(""), "''");
    }

    #[test]
    fn a_text_that_starts_with_a_dash_is_never_an_option() {
        let args = args("--system", "-1");
        assert!(args.iter().skip(10).all(|a| !a.starts_with('-')), "{args:?}");
        assert_eq!(args[13], "'--system'");
        assert_eq!(args[14], "'-1'");
    }

    #[test]
    fn a_desktop_without_a_notification_service_is_said_plainly() {
        for said in [
            "Error: GDBus.Error:org.freedesktop.DBus.Error.ServiceUnknown: The name is not activatable\n",
            "Error: GDBus.Error:org.freedesktop.DBus.Error.NameHasNoOwner: Could not get owner of name 'org.freedesktop.Notifications': no such name\n",
        ] {
            let runner = RecordingRunner::default();
            runner.prepare(When::Arg("org.freedesktop.Notifications.Notify".into()), 1, said);
            assert_eq!(post(&runner, "t", "b"), Err(crate::i18n::t(NO_SERVICE).to_string()), "{said}");
        }
    }

    #[test]
    fn another_failure_says_the_exit_code_and_what_gdbus_said() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Arg("org.freedesktop.Notifications.Notify".into()), 1, "Error connecting: Could not connect: No such file or directory\n");
        assert_eq!(post(&runner, "t", "b"), Err("Could not show the notification (gdbus exit code 1). Error connecting: Could not connect: No such file or directory".to_string()));
        assert_eq!(post(&RecordingRunner::default(), "t", "b"), Err("Could not show the notification: gdbus did not start.".to_string()));
    }

    #[test]
    fn the_last_outcome_is_the_problem_until_a_notification_shows() {
        remember(Err(NO_SERVICE.into()));
        assert_eq!(problem().as_deref(), Some(NO_SERVICE));
        remember(Ok(()));
        assert_eq!(problem(), None);
    }
}
