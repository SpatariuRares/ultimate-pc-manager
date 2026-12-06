//! Linux: no uninstall registry of programs; the packages of the system's
//! own sources are removed and updated with each source's own command.

use std::sync::atomic::AtomicBool;

use super::{PackageSource, PackageWork};
use crate::addons::package_manager::readiness::run_reading;
use crate::platform::winget::join_names;
use crate::platform::{AddonContext, Ran};

mod dpkg;
mod rpm;

/// Linux has no uninstall registry entries: nothing lists one, so "still
/// listed" is never asked.
pub fn still_listed(_: &str) -> bool {
    true
}

/// Linux has no uninstall registry: no entry is there.
pub fn entry(_: &str) -> Option<(String, bool)> {
    None
}

/// There are no Store packages on this system.
pub fn remove_package(_: &AddonContext, _: &str) -> Result<serde_json::Value, String> {
    Err(crate::availability::not_read_on_this_system())
}

/// Splits the arguments of a command line at whitespace: no uninstall
/// registry here, and Windows' quoting rules do not apply.
/// Only for uninstall entries, which this system does not have.
pub fn split_arguments(params: &str) -> Vec<String> {
    params.split_whitespace().map(str::to_string).collect()
}

/// What the messages say of `work`: (done, doing, verb).
fn words(work: PackageWork) -> (&'static str, &'static str, &'static str) {
    match work {
        PackageWork::Remove => ("uninstalled", "uninstalling", "uninstall"),
        PackageWork::Update => ("updated", "updating", "update"),
    }
}

/// Runs the source's own command on its packages `ids` through the
/// context's process runner, behind `pkexec` unless they are the user's
/// own; a set `stop` ends it. `name` names the packages in the messages.
pub fn run_package(ctx: &AddonContext, work: PackageWork, source: PackageSource, ids: &[String], user_scope: bool, name: &str, stop: &AtomicBool) -> Result<(), String> {
    let (done, doing, verb) = words(work);
    let front_end = FrontEnd::of(ctx, source, stop);
    let Some(mut command) = front_end.command(work, user_scope) else {
        return Err(format!("{name} was not {done}: its source is not supported yet."));
    };
    // An id must never be read as an option of the command run as root:
    // "--" ends the options where the front end takes it, and an id that
    // starts with a dash is refused where it does not.
    let ends_options = front_end.ends_options();
    if let Some(id) = ids.iter().find(|id| !ends_options && id.starts_with('-')) {
        return Err(format!("{name} was not {done}: {} can't take the package name \"{id}\".", front_end.program()));
    }
    if work == PackageWork::Remove {
        front_end.check_removal(ctx, ids, name, stop)?;
    }
    if ends_options {
        command.push("--".into());
    }
    command.extend(ids.iter().cloned());
    if !user_scope {
        command.insert(0, "pkexec".into());
    }
    let args: Vec<&str> = command[1..].iter().map(String::as_str).collect();
    let (ran, said) = run_reading(ctx, &command[0], &args, stop);
    match ran {
        Ran::Exited(0) => Ok(()),
        // pkexec's own codes: the prompt was dismissed, or permission was
        // not granted.
        Ran::Exited(126) if !user_scope => Err(format!("{name} was not {done}: the password prompt was closed.")),
        Ran::Exited(127) if !user_scope => Err(format!("{name} was not {done}: permission was not granted.")),
        Ran::Exited(code) => Err(front_end.refusal(name, (done, verb), code, &said)),
        Ran::NotStarted(why) => Err(format!("{name} was not {done}: {} did not start ({why}).", command[0])),
        Ran::Stopped => Err(format!("Stopped {doing} {name}.")),
    }
}

/// The program that removes and updates a source's packages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrontEnd {
    Pacman,
    Apt,
    Rpm(rpm::FrontEnd),
    Flatpak,
    Snap,
    /// Disk Space's trash command, for a hand-installed desktop entry.
    Trash,
}

impl FrontEnd {
    /// The front end of `source` on this PC.
    fn of(ctx: &AddonContext, source: PackageSource, stop: &AtomicBool) -> Self {
        match source {
            PackageSource::Pacman => FrontEnd::Pacman,
            PackageSource::Dpkg => FrontEnd::Apt,
            PackageSource::Rpm => FrontEnd::Rpm(rpm::FrontEnd::of(ctx, stop)),
            PackageSource::Flatpak => FrontEnd::Flatpak,
            PackageSource::Snap => FrontEnd::Snap,
            PackageSource::DesktopEntry => FrontEnd::Trash,
        }
    }

    /// Its command for `work` on packages of the user's own installation or
    /// of the system's, before the package ids.
    fn command(self, work: PackageWork, user_scope: bool) -> Option<Vec<String>> {
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect();
        let scope = if user_scope { "--user" } else { "--system" };
        Some(match (self, work) {
            (FrontEnd::Rpm(front_end), work) => words(&front_end.command(work)),
            (FrontEnd::Pacman, PackageWork::Remove) => words(&["pacman", "-R", "--noconfirm"]),
            // Arch does not support partial upgrades: the databases are synced
            // and the whole system is upgraded together with the packages asked for.
            (FrontEnd::Pacman, PackageWork::Update) => words(&["pacman", "-Syu", "--needed", "--noconfirm"]),
            (FrontEnd::Apt, work) => words(&dpkg::command(work)),
            (FrontEnd::Flatpak, PackageWork::Remove) => words(&["flatpak", "uninstall", scope, "--noninteractive"]),
            (FrontEnd::Flatpak, PackageWork::Update) => words(&["flatpak", "update", scope, "--noninteractive"]),
            // A hand-installed desktop entry's ids are its files: they go to the
            // trash with the command Disk Space uses on Linux, which takes several.
            (FrontEnd::Trash, PackageWork::Remove) => words(&["gio", "trash"]),
            (FrontEnd::Trash, PackageWork::Update) => return None,
            // snapd authorises a non-root caller through polkit itself, but the
            // `snap` command lets polkit ask for a password only when its input
            // is a terminal (it sends snapd X-Allow-Interaction only then, and
            // snapd's API defaults it to false). The runner starts it without
            // one, so snapd would refuse with "access denied (try with sudo)":
            // pkexec asks instead, as for the other system-wide sources.
            (FrontEnd::Snap, PackageWork::Remove) => words(&["snap", "remove"]),
            (FrontEnd::Snap, PackageWork::Update) => words(&["snap", "refresh"]),
        })
    }

    /// Whether it takes "--" as the end of its options. pacman, apt-get,
    /// dnf (4 and 5), flatpak, snap and gio do; zypper is not relied on to.
    fn ends_options(self) -> bool {
        self != FrontEnd::Rpm(rpm::FrontEnd::Zypper)
    }

    /// Before removing `ids`: asks the front end, without root, what else
    /// the removal would take, where it would take more than asked for.
    fn check_removal(self, ctx: &AddonContext, ids: &[String], name: &str, stop: &AtomicBool) -> Result<(), String> {
        match self {
            FrontEnd::Apt => dpkg::check_removal(ctx, ids, name, stop),
            FrontEnd::Rpm(_) => rpm::check_removal(ctx, ids, name, stop),
            _ => Ok(()),
        }
    }

    /// Why it refused, in plain words: the packages that need the one being
    /// removed, else its last line.
    fn refusal(self, name: &str, (done, verb): (&str, &str), code: i32, said: &str) -> String {
        match self {
            FrontEnd::Apt => return dpkg::refusal(name, (done, verb), code, said),
            FrontEnd::Rpm(front_end) => {
                if let Some(why) = front_end.refusal(name, done, said) {
                    return why;
                }
            }
            FrontEnd::Pacman => {
                if let Some(why) = pacman_refusal(name, done, said) {
                    return why;
                }
            }
            FrontEnd::Flatpak | FrontEnd::Snap | FrontEnd::Trash => {}
        }
        let program = self.program();
        match said.lines().map(str::trim).rev().find(|l| !l.is_empty()) {
            Some(last) => format!("{program} did not {verb} {name}: {}.", last.trim_start_matches("error:").trim_start_matches("Error:").trim().trim_end_matches('.')),
            None => format!("{program} did not {verb} {name} (exit code {code})."),
        }
    }

    /// Its program's name, as the messages say it.
    fn program(self) -> &'static str {
        match self {
            FrontEnd::Pacman => "pacman",
            FrontEnd::Apt => "apt-get",
            FrontEnd::Rpm(front_end) => front_end.program(),
            FrontEnd::Flatpak => "flatpak",
            FrontEnd::Snap => "snap",
            FrontEnd::Trash => "gio",
        }
    }
}

/// pacman's refusal to remove a package others need: ":: removing gtk3
/// breaks dependency 'gtk3' required by gimp".
fn pacman_refusal(name: &str, done: &str, said: &str) -> Option<String> {
    let mut removed: Vec<&str> = Vec::new();
    let mut by: Vec<String> = Vec::new();
    for line in said.lines() {
        let Some(rest) = line.trim().strip_prefix(":: removing ") else { continue };
        let Some((package, rest)) = rest.split_once(" breaks dependency ") else { continue };
        let Some((_, needer)) = rest.split_once(" required by ") else { continue };
        if !removed.contains(&package.trim()) {
            removed.push(package.trim());
        }
        by.push(needer.trim().to_string());
    }
    if by.is_empty() {
        return None;
    }
    let needs = if by.len() == 1 { "needs" } else { "need" };
    Some(format!("{name} was not {done}: {} {needs} {}.", join_names(&by), removed.join(", ")))
}

/// The packages a front end's dry run would remove besides `ids`, refused
/// in plain words when there are any. `removed` names the packages the dry
/// run lists; `bare` reduces a name to the one `ids` use.
fn refuse_dependents(ids: &[String], name: &str, removed: impl Iterator<Item = String>, bare: impl Fn(&str) -> String) -> Result<(), String> {
    let asked: Vec<String> = ids.iter().map(|i| bare(i)).collect();
    let mut others: Vec<String> = Vec::new();
    for package in removed {
        let package = bare(&package);
        if !asked.contains(&package) && !others.contains(&package) {
            others.push(package);
        }
    }
    if others.is_empty() {
        return Ok(());
    }
    let needs = if others.len() == 1 { "needs" } else { "need" };
    let (was, it) = if ids.len() == 1 { ("was", "it") } else { ("were", "them") };
    Err(format!("{name} {was} not uninstalled: {} {needs} {it}.", join_names(&others)))
}
