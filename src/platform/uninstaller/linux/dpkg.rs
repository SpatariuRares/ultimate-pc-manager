//! dpkg's packages (Debian, Ubuntu, Mint…) are removed and updated with
//! apt, which resolves their dependencies.

use std::sync::atomic::AtomicBool;

use super::{refuse_dependents, PackageWork};
use crate::addons::package_manager::readiness::run_reading_untranslated;
use crate::platform::{AddonContext, Ran};

/// apt's command for `work`, before the package ids.
pub(super) fn command(work: PackageWork) -> Vec<&'static str> {
    match work {
        PackageWork::Remove => vec!["apt-get", "remove", "--yes"],
        // Only the packages asked for, from the package lists already
        // downloaded.
        PackageWork::Update => vec!["apt-get", "install", "--only-upgrade", "--yes"],
    }
}

/// Asks apt, without root, what removing `ids` would remove: apt removes
/// the packages that need them too, so the removal is refused when any
/// other package would go. `name` names the packages in the messages.
pub(super) fn check_removal(ctx: &AddonContext, ids: &[String], name: &str, stop: &AtomicBool) -> Result<(), String> {
    let mut args = vec!["--simulate", "remove", "--"];
    args.extend(ids.iter().map(String::as_str));
    let (ran, said) = run_reading_untranslated(ctx, "apt-get", &args, stop);
    match ran {
        Ran::Exited(0) => {}
        Ran::Exited(code) => return Err(refusal(name, ("uninstalled", "uninstall"), code, &said)),
        Ran::NotStarted(why) => return Err(format!("{name} was not uninstalled: apt-get did not start ({why}).")),
        Ran::Stopped => return Err(format!("Stopped uninstalling {name}.")),
    }
    // "Remv gimp [2.10.34-1+deb12u2] [libgtk-3-0:amd64 ]"
    let removed = said.lines().filter_map(|l| l.trim().strip_prefix("Remv ").and_then(|r| r.split_whitespace().next()).map(str::to_string));
    refuse_dependents(ids, name, removed, |p| p.split(':').next().unwrap_or_default().to_string())
}

/// Why apt refused, in plain words: its last error line, else its last line.
pub(super) fn refusal(name: &str, (done, verb): (&str, &str), code: i32, said: &str) -> String {
    let lines: Vec<&str> = said.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let why = lines.iter().rev().find_map(|l| l.strip_prefix("E: ")).or_else(|| lines.last().copied());
    match why {
        Some(why) => format!("apt did not {verb} {name}: {}.", why.trim().trim_end_matches('.')),
        None => format!("{name} was not {done}: apt stopped with exit code {code}."),
    }
}
