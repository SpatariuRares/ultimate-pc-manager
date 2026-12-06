//! The rpm database's packages are removed and updated by its installed
//! front end: dnf when present (Fedora, RHEL), zypper otherwise (openSUSE).

use std::sync::atomic::AtomicBool;

use super::super::PackageWork;
use crate::platform::{AddonContext, Ran};

/// The front end's command for `work`, before the package ids: dnf's when
/// it starts, else zypper's.
pub(super) fn command(ctx: &AddonContext, work: PackageWork, stop: &AtomicBool) -> Vec<&'static str> {
    let output = super::output_file();
    let dnf = matches!(ctx.run("dnf", &["--version"], &output, stop, &mut |_| {}), Ran::Exited(0));
    let _ = std::fs::remove_file(&output);
    match (dnf, work) {
        (true, PackageWork::Remove) => vec!["dnf", "remove", "-y"],
        (true, PackageWork::Update) => vec!["dnf", "upgrade", "-y"],
        (false, PackageWork::Remove) => vec!["zypper", "--non-interactive", "remove"],
        (false, PackageWork::Update) => vec!["zypper", "--non-interactive", "update"],
    }
}

/// Why the front end refused, in plain words, where it says something
/// clearer than its last line: dnf's "removing the following protected
/// packages: systemd".
pub(super) fn refusal(front_end: &str, name: &str, done: &str, said: &str) -> Option<String> {
    if front_end != "dnf" {
        return None;
    }
    let (_, protected) = said.lines().find_map(|l| l.split_once("the following protected packages:"))?;
    Some(format!("{name} was not {done}: the system protects {}.", protected.trim()))
}
