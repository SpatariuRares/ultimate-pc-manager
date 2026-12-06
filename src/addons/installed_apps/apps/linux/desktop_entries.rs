//! Hand-installed desktop entries (spec #271, #276): AppImages and other
//! programs whose desktop entry no package owns, read from the XDG
//! application folders through an [`FsRoot`].

use super::*;
use std::collections::HashSet;

/// The rows of the visible desktop entries in the user's application
/// folders under the root that no package owns. `packages` are the rows the
/// package sources listed: a package's recorded entries
/// ([`App::entries`]) are its own. Without rows of the system's package
/// database nothing tells who owns the system folders' entries: only the
/// user's own folder is listed then.
pub(super) fn read(reading: &Reading, packages: &[App]) -> Vec<App> {
    let (root, env) = (reading.root, reading.env);
    let owned: HashSet<&str> = packages.iter().flat_map(|a| a.entries.iter().map(String::as_str)).collect();
    let native_read = packages.iter().any(|a| matches!(a.source, Source::Pacman | Source::Dpkg | Source::Rpm));
    let dirs = application_dirs(env);
    // The user's own folder comes first when the environment names it.
    let has_home = ["XDG_DATA_HOME", "HOME"].iter().any(|n| env(n).is_some_and(|v| !v.is_empty()));
    let mut apps = Vec::new();
    for (i, dir) in dirs.iter().enumerate() {
        let user_scope = has_home && i == 0;
        // Flatpak's and snapd's exported entries belong to their apps.
        if (!user_scope && !native_read) || dir.contains("/flatpak/exports/") || dir.contains("/snapd/") {
            continue;
        }
        for entry in desktop_entries_in(root, std::slice::from_ref(dir)) {
            if !entry.visible() || owned.contains(entry.path.as_str()) {
                continue;
            }
            apps.push(row(root, &entry, user_scope));
        }
    }
    apps
}

/// The row of the hand-installed `entry`.
fn row(root: &FsRoot, entry: &DesktopEntry, user_scope: bool) -> App {
    let path = root.path(&entry.path).display().to_string();
    let file_name = entry.path.rsplit('/').next().unwrap_or_default();
    // The program, when the entry names it by its full path.
    let program = entry.programs().into_iter().find(|p| p.starts_with('/')).map(|p| p.trim_start_matches('/').to_string());
    let mut files = vec![path.clone()];
    if let Some(program) = program.as_deref().filter(|p| p.to_lowercase().ends_with(".appimage") && root.probe(p)) {
        files.push(root.path(program).display().to_string());
    }
    let location = program.as_deref().and_then(|p| p.rsplit_once('/')).map(|(dir, _)| root.path(dir).display().to_string()).unwrap_or_default();
    App {
        key: Source::DesktopEntry.row_key(&path),
        name: row_name(Some(entry), file_name.trim_end_matches(".desktop")),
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
    use super::super::read_apps_in;
    use super::*;
    use crate::fs_root::fixture;
    use crate::platform::RecordingRunner;

    /// The environment of a user "me" whose data folders include Flatpak's
    /// and snapd's exports.
    fn env(name: &str) -> Option<String> {
        match name {
            "HOME" => Some("/home/me".into()),
            "XDG_DATA_DIRS" => Some("/home/me/.local/share/flatpak/exports/share:/var/lib/flatpak/exports/share:/usr/local/share:/usr/share:/var/lib/snapd/desktop".into()),
            _ => None,
        }
    }

    /// The desktop-entry rows of the fixture `name`, by key.
    fn entry_rows(root: &FsRoot, runner: &RecordingRunner) -> Vec<App> {
        let mut apps: Vec<App> = read_apps_in(root, runner, &env).apps.into_iter().filter(|a| a.source == Source::DesktopEntry).collect();
        apps.sort_by(|a, b| a.key.cmp(&b.key));
        apps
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
        assert_eq!(shown, [("Some AppImage", "some-appimage", true), ("Tool", "tool", false)], "the user's folder first (its path sorts first)");
        let appimage = &apps[0];
        let entry = real(&root, "home/me/.local/share/applications/appimagekit-some.desktop");
        assert_eq!(appimage.key, format!("desktop\\{entry}"));
        assert_eq!(appimage.package, entry, "the queue's id: the entry's file");
        assert_eq!(appimage.location, real(&root, "home/me/Apps"), "Open location: the folder of its program");
        assert!(appimage.desktop_app, "always a desktop app");
        assert_eq!(apps[1].location, real(&root, "opt/tool"));
        assert_eq!((appimage.folder(), apps[1].folder()), (Some(real(&root, "home/me/Apps")), Some(real(&root, "opt/tool"))), "Open location");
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
        let names: Vec<String> = read(&Reading { root: &fixture("installed-desktop"), runner: &RecordingRunner::default(), env: &env }, &[]).into_iter().map(|a| a.name).collect();
        assert_eq!(names, ["Some AppImage"], "a system entry may be a package's that no reader listed");
    }

    #[test]
    fn uninstalling_trashes_the_entry_and_the_appimage_it_starts() {
        let root = fixture("installed-desktop");
        let apps = entry_rows(&root, &RecordingRunner::default());
        let files = |a: &App| a.files.clone();
        assert_eq!(files(&apps[0]), [real(&root, "home/me/.local/share/applications/appimagekit-some.desktop"), real(&root, "home/me/Apps/Some.AppImage")]);
        assert_eq!(files(&apps[1]), [real(&root, "usr/share/applications/tool.desktop")], "a program that is not an AppImage stays");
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
        let (commands, message) = uninstall(vec![apps[0].clone()]);
        let entry = real(&root, "home/me/.local/share/applications/appimagekit-some.desktop");
        let appimage = real(&root, "home/me/Apps/Some.AppImage");
        assert_eq!(commands, [vec!["gio".to_string(), "trash".into(), "--".into(), entry, appimage]], "no pkexec, no update check");
        assert_eq!(message, Some(("Some AppImage was uninstalled.".into(), false)));
    }

    #[test]
    fn uninstalling_a_system_entry_asks_through_pkexec() {
        let root = fixture("installed-desktop");
        let apps = entry_rows(&root, &RecordingRunner::default());
        let (commands, _) = uninstall(vec![apps[1].clone()]);
        assert_eq!(commands[0], ["pkexec", "gio", "trash", "--", &real(&root, "usr/share/applications/tool.desktop")]);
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
