//! Tests for `crate::addons::installed_apps::apps::linux`.

use super::*;
use crate::fs_root::fixture;
use crate::platform::{RecordingRunner, When};

/// A root of its own under the system's temporary folder, removed by
/// the caller.
fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("upcm-unread-{tag}-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The unread sources of `listing`, by label.
fn unread(listing: &Listing) -> Vec<&'static str> {
    listing.unread.iter().map(|u| u.source.label()).collect()
}

#[test]
fn a_package_owning_an_entry_in_a_subfolder_is_a_desktop_app() {
    let root = fixture("desktop-subfolders");
    let listing = read_apps_in(&root, &RecordingRunner::default(), &|name| (name == "HOME").then(|| "/home/me".to_string()));
    let kate = listing.apps.iter().find(|a| a.key == "pacman\\kate").expect("kate's row");
    assert_eq!((kate.name.as_str(), kate.desktop_app), ("Kate", true));
    assert_eq!(kate.entry, root.path("usr/share/applications/kde4/kate.desktop").display().to_string());
}

/// The names of the package row "editor" and of the hand-installed
/// entry "notes" of the fixture, for a user "me" whose locale
/// variables are `vars`.
fn names_with_locale(vars: &[(&str, &str)]) -> (String, String) {
    let env = |name: &str| if name == "HOME" { Some("/home/me".to_string()) } else { vars.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string()) };
    let apps = read_apps_in(&fixture("desktop-localized"), &RecordingRunner::default(), &env).apps;
    let name = |found: &dyn Fn(&App) -> bool| apps.iter().find(|a| found(a)).map(|a| a.name.clone()).expect("the row");
    (name(&|a| a.key == "pacman\\editor"), name(&|a| a.source == Source::DesktopEntry && a.package.ends_with("/notes.desktop")))
}

fn names(editor: &str, notes: &str) -> (String, String) {
    (editor.to_string(), notes.to_string())
}

#[test]
fn with_an_italian_locale_rows_take_the_italian_name() {
    assert_eq!(names_with_locale(&[("LANG", "it_IT.UTF-8")]), names("Editor di testo", "Appunti"));
}

#[test]
fn with_a_locale_no_entry_has_a_name_for_rows_take_the_plain_name() {
    for vars in [&[("LANG", "de_DE.UTF-8")][..], &[("LANG", "C.UTF-8")], &[]] {
        assert_eq!(names_with_locale(vars), names("Text Editor", "Notes"), "{vars:?}");
    }
}

#[test]
fn a_locale_falls_back_from_its_country_to_its_language_then_to_the_plain_name() {
    assert_eq!(names_with_locale(&[("LANG", "pt_BR.UTF-8")]).0, "Editor de textos", "Name[pt_BR]");
    assert_eq!(names_with_locale(&[("LANG", "pt_PT.UTF-8")]).0, "Editor de texto", "no Name[pt_PT]: Name[pt]");
    assert_eq!(names_with_locale(&[("LANG", "sr_RS@latin")]).0, "Uređivač teksta", "no Name[sr_RS@latin] nor Name[sr_RS]: Name[sr@latin]");
    assert_eq!(names_with_locale(&[("LANG", "sr_RS.UTF-8")]).0, "Уређивач текста", "Name[sr]");
    assert_eq!(names_with_locale(&[("LANG", "pt_BR.UTF-8")]).1, "Notes", "no Name[pt_BR] nor Name[pt]: Name");
}

#[test]
fn the_messages_locale_is_lc_all_else_lc_messages_else_lang() {
    assert_eq!(names_with_locale(&[("LANG", "de_DE.UTF-8"), ("LC_MESSAGES", "it_IT.UTF-8")]).0, "Editor di testo");
    assert_eq!(names_with_locale(&[("LANG", "it_IT.UTF-8"), ("LC_MESSAGES", "it_IT.UTF-8"), ("LC_ALL", "pt_BR.UTF-8")]).0, "Editor de textos");
    assert_eq!(names_with_locale(&[("LANG", "it_IT.UTF-8"), ("LC_MESSAGES", "")]).0, "Editor di testo", "an empty variable is not set");
}

/// (name, desktop app) of the pacman row of `package` in the fixture
/// whose user "me" has a menu editor's copies of the system's entries.
fn overridden(package: &str) -> (String, bool) {
    let env = |name: &str| (name == "HOME").then(|| "/home/me".to_string());
    let apps = read_apps_in(&fixture("desktop-overrides"), &RecordingRunner::default(), &env).apps;
    let a = apps.iter().find(|a| a.key == format!("pacman\\{package}")).unwrap_or_else(|| panic!("no row {package}"));
    (a.name.clone(), a.desktop_app)
}

#[test]
fn a_user_override_that_hides_its_entry_hides_the_package_from_the_desktop_apps_view() {
    assert_eq!(overridden("gimp"), ("gimp".into(), false), "Hidden=true");
    assert_eq!(overridden("vlc"), ("vlc".into(), false), "NoDisplay=true");
}

#[test]
fn a_user_override_names_the_package_row_it_overrides() {
    assert_eq!(overridden("firefox"), ("My Firefox".into(), true));
    assert_eq!(overridden("kate"), ("Kate (mine)".into(), true), "by id: kde4/kate.desktop is kde4-kate.desktop");
}

#[test]
fn a_source_whose_records_cannot_be_read_is_named_and_the_others_are_listed() {
    let dir = scratch("pacman");
    // pacman's local database is a file, not a folder; dpkg's status file reads.
    std::fs::create_dir_all(dir.join("var/lib/pacman")).unwrap();
    std::fs::write(dir.join("var/lib/pacman/local"), "").unwrap();
    std::fs::create_dir_all(dir.join("var/lib/dpkg")).unwrap();
    std::fs::write(dir.join("var/lib/dpkg/status"), "Package: tool\nStatus: install ok installed\nVersion: 1\n").unwrap();
    let listing = read_apps(&FsRoot::at(&dir), &RecordingRunner::default());
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(listing.apps.iter().map(|a| a.key.as_str()).collect::<Vec<_>>(), ["dpkg\\tool"], "dpkg's rows are still listed");
    assert_eq!(unread(&listing), ["pacman"]);
    assert!(listing.unread[0].why.contains("local database"), "{:?}", listing.unread);
    assert!(!listing.no_source);
}

#[test]
fn a_failed_query_command_is_a_read_failure_too() {
    let runner = RecordingRunner::default();
    runner.prepare(When::Arg("-qa".into()), 1, "error: rpmdb: damaged header #42 retrieved -- skipping.\n");
    let listing = read_apps(&fixture("installed-rpm"), &runner);
    assert_eq!(unread(&listing), ["dnf/zypper"]);
    assert!(listing.unread[0].why.contains("damaged header #42"), "{:?}", listing.unread);
    assert!(listing.apps.iter().all(|a| a.source != Source::Rpm));
}

#[test]
fn the_hub_keeps_what_the_read_could_not_read_for_the_page() {
    let (ctx, _) = AddonContext::recording();
    let unread = vec![Unread { source: Source::Snap, why: "snap did not start".into() }];
    let listing = Listing { apps: Vec::new(), unread: unread.clone(), no_source: false };
    let hub = Hub::new(ctx).with_registry(move || listing.clone());
    hub.refresh();
    crate::addons::until("the list is read", || !hub.lock().listing && !hub.lock().listed_at.is_empty());
    assert_eq!(hub.lock().unread, unread);
}

#[test]
fn a_snap_list_is_still_read_when_the_users_locale_is_not_english() {
    let english = "Name      Version  Rev   Tracking         Publisher  Notes\nfirefox   122.0-2  3779  latest/stable/…  mozilla✓   -\n";
    let italian = "Nome      Versione  Rev   Tracciamento     Editore    Note\nfirefox   122.0-2   3779  latest/stable/…  mozilla✓   -\n";
    let runner = RecordingRunner::default();
    runner.prepare_translated(When::Arg("list".into()), 0, english, italian);
    let listing = read_apps(&fixture("installed-snap"), &runner);
    let snaps: Vec<&str> = listing.apps.iter().filter(|a| a.source == Source::Snap).map(|a| a.key.as_str()).collect();
    assert_eq!(snaps, ["snap\\firefox"], "unread: {:?}", listing.unread);
}

#[test]
fn every_command_whose_output_is_read_runs_in_the_fixed_locale() {
    let reading = RecordingRunner::default();
    // rpm lists its packages, so the owners of the entries are asked too.
    reading.prepare(When::Arg("-qa".into()), 0, "");
    for root in ["installed-rpm", "installed-snap"] {
        read_apps(&fixture(root), &reading);
    }
    let row = |source: Source, user_scope: bool| App { key: format!("{}\\tool", source.label()), package: "tool".into(), source, user_scope, installation: if user_scope { Installation::User } else { Installation::System }, ..Default::default() };
    let mut apps = [Source::Pacman, Source::Dpkg, Source::Rpm, Source::Snap, Source::Flatpak].map(|s| row(s, false)).to_vec();
    apps.push(row(Source::Flatpak, true));
    apps.push(App { installation: Installation::Named { id: "sdcard".into(), name: "SD card".into() }, ..row(Source::Flatpak, false) });
    let mut runs: Vec<crate::platform::Launch> = reading.launches();
    // Each rpm front end's check: dnf's, yum's and zypper's systems.
    for programs in ["root-programs", "root-programs-yum", "root-programs-zypper"] {
        let (ctx, checking) = AddonContext::recording();
        updates(&ctx.with_programs(fixture(programs)), &mut apps.clone());
        runs.extend(checking.launches());
    }
    let programs: std::collections::BTreeSet<String> = runs
        .iter()
        .filter_map(|l| match l {
            crate::platform::Launch::Run { program, .. } => Some(program.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(programs.into_iter().collect::<Vec<_>>(), ["/usr/bin/dnf", "/usr/bin/yum", "/usr/sbin/zypper", "apt-get", "checkupdates", "flatpak", "rpm", "snap"], "every reading and every update check");
    // rpm's "is not owned by any package" and yum's cached check are
    // read in English too.
    let ran = |program: &str, first: &[&str]| {
        runs.iter().any(|l| matches!(l, crate::platform::Launch::Run { program: p, args, .. } if p == program && args.iter().zip(first).all(|(a, b)| a == b) && args.len() >= first.len()))
    };
    assert!(ran("rpm", &["-qf", "--queryformat"]), "rpm's owners of the desktop entries: {runs:?}");
    assert!(ran("/usr/bin/yum", &["-C", "-q", "check-update"]), "yum's cached check: {runs:?}");
    assert!(
        runs.iter().any(|l| matches!(l, crate::platform::Launch::Run { args, .. } if args.iter().any(|a| a == "--installation=sdcard"))),
        "a Flatpak installation is asked too: {runs:?}"
    );
    for run in runs {
        assert!(matches!(run, crate::platform::Launch::Run { untranslated: true, .. }), "{run:?}");
    }
}

#[test]
fn no_source_on_the_pc_is_told_apart_from_sources_that_list_nothing() {
    let runner = RecordingRunner::default();
    let none = read_apps(&fixture("desktop"), &runner);
    assert!(none.no_source && none.unread.is_empty(), "no package source: {:?}", none.unread);
    let dir = scratch("empty-dpkg");
    std::fs::create_dir_all(dir.join("var/lib/dpkg")).unwrap();
    std::fs::write(dir.join("var/lib/dpkg/status"), "\n").unwrap();
    let empty = read_apps(&FsRoot::at(&dir), &runner);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!empty.no_source && empty.apps.is_empty() && empty.unread.is_empty(), "dpkg is there and lists nothing: {:?}", empty.unread);
}

/// The rows of the fixture `name`, read for a user without a home.
fn rows_of(name: &str, runner: &RecordingRunner) -> Vec<App> {
    read_apps_in(&fixture(name), runner, &|_| None).apps
}

fn row<'a>(apps: &'a [App], key: &str) -> &'a App {
    apps.iter().find(|a| a.key == key).unwrap_or_else(|| panic!("no row {key}: {:?}", apps.iter().map(|a| &a.key).collect::<Vec<_>>()))
}

/// The Flatpak and hand-installed rows of `apps` are there and offer
/// their actions.
fn others_keep_their_actions(apps: &[App]) {
    for source in [Source::Flatpak, Source::DesktopEntry] {
        let rows: Vec<&App> = apps.iter().filter(|a| a.source == source).collect();
        assert!(!rows.is_empty(), "{source:?} rows are listed");
        assert!(rows.iter().all(|a| a.uninstall_blocker().is_none()), "{source:?}: {:?}", rows.iter().map(|a| a.uninstall_blocker()).collect::<Vec<_>>());
    }
}

#[test]
fn on_an_rpm_ostree_system_rpm_rows_belong_to_the_system_image() {
    let runner = RecordingRunner::default();
    runner.prepare(When::Arg("-qa".into()), 0, "firefox\t133.0-1.fc41\tx86_64\tFedora Project\tFedora Project\t250000000\t1733011200\n");
    runner.prepare(When::Arg("-qf".into()), 1, "/usr/share/applications/firefox.desktop\tfirefox\nfile /usr/share/applications/some-appimage.desktop is not owned by any package\n");
    let mut apps = rows_of("installed-image-ostree", &runner);
    assert_eq!(row(&apps, "rpm\\firefox").uninstall_blocker().as_deref(), Some("Firefox is part of the system image: it can't be uninstalled or updated here."));
    others_keep_their_actions(&apps);
    assert_eq!(rpm_updates_offered(&mut apps), Vec::<String>::new(), "no Update either");
}

/// The rpm rows of `apps` given a newer version, every front end's
/// cached check reporting a newer firefox.
fn rpm_updates_offered(apps: &mut [App]) -> Vec<String> {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("check-update".into()), 100, "firefox.x86_64    134.0-1    updates\n");
    runner.prepare(When::Arg("list-updates".into()), 0, "v | Main | firefox | 133.0-1.1 | 134.0-1.1 | x86_64\n");
    updates(&ctx, apps);
    apps.iter().filter(|a| a.source == Source::Rpm && a.has_update()).map(|a| a.key.clone()).collect()
}

#[test]
fn on_a_read_only_package_root_zypper_rows_offer_no_uninstall_and_no_update() {
    let runner = RecordingRunner::default();
    runner.prepare(When::Arg("-qa".into()), 0, "firefox\t133.0-1.1\tx86_64\topenSUSE\topenSUSE\t250000000\t1733011200\n");
    let mut apps = rows_of("installed-image-zypper", &runner);
    assert_eq!(row(&apps, "rpm\\firefox").uninstall_blocker().as_deref(), Some("firefox is part of the system image: it can't be uninstalled or updated here."), "zypper is installed, but /usr is read-only");
    assert_eq!(rpm_updates_offered(&mut apps), Vec::<String>::new());
}

#[test]
fn on_a_read_only_package_root_package_rows_offer_no_action_and_say_why() {
    let apps = rows_of("installed-image-pacman", &RecordingRunner::default());
    assert_eq!(row(&apps, "pacman\\firefox").uninstall_blocker().as_deref(), Some("Firefox is part of the system image: it can't be uninstalled or updated here."));
    let pacman: Vec<&App> = apps.iter().filter(|a| a.source == Source::Pacman).collect();
    assert!(pacman.iter().all(|a| a.uninstall_blocker().is_some_and(|b| b.ends_with("is part of the system image: it can't be uninstalled or updated here."))));
    others_keep_their_actions(&apps);
    let writable = rows_of("installed-pacman", &RecordingRunner::default());
    assert!(writable.iter().all(|a| a.uninstall_blocker().is_none()), "a package root that is not read-only");
}

#[test]
fn a_system_image_package_is_never_offered_an_update() {
    let mut apps = rows_of("installed-image-pacman", &RecordingRunner::default());
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Nth(0), 0, "firefox 133.0-1 -> 134.0-1\n");
    updates(&ctx, &mut apps);
    let offered: Vec<&str> = apps.iter().filter(|a| a.source == Source::Pacman && a.has_update()).map(|a| a.key.as_str()).collect();
    assert!(offered.is_empty(), "{offered:?}");
}
