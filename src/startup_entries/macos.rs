//! Startup entries on macOS: the user's LaunchAgents, the Mac-wide
//! LaunchAgents and the LaunchDaemons (see [`super::launch_jobs`]), each a
//! source of its own, listed together.

use std::sync::Arc;

use super::launch_jobs::{Kind, LaunchJobs, AGENTS, DAEMONS, USER_AGENTS};
use super::{list_all, set_enabled_in, StartupEntry, StartupSource};
use crate::fs_root::FsRoot;
use crate::platform::SystemRunner;

/// The sources of this Mac, in the order their entries are shown.
fn sources() -> Vec<Box<dyn StartupSource>> {
    let home = std::env::var("HOME").unwrap_or_default();
    // SAFETY: getuid cannot fail and touches no memory.
    let uid = unsafe { libc::getuid() };
    [Kind::UserAgents, Kind::Agents, Kind::Daemons]
        .into_iter()
        .map(|kind| Box::new(LaunchJobs { kind, root: FsRoot::system(), home: home.clone(), uid, runner: Arc::new(SystemRunner) }) as Box<dyn StartupSource>)
        .collect()
}

/// Where the list comes from, as the page's band says it.
pub fn sources_note() -> &'static str {
    "From your LaunchAgents and the Mac-wide LaunchAgents and LaunchDaemons"
}

/// The entries of every source that can be read, and a notice ("source:
/// why") for each one that cannot (it lists nothing; the others still show).
pub fn list_startup_noticed() -> (Vec<StartupEntry>, Vec<String>) {
    noticed(&sources())
}

/// What a source is called in a notice.
fn label(id: &str) -> &str {
    match id {
        USER_AGENTS => "your LaunchAgents",
        AGENTS => "Mac-wide LaunchAgents",
        DAEMONS => "LaunchDaemons",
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
}
