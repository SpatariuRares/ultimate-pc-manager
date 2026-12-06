//! Hand-installed desktop entries (spec #271, #276): AppImages and other
//! programs whose desktop entry no package owns, read from the XDG
//! application folders through an [`FsRoot`].

use super::*;
use std::collections::HashSet;
use std::path::Path;

/// Who owns a file or folder, and its permission bits: what tells whether
/// only root can change it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Owner {
    pub uid: u32,
    pub mode: u32,
}

impl Owner {
    /// Only root can change it: root owns it, and neither its group nor
    /// the others may write it.
    pub fn root_only(self) -> bool {
        self.uid == 0 && self.mode & 0o022 == 0
    }
}

/// The owner of `path` on disk: a link's own (a link's permission bits
/// mean nothing, its owner and its folder decide), not its target's.
pub(super) fn owner_on_disk(path: &Path) -> Option<Owner> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).ok()?;
    let mode = if meta.file_type().is_symlink() { meta.mode() & !0o777 } else { meta.mode() };
    Some(Owner { uid: meta.uid(), mode })
}

/// Whether only root can change the file `rel` under the reading's root:
/// root alone can write it and every folder above it, so nothing the user
/// writes can swap it for another file. Unknown owners are the user's.
fn root_only(reading: &Reading, rel: &str) -> bool {
    let mut rel = rel.trim_matches('/');
    loop {
        if !(reading.owner)(&reading.root.path(rel)).is_some_and(Owner::root_only) {
            return false;
        }
        if rel.is_empty() {
            return true;
        }
        rel = rel.rsplit_once('/').map_or("", |(parent, _)| parent);
    }
}

/// The rows of the visible desktop entries in the application folders under
/// the root that no package owns. `packages` are the rows the package
/// sources listed: a package's recorded entries ([`App::entries`]) are its
/// own. An entry only root can change is the system's (removed through
/// pkexec); any other is the user's, wherever its folder is. Without rows of
/// the system's package database nothing tells who owns the system's
/// entries: only the user's are listed then.
pub(super) fn read(reading: &Reading, packages: &[App]) -> Vec<App> {
    let owned: HashSet<&str> = packages.iter().flat_map(|a| a.entries.iter().map(String::as_str)).collect();
    let native_read = packages.iter().any(|a| matches!(a.source, Source::Pacman | Source::Dpkg | Source::Rpm));
    let locales = name_locales(reading.env);
    let overrides = Overrides::read(reading, &locales);
    let mut apps = Vec::new();
    for dir in application_dirs(reading.env) {
        // Flatpak's and snapd's exported entries belong to their apps.
        if dir.contains("/flatpak/exports/") || dir.contains("/snapd/") {
            continue;
        }
        for entry in desktop_entries_in(reading.root, std::slice::from_ref(&dir)) {
            let Some(entry) = overrides.apply(entry.localized(&locales)) else { continue };
            if !entry.visible() || owned.contains(entry.path.as_str()) {
                continue;
            }
            let system = root_only(reading, &entry.path);
            if system && !native_read {
                continue;
            }
            apps.push(row(reading, &entry, !system));
        }
    }
    apps
}

/// The row of the hand-installed `entry`, of the user's own scope or of the
/// system's.
fn row(reading: &Reading, entry: &DesktopEntry, user_scope: bool) -> App {
    let root = reading.root;
    let path = root.path(&entry.path).display().to_string();
    // The program, when the entry names it by its full path.
    let program = entry.programs().into_iter().find(|p| p.starts_with('/')).map(|p| p.trim_start_matches('/').to_string());
    let mut files = vec![path.clone()];
    // Its AppImage goes with it only when it has the entry's scope: a
    // system entry (removed as root) never takes a file the user can write.
    let appimage = program.as_deref().filter(|p| p.to_lowercase().ends_with(".appimage") && root.probe(p));
    if let Some(program) = appimage.filter(|p| root_only(reading, p) != user_scope) {
        files.push(root.path(program).display().to_string());
    }
    let location = program.as_deref().and_then(|p| p.rsplit_once('/')).map(|(dir, _)| root.path(dir).display().to_string()).unwrap_or_default();
    App {
        key: Source::DesktopEntry.row_key(&path),
        name: row_name(Some(entry), entry.id.trim_end_matches(".desktop")),
        icon: entry.icon.clone(),
        location,
        source: Source::DesktopEntry,
        entry: path.clone(),
        package: path,
        user_scope,
        desktop_app: true,
        files,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::super::read_listing;
    use super::*;
    use crate::fs_root::fixture;
    use crate::platform::RecordingRunner;

    /// The environment of a user "me" whose data folders include Flatpak's
    /// and snapd's exports, and a folder of their own after the system's.
    fn env(name: &str) -> Option<String> {
        match name {
            "HOME" => Some("/home/me".into()),
            "XDG_DATA_DIRS" => Some("/home/me/.local/share/flatpak/exports/share:/var/lib/flatpak/exports/share:/usr/local/share:/usr/share:/var/lib/snapd/desktop:/home/me/.nix-profile/share".into()),
            _ => None,
        }
    }

    /// The owners of the fixture `root`: the user "me" (uid 1000) owns
    /// their home, root owns the rest; nothing is writable by others.
    fn owners(root: &FsRoot) -> impl Fn(&Path) -> Option<Owner> {
        let home = root.path("home/me");
        move |path| Some(Owner { uid: if path.starts_with(&home) { 1000 } else { 0 }, mode: 0o755 })
    }

    /// The desktop-entry rows of the fixture `root`, by key.
    fn entry_rows(root: &FsRoot, runner: &RecordingRunner) -> Vec<App> {
        let owner = owners(root);
        let mut apps: Vec<App> = read_listing(&Reading { root, runner, env: &env, owner: &owner }).apps.into_iter().filter(|a| a.source == Source::DesktopEntry).collect();
        apps.sort_by(|a, b| a.key.cmp(&b.key));
        apps
    }

    /// The row named `name`.
    fn named<'a>(apps: &'a [App], name: &str) -> &'a App {
        apps.iter().find(|a| a.name == name).unwrap_or_else(|| panic!("no row {name}"))
    }

    /// The file at `rel` under `root`, as the system names it.
    fn real(root: &FsRoot, rel: &str) -> String {
        root.path(rel).display().to_string()
    }

    #[test]
    fn entries_no_package_owns_are_listed_with_their_scope() {
        let root = fixture("installed-desktop");
        let runner = RecordingRunner::default();
        let apps = entry_rows(&root, &runner);
        let others: Vec<_> = runner.launches().into_iter().filter(|l| !matches!(l, crate::platform::Launch::Run { program, .. } if program == "snap")).collect();
        assert!(others.is_empty(), "read from the files, no command but snapd's own list: {others:?}");
        let shown: Vec<(&str, &str, bool)> = apps.iter().map(|a| (a.name.as_str(), a.icon.as_str(), a.user_scope)).collect();
        assert_eq!(shown, [("Some AppImage", "some-appimage", true), ("Nix Tool", "nix-tool", true), ("Tool", "tool", false), ("AppImage Launcher", "appimage-launcher", false)], "by path");
        let appimage = &apps[0];
        let entry = real(&root, "home/me/.local/share/applications/appimagekit-some.desktop");
        assert_eq!(appimage.key, format!("desktop\\{entry}"));
        assert_eq!(appimage.package, entry, "the queue's id: the entry's file");
        assert_eq!(appimage.location, real(&root, "home/me/Apps"), "Open location: the folder of its program");
        assert!(appimage.desktop_app, "always a desktop app");
        let tool = named(&apps, "Tool");
        assert_eq!(tool.location, real(&root, "opt/tool"));
        assert_eq!((appimage.folder(), tool.folder()), (Some(real(&root, "home/me/Apps")), Some(real(&root, "opt/tool"))), "Open location");
    }

    #[test]
    fn an_entry_in_a_folder_the_user_owns_is_theirs_wherever_the_folder_is_listed() {
        let apps = entry_rows(&fixture("installed-desktop"), &RecordingRunner::default());
        assert!(named(&apps, "Nix Tool").user_scope, "an XDG_DATA_DIRS folder after the first, but the user's own");
    }

    #[test]
    fn the_scope_follows_who_can_write_the_entry_and_every_folder_above_it() {
        let root = fixture("installed-desktop");
        let reading = |owner: &dyn Fn(&Path) -> Option<Owner>| root_only(&Reading { root: &root, runner: &RecordingRunner::default(), env: &env, owner }, "usr/share/applications/tool.desktop");
        let root_owned = |_: &Path| Some(Owner { uid: 0, mode: 0o755 });
        assert!(reading(&root_owned));
        let user_share = root.path("usr/share");
        assert!(!reading(&|p: &Path| Some(Owner { uid: if p == user_share { 1000 } else { 0 }, mode: 0o755 })), "a folder above it the user owns");
        assert!(!reading(&|p: &Path| Some(Owner { uid: 0, mode: if p == user_share { 0o777 } else { 0o755 } })), "a folder above it anyone can write");
        assert!(!reading(&|p: &Path| Some(Owner { uid: 0, mode: if p == user_share { 0o775 } else { 0o755 } })), "a folder above it its group can write");
        assert!(!reading(&|p: &Path| (p != user_share).then_some(Owner { uid: 0, mode: 0o755 })), "an owner that can't be read");
    }

    #[test]
    fn an_entry_owned_by_a_package_is_not_a_desktop_entry_row() {
        let apps = entry_rows(&fixture("installed-desktop"), &RecordingRunner::default());
        assert!(apps.iter().all(|a| a.name != "GNU Image Manipulation Program"), "gimp's package owns gimp.desktop");
    }

    #[test]
    fn hidden_flatpak_and_snap_entries_are_not_listed() {
        let names: Vec<String> = entry_rows(&fixture("installed-desktop"), &RecordingRunner::default()).into_iter().map(|a| a.name).collect();
        for absent in ["Hidden Tool", "Tool Helper", "Hidden AppImage", "Flathub App", "Snap App"] {
            assert!(!names.iter().any(|n| n == absent), "{absent} is listed: {names:?}");
        }
    }

    #[test]
    fn without_a_package_database_read_only_the_users_own_entries_are_listed() {
        let root = fixture("installed-desktop");
        let owner = owners(&root);
        let names: Vec<String> = read(&Reading { root: &root, runner: &RecordingRunner::default(), env: &env, owner: &owner }, &[]).into_iter().map(|a| a.name).collect();
        assert_eq!(names, ["Some AppImage", "Nix Tool"], "a system entry may be a package's that no reader listed");
    }

    #[test]
    fn uninstalling_trashes_the_entry_and_the_appimage_it_starts() {
        let root = fixture("installed-desktop");
        let apps = entry_rows(&root, &RecordingRunner::default());
        let files = |name: &str| named(&apps, name).files.clone();
        assert_eq!(files("Some AppImage"), [real(&root, "home/me/.local/share/applications/appimagekit-some.desktop"), real(&root, "home/me/Apps/Some.AppImage")]);
        assert_eq!(files("Tool"), [real(&root, "usr/share/applications/tool.desktop")], "a program that is not an AppImage stays");
    }

    #[test]
    fn a_system_entry_never_takes_an_appimage_the_user_owns() {
        let root = fixture("installed-desktop");
        let apps = entry_rows(&root, &RecordingRunner::default());
        let launcher = named(&apps, "AppImage Launcher");
        assert!(!launcher.user_scope);
        assert_eq!(launcher.files, [real(&root, "usr/share/applications/zz-appimage-launcher.desktop")], "root would trash the user's file");
    }

    #[test]
    fn an_entry_in_a_subfolder_is_listed_with_its_subfolder_based_id() {
        let root = fixture("desktop-subfolders");
        let apps = entry_rows(&root, &RecordingRunner::default());
        let shown: Vec<(&str, String)> = apps.iter().map(|a| (a.name.as_str(), a.package.clone())).collect();
        let file = |name: &str| real(&root, &format!("home/me/.local/share/applications/wine/Programs/{name}.desktop"));
        assert_eq!(shown, [("Notepad", file("Notepad")), ("wine-Programs-Untitled", file("Untitled"))], "without a name: its id, the subfolders joined by '-'");
    }

    #[test]
    fn a_user_copy_of_a_system_entry_is_not_a_hand_installed_entry() {
        let root = fixture("desktop-overrides");
        let apps = entry_rows(&root, &RecordingRunner::default());
        let users: Vec<&str> = apps.iter().filter(|a| a.package.starts_with(&real(&root, "home"))).map(|a| a.name.as_str()).collect();
        assert_eq!(users, ["My App"], "the user's gimp, vlc, firefox, kde4-kate and tool entries are copies of the system's");
    }

    #[test]
    fn a_hand_installed_entry_without_a_system_counterpart_is_still_listed() {
        let apps = entry_rows(&fixture("desktop-overrides"), &RecordingRunner::default());
        assert!(named(&apps, "My App").user_scope);
    }

    #[test]
    fn a_user_override_names_the_system_entry_row_it_overrides() {
        let root = fixture("desktop-overrides");
        let apps = entry_rows(&root, &RecordingRunner::default());
        assert_eq!(named(&apps, "My Tool").package, real(&root, "usr/share/applications/tool.desktop"), "no package owns tool.desktop");
    }

    /// Uninstalls the desktop-entry rows `apps` of the fixture: the
    /// commands run and the message.
    fn uninstall(apps: Vec<App>) -> (Vec<Vec<String>>, Option<(String, bool)>) {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(crate::platform::When::Arg("trash".into()), 0, "");
        let keys = apps.iter().map(|a| a.key.clone()).collect();
        let listed = apps.clone();
        let hub = Hub::new(ctx).with_registry(move || listed.clone());
        hub.lock().apps = apps;
        hub.uninstall(keys);
        crate::addons::until("the job ends", || hub.lock().busy.is_none() && !hub.running());
        let commands = runner
            .launches()
            .into_iter()
            .filter_map(|l| match l {
                crate::platform::Launch::Run { program, args, .. } => Some(std::iter::once(program).chain(args).collect()),
                _ => None,
            })
            .collect();
        let message = hub.lock().message.clone();
        (commands, message)
    }

    #[test]
    fn uninstalling_a_user_appimage_moves_both_files_to_the_trash_without_pkexec() {
        let root = fixture("installed-desktop");
        let apps = entry_rows(&root, &RecordingRunner::default());
        let (commands, message) = uninstall(vec![named(&apps, "Some AppImage").clone()]);
        let entry = real(&root, "home/me/.local/share/applications/appimagekit-some.desktop");
        let appimage = real(&root, "home/me/Apps/Some.AppImage");
        assert_eq!(commands, [vec!["gio".to_string(), "trash".into(), "--".into(), entry, appimage]], "no pkexec, no update check");
        assert_eq!(message, Some(("Some AppImage was uninstalled.".into(), false)));
    }

    #[test]
    fn uninstalling_an_entry_in_the_users_extra_data_folder_never_runs_pkexec() {
        let root = fixture("installed-desktop");
        let apps = entry_rows(&root, &RecordingRunner::default());
        let (commands, _) = uninstall(vec![named(&apps, "Nix Tool").clone()]);
        assert_eq!(commands, [vec!["gio".to_string(), "trash".into(), "--".into(), real(&root, "home/me/.nix-profile/share/applications/nix-tool.desktop")]]);
    }

    #[test]
    fn uninstalling_a_system_entry_asks_through_pkexec() {
        let root = fixture("installed-desktop");
        let apps = entry_rows(&root, &RecordingRunner::default());
        let (commands, _) = uninstall(vec![named(&apps, "Tool").clone()]);
        assert_eq!(commands[0], ["/usr/bin/pkexec", "/usr/bin/gio", "trash", "--", &real(&root, "usr/share/applications/tool.desktop")]);
    }

    /// Reads this PC's hand-installed desktop entries (read-only, no command).
    #[test]
    #[ignore]
    fn real_linux_lists_its_hand_installed_desktop_entries() {
        let apps: Vec<App> = super::super::read_apps(&FsRoot::system(), &crate::platform::SystemRunner).apps.into_iter().filter(|a| a.source == Source::DesktopEntry).collect();
        for a in &apps {
            println!("{:<40} {:<12} {:<60} {}", a.name, a.scope_label(), a.package, a.files.join(" "));
        }
        assert!(apps.iter().all(|a| a.desktop_app && a.files.first() == Some(&a.package)));
    }
}
