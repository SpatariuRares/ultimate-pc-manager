//! Linux: no uninstall registry of programs; the packages of the system's
//! own sources are removed and updated with each source's own command.

use std::sync::atomic::AtomicBool;

use super::{Installation, NotRunnable, PackageSource, PackageWork};
use crate::action_elevation::{elevated_argv, PkexecRefusal};
use crate::system::System;
use crate::addons::package_manager::readiness::{run_reading, Locale};
use crate::fs_root::FsRoot;
use crate::platform::winget::join_names;
use crate::platform::{AddonContext, Ran};

mod dpkg;
mod rpm;
mod trash;

pub(crate) use rpm::FrontEnd as RpmFrontEnd;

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
/// own (`installation`, which also names the Flatpak installation they are
/// in). A set `stop` ends it. `name` names the packages in the messages.
pub fn run_package(ctx: &AddonContext, work: PackageWork, source: PackageSource, ids: &[String], installation: &Installation, name: &str, stop: &AtomicBool) -> Result<(), String> {
    run_package_in(ctx, work, source, ids, installation, name, stop, &|name| std::env::var_os(name))
}

/// [`run_package`] for the user whose environment is `env` (their trash,
/// when gio is missing).
#[allow(clippy::too_many_arguments)]
fn run_package_in(ctx: &AddonContext, work: PackageWork, source: PackageSource, ids: &[String], installation: &Installation, name: &str, stop: &AtomicBool, env: crate::app_folders::Env) -> Result<(), String> {
    let (done, doing, verb) = words(work);
    let user_scope = installation.is_user();
    let Some(front_end) = FrontEnd::of(ctx, source) else {
        return Err(format!("{name} was not {done}: no supported package manager (dnf, yum or zypper) was found."));
    };
    let Some(mut command) = front_end.command(work, installation) else {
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
        elevate(&programs_root(ctx), &mut command, name, done)?;
    }
    if work == PackageWork::Remove {
        front_end.check_removal(ctx, ids, name, stop)?;
    }
    if ends_options {
        command.push("--".into());
    }
    command.extend(ids.iter().cloned());
    let args: Vec<&str> = command[1..].iter().map(String::as_str).collect();
    let (ran, said) = run_reading(ctx, &command[0], &args, stop, Locale::Fixed);
    match ran {
        Ran::Exited(0) => Ok(()),
        Ran::Exited(code) => match PkexecRefusal::of(code, &said).filter(|_| !user_scope) {
            // pkexec's own codes: the prompt was dismissed; or no
            // authentication agent could ask, or permission was not granted.
            Some(refusal) => Err(format!("{name} was not {done}: {}.", refusal.words())),
            None => Err(front_end.refusal(name, (done, verb), code, &said)),
        },
        // gio is missing: the user's own files go to their trash all the same.
        Ran::NotStarted(_) if front_end == FrontEnd::Trash && user_scope => trash::move_to_users_trash(ids, name, env),
        Ran::NotStarted(why) => Err(format!("{name} was not {done}: {} did not start ({why}).", command[0])),
        Ran::Stopped => Err(format!("Stopped {doing} {name}.")),
    }
}

/// Where pkexec is looked for, by its full path: never one the user's PATH
/// finds first. NixOS keeps the setuid pkexec among its wrappers (the copy
/// in its system profile is not setuid and cannot ask).
const PKEXEC_PATHS: [&str; 2] = ["/usr/bin/pkexec", "/run/wrappers/bin/pkexec"];

/// The folders only root writes, where a program run as root is looked for
/// (never the user's PATH, where a planted program would run as root); the
/// last is NixOS's system profile.
pub(crate) const ROOT_BIN_DIRS: [&str; 5] = ["/usr/bin", "/usr/sbin", "/bin", "/sbin", "/run/current-system/sw/bin"];

/// The root the programs run as root are looked for under: the system's
/// (in the app's tests, the context's, else a fixture holding each front
/// end).
#[cfg(not(test))]
pub(crate) fn programs_root(_: &AddonContext) -> FsRoot {
    FsRoot::system()
}

#[cfg(test)]
pub(crate) fn programs_root(ctx: &AddonContext) -> FsRoot {
    ctx.programs().cloned().unwrap_or_else(|| crate::fs_root::fixture("root-programs"))
}

/// `program`'s full path in the first of [`ROOT_BIN_DIRS`] under `root`
/// that holds it.
pub(crate) fn root_program(root: &FsRoot, program: &str) -> Option<String> {
    ROOT_BIN_DIRS.iter().map(|dir| format!("{dir}/{program}")).find(|path| root.path(path).is_file())
}

/// [`root_program`] under the programs root of `ctx`.
pub(crate) fn root_program_of(ctx: &AddonContext, program: &str) -> Option<String> {
    root_program(&programs_root(ctx), program)
}

/// [`root_program`] on this PC (in the app's tests, the fixture system's
/// programs), for a question asked without a context.
pub(crate) fn system_root_program(program: &str) -> Option<String> {
    #[cfg(not(test))]
    let root = FsRoot::system();
    #[cfg(test)]
    let root = crate::fs_root::fixture("root-programs");
    root_program(&root, program)
}

/// pkexec's full path, the first of [`PKEXEC_PATHS`] under `root` that
/// holds it (as `root` names it: `/usr/bin/pkexec` on the system).
fn pkexec_path(root: &FsRoot) -> Option<&'static str> {
    PKEXEC_PATHS.into_iter().find(|path| root.path(path).is_file())
}

/// `program` run as root: pkexec by its own full path in [`PKEXEC_PATHS`]
/// under `root`, then (when `env` gives any) `env` with the display
/// variables a window needs, then the program by its full path in
/// [`ROOT_BIN_DIRS`]. The caller adds the program's arguments, each one
/// argument (never a shell string), and words pkexec's own exit codes with
/// [`PkexecRefusal`]. Nothing runs when either program is missing.
pub(crate) fn root_command_in(root: &FsRoot, program: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<Vec<String>, NotRunnable> {
    let pkexec = pkexec_path(root).ok_or(NotRunnable::NoPkexec)?;
    let full = root_program(root, program).ok_or_else(|| NotRunnable::NotFound(format!("{program} was not found in {}", ROOT_BIN_DIRS.join(", "))))?;
    // A full path in ROOT_BIN_DIRS is one word: nothing in it is split.
    let mut argv = elevated_argv(System::Linux, &full, env).map_err(NotRunnable::NotFound)?;
    argv[0] = pkexec.to_string();
    Ok(argv)
}

/// [`root_command_in`] under the programs root of `ctx`.
pub(crate) fn root_command(ctx: &AddonContext, program: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<Vec<String>, NotRunnable> {
    root_command_in(&programs_root(ctx), program, env)
}

/// Makes `command` run as root through [`root_command_in`], passing no
/// display variables on. Nothing runs when pkexec or the program is not there.
fn elevate(root: &FsRoot, command: &mut Vec<String>, name: &str, done: &str) -> Result<(), String> {
    let mut argv = root_command_in(root, &command[0], &|_| None).map_err(|why| format!("{name} was not {done}: {why}."))?;
    argv.extend(command.drain(1..));
    *command = argv;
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
    /// The front end of `source` on this PC; none when the rpm database's
    /// is not installed.
    fn of(ctx: &AddonContext, source: PackageSource) -> Option<Self> {
        Some(match source {
            PackageSource::Pacman => FrontEnd::Pacman,
            PackageSource::Dpkg => FrontEnd::Apt,
            PackageSource::Rpm => FrontEnd::Rpm(rpm::FrontEnd::of(&programs_root(ctx))?.0),
            PackageSource::Flatpak => FrontEnd::Flatpak,
            PackageSource::Snap => FrontEnd::Snap,
            PackageSource::DesktopEntry => FrontEnd::Trash,
        })
    }

    /// Its command for `work` on packages of `installation`, before the
    /// package ids.
    fn command(self, work: PackageWork, installation: &Installation) -> Option<Vec<String>> {
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect();
        let scope = &installation.flatpak_option();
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
    /// dnf (4 and 5), yum, flatpak, snap and gio do; zypper is not relied on to.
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

    /// Every job of every source: (source, work, whether dnf is installed,
    /// else zypper alone).
    const JOBS: [(PackageSource, PackageWork, bool); 13] = [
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

    /// The runs `run_package` asked for `source` (dnf installed when `dnf`
    /// is set, else zypper alone), its dry runs answering yes.
    fn launched(source: PackageSource, work: PackageWork, dnf: bool, scope: &Installation) -> Vec<Launch> {
        let (ctx, runner) = AddonContext::recording();
        let ctx = if source == PackageSource::Rpm && !dnf { ctx.with_programs(crate::fs_root::fixture("root-programs-zypper")) } else { ctx };
        runner.prepare(When::Arg("--test".into()), 0, "");
        runner.prepare(When::Arg("--simulate".into()), 0, "");
        let _ = run_package(&ctx, work, source, &["tool".into()], scope, "Tool", &AtomicBool::new(false));
        runner.launches().into_iter().filter(|l| matches!(l, Launch::Run { .. })).collect()
    }

    /// The last command `run_package` ran for the system-wide `source`
    /// (dnf installed when `dnf` is set), its dry runs answering yes.
    fn elevated(source: PackageSource, work: PackageWork, dnf: bool) -> Vec<String> {
        let commands = launched(source, work, dnf, &Installation::System).into_iter().filter_map(|l| match l {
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
        let env = |name: &str| (name == "XDG_DATA_HOME").then(|| data.as_os_str().to_owned());
        let result = run_package_in(&ctx, PackageWork::Remove, PackageSource::DesktopEntry, files, if user_scope { &Installation::User } else { &Installation::System }, "Some AppImage", &AtomicBool::new(false), &env);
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
    fn every_command_of_a_job_runs_in_the_fixed_locale() {
        for (source, work, dnf) in JOBS {
            // System-wide, the user's own, and a Flatpak installation named
            // by `--installation=<id>`.
            for scope in [Installation::System, Installation::User, Installation::Named { id: "sdcard".into(), name: "SD card".into() }] {
                let runs = launched(source, work, dnf, &scope);
                assert!(!runs.is_empty(), "{source:?} {work:?}");
                for run in runs {
                    assert!(matches!(run, Launch::Run { untranslated: true, .. }), "{source:?} {work:?}: {run:?}");
                }
            }
        }
    }

    #[test]
    fn in_a_translated_locale_rpm_still_names_the_packages_that_need_the_removed_one() {
        let (ctx, runner) = AddonContext::recording();
        // rpm on Fedora 41 with LANG=it_IT.UTF-8, and untranslated.
        let english = "error: Failed dependencies:\n\tlibgtk-3.so.0()(64bit) is needed by (installed) gimp-2.10.38-1.fc41.x86_64\n";
        let italian = "errore: Dipendenze fallite:\n\tlibgtk-3.so.0()(64bit) è necessario a (installato) gimp-2.10.38-1.fc41.x86_64\n";
        runner.prepare_translated(When::Arg("--test".into()), 1, english, italian);
        let ran = run_package(&ctx, PackageWork::Remove, PackageSource::Rpm, &["gtk3".into()], &Installation::System, "GTK", &AtomicBool::new(false));
        assert_eq!(ran, Err("GTK was not uninstalled: gimp needs it.".into()));
    }

    #[test]
    fn a_root_program_is_found_only_in_the_folders_root_writes() {
        let root = crate::fs_root::fixture("root-programs");
        assert_eq!(root_program(&root, "pacman").as_deref(), Some("/usr/bin/pacman"));
        assert_eq!(root_program(&root, "zypper").as_deref(), Some("/usr/sbin/zypper"));
        assert_eq!(root_program(&root, "planted"), None, "a program only in a user's folder is not run as root");
        let mut command = vec!["planted".to_string(), "-R".into()];
        let refused = elevate(&root, &mut command, "Tool", "uninstalled");
        assert_eq!(refused, Err(format!("Tool was not uninstalled: planted was not found in {}.", ROOT_BIN_DIRS.join(", "))));
        assert_eq!(command, ["planted", "-R"], "nothing to run");
    }

    #[test]
    fn on_nixos_pkexec_and_the_program_are_found_where_nixos_keeps_them() {
        let root = crate::fs_root::fixture("root-programs-nixos");
        let mut command = vec!["pacman".to_string(), "-R".into()];
        assert_eq!(elevate(&root, &mut command, "Tool", "uninstalled"), Ok(()));
        assert_eq!(command, ["/run/wrappers/bin/pkexec", "/run/current-system/sw/bin/pacman", "-R"], "the setuid wrapper, not the store's copy");
        let mut planted = vec!["planted".to_string()];
        assert!(elevate(&root, &mut planted, "Tool", "uninstalled").is_err(), "a program in the user's profile is not run as root");
    }

    #[test]
    fn without_pkexec_nothing_starts_and_the_message_says_it_is_not_installed() {
        // The fixture's only pkexec is in the user's own folder.
        let root = crate::fs_root::fixture("root-programs-no-pkexec");
        let mut command = vec!["pacman".to_string(), "-R".into()];
        let refused = elevate(&root, &mut command, "Tool", "uninstalled");
        assert_eq!(
            refused,
            Err("Tool was not uninstalled: pkexec is not installed. It comes with polkit: the \"pkexec\" package on recent Debian and Ubuntu, \"polkit\" on Fedora, openSUSE and Arch.".into())
        );
        assert_eq!(command, ["pacman", "-R"], "nothing to run");
    }

    #[test]
    fn pkexec_without_an_authentication_agent_is_told_apart_from_a_refusal() {
        // pkexec's own words (polkit src/programs/pkexec.c): it exits 127 both
        // when no agent can ask and when permission is not granted.
        let no_agent = [
            "Error creating textual authentication agent: Error opening current controlling terminal for the process (`/dev/tty'): No such device or address\n",
            "Error executing command as another user: No authentication agent found.\n",
            "Error registering local authentication agent: GDBus.Error:org.freedesktop.PolicyKit1.Error.Failed: Cannot register\n",
        ];
        let not_authorized = "Error executing command as another user: Not authorized\n\nThis incident has been reported.\n";
        let cases = no_agent
            .iter()
            .map(|said| (127, *said, "no authentication agent could ask for the password"))
            .chain([(127, not_authorized, "permission was not granted"), (127, "", "permission was not granted"), (126, "", "the password prompt was closed")]);
        for (code, said, why) in cases {
            let (ctx, runner) = AddonContext::recording();
            runner.prepare(When::Arg("--noconfirm".into()), code, said);
            let ran = run_package(&ctx, PackageWork::Remove, PackageSource::Pacman, &["tool".into()], &Installation::System, "Tool", &AtomicBool::new(false));
            assert_eq!(ran, Err(format!("Tool was not uninstalled: {why}.")), "pkexec {code}: {said:?}");
        }
    }

    #[test]
    fn every_root_command_runs_pkexec_and_its_program_by_absolute_path() {
        for (source, work, dnf) in JOBS {
            let command = elevated(source, work, dnf);
            assert_eq!(command.first().map(String::as_str), Some("/usr/bin/pkexec"), "{source:?} {work:?}: {command:?}");
            assert!(command.get(1).is_some_and(|p| p.starts_with('/')), "{source:?} {work:?}: {command:?}");
        }
    }
}
