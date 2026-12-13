//! Startup entries on macOS: the user's Login Items (see
//! [`super::login_items`]), the user's LaunchAgents, the Mac-wide
//! LaunchAgents and the LaunchDaemons (see [`super::launch_jobs`]), each a
//! source of its own, listed together.

/// The system facilities the startup entries implement on macOS: the Login
/// Items and the LaunchAgents and LaunchDaemons that run at load or are kept
/// alive.
pub const FACILITIES: &[crate::availability::SystemFacility] = &[crate::availability::SystemFacility::StartupEntries];

use std::sync::Arc;

use super::launch_jobs::{Kind, LaunchJobs, AGENTS, DAEMONS, USER_AGENTS};
use super::login_items::{LoginItems, LOGIN_ITEMS};
use super::{list_all, set_enabled_in, StartupEntry, StartupSource};
use crate::fs_root::FsRoot;
use crate::platform::SystemRunner;

/// The file of this app's data folder remembering the Login Items removed here.
const REMOVED_LOGIN_ITEMS: &str = "removed-login-items.tsv";

/// The sources of this Mac, in the order their entries are shown.
fn sources() -> Vec<Box<dyn StartupSource>> {
    let home = std::env::var("HOME").unwrap_or_default();
    // SAFETY: getuid cannot fail and touches no memory.
    let uid = unsafe { libc::getuid() };
    let removed = crate::settings::app_dir().map(|d| d.join(REMOVED_LOGIN_ITEMS)).unwrap_or_default();
    let login_items = Box::new(LoginItems { runner: Arc::new(SystemRunner), removed }) as Box<dyn StartupSource>;
    let jobs = [Kind::UserAgents, Kind::Agents, Kind::Daemons]
        .into_iter()
        .map(|kind| Box::new(LaunchJobs { kind, root: FsRoot::system(), home: home.clone(), uid, runner: Arc::new(SystemRunner) }) as Box<dyn StartupSource>);
    std::iter::once(login_items).chain(jobs).collect()
}

/// Where the list comes from, as the page's band says it.
pub fn sources_note() -> &'static str {
    crate::i18n::t("startup.sources.macos")
}

/// The entries of every source that can be read, and a notice ("source:
/// why") for each one that cannot (it lists nothing; the others still show).
pub fn list_startup_noticed() -> (Vec<StartupEntry>, Vec<String>) {
    noticed(&sources())
}

/// What a source is called in a notice.
fn label(id: &str) -> &str {
    match id {
        LOGIN_ITEMS => crate::i18n::t("startup.notice.loginItems"),
        USER_AGENTS => crate::i18n::t("startup.notice.yourLaunchAgents"),
        AGENTS => crate::i18n::t("startup.notice.macLaunchAgents"),
        DAEMONS => crate::i18n::t("startup.notice.launchDaemons"),
        other => other,
    }
}

fn noticed(sources: &[Box<dyn StartupSource>]) -> (Vec<StartupEntry>, Vec<String>) {
    let (entries, failures) = list_all(sources);
    (entries, failures.into_iter().map(|(id, why)| format!("{}: {why}", label(id))).collect())
}

/// Turns an entry on or off through the source that read it.
pub fn set_startup_enabled(entry: &StartupEntry, enable: bool) -> Result<(), String> {
    set_enabled_in(&sources(), entry, enable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{RecordingRunner, When};
    use crate::startup_entries::login_items::AUTOMATION_DENIED;

    #[test]
    fn a_source_that_cannot_be_read_is_told_while_the_others_still_list() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 113, "Could not find domain for port identifier: gui/501\n");
        runner.prepare(When::Nth(1), 0, "\n\tdisabled services = {\n\t}\n");
        let root = FsRoot::at(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/macos/startup"));
        let source = |kind| Box::new(LaunchJobs { kind, root: root.clone(), home: "/Users/me".into(), uid: 501, runner: runner.clone() }) as Box<dyn StartupSource>;
        let (entries, notices) = noticed(&[source(Kind::UserAgents), source(Kind::Daemons)]);
        let seen: Vec<_> = entries.iter().map(|e| (e.source.as_str(), e.name.as_str(), e.location.as_str())).collect();
        assert_eq!(seen, [(DAEMONS, "com.vendor.daemon", "LaunchDaemon")]);
        assert_eq!(notices, ["your LaunchAgents: Could not find domain for port identifier: gui/501"]);
    }

    #[test]
    fn login_items_without_automation_permission_say_which_permission_while_launchd_entries_still_list() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 1, "54:62: execution error: Not authorized to send Apple events to System Events. (-1743)\n");
        runner.prepare(When::Nth(1), 0, "\n\tdisabled services = {\n\t}\n");
        runner.prepare(When::Nth(2), 0, "Spotify\t/Applications/Spotify.app\tfalse\n");
        runner.prepare(When::Nth(3), 113, "Could not find domain for port identifier: gui/501\n");
        let root = FsRoot::at(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/macos/startup"));
        let removed = std::env::temp_dir().join(format!("upcm-macos-sources-{}/removed-login-items.tsv", std::process::id()));
        let sources = || -> Vec<Box<dyn StartupSource>> {
            vec![
                Box::new(LoginItems { runner: runner.clone(), removed: removed.clone() }),
                Box::new(LaunchJobs { kind: Kind::Daemons, root: root.clone(), home: "/Users/me".into(), uid: 501, runner: runner.clone() }),
            ]
        };
        let (entries, notices) = noticed(&sources());
        let seen: Vec<_> = entries.iter().map(|e| (e.source.as_str(), e.name.as_str(), e.location.as_str())).collect();
        assert_eq!(seen, [(DAEMONS, "com.vendor.daemon", "LaunchDaemon")]);
        assert_eq!(notices, [format!("Login Items: {}", crate::i18n::t(AUTOMATION_DENIED))]);
        assert!(notices[0].contains("Automation"));

        let (entries, notices) = noticed(&sources());
        let seen: Vec<_> = entries.iter().map(|e| (e.source.as_str(), e.name.as_str(), e.location.as_str())).collect();
        assert_eq!(seen, [(LOGIN_ITEMS, "Spotify", "Login Item")], "and the other way round");
        assert_eq!(notices, ["LaunchDaemons: Could not find domain for port identifier: gui/501"]);
    }

    #[test]
    fn the_band_names_login_items_among_the_sources() {
        assert!(sources_note().contains("Login Items"));
    }
}
