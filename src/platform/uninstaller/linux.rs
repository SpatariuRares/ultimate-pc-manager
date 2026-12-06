//! Linux: no uninstall registry of programs; the packages of the system's
//! own sources are removed and updated with each source's own command.

use std::sync::atomic::AtomicBool;

use super::{PackageSource, PackageWork};
use crate::addons::package_manager::readiness::run_reading;
use crate::fs_root::FsRoot;
use crate::platform::winget::join_names;
use crate::platform::{AddonContext, Ran};

mod dpkg;
mod rpm;
mod trash;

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
    if !user_scope {
        elevate(&programs_root(), &mut command, name, done)?;
    }
    if work == PackageWork::Remove {
        front_end.check_removal(ctx, ids, name, stop)?;
    }
    if ends_options {
        command.push("--".into());
    }
    command.extend(ids.iter().cloned());
    let args: Vec<&str> = command[1..].iter().map(String::as_str).collect();
    let (ran, said) = run_reading(ctx, &command[0], &args, stop);
    match ran {
        Ran::Exited(0) => Ok(()),
        // pkexec's own codes: the prompt was dismissed, or permission was
        // not granted.
        Ran::Exited(126) if !user_scope => Err(format!("{name} was not {done}: the password prompt was closed.")),
        Ran::Exited(127) if !user_scope => Err(format!("{name} was not {done}: permission was not granted.")),
        Ran::Exited(code) => Err(front_end.refusal(name, (done, verb), code, &said)),
        // gio is missing: the user's own files go to their trash all the same.
        Ran::NotStarted(_) if front_end == FrontEnd::Trash && user_scope => trash::move_to_users_trash(ids, name),
        Ran::NotStarted(why) => Err(format!("{name} was not {done}: {} did not start ({why}).", command[0])),
        Ran::Stopped => Err(format!("Stopped {doing} {name}.")),
    }
}

/// pkexec, by its full path: never one the user's PATH finds first.
const PKEXEC: &str = "/usr/bin/pkexec";

/// The folders only root writes, where a program run as root is looked for
/// (never the user's PATH, where a planted program would run as root).
const ROOT_BIN_DIRS: [&str; 4] = ["/usr/bin", "/usr/sbin", "/bin", "/sbin"];

/// The root the programs run as root are looked for under: the system's
/// (in the app's tests, a fixture holding each front end).
#[cfg(not(test))]
fn programs_root() -> FsRoot {
    FsRoot::system()
}

#[cfg(test)]
fn programs_root() -> FsRoot {
    crate::fs_root::fixture("root-programs")
}

/// `program`'s full path in the first of [`ROOT_BIN_DIRS`] under `root`
/// that holds it.
fn root_program(root: &FsRoot, program: &str) -> Option<String> {
    ROOT_BIN_DIRS.iter().map(|dir| format!("{dir}/{program}")).find(|path| root.path(path).is_file())
}

/// Makes `command` run as root: its program by its full path in
/// [`ROOT_BIN_DIRS`] under `root`, behind pkexec by its own. The source is
/// unavailable when its program is not there.
fn elevate(root: &FsRoot, command: &mut Vec<String>, name: &str, done: &str) -> Result<(), String> {
    let Some(program) = root_program(root, &command[0]) else {
        return Err(format!("{name} was not {done}: {} was not found in {}.", command[0], ROOT_BIN_DIRS.join(", ")));
    };
    command[0] = program;
    command.insert(0, PKEXEC.into());
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Launch, When};

    /// The last command `run_package` ran for the system-wide `source`
    /// (dnf installed when `dnf` is set), its dry runs answering yes.
    fn elevated(source: PackageSource, work: PackageWork, dnf: bool) -> Vec<String> {
        let (ctx, runner) = AddonContext::recording();
        if dnf {
            runner.prepare(When::Arg("--version".into()), 0, "");
        }
        runner.prepare(When::Arg("--test".into()), 0, "");
        runner.prepare(When::Arg("--simulate".into()), 0, "");
        let _ = run_package(&ctx, work, source, &["tool".into()], false, "Tool", &AtomicBool::new(false));
        let commands = runner.launches().into_iter().filter_map(|l| match l {
            Launch::Run { program, args, .. } => Some(std::iter::once(program).chain(args).collect::<Vec<String>>()),
            _ => None,
        });
        commands.last().unwrap_or_default()
    }

    /// A new, empty folder of the test `tag` under the system's temporary
    /// folder (outside the worktree), standing in for the user's files.
    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("upcm-trash-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Uninstalls the desktop entry whose files are `files`, of the user's
    /// own scope or the system's, with `data` as the user's data folder;
    /// gio answers `gio` (exit code) or is missing. The result and the
    /// commands run.
    fn uninstall_entry(data: &std::path::Path, files: &[String], user_scope: bool, gio: Option<i32>) -> (Result<(), String>, Vec<Vec<String>>) {
        let (ctx, runner) = AddonContext::recording();
        if let Some(code) = gio {
            runner.prepare(When::Arg("trash".into()), code, "");
        }
        trash::DATA_HOME.with(|d| *d.borrow_mut() = Some(data.to_path_buf()));
        let result = run_package(&ctx, PackageWork::Remove, PackageSource::DesktopEntry, files, user_scope, "Some AppImage", &AtomicBool::new(false));
        trash::DATA_HOME.with(|d| *d.borrow_mut() = None);
        let commands = runner
            .launches()
            .into_iter()
            .filter_map(|l| match l {
                Launch::Run { program, args, .. } => Some(std::iter::once(program).chain(args).collect()),
                _ => None,
            })
            .collect();
        (result, commands)
    }

    /// A hand-installed AppImage under `dir`: its entry and its AppImage
    /// (in a folder whose name needs escaping).
    fn appimage_in(dir: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
        let entry = dir.join("applications/appimagekit-some.desktop");
        let appimage = dir.join("My Apps/Some.AppImage");
        for (file, text) in [(&entry, "[Desktop Entry]\n"), (&appimage, "ELF")] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        (entry, appimage)
    }

    fn names(files: &[&std::path::PathBuf]) -> Vec<String> {
        files.iter().map(|f| f.display().to_string()).collect()
    }

    /// The permission bits of `path`.
    fn mode(path: &std::path::Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn without_gio_a_user_entry_and_its_appimage_go_to_the_users_trash_with_their_trash_info() {
        let dir = scratch("no-gio");
        let data = dir.join("data");
        let (entry, appimage) = appimage_in(&dir);
        let (result, commands) = uninstall_entry(&data, &names(&[&entry, &appimage]), true, None);
        assert_eq!(result, Ok(()));
        assert_eq!(commands, [["gio", "trash", "--", &entry.display().to_string(), &appimage.display().to_string()]], "gio is tried first");
        assert!(!entry.exists() && !appimage.exists(), "both moved");
        let trash = data.join("Trash");
        assert_eq!(std::fs::read_to_string(trash.join("files/appimagekit-some.desktop")).unwrap(), "[Desktop Entry]\n");
        assert_eq!(std::fs::read_to_string(trash.join("files/Some.AppImage")).unwrap(), "ELF");
        for (name, path) in [("appimagekit-some.desktop", format!("{}/applications/appimagekit-some.desktop", dir.display())), ("Some.AppImage", format!("{}/My%20Apps/Some.AppImage", dir.display()))] {
            let info = std::fs::read_to_string(trash.join(format!("info/{name}.trashinfo"))).unwrap();
            let lines: Vec<&str> = info.lines().collect();
            assert_eq!(lines[..2], ["[Trash Info]", &format!("Path={path}")], "{info}");
            let date = lines[2].strip_prefix("DeletionDate=").unwrap_or_else(|| panic!("{info}"));
            let shape: String = date.chars().map(|c| if c.is_ascii_digit() { '9' } else { c }).collect();
            assert_eq!(shape, "9999-99-99T99:99:99", "local time: {date}");
            assert_eq!(lines.len(), 3, "{info}");
        }
        assert_eq!([mode(&trash), mode(&trash.join("files")), mode(&trash.join("info"))], [0o700; 3], "the trash is the user's alone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_gio_a_name_already_in_the_trash_gets_a_new_one() {
        let dir = scratch("clash");
        let data = dir.join("data");
        let trash = data.join("Trash");
        std::fs::create_dir_all(trash.join("files")).unwrap();
        std::fs::create_dir_all(trash.join("info")).unwrap();
        std::fs::write(trash.join("files/Some.AppImage"), "older").unwrap();
        std::fs::write(trash.join("info/Some.AppImage.trashinfo"), "[Trash Info]\nPath=/elsewhere/Some.AppImage\nDeletionDate=2026-01-01T00:00:00\n").unwrap();
        let (_, appimage) = appimage_in(&dir);
        let (result, _) = uninstall_entry(&data, &names(&[&appimage]), true, None);
        assert_eq!(result, Ok(()));
        assert_eq!(std::fs::read_to_string(trash.join("files/Some.AppImage")).unwrap(), "older", "the trashed file stays");
        assert_eq!(std::fs::read_to_string(trash.join("files/Some.2.AppImage")).unwrap(), "ELF");
        let info = std::fs::read_to_string(trash.join("info/Some.2.AppImage.trashinfo")).unwrap();
        assert!(info.contains(&format!("\nPath={}/My%20Apps/Some.AppImage\n", dir.display())), "{info}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn with_gio_the_entry_goes_to_the_trash_through_gio_alone() {
        let dir = scratch("gio");
        let data = dir.join("data");
        let (entry, appimage) = appimage_in(&dir);
        let (result, commands) = uninstall_entry(&data, &names(&[&entry, &appimage]), true, Some(0));
        assert_eq!(result, Ok(()));
        assert_eq!(commands.len(), 1);
        assert!(entry.exists() && appimage.exists() && !data.join("Trash").exists(), "gio moves them, not the app");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_gio_a_system_entry_keeps_its_route() {
        let dir = scratch("system");
        let data = dir.join("data");
        let (entry, _) = appimage_in(&dir);
        let (result, commands) = uninstall_entry(&data, &names(&[&entry]), false, None);
        assert_eq!(commands, [["/usr/bin/pkexec", "/usr/bin/gio", "trash", "--", &entry.display().to_string()]]);
        assert_eq!(result, Err("Some AppImage was not uninstalled: /usr/bin/pkexec did not start (Not launched: test executor.).".into()));
        assert!(entry.exists() && !data.join("Trash").exists(), "never the user's trash");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_root_program_is_found_only_in_the_folders_root_writes() {
        let root = crate::fs_root::fixture("root-programs");
        assert_eq!(root_program(&root, "pacman").as_deref(), Some("/usr/bin/pacman"));
        assert_eq!(root_program(&root, "zypper").as_deref(), Some("/usr/sbin/zypper"));
        assert_eq!(root_program(&root, "planted"), None, "a program only in a user's folder is not run as root");
        let mut command = vec!["planted".to_string(), "-R".into()];
        let refused = elevate(&root, &mut command, "Tool", "uninstalled");
        assert_eq!(refused, Err("Tool was not uninstalled: planted was not found in /usr/bin, /usr/sbin, /bin, /sbin.".into()));
        assert_eq!(command, ["planted", "-R"], "nothing to run");
    }

    #[test]
    fn every_root_command_runs_pkexec_and_its_program_by_absolute_path() {
        let jobs = [
            (PackageSource::Pacman, PackageWork::Remove, false),
            (PackageSource::Pacman, PackageWork::Update, false),
            (PackageSource::Dpkg, PackageWork::Remove, false),
            (PackageSource::Dpkg, PackageWork::Update, false),
            (PackageSource::Rpm, PackageWork::Remove, true),
            (PackageSource::Rpm, PackageWork::Update, true),
            (PackageSource::Rpm, PackageWork::Remove, false),
            (PackageSource::Rpm, PackageWork::Update, false),
            (PackageSource::Flatpak, PackageWork::Remove, false),
            (PackageSource::Flatpak, PackageWork::Update, false),
            (PackageSource::Snap, PackageWork::Remove, false),
            (PackageSource::Snap, PackageWork::Update, false),
            (PackageSource::DesktopEntry, PackageWork::Remove, false),
        ];
        for (source, work, dnf) in jobs {
            let command = elevated(source, work, dnf);
            assert_eq!(command.first().map(String::as_str), Some("/usr/bin/pkexec"), "{source:?} {work:?}: {command:?}");
            assert!(command.get(1).is_some_and(|p| p.starts_with('/')), "{source:?} {work:?}: {command:?}");
        }
    }
}
