//! Linux: no uninstall registry of programs; the packages of the system's
//! own sources are removed and updated with each source's own command.

use std::sync::atomic::AtomicBool;

use super::PackageWork;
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

/// Runs the source's own command on its packages `ids` through the
/// context's process runner, behind `pkexec` unless they are the user's
/// own; a set `stop` ends it. `name` names the packages in the messages.
pub fn run_package(ctx: &AddonContext, work: PackageWork, catalog: &str, ids: &[String], user_scope: bool, name: &str, stop: &AtomicBool) -> Result<(), String> {
    let (done, doing, verb) = match work {
        PackageWork::Remove => ("uninstalled", "uninstalling", "uninstall"),
        PackageWork::Update => ("updated", "updating", "update"),
    };
    let Some(mut command) = command(ctx, work, catalog, user_scope, stop) else {
        return Err(format!("{name} was not {done}: its source is not supported yet."));
    };
    if catalog == "dpkg" && work == PackageWork::Remove {
        dpkg::check_removal(ctx, ids, name, stop)?;
    }
    let front_end = command[0].clone();
    command.extend(ids.iter().cloned());
    if !user_scope {
        command.insert(0, "pkexec".into());
    }
    let output = output_file();
    let args: Vec<&str> = command[1..].iter().map(String::as_str).collect();
    let ran = ctx.run(&command[0], &args, &output, stop, &mut |_| {});
    let said = std::fs::read(&output).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let _ = std::fs::remove_file(&output);
    match ran {
        Ran::Exited(0) => Ok(()),
        // pkexec's own codes: the prompt was dismissed, or permission was
        // not granted.
        Ran::Exited(126) if !user_scope => Err(format!("{name} was not {done}: the password prompt was closed.")),
        Ran::Exited(127) if !user_scope => Err(format!("{name} was not {done}: permission was not granted.")),
        Ran::Exited(code) => Err(refusal(&front_end, name, (done, verb), code, &said)),
        Ran::NotStarted(why) => Err(format!("{name} was not {done}: {} did not start ({why}).", command[0])),
        Ran::Stopped => Err(format!("Stopped {doing} {name}.")),
    }
}

/// The source's own command for `work` on packages of the user's own
/// installation or of the system's, before the package ids.
fn command(ctx: &AddonContext, work: PackageWork, catalog: &str, user_scope: bool, stop: &AtomicBool) -> Option<Vec<String>> {
    let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect();
    let scope = if user_scope { "--user" } else { "--system" };
    Some(match (catalog, work) {
        ("rpm", work) => words(&rpm::command(ctx, work, stop)),
        ("pacman", PackageWork::Remove) => words(&["pacman", "-R", "--noconfirm"]),
        // Arch does not support partial upgrades: the databases are synced
        // and the whole system is upgraded together with the packages asked for.
        ("pacman", PackageWork::Update) => words(&["pacman", "-Syu", "--needed", "--noconfirm"]),
        ("dpkg", work) => words(&dpkg::command(work)),
        ("flatpak", PackageWork::Remove) => words(&["flatpak", "uninstall", scope, "--noninteractive"]),
        ("flatpak", PackageWork::Update) => words(&["flatpak", "update", scope, "--noninteractive"]),
        // A hand-installed desktop entry's ids are its files: they go to the
        // trash with Disk Space's own trash command, which takes several.
        ("desktop", PackageWork::Remove) => {
            let (program, mut args) = crate::addons::disk_space::actions::trash_command(std::path::Path::new(""))?;
            args.pop(); // the empty path
            std::iter::once(program.to_string()).chain(args).collect()
        }
        // snapd authorises a non-root caller through polkit itself, but the
        // `snap` command lets polkit ask for a password only when its input
        // is a terminal (it sends snapd X-Allow-Interaction only then, and
        // snapd's API defaults it to false). The runner starts it without
        // one, so snapd would refuse with "access denied (try with sudo)":
        // pkexec asks instead, as for the other system-wide sources.
        ("snap", PackageWork::Remove) => words(&["snap", "remove"]),
        ("snap", PackageWork::Update) => words(&["snap", "refresh"]),
        _ => return None,
    })
}

/// Why the source's front end refused, in plain words: the packages that
/// need the one being removed, else the front end's last line.
fn refusal(front_end: &str, name: &str, (done, verb): (&str, &str), code: i32, said: &str) -> String {
    if front_end == "apt-get" {
        return dpkg::refusal(name, (done, verb), code, said);
    }
    if let Some(why) = rpm::refusal(front_end, name, done, said) {
        return why;
    }
    // pacman: ":: removing gtk3 breaks dependency 'gtk3' required by gimp".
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
    if !by.is_empty() {
        let needs = if by.len() == 1 { "needs" } else { "need" };
        return format!("{name} was not {done}: {} {needs} {}.", join_names(&by), removed.join(", "));
    }
    match said.lines().map(str::trim).rev().find(|l| !l.is_empty()) {
        Some(last) => format!("{front_end} did not {verb} {name}: {}.", last.trim_start_matches("error:").trim_start_matches("Error:").trim().trim_end_matches('.')),
        None => format!("{front_end} did not {verb} {name} (exit code {code})."),
    }
}

/// A temporary file no other run shares, for a command's output.
fn output_file() -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    std::env::temp_dir().join(format!("upcm-package-{}-{nanos}-{n}.txt", std::process::id()))
}
