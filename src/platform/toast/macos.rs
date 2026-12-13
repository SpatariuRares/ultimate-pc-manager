//! macOS notifications: shown in Notification Center by `osascript`'s
//! `display notification` (an app without a bundle cannot post its own),
//! run through the process runner.

use crate::platform::ProcessRunner;
use crate::services::sources::{run_text, Output};
use crate::availability::SystemFacility;

/// The system facilities the notifications implement on macOS: they are
/// posted to Notification Center.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::Notifications];

/// The arguments of `osascript` that show `title` and `body`: they are the
/// script's arguments, never part of its text.
fn args(title: &str, body: &str) -> Vec<String> {
    let script = ["on run argv", "display notification (item 2 of argv) with title (item 1 of argv)", "end run"];
    let mut args: Vec<String> = script.iter().flat_map(|line| ["-e".to_string(), line.to_string()]).collect();
    args.extend([title.to_string(), body.to_string()]);
    args
}

/// Posts the notification through `runner` and waits for `osascript`.
fn post(runner: &dyn ProcessRunner, title: &str, body: &str) -> Result<(), String> {
    let args = args(title, body);
    match run_text(runner, "osascript", &args.iter().map(String::as_str).collect::<Vec<_>>()) {
        Output::Exited(0, _) => Ok(()),
        Output::Exited(code, said) => Err(crate::i18n::tf("shell.errors.notificationExit", &[("tool", &"osascript"), ("code", &code), ("said", &said.trim())]).trim_end().to_string()),
        Output::NotStarted => Err(crate::i18n::tf("shell.errors.notificationNotStarted", &[("tool", &"osascript")])),
    }
}

/// Shows a notification without waiting for it: a thread posts it through
/// the system's process runner.
pub fn show(title: &str, body: &str) -> Result<(), String> {
    let (title, body) = (title.to_string(), body.to_string());
    std::thread::Builder::new()
        .name("toast".into())
        .spawn(move || {
            let _ = post(&crate::platform::SystemRunner, &title, &body);
        })
        .map(|_| ())
        .map_err(|e| crate::i18n::tf("shell.errors.notificationThread", &[("error", &e)]))
}

/// Nothing to remove: Notification Center keeps the notifications.
pub fn shutdown() {}

/// Not known after the post: `osascript`'s outcome is not kept.
pub fn problem() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Launch, RecordingRunner, When};

    #[test]
    fn a_notification_runs_osascript_through_the_runner_with_the_title_and_text_as_arguments() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Arg("end run".into()), 0, "");
        assert_eq!(post(&runner, "CPU \"Package\"", "above 90 °C; do shell script"), Ok(()));
        let launches = runner.launches();
        let [Launch::Run { program, args, .. }] = launches.as_slice() else { panic!("{launches:?}") };
        assert_eq!(program, "osascript");
        assert_eq!(
            args,
            &[
                "-e",
                "on run argv",
                "-e",
                "display notification (item 2 of argv) with title (item 1 of argv)",
                "-e",
                "end run",
                "CPU \"Package\"",
                "above 90 °C; do shell script",
            ]
        );
    }

    #[test]
    fn a_notification_osascript_refuses_says_why() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Arg("end run".into()), 1, "execution error: Not authorised (-1743)\n");
        assert_eq!(post(&runner, "t", "b"), Err("Could not show the notification (osascript exit code 1). execution error: Not authorised (-1743)".to_string()));
        assert_eq!(post(&RecordingRunner::default(), "t", "b"), Err("Could not show the notification: osascript did not start.".to_string()));
    }
}
