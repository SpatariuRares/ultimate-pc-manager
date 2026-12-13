//! The user's Login Items (macOS), a [`StartupSource`] of their own.
//!
//! They are read and changed through System Events with `osascript`, run by
//! the [`ProcessRunner`]; macOS asks once for the Automation permission to
//! control System Events, and a denied permission is worded, never an empty
//! list. A Login Item has no off switch: turning one off removes it and
//! turning it on adds it again. A removed item is remembered (name, path,
//! hidden) in a file of this app, so it stays listed, off, until it is added
//! again. Items only reachable through private APIs (the background items of
//! `SMAppService`) are not listed.

use std::path::PathBuf;
use std::sync::Arc;

use super::{StartupEntry, StartupSource};
use crate::platform::ProcessRunner;
use crate::i18n::{t as tr, tf};
use crate::services::sources::{run_text, Output};

pub const LOGIN_ITEMS: &str = "login-items";
const NO_OSASCRIPT: &str = "startup.errors.osascriptNotStarted";
/// Said when macOS refuses to let this app control System Events.
pub const AUTOMATION_DENIED: &str = "startup.errors.automationDenied";

/// The Login Items of the user, and the file remembering the removed ones.
pub struct LoginItems {
    pub runner: Arc<dyn ProcessRunner>,
    pub removed: PathBuf,
}

/// Every Login Item as a line: name, path and hidden, split by tabs.
const LIST_SCRIPT: &[&str] = &[
    "set out to \"\"",
    "tell application \"System Events\"",
    "repeat with i in every login item",
    "set out to out & (name of i) & tab & (path of i) & tab & (hidden of i) & linefeed",
    "end repeat",
    "end tell",
    "return out",
];

/// Removes the Login Item named `item 1 of argv`; says what it was, as a
/// listed line, so it can be added again.
const REMOVE_SCRIPT: &[&str] = &[
    "tell application \"System Events\"",
    "set i to login item (item 1 of argv)",
    "set out to (name of i) & tab & (path of i) & tab & (hidden of i)",
    "delete i",
    "end tell",
    "return out",
];

/// Adds a Login Item for the path `item 1 of argv`, hidden when `item 2` is "true".
const ADD_SCRIPT: &[&str] = &[
    "tell application \"System Events\"",
    "make login item at end with properties {path:(item 1 of argv), hidden:((item 2 of argv) is \"true\")}",
    "end tell",
];

/// One Login Item: what System Events reports, and what is remembered of a
/// removed one.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Item {
    name: String,
    path: String,
    hidden: bool,
}

impl Item {
    /// A "name<TAB>path<TAB>hidden" line.
    fn parse(line: &str) -> Option<Item> {
        let mut parts = line.split('\t');
        let (name, path, hidden) = (parts.next()?.trim(), parts.next()?.trim(), parts.next()?.trim());
        if name.is_empty() || path.is_empty() {
            return None;
        }
        Some(Item { name: name.into(), path: path.into(), hidden: hidden == "true" })
    }

    fn line(&self) -> String {
        format!("{}\t{}\t{}", self.name, self.path, self.hidden)
    }

    fn entry(&self, enabled: bool) -> StartupEntry {
        StartupEntry {
            name: self.name.clone(),
            command: self.path.clone(),
            location: "Login Item".into(),
            enabled,
            key: self.name.clone(),
            file: self.path.clone(),
            ..Default::default()
        }
    }
}

impl LoginItems {
    /// The removed items, as the file keeps them (none when it is missing).
    fn remembered(&self) -> Vec<Item> {
        std::fs::read_to_string(&self.removed).map(|t| t.lines().filter_map(Item::parse).collect()).unwrap_or_default()
    }

    fn remember(&self, items: &[Item]) -> Result<(), String> {
        if items.is_empty() && !self.removed.exists() {
            return Ok(());
        }
        if let Some(dir) = self.removed.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let text: String = items.iter().map(|i| i.line() + "\n").collect();
        std::fs::write(&self.removed, text).map_err(|e| tf("startup.errors.rememberRemoved", &[("error", &e)]))
    }

    /// Runs the AppleScript `lines` with `args` (passed as `argv`, never
    /// spliced into the script); its output, or why it failed in words.
    fn osascript(&self, lines: &[&str], args: &[&str]) -> Result<String, String> {
        let mut argv: Vec<&str> = vec!["-e", "on run argv"];
        for line in lines {
            argv.extend(["-e", line]);
        }
        argv.extend(["-e", "end run"]);
        argv.extend(args);
        match run_text(self.runner.as_ref(), "osascript", &argv) {
            Output::NotStarted => Err(tr(NO_OSASCRIPT).into()),
            Output::Exited(0, text) => Ok(text),
            Output::Exited(code, text) => Err(match crate::action_elevation::script_error(&text) {
                // errAEEventNotPermitted: the Automation permission is denied.
                Some((-1743, _)) => tr(AUTOMATION_DENIED).into(),
                Some((_, message)) if !message.is_empty() => message,
                _ => tf("startup.errors.programEnded", &[("program", &"osascript"), ("code", &code)]),
            }),
        }
    }
}

impl StartupSource for LoginItems {
    fn id(&self) -> &'static str {
        LOGIN_ITEMS
    }

    fn list(&self) -> Result<Vec<StartupEntry>, String> {
        let text = self.osascript(LIST_SCRIPT, &[])?;
        let present: Vec<Item> = text.lines().filter_map(Item::parse).collect();
        // A removed item added again elsewhere (System Settings) is on.
        let removed = self.remembered().into_iter().filter(|r| !present.iter().any(|p| p.path == r.path));
        let mut rows: Vec<StartupEntry> = present.iter().map(|i| i.entry(true)).chain(removed.map(|i| i.entry(false))).collect();
        rows.sort_by_key(|r| r.name.to_lowercase());
        Ok(rows)
    }

    /// Off removes the item (remembering it), on adds it again from its path.
    fn set_enabled(&self, entry: &StartupEntry, enable: bool) -> Result<(), String> {
        if entry.key.trim().is_empty() || entry.command.trim().is_empty() {
            return Err(tf("startup.errors.notALoginItem", &[("name", &entry.name)]));
        }
        let mut remembered = self.remembered();
        if enable {
            let hidden = remembered.iter().find(|r| r.path == entry.command).is_some_and(|r| r.hidden);
            self.osascript(ADD_SCRIPT, &[&entry.command, if hidden { "true" } else { "false" }])?;
            remembered.retain(|r| r.path != entry.command);
        } else {
            let said = self.osascript(REMOVE_SCRIPT, &[&entry.key])?;
            let item = Item::parse(said.trim()).unwrap_or(Item { name: entry.name.clone(), path: entry.command.clone(), hidden: false });
            remembered.retain(|r| r.path != item.path);
            remembered.push(item);
        }
        self.remember(&remembered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Launch, RecordingRunner, When};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("upcm-login-items-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("removed-login-items.tsv")
    }

    fn source(runner: &Arc<RecordingRunner>, removed: PathBuf) -> LoginItems {
        LoginItems { runner: runner.clone(), removed }
    }

    fn seen(rows: &[StartupEntry]) -> Vec<(&str, bool, &str, &str)> {
        rows.iter().map(|r| (r.name.as_str(), r.enabled, r.command.as_str(), r.location.as_str())).collect()
    }

    #[test]
    fn the_login_items_system_events_reports_are_listed_on() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 0, "Spotify\t/Applications/Spotify.app\tfalse\nNotes Helper\t/Users/me/Apps/Notes Helper.app\ttrue\n");
        let rows = source(&runner, scratch("list")).list().unwrap();
        assert_eq!(
            seen(&rows),
            [("Notes Helper", true, "/Users/me/Apps/Notes Helper.app", "Login Item"), ("Spotify", true, "/Applications/Spotify.app", "Login Item")]
        );
        assert_eq!(rows[1].key, "Spotify");
        assert_eq!(rows[1].file, "/Applications/Spotify.app", "Open file location reveals the app");
        let launches = runner.launches();
        let Launch::Run { program, args, .. } = &launches[0] else { panic!("{launches:?}") };
        assert_eq!(program, "osascript");
        let script = args.join("\n");
        assert!(script.contains("System Events") && script.contains("every login item"), "{script}");
    }

    #[test]
    fn a_denied_automation_permission_is_worded_not_an_empty_list() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 1, "54:62: execution error: Not authorized to send Apple events to System Events. (-1743)\n");
        assert_eq!(source(&runner, scratch("denied")).list().unwrap_err(), tr(AUTOMATION_DENIED));
        assert!(tr(AUTOMATION_DENIED).contains("Automation"), "names the permission that unlocks them");
    }

    #[test]
    fn another_script_failure_says_why_and_a_missing_osascript_is_told() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 1, "10:20: execution error: System Events got an error: Connection is invalid. (-609)\n");
        assert_eq!(source(&runner, scratch("fail")).list().unwrap_err(), "System Events got an error: Connection is invalid.");
        let runner = Arc::new(RecordingRunner::default());
        assert_eq!(source(&runner, scratch("missing")).list().unwrap_err(), tr(NO_OSASCRIPT));
    }

    fn asked(runner: &RecordingRunner) -> Vec<(String, Vec<String>)> {
        runner
            .launches()
            .into_iter()
            .map(|l| match l {
                // The script's lines, then what is passed as argv after "end run".
                Launch::Run { program, args, .. } => {
                    assert_eq!(program, "osascript");
                    let end = args.iter().position(|a| a == "end run").unwrap();
                    (args[..end].iter().filter(|a| *a != "-e").cloned().collect::<Vec<_>>().join("\n"), args[end + 1..].to_vec())
                }
                other => panic!("unexpected {other:?}"),
            })
            .collect()
    }

    fn helper() -> StartupEntry {
        StartupEntry {
            name: "Notes Helper".into(),
            key: "Notes Helper".into(),
            command: "/Users/me/Apps/Notes Helper.app".into(),
            source: LOGIN_ITEMS.into(),
            enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn a_removed_login_item_stays_listed_off_and_is_added_again_with_its_path_and_hidden_flag() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 0, "Notes Helper\t/Users/me/Apps/Notes Helper.app\ttrue");
        runner.prepare(When::Nth(1), 0, "Spotify\t/Applications/Spotify.app\tfalse\n");
        runner.prepare(When::Nth(2), 0, "login item Notes Helper\n");
        runner.prepare(When::Nth(3), 0, "Spotify\t/Applications/Spotify.app\tfalse\nNotes Helper\t/Users/me/Apps/Notes Helper.app\ttrue\n");
        let s = source(&runner, scratch("remove"));

        s.set_enabled(&helper(), false).unwrap();
        let rows = s.list().unwrap();
        assert_eq!(seen(&rows), [("Notes Helper", false, "/Users/me/Apps/Notes Helper.app", "Login Item"), ("Spotify", true, "/Applications/Spotify.app", "Login Item")]);

        s.set_enabled(&rows[0], true).unwrap();
        let rows = s.list().unwrap();
        assert_eq!(seen(&rows), [("Notes Helper", true, "/Users/me/Apps/Notes Helper.app", "Login Item"), ("Spotify", true, "/Applications/Spotify.app", "Login Item")], "listed once, on");

        let asked = asked(&runner);
        assert!(asked[0].0.contains("delete"), "{}", asked[0].0);
        assert_eq!(asked[0].1, ["Notes Helper"], "the name goes as an argument, never into the script");
        assert!(asked[2].0.contains("make login item"), "{}", asked[2].0);
        assert_eq!(asked[2].1, ["/Users/me/Apps/Notes Helper.app", "true"], "added again from its path, hidden as it was");
    }

    #[test]
    fn a_removal_that_fails_is_told_and_nothing_is_remembered() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 1, "1:2: execution error: Not authorized to send Apple events to System Events. (-1743)\n");
        runner.prepare(When::Nth(1), 0, "");
        let s = source(&runner, scratch("refused"));
        assert_eq!(s.set_enabled(&helper(), false).unwrap_err(), tr(AUTOMATION_DENIED));
        assert!(s.list().unwrap().is_empty());
    }

    #[test]
    fn an_entry_without_a_name_or_path_changes_nothing() {
        let runner = Arc::new(RecordingRunner::default());
        let s = source(&runner, scratch("empty"));
        let nameless = StartupEntry { source: LOGIN_ITEMS.into(), ..Default::default() };
        assert!(s.set_enabled(&nameless, false).is_err());
        assert!(s.set_enabled(&nameless, true).is_err());
        assert!(runner.launches().is_empty());
    }
}
