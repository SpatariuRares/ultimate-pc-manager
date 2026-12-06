//! Hand-installed desktop entries (spec #271, #276): AppImages and other
//! programs whose desktop entry no package owns, read from the XDG
//! application folders through an [`FsRoot`].

use super::*;
use std::collections::HashSet;
use std::path::Path;

/// Who owns a file or folder, its group and its permission bits: what tells
/// who can change it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Owner {
    pub uid: u32,
    pub gid: u32,
    pub mode: u32,
    /// It is, or a link to, a file of a read-only store (Nix's, Guix's)
    /// that only the store's own tool changes.
    pub store: bool,
}

/// The user reading the entries: their user id and every group they are in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct User {
    pub uid: u32,
    pub groups: Vec<u32>,
}

impl User {
    /// The user this app runs as.
    pub fn current() -> User {
        // SAFETY: plain queries of this process's own identity; getgroups
        // writes at most the length it is given.
        let (uid, gid) = unsafe { (libc::geteuid(), libc::getegid()) };
        let count = unsafe { libc::getgroups(0, std::ptr::null_mut()) }.max(0);
        let mut groups = vec![0 as libc::gid_t; count as usize];
        let count = unsafe { libc::getgroups(count, groups.as_mut_ptr()) }.max(0);
        groups.truncate(count as usize);
        groups.push(gid);
        User { uid, groups }
    }
}

impl Owner {
    /// Whether `user` may add and remove files in it, as a folder: its
    /// owner's, its group's or the others' write and search bits, by who
    /// the user is (root may always).
    fn changeable_by(self, user: &User) -> bool {
        let bits = if user.uid == 0 {
            return true;
        } else if self.uid == user.uid {
            self.mode >> 6
        } else if user.groups.contains(&self.gid) {
            self.mode >> 3
        } else {
            self.mode
        };
        bits & 0o3 == 0o3
    }
}

/// The owner of `path` on disk: a link's own (a link's permission bits
/// mean nothing, its owner and its folder decide), not its target's; it is
/// in a store when its real path is.
pub(super) fn owner_on_disk(path: &Path) -> Option<Owner> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).ok()?;
    let mode = if meta.file_type().is_symlink() { meta.mode() & !0o777 } else { meta.mode() };
    let store = std::fs::canonicalize(path).is_ok_and(|real| in_store(&real));
    Some(Owner { uid: meta.uid(), gid: meta.gid(), mode, store })
}

/// Whether the real path `path` is in a read-only store: Nix's or Guix's.
fn in_store(path: &Path) -> bool {
    path.starts_with("/nix/store") || path.starts_with("/gnu/store")
}

/// Who can remove a hand-installed file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Removal {
    /// The user, without root.
    User,
    /// Root alone: no folder above it is one the user can change.
    System,
    /// Neither: another user owns it or a folder above it.
    OtherUser,
    /// Neither: it is in a read-only store.
    Store,
    /// Neither safely: only root can remove it, but the user can change a
    /// folder above it, so the file root would remove could be swapped.
    Unsafe,
}

/// Who can remove the file `rel` under the reading's root, by the folder
/// it is in (its write bits, and a sticky folder's owners) and every folder
/// above it. Unknown owners are the user's.
fn removal(reading: &Reading, rel: &str) -> Removal {
    let owner = |rel: &str| (reading.owner)(&reading.root.path(rel));
    let parent = |rel: &str| rel.rsplit_once('/').map_or("", |(parent, _)| parent).to_string();
    let user = reading.user;
    let rel = rel.trim_matches('/');
    let Some(file) = owner(rel) else { return Removal::User };
    if file.store {
        return Removal::Store;
    }
    let mut dir = parent(rel);
    let Some(folder) = owner(&dir) else { return Removal::User };
    let sticky = folder.mode & 0o1000 != 0;
    if folder.changeable_by(user) && (!sticky || user.uid == 0 || [folder.uid, file.uid].contains(&user.uid)) {
        return Removal::User;
    }
    let others = |o: Owner| o.uid != 0 && o.uid != user.uid;
    let mut other_user = others(file);
    let mut changeable = false;
    loop {
        let Some(folder) = owner(&dir) else { return Removal::User };
        other_user |= others(folder);
        changeable |= folder.uid != 0 || folder.changeable_by(user);
        if dir.is_empty() {
            break;
        }
        dir = parent(&dir);
    }
    if other_user {
        Removal::OtherUser
    } else if changeable {
        Removal::Unsafe
    } else {
        Removal::System
    }
}

impl Removal {
    /// Why `name` offers no Uninstall, when it does not.
    fn blocker(self, name: &str) -> Option<String> {
        match self {
            Removal::User | Removal::System => None,
            Removal::OtherUser => Some(format!("{name} belongs to another user: only they can uninstall it.")),
            Removal::Store => Some(format!("{name} is in a read-only store, such as Nix's: the tool that installed it removes it.")),
            Removal::Unsafe => Some(format!("Only root can remove {name}, but from a folder you can change: it is not removed as root from there.")),
        }
    }
}

/// The rows of the visible desktop entries in the application folders under
/// the root that no package owns. `packages` are the rows the package
/// sources listed: a package's recorded entries ([`App::entries`]) are its
/// own. An entry the user can remove is removed by them, wherever its
/// folder is; one only root can is removed through pkexec; any other
/// offers no Uninstall and says why. Its scope is the folder's: the user's
/// in their own folders, else the machine's. Without rows of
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
            let scope = removal(reading, &entry.path);
            if scope == Removal::System && !native_read {
                continue;
            }
            apps.push(row(reading, &entry, scope));
        }
    }
    apps
}

/// Whether the file `rel` under the root is in one of the user's own
/// folders: their home, or their data folder wherever it is.
fn in_users_folder(reading: &Reading, rel: &str) -> bool {
    let data = user_application_dir(reading.env).and_then(|d| d.rsplit_once('/').map(|(data, _)| data.to_string()));
    let home = (reading.env)("HOME").filter(|h| !h.is_empty());
    let rel = rel.trim_start_matches('/');
    [home, data].into_iter().flatten().any(|dir| {
        let dir = dir.trim_matches('/');
        !dir.is_empty() && rel.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'))
    })
}

/// The row of the hand-installed `entry`, which `scope` removes.
fn row(reading: &Reading, entry: &DesktopEntry, scope: Removal) -> App {
    let root = reading.root;
    let path = root.path(&entry.path).display().to_string();
    // The program, when the entry names it by its full path.
    let program = entry.programs().into_iter().find(|p| p.starts_with('/')).map(|p| p.trim_start_matches('/').to_string());
    let mut files = vec![path.clone()];
    // Its AppImage goes with it only when the same one removes it: a
    // system entry (removed as root) never takes a file the user can write.
    let appimage = program.as_deref().filter(|p| p.to_lowercase().ends_with(".appimage") && root.probe(p));
    if let Some(program) = appimage.filter(|p| removal(reading, p) == scope) {
        files.push(root.path(program).display().to_string());
    }
    let name = row_name(Some(entry), entry.id.trim_end_matches(".desktop"));
    let location = program.as_deref().and_then(|p| p.rsplit_once('/')).map(|(dir, _)| root.path(dir).display().to_string()).unwrap_or_default();
    App {
        key: Source::DesktopEntry.row_key(&path),
        blocked: scope.blocker(&name).unwrap_or_default(),
        name,
        icon: entry.icon.clone(),
        location,
        source: Source::DesktopEntry,
        entry: path.clone(),
        package: path,
        user_scope: in_users_folder(reading, &entry.path),
        installation: if scope == Removal::User { Installation::User } else { Installation::System },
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

    /// The user "me": uid 1000, in their own group (1000) only.
    fn me() -> User {
        User { uid: 1000, groups: vec![1000] }
    }

    /// A file or folder of `uid` and its group `gid`, with the permission bits `mode`.
    fn owned(uid: u32, gid: u32, mode: u32) -> Option<Owner> {
        Some(Owner { uid, gid, mode, store: false })
    }

    /// The owners of the fixture `root`: the user "me" (uid 1000) owns
    /// their home, root owns the rest; nothing is writable by others.
    fn owners(root: &FsRoot) -> impl Fn(&Path) -> Option<Owner> {
        let home = root.path("home/me");
        move |path| if path.starts_with(&home) { owned(1000, 1000, 0o755) } else { owned(0, 0, 0o755) }
    }

    /// The desktop-entry rows of the fixture `root`, by key.
    fn entry_rows(root: &FsRoot, runner: &RecordingRunner) -> Vec<App> {
        rows_for(root, runner, &owners(root), &me())
    }

    /// The desktop-entry rows of the fixture `root` read by `user`, `owner`
    /// telling who owns each file, by key.
    fn rows_for(root: &FsRoot, runner: &RecordingRunner, owner: &dyn Fn(&Path) -> Option<Owner>, user: &User) -> Vec<App> {
        let mut apps: Vec<App> = read_listing(&Reading { root, runner, env: &env, owner, user }).apps.into_iter().filter(|a| a.source == Source::DesktopEntry).collect();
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
        let reading = |owner: &dyn Fn(&Path) -> Option<Owner>| removal(&Reading { root: &root, runner: &RecordingRunner::default(), env: &env, owner, user: &me() }, "usr/share/applications/tool.desktop");
        assert_eq!(reading(&|_: &Path| owned(0, 0, 0o755)), Removal::System);
        let user_share = root.path("usr/share");
        let apps = root.path("usr/share/applications");
        assert_eq!(reading(&|p: &Path| if p == user_share { owned(1000, 1000, 0o755) } else { owned(0, 0, 0o755) }), Removal::Unsafe, "a folder above it the user owns");
        assert_eq!(reading(&|p: &Path| owned(0, 0, if p == user_share { 0o777 } else { 0o755 })), Removal::Unsafe, "a folder above it anyone can write");
        assert_eq!(reading(&|p: &Path| owned(0, 0, if p == user_share { 0o775 } else { 0o755 })), Removal::System, "a folder above it a group the user is not in can write");
        assert_eq!(reading(&|p: &Path| owned(0, 0, if p == apps { 0o777 } else { 0o755 })), Removal::User, "its folder anyone can write");
        assert_eq!(reading(&|p: &Path| if p == apps { owned(0, 0, 0o1777) } else { owned(0, 0, 0o755) }), Removal::Unsafe, "a sticky folder anyone can write: the user removes only their own files there, and root does not remove from it");
        assert_eq!(reading(&|p: &Path| (p != user_share).then_some(Owner { uid: 0, gid: 0, mode: 0o755, store: false })), Removal::User, "an owner that can't be read");
    }

    #[test]
    fn an_entry_in_a_group_writable_folder_is_the_users_only_if_they_are_in_its_group() {
        let root = fixture("installed-desktop");
        let home = root.path("home/me");
        // Debian's /usr/local: root:staff (gid 50), its group may write it.
        let staff = root.path("usr/share/applications");
        let owner = move |p: &Path| if p.starts_with(&home) { owned(1000, 1000, 0o755) } else if p == staff { owned(0, 50, 0o2775) } else { owned(0, 0, 0o755) };
        let tool = |user: &User| named(&rows_for(&root, &RecordingRunner::default(), &owner, user), "Tool").clone();
        let outsider = tool(&me());
        assert_eq!(outsider.installation, Installation::System, "not in staff: only root can remove it");
        let (commands, _) = uninstall(vec![outsider]);
        assert_eq!(commands[0][..2], ["/usr/bin/pkexec", "/usr/bin/gio"]);
        let member = tool(&User { uid: 1000, groups: vec![1000, 50] });
        assert_eq!(member.installation, Installation::User, "in staff: theirs to remove");
        assert_eq!(member.scope_label(), "Machine", "in a folder of the system's, all the same");
        let (commands, _) = uninstall(vec![member]);
        assert_eq!(commands, [vec!["gio".to_string(), "trash".into(), "--".into(), real(&root, "usr/share/applications/tool.desktop")]]);
    }

    #[test]
    fn an_entry_another_user_owns_offers_no_uninstall_and_says_why() {
        let root = fixture("installed-desktop");
        let home = root.path("home/me");
        let theirs = root.path("usr/share/applications");
        let owner = move |p: &Path| if p.starts_with(&home) { owned(1000, 1000, 0o755) } else if p.starts_with(&theirs) { owned(1001, 1001, 0o755) } else { owned(0, 0, 0o755) };
        let tool = named(&rows_for(&root, &RecordingRunner::default(), &owner, &me()), "Tool").clone();
        assert_eq!(tool.uninstall_blocker().as_deref(), Some("Tool belongs to another user: only they can uninstall it."));
        let (commands, message) = uninstall(vec![tool]);
        assert!(commands.is_empty(), "{commands:?}");
        assert_eq!(message, Some(("Tool belongs to another user: only they can uninstall it.".into(), true)));
    }

    #[test]
    fn an_entry_in_a_read_only_store_offers_no_uninstall_and_says_why() {
        let root = fixture("installed-desktop");
        let home = root.path("home/me");
        // ~/.nix-profile's entries are links into /nix/store.
        let linked = root.path("home/me/.nix-profile/share/applications/nix-tool.desktop");
        let owner = move |p: &Path| if p == linked { Some(Owner { uid: 1000, gid: 1000, mode: 0o120000, store: true }) } else if p.starts_with(&home) { owned(1000, 1000, 0o755) } else { owned(0, 0, 0o755) };
        let nix = named(&rows_for(&root, &RecordingRunner::default(), &owner, &me()), "Nix Tool").clone();
        let why = "Nix Tool is in a read-only store, such as Nix's: the tool that installed it removes it.";
        assert_eq!(nix.uninstall_blocker().as_deref(), Some(why));
        assert_eq!(nix.scope_label(), "Current user", "the scope follows the folder it sits in, the user's own");
        let (commands, message) = uninstall(vec![nix]);
        assert!(commands.is_empty(), "{commands:?}");
        assert_eq!(message, Some((why.into(), true)));
    }

    #[test]
    fn a_file_whose_real_path_is_in_nix_or_guix_store_is_in_a_read_only_store() {
        assert!(in_store(Path::new("/nix/store/abc-tool/share/applications/tool.desktop")));
        assert!(in_store(Path::new("/gnu/store/abc-tool/share/applications/tool.desktop")));
        assert!(!in_store(Path::new("/home/me/.nix-profile/share/applications/tool.desktop")));
        assert!(!in_store(Path::new("/nix/var/nix/profiles/default")));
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
        let names: Vec<String> = read(&Reading { root: &root, runner: &RecordingRunner::default(), env: &env, owner: &owner, user: &me() }, &[]).into_iter().map(|a| a.name).collect();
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
