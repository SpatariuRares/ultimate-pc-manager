//! The actions on a chosen item (pure: no UI, nothing launched but the
//! trash command): "Show in File Explorer" ("Open location" off Windows),
//! "Open the folder", "Copy path" and, where the system has a trash,
//! "Move to trash". Each one is turned into an [`Outcome`] the add-on
//! carries out: a move inside Disk Space, a shared action the app runs, or
//! a message. The system's own wording and trash command are in
//! `actions/{windows,linux,macos}.rs`, the one of the running system
//! compiled in (ADR-0001).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::nav::Key;
use crate::availability::{unavailable_error, Availability, SystemFacility};
use crate::i18n::{t as tr, tf};
use crate::platform::{AddonContext, Owner, Ran};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;

/// The system facilities the trash action declares on this system, and the
/// reasons it names, next to its per-system code.
pub use system::{FACILITIES, REASONS};

/// The words of the actions that differ per system, as catalog keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Words {
    /// Shows an item in the system's file manager.
    pub reveal: &'static str,
    /// Moves an item to the trash.
    pub trash: &'static str,
}

/// Said when the item is no longer where the scan found it.
pub const MOVED: &str = "diskSpace.actions.moved";
/// Said for a piece that is no single item ("N other items").
pub const UNAVAILABLE: &str = "diskSpace.actions.unavailable";

/// One action on an item, in the order the panel and menus list them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    /// Explorer opens the item's folder with the item selected.
    ShowInExplorer,
    /// Disk Space enters the folder (a file: the folder holding it), #80.
    OpenFolder,
    /// The item's full path goes to the clipboard.
    CopyPath,
    /// The item goes to the desktop's trash (where the system has one).
    MoveToTrash,
}

impl Verb {
    /// Every action, in the order they are offered.
    pub const ALL: [Verb; 4] = [Verb::ShowInExplorer, Verb::OpenFolder, Verb::CopyPath, Verb::MoveToTrash];

    /// The actions offered for an item, in order. The trash is offered when
    /// the system has one ([`SystemFacility::MoveToTrash`] in `availability`)
    /// and `trashable` (see [`trashable`]).
    pub fn offered(trashable: bool, availability: Availability) -> Vec<Verb> {
        Verb::ALL.into_iter().filter(|v| *v != Verb::MoveToTrash || (trashable && availability.is_available(SystemFacility::MoveToTrash))).collect()
    }

    /// Its words on the button and in the context menu on this system.
    pub fn label(self) -> &'static str {
        match self {
            Verb::ShowInExplorer => tr(system::WORDS.reveal),
            Verb::OpenFolder => tr("diskSpace.actions.openFolder"),
            Verb::CopyPath => tr("diskSpace.actions.copyPath"),
            Verb::MoveToTrash => tr(system::WORDS.trash),
        }
    }
}

/// What carrying out a verb comes to.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Enter this folder (or the folder holding this file) in the canvas.
    Open(PathBuf),
    /// Explorer, with the item selected.
    Reveal(PathBuf),
    /// The clipboard.
    Copy(String),
    /// The trash.
    Trash(PathBuf),
    /// Nothing done; this is why.
    Say(&'static str),
}

/// The item a piece stands for: a folder or file by its path, "this
/// folder" as the level's own folder; None for "N other items".
pub fn item(key: &Key, level: &Path) -> Option<PathBuf> {
    match key {
        Key::Folder(p) | Key::File(p) => Some(p.clone()),
        Key::ThisFolder => Some(level.to_path_buf()),
        Key::Rest => None,
    }
}

/// What `verb` on `item` comes to. Explorer and the clipboard first check
/// with `exists` that the item is still there; "Open the folder" moves
/// inside the scan's results, which keep it either way.
pub fn outcome(verb: Verb, item: Option<&Path>, exists: impl Fn(&Path) -> bool) -> Outcome {
    let Some(path) = item else {
        return Outcome::Say(tr(UNAVAILABLE));
    };
    if verb != Verb::OpenFolder && !exists(path) {
        return Outcome::Say(tr(MOVED));
    }
    match verb {
        Verb::ShowInExplorer => Outcome::Reveal(path.to_path_buf()),
        Verb::OpenFolder => Outcome::Open(path.to_path_buf()),
        Verb::CopyPath => Outcome::Copy(path.display().to_string()),
        Verb::MoveToTrash => Outcome::Trash(path.to_path_buf()),
    }
}

/// Said for the scan's folder and a drive, which are never moved to the trash.
pub const NOT_TRASHABLE: &str = "diskSpace.actions.notTrashable";

/// Said when the trash command ended before it was done (its run was stopped).
pub const TRASH_CANCELLED: &str = "diskSpace.actions.trashCancelled";

/// Said when the trash can't be reached at all (no add-on context to run it).
pub const TRASH_FAILED: &str = "diskSpace.actions.trashFailed";

/// Whether `path` may be moved to the trash: not one of `protected` (the
/// scan's folder and the drives' roots) and not the root of a filesystem.
pub fn trashable(path: &Path, protected: &[PathBuf]) -> bool {
    path.parent().is_some() && !protected.iter().any(|p| p == path)
}

/// The program and arguments that move `path` to the trash on this system
/// (the tests compare the launched command with it); None where the system
/// has none (Windows).
#[cfg(test)]
pub fn trash_command(path: &Path) -> Option<(&'static str, Vec<String>)> {
    system::trash_command(path)
}

/// Moves `path` to the trash with this system's own command; what to say
/// afterwards, or why it failed. Where the system has no trash command
/// nothing is run and the reason is the [`SystemFacility::MoveToTrash`] one.
pub fn move_to_trash(context: &AddonContext, path: &Path) -> Result<String, String> {
    let Some((program, args)) = system::trash_command(path) else {
        return Err(tf("diskSpace.actions.trashFailedWhy", &[("why", &unavailable_error(SystemFacility::MoveToTrash))]));
    };
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // The runner takes a file for the program's output (it has no capture without one); the lines it
    // gives `on_line` are all that is read, and the scratch file is removed once the program ended.
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let output = std::env::temp_dir().join(format!("upm-trash-{}-{nanos}.log", std::process::id()));
    let mut said = Vec::new();
    let ran = context.run(program, &args, &output, &std::sync::atomic::AtomicBool::new(false), &mut |l| said.push(l.to_string()));
    let _ = std::fs::remove_file(&output);
    trash_result(path, ran, &said)
}

/// What to say about how the trash command for `path` went (`said` is what
/// it wrote). The scan tree cannot drop an item, so the sizes are not
/// updated and the message says to rescan.
fn trash_result(path: &Path, ran: Ran, said: &[String]) -> Result<String, String> {
    match ran {
        Ran::Exited(0) => Ok(tf("diskSpace.actions.trashed", &[("path", &path.display())])),
        Ran::Exited(_) => {
            let why = said.iter().find(|l| !l.trim().is_empty()).cloned().unwrap_or_default();
            Err(tf("diskSpace.actions.trashFailedWhy", &[("why", &why)]).trim_end().to_string())
        }
        Ran::NotStarted(_) => Err(tf("diskSpace.actions.trashFailedWhy", &[("why", &unavailable_error(SystemFacility::MoveToTrash))])),
        Ran::Stopped => Err(tr(TRASH_CANCELLED).to_string()),
    }
}

/// How long a link to another add-on's row is trusted before asking again.
pub const LINK_FOR: Duration = Duration::from_secs(2);

/// The last answer to "who owns this item?" (asking Installed Apps looks
/// at every app's folder, too slow for every frame).
#[derive(Default)]
pub struct Links {
    last: Option<(PathBuf, Instant, Option<Owner>)>,
}

impl Links {
    /// The owner of `path`, from `ask` when the item changed or the
    /// answer is older than [`LINK_FOR`].
    pub fn get(&mut self, path: &Path, now: Instant, ask: impl FnOnce(&Path) -> Option<Owner>) -> Option<Owner> {
        match &self.last {
            Some((p, at, owner)) if p == path && now.duration_since(*at) < LINK_FOR => owner.clone(),
            _ => {
                let owner = ask(path);
                self.last = Some((path.to_path_buf(), now, owner.clone()));
                owner
            }
        }
    }
}

/// Whether the item is still on disk (a broken link counts: it is there),
/// however long its path.
pub fn on_disk(path: &Path) -> bool {
    std::fs::symlink_metadata(crate::long_path::long_path(path)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there(_: &Path) -> bool {
        true
    }

    fn gone(_: &Path) -> bool {
        false
    }

    #[test]
    fn a_piece_names_its_item_and_this_folder_is_the_level() {
        let level = Path::new(r"C:\Users");
        assert_eq!(item(&Key::Folder(PathBuf::from(r"C:\Users\a")), level), Some(PathBuf::from(r"C:\Users\a")));
        assert_eq!(item(&Key::File(PathBuf::from(r"C:\Users\a.txt")), level), Some(PathBuf::from(r"C:\Users\a.txt")));
        assert_eq!(item(&Key::ThisFolder, level), Some(PathBuf::from(r"C:\Users")));
        assert_eq!(item(&Key::Rest, level), None);
    }

    #[test]
    fn each_verb_on_an_item_that_is_there() {
        let p = Path::new(r"C:\Users\a\movie.mkv");
        assert_eq!(outcome(Verb::ShowInExplorer, Some(p), there), Outcome::Reveal(p.to_path_buf()));
        assert_eq!(outcome(Verb::OpenFolder, Some(p), there), Outcome::Open(p.to_path_buf()));
        assert_eq!(outcome(Verb::CopyPath, Some(p), there), Outcome::Copy(r"C:\Users\a\movie.mkv".into()));
    }

    #[test]
    fn an_item_gone_since_the_scan_is_not_shown_nor_copied_but_its_folder_still_opens() {
        let p = Path::new(r"C:\gone.bin");
        assert_eq!(outcome(Verb::ShowInExplorer, Some(p), gone), Outcome::Say("This item may have moved or been deleted since the scan."));
        assert_eq!(outcome(Verb::CopyPath, Some(p), gone), Outcome::Say("This item may have moved or been deleted since the scan."));
        assert_eq!(outcome(Verb::OpenFolder, Some(p), gone), Outcome::Open(p.to_path_buf()));
    }

    #[test]
    fn the_rest_is_no_item() {
        for verb in Verb::ALL {
            assert_eq!(outcome(verb, None, there), Outcome::Say("Item unavailable"));
        }
    }

    #[test]
    fn the_owner_is_asked_again_only_for_another_item_or_after_a_while() {
        let tool = Owner { addon: "installed-apps", page: "Installed Apps", label: "Tool".into() };
        let (mut links, t0, asked) = (Links::default(), Instant::now(), std::cell::Cell::new(0));
        let ask = |_: &Path| {
            asked.set(asked.get() + 1);
            Some(tool.clone())
        };
        let a = Path::new(r"C:\Tool\a.exe");
        assert_eq!(links.get(a, t0, ask), Some(tool.clone()));
        assert_eq!(links.get(a, t0 + Duration::from_millis(500), ask), Some(tool.clone()));
        assert_eq!(asked.get(), 1, "the same item soon after: the last answer");
        links.get(Path::new(r"C:\b.txt"), t0 + Duration::from_millis(600), ask);
        links.get(Path::new(r"C:\b.txt"), t0 + Duration::from_secs(3), ask);
        assert_eq!(asked.get(), 3, "another item, then the same one later");
    }

    /// The words of every action on this system, in order.
    fn labels() -> Vec<&'static str> {
        Verb::ALL.into_iter().map(Verb::label).collect()
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_the_actions_are_named_as_they_were() {
        assert_eq!(labels(), ["Show in File Explorer", "Open the folder", "Copy path", "Move to trash"]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_the_actions_are_named_in_its_words() {
        assert_eq!(labels(), ["Open location", "Open the folder", "Copy path", "Move to trash"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_actions_are_named_as_they_were() {
        assert_eq!(labels(), ["Open location", "Open the folder", "Copy path", "Move to trash"]);
    }

    #[test]
    fn the_trash_is_offered_for_an_item_that_can_go_there_and_where_the_system_has_one() {
        let everything = Availability::everything();
        assert_eq!(Verb::offered(true, everything), Verb::ALL);
        assert_eq!(Verb::offered(false, everything), [Verb::ShowInExplorer, Verb::OpenFolder, Verb::CopyPath], "not for the scanned folder or a drive");
        let no_trash = Availability::everything_without(&[SystemFacility::MoveToTrash]);
        assert_eq!(Verb::offered(true, no_trash), [Verb::ShowInExplorer, Verb::OpenFolder, Verb::CopyPath], "hidden where the system has no trash");
    }

    #[test]
    fn without_program_launch_the_trash_is_not_offered() {
        let no_launch = Availability::everything_without(&[SystemFacility::ProgramLaunch]);
        assert_eq!(Verb::offered(true, no_launch), [Verb::ShowInExplorer, Verb::OpenFolder, Verb::CopyPath], "the trash command could not be started");
    }

    #[test]
    fn on_this_system_the_trash_is_offered_on_macos_and_linux() {
        assert_eq!(
            Verb::offered(true, Availability::this_system()).contains(&Verb::MoveToTrash),
            cfg!(any(target_os = "macos", target_os = "linux")),
            "Linux starts gio; Windows leaves the Recycle Bin to File Explorer"
        );
    }

    #[test]
    fn the_scanned_folder_and_the_drives_are_not_trashable() {
        let protected = [PathBuf::from("/home/a"), PathBuf::from("/mnt/data")];
        assert!(!trashable(Path::new("/home/a"), &protected), "the scan's folder");
        assert!(!trashable(Path::new("/mnt/data"), &protected), "a drive's root");
        assert!(!trashable(Path::new("/"), &protected), "the filesystem root");
        assert!(trashable(Path::new("/home/a/movie.mkv"), &protected));
    }

    #[test]
    fn a_cancelled_trash_is_not_a_missing_tool_and_a_missing_tool_says_so_through_availability() {
        let path = Path::new("/home/a/movie.mkv");
        assert_eq!(trash_result(path, Ran::Stopped, &[]), Err(crate::i18n::t(TRASH_CANCELLED).to_string()));
        assert!(!crate::i18n::t(TRASH_CANCELLED).contains("gio"));
        let missing = trash_result(path, Ran::NotStarted("no such file".into()), &[]).unwrap_err();
        assert_eq!(missing, format!("Couldn't move the item to the trash. {}", unavailable_error(SystemFacility::MoveToTrash)));
    }

    #[test]
    fn trashing_an_item_that_is_there_or_gone() {
        let p = Path::new("/home/a/movie.mkv");
        assert_eq!(outcome(Verb::MoveToTrash, Some(p), there), Outcome::Trash(p.to_path_buf()));
        assert_eq!(outcome(Verb::MoveToTrash, Some(p), gone), Outcome::Say(crate::i18n::t(MOVED)));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_the_trash_command_keeps_a_dashed_name_as_a_name() {
        let command = trash_command(Path::new("/home/a/-rf"));
        assert_eq!(command, Some(("gio", vec!["trash".to_string(), "--".into(), "/home/a/-rf".into()])));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_the_trash_runs_gio_and_says_how_it_went() {
        use crate::platform::{Launch, When};
        let path = Path::new("/home/a/movie.mkv");
        let run = |code: i32, text: &str| {
            let (ctx, runner) = AddonContext::recording();
            runner.prepare(When::Nth(0), code, text);
            let result = move_to_trash(&ctx, path);
            (result, runner.launches())
        };
        let (done, launches) = run(0, "");
        assert_eq!(done, Ok("Moved to the trash: /home/a/movie.mkv. Rescan to update the sizes.".to_string()));
        assert!(matches!(&launches[..], [Launch::Run { program, args, .. }] if program == "gio" && args == &["trash", "--", "/home/a/movie.mkv"]), "{launches:?}");
        let (failed, _) = run(1, "gio: /home/a/movie.mkv: Unable to trash file: Permission denied");
        assert_eq!(failed, Err("Couldn't move the item to the trash. gio: /home/a/movie.mkv: Unable to trash file: Permission denied".to_string()));
        let (ctx, _) = AddonContext::recording();
        let missing = move_to_trash(&ctx, path).unwrap_err();
        assert_eq!(missing, format!("Couldn't move the item to the trash. {}", unavailable_error(SystemFacility::MoveToTrash)), "the tool could not be started");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_finder_deletes_the_item_named_as_one_argument() {
        let (program, args) = trash_command(Path::new("/Users/a/-rf \"x\".txt")).expect("the Finder's trash");
        assert_eq!(program, "osascript");
        assert_eq!(
            args,
            ["-e", "on run argv", "-e", "tell application \"Finder\" to delete (POSIX file (item 1 of argv))", "-e", "end run", "/Users/a/-rf \"x\".txt"],
            "the path is never spliced into the script"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_trash_runs_the_finder_and_says_how_it_went() {
        use crate::platform::{Launch, When};
        let path = Path::new("/Users/a/movie.mkv");
        let run = |code: i32, text: &str| {
            let (ctx, runner) = AddonContext::recording();
            runner.prepare(When::Nth(0), code, text);
            let result = move_to_trash(&ctx, path);
            (result, runner.launches())
        };
        let (done, launches) = run(0, "");
        assert_eq!(done, Ok("Moved to the trash: /Users/a/movie.mkv. Rescan to update the sizes.".to_string()));
        assert!(matches!(&launches[..], [Launch::Run { program, args, .. }] if program == "osascript" && args.last().map(String::as_str) == Some("/Users/a/movie.mkv")), "{launches:?}");
        let denied = "execution error: Not authorized to send Apple events to Finder. (-1743)";
        let (failed, _) = run(1, denied);
        assert_eq!(failed, Err(format!("Couldn't move the item to the trash. {denied}")));
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_the_trash_has_no_command_and_runs_nothing() {
        let path = Path::new(r"C:\a\movie.mkv");
        assert_eq!(trash_command(path), None);
        let (ctx, runner) = AddonContext::recording();
        let refused = move_to_trash(&ctx, path);
        assert_eq!(refused, Err(format!("Couldn't move the item to the trash. {}", unavailable_error(SystemFacility::MoveToTrash))));
        assert!(runner.launches().is_empty(), "nothing is launched");
    }
}
