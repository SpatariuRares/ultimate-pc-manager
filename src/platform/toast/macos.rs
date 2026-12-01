//! macOS notifications: shown in Notification Center by `osascript`'s
//! `display notification` (an app without a bundle cannot post its own).

/// The program and arguments that show `title` and `body`: they are the
/// script's arguments, never part of its text.
fn launch(title: &str, body: &str) -> Vec<String> {
    let script = ["on run argv", "display notification (item 2 of argv) with title (item 1 of argv)", "end run"];
    let mut argv = vec!["osascript".to_string()];
    argv.extend(script.iter().flat_map(|line| ["-e".to_string(), line.to_string()]));
    argv.extend([title.to_string(), body.to_string()]);
    argv
}

/// Shows a notification without waiting for it (a thread reaps `osascript`
/// once it ends).
pub fn show(title: &str, body: &str) -> Result<(), String> {
    let argv = launch(title, body);
    let mut child = std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not show the notification: {e}"))?;
    std::thread::Builder::new()
        .name("toast".into())
        .spawn(move || {
            let _ = child.wait();
        })
        .map(|_| ())
        .map_err(|e| format!("Could not start the notification thread: {e}"))
}

/// Nothing to remove: Notification Center keeps the notifications.
pub fn shutdown() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_and_the_text_are_the_scripts_arguments_never_its_text() {
        assert_eq!(
            launch("CPU \"Package\"", "above 90 °C; do shell script"),
            [
                "osascript",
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
}
