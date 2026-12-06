//! pacman's local database (Arch, Manjaro, CachyOS…): the packages pacman
//! installed, AUR packages among them, read from the database's files.

use super::*;

/// pacman's database folder when its configuration sets none.
const DB_PATH: &str = "/var/lib/pacman/";

/// pacman's configuration, where `DBPath` may move its database.
const CONF: &str = "etc/pacman.conf";

/// pacman's local database (relative to the root): `local` in the folder
/// `DBPath` of pacman.conf's `[options]` names, else in the default one.
/// One folder per installed package, its `desc` file holding the
/// package's details.
fn local_database(root: &FsRoot) -> String {
    let conf = root.read(CONF).unwrap_or_default();
    let mut options = false;
    let mut db_path = DB_PATH;
    // pacman ends a line at '#'.
    for line in conf.lines().map(|l| l.split('#').next().unwrap_or_default().trim()) {
        if line.starts_with('[') {
            options = line == "[options]";
        } else if let Some((key, value)) = line.split_once('=').filter(|_| options) {
            if key.trim() == "DBPath" && !value.trim().is_empty() {
                db_path = value.trim();
            }
        }
    }
    format!("{}/local", db_path.trim_matches('/'))
}

/// The packages of pacman's local database; absent when there is none.
/// A package folder without a readable `desc` naming it is a record that
/// could not be read.
pub(super) fn read(reading: &Reading) -> Read {
    let root = reading.root;
    let local = local_database(root);
    if !root.probe(&local) {
        return Read::Absent;
    }
    if let Err(e) = std::fs::read_dir(root.path(&local)) {
        return Read::failed(format!("its local database could not be read ({e})"));
    }
    let entries = SystemEntries::read(reading);
    let mut apps = Vec::new();
    let mut unreadable = 0;
    // One folder per package (beside a file with the database's version).
    for dir in root.list_dir(&local).into_iter().filter(|d| root.path(&format!("{local}/{d}")).is_dir()) {
        let desc = root.read(&format!("{local}/{dir}/desc")).unwrap_or_default();
        let fields = fields(&desc);
        let field = |key: &str| fields.iter().find(|(k, _)| *k == key).map(|(_, v)| v.as_str()).unwrap_or_default();
        let name = field("NAME");
        if name.is_empty() {
            unreadable += 1;
            continue;
        }
        // The package's files, as pacman recorded them when it installed it.
        let files = root.read(&format!("{local}/{dir}/files")).unwrap_or_default();
        let owned = owned_entries(files.lines());
        let entry = entries.first_visible(&owned);
        apps.push(App {
            key: Source::Pacman.row_key(name),
            name: row_name(entry, name),
            desktop_app: entry.is_some(),
            entry: entry_file(root, entry),
            version: field("VERSION").to_string(),
            publisher: without_email(field("PACKAGER")),
            size_reported: field("SIZE").parse().unwrap_or(0),
            installed: field("INSTALLDATE").parse::<i64>().map(ymd).unwrap_or_default(),
            source: Source::Pacman,
            package: name.to_string(),
            entries: owned,
            ..Default::default()
        });
    }
    let failed = (unreadable > 0).then(|| format!("the records of {} in its local database could not be read", crate::addons::plural(unreadable, "package")));
    Read::Found(apps, failed)
}

/// The `%KEY%` sections of a pacman database file, each with its first line.
fn fields(text: &str) -> Vec<(&str, String)> {
    let mut fields = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if let Some(key) = line.trim().strip_prefix('%').and_then(|k| k.strip_suffix('%')) {
            fields.push((key, lines.next().unwrap_or_default().trim().to_string()));
        }
    }
    fields
}

/// Gives the pacman rows the newer versions `checkupdates` (pacman-contrib)
/// lists: it syncs a copy of the databases, without root. Whether it could
/// check; without checkupdates, `unchecked` is told what is missing.
pub(super) fn updates(ctx: &AddonContext, apps: &mut [App], unchecked: &mut Vec<Unread>) -> bool {
    use crate::addons::package_manager::readiness::{ask_untranslated, Answer};
    let mut missing = false;
    // 0: newer versions listed; 2: none; anything else: no check.
    let check = || {
        let answer = ask_untranslated(ctx, "checkupdates", &[], &std::sync::atomic::AtomicBool::new(false));
        missing = matches!(answer, Some(Answer::NotStarted));
        let text = accepted(answer, |code| matches!(code, 0 | 2))?;
        // "firefox 133.0-1 -> 134.0-1"
        let newer: HashMap<String, String> = text
            .lines()
            .filter_map(|l| {
                let mut words = l.split_whitespace();
                let (name, _, arrow, version) = (words.next()?, words.next()?, words.next()?, words.next()?);
                (arrow == "->").then(|| (name.to_string(), version.to_string()))
            })
            .collect();
        Some(newer)
    };
    let checked = give_newer(apps, |a| a.source == Source::Pacman, check, |newer, a| newer.get(&a.package).cloned());
    if missing {
        unchecked.push(Unread { source: Source::Pacman, why: "update checks need pacman-contrib (checkupdates is not installed)".into() });
    }
    checked
}

#[cfg(test)]
mod tests {
    use super::super::testing::{commands, hub_of, until_idle, words};
    use super::*;
    use crate::fs_root::fixture;

    /// (key, name, version, publisher, size, installed, source, user scope).
    type Row = (String, String, String, String, u64, String, Source, bool);

    /// Each row's [`Row`], by key.
    fn rows(apps: &[App]) -> Vec<Row> {
        let mut v: Vec<_> = apps.iter().map(|a| (a.key.clone(), a.name.clone(), a.version.clone(), a.publisher.clone(), a.size_reported, a.installed.clone(), a.source, a.user_scope)).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }

    fn row(key: &str, name: &str, version: &str, publisher: &str, size: u64, installed: &str) -> Row {
        (key.into(), name.into(), version.into(), publisher.into(), size, installed.into(), Source::Pacman, false)
    }

    #[test]
    fn the_pacman_reader_lists_every_installed_package_with_its_details() {
        let runner = crate::platform::RecordingRunner::default();
        let apps = read_apps(&fixture("installed-pacman"), &runner).apps;
        assert!(runner.launches().is_empty(), "read from the files, no command: {:?}", runner.launches());
        let glibc = row("pacman\\glibc", "glibc", "2.40-1", "Frederik Schwan", 48_000_000, "2023-07-22");
        assert!(rows(&apps).contains(&glibc), "{:?}", rows(&apps));
        assert_eq!(apps.iter().filter(|a| a.source == Source::Pacman).count(), 5, "one row per installed package");
        let tool = apps.iter().find(|a| a.package == "helper-tool").expect("an AUR package is a pacman row");
        assert_eq!((tool.publisher.as_str(), tool.source), ("Unknown Packager", Source::Pacman));
    }

    /// (name, desktop app) of the row of `package`.
    fn shown(apps: &[App], package: &str) -> (String, bool) {
        let a = apps.iter().find(|a| a.package == package).unwrap_or_else(|| panic!("no row for {package}"));
        (a.name.clone(), a.desktop_app)
    }

    #[test]
    fn a_package_owning_a_visible_desktop_entry_is_a_desktop_app_named_after_it() {
        // No locale: the plain names, whatever the locale running the tests.
        let apps = read_apps_in(&fixture("installed-pacman"), &crate::platform::RecordingRunner::default(), &|_| None).apps;
        assert_eq!(shown(&apps, "firefox"), ("Firefox".into(), true));
        assert_eq!(shown(&apps, "gimp"), ("GNU Image Manipulation Program".into(), true));
        assert_eq!(shown(&apps, "glibc"), ("glibc".into(), false), "no desktop entry: the package name");
        assert_eq!(shown(&apps, "helper-tool"), ("helper-tool".into(), false), "its only entry has NoDisplay=true");
        assert_eq!(shown(&apps, "ghost"), ("ghost".into(), false), "its only entry has Hidden=true");
        assert_eq!(apps.iter().filter(|a| a.source == Source::Pacman).count(), 5, "an entry no package owns adds no pacman row");
    }

    #[test]
    fn a_desktop_app_row_names_the_file_of_its_desktop_entry() {
        let root = fixture("installed-pacman");
        let apps = read_apps(&root, &crate::platform::RecordingRunner::default()).apps;
        let entry = |package: &str| apps.iter().find(|a| a.package == package).map(|a| a.entry.clone()).unwrap_or_default();
        assert_eq!(entry("gimp"), root.path("usr/share/applications/gimp.desktop").display().to_string());
        assert_eq!(entry("helper-tool"), "", "no visible entry");
    }

    fn pacman_row(package: &str, name: &str) -> App {
        App { key: format!("pacman\\{package}"), name: name.into(), package: package.into(), source: Source::Pacman, desktop_app: true, ..Default::default() }
    }

    /// Uninstalls `keys` of `apps`, the remove command answering `code`
    /// and `output`: the commands run, the message and the rows left.
    fn uninstall(apps: Vec<App>, keys: &[&str], code: i32, output: &str) -> (Vec<Vec<String>>, Option<(String, bool)>, usize) {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(crate::platform::When::Arg("-R".into()), code, output);
        let hub = hub_of(ctx, apps);
        hub.uninstall(keys.iter().map(|k| k.to_string()).collect());
        until_idle(&hub);
        let st = hub.lock();
        (commands(&runner), st.message.clone(), st.apps.len())
    }

    #[test]
    fn uninstalling_a_pacman_row_removes_it_with_pacman_through_pkexec() {
        let (commands, message, _) = uninstall(vec![pacman_row("firefox", "Firefox")], &["pacman\\firefox"], 0, "");
        assert_eq!(commands[0], words(&["/usr/bin/pkexec", "/usr/bin/pacman", "-R", "--noconfirm", "--", "firefox"]));
        assert_eq!(commands[1..], [words(&["checkupdates"])], "then the list is read again");
        assert_eq!(message, Some(("Firefox was uninstalled.".into(), false)));
    }

    #[test]
    fn a_package_id_that_looks_like_an_option_comes_after_the_end_of_options() {
        let (commands, _, _) = uninstall(vec![pacman_row("--root=/x", "X")], &["pacman\\--root=/x"], 0, "");
        assert_eq!(commands[0], words(&["/usr/bin/pkexec", "/usr/bin/pacman", "-R", "--noconfirm", "--", "--root=/x"]));
    }

    #[test]
    fn two_ticked_pacman_rows_are_removed_in_one_command() {
        let apps = vec![pacman_row("firefox", "Firefox"), pacman_row("gimp", "GIMP")];
        let (commands, message, _) = uninstall(apps, &["pacman\\firefox", "pacman\\gimp"], 0, "");
        assert_eq!(commands[0], words(&["/usr/bin/pkexec", "/usr/bin/pacman", "-R", "--noconfirm", "--", "firefox", "gimp"]));
        assert_eq!(commands.iter().filter(|c| c[0] == "/usr/bin/pkexec").count(), 1, "one command: {commands:?}");
        assert_eq!(message, Some(("2 of 2 applications were uninstalled.".into(), false)));
    }

    #[test]
    fn a_refused_password_prompt_leaves_the_row_and_says_so() {
        for (code, why) in [(126, "the password prompt was closed"), (127, "permission was not granted")] {
            let (_, message, left) = uninstall(vec![pacman_row("firefox", "Firefox")], &["pacman\\firefox"], code, "");
            assert_eq!(message, Some((format!("Firefox was not uninstalled: {why}."), true)), "pkexec {code}");
            assert_eq!(left, 1, "the row stays");
        }
    }

    #[test]
    fn pacman_refusing_a_package_another_needs_is_said_in_plain_words() {
        let refusal = "checking dependencies...\nerror: failed to prepare transaction (could not satisfy dependencies)\n:: removing gtk3 breaks dependency 'gtk3' required by gimp\n:: removing gtk3 breaks dependency 'gtk3' required by firefox\n";
        let (_, message, left) = uninstall(vec![pacman_row("gtk3", "gtk3")], &["pacman\\gtk3"], 1, refusal);
        assert_eq!(message, Some(("gtk3 was not uninstalled: gimp and firefox need gtk3.".into(), true)));
        assert_eq!(left, 1);
        let (_, message, _) = uninstall(vec![pacman_row("x", "X")], &["pacman\\x"], 1, "error: target not found: x\n");
        assert_eq!(message, Some(("pacman did not uninstall X: target not found: x.".into(), true)));
    }

    #[test]
    fn a_running_pacman_uninstall_runs_as_root_and_offers_no_stop() {
        let (ctx, runner) = AddonContext::recording();
        runner.hold();
        let hub = hub_of(ctx, vec![pacman_row("firefox", "Firefox")]);
        hub.uninstall(vec!["pacman\\firefox".into()]);
        runner.wait_for(1);
        {
            let st = hub.lock();
            assert!(!st.waiting, "a user's stop can't end pkexec's root child");
            assert!(st.as_root, "the page says the job runs as root");
        }
        runner.release();
        until_idle(&hub);
        assert!(!hub.lock().as_root && !hub.lock().waiting, "cleared once it ends");
    }

    /// Reads the list of `apps` with `checkupdates` answering `reply`
    /// (none: it is not installed): each row's newer version, and whether
    /// a source could check.
    fn listed_with_updates(reply: Option<(i32, &str)>) -> (Vec<(String, String)>, bool, Vec<Vec<String>>) {
        let (ctx, runner) = AddonContext::recording();
        if let Some((code, text)) = reply {
            runner.prepare(crate::platform::When::Nth(0), code, text);
        }
        let hub = hub_of(ctx, vec![pacman_row("firefox", "Firefox"), pacman_row("gimp", "GIMP")]);
        hub.refresh();
        crate::addons::until("the list is read", || !hub.lock().listing);
        let st = hub.lock();
        (st.apps.iter().map(|a| (a.package.clone(), a.available.clone())).collect(), st.sources_checked, commands(&runner))
    }

    #[test]
    fn newer_pacman_versions_come_from_checkupdates_without_root() {
        let (rows, checked, commands) = listed_with_updates(Some((0, "firefox 133.0-1 -> 134.0-1\n")));
        assert_eq!(rows, [("firefox".to_string(), "134.0-1".to_string()), ("gimp".to_string(), String::new())]);
        assert!(checked, "the Updates group is shown");
        assert_eq!(commands, [words(&["checkupdates"])], "no pkexec, no sync of the system's databases");
    }

    #[test]
    fn nothing_newer_is_a_check_too() {
        let (rows, checked, _) = listed_with_updates(Some((2, "")));
        assert!(rows.iter().all(|(_, newer)| newer.is_empty()));
        assert!(checked);
    }

    #[test]
    fn without_checkupdates_no_source_can_check() {
        let (rows, checked, _) = listed_with_updates(None);
        assert!(rows.iter().all(|(_, newer)| newer.is_empty()));
        assert!(!checked, "the Updates group stays hidden");
    }

    /// What the hub of pacman rows tells the page about sources that could
    /// not check, `checkupdates` answering `reply` (none: not installed).
    fn unchecked_with(reply: Option<(i32, &str)>) -> Vec<Unread> {
        let (ctx, runner) = AddonContext::recording();
        if let Some((code, text)) = reply {
            runner.prepare(crate::platform::When::Nth(0), code, text);
        }
        let hub = hub_of(ctx, vec![pacman_row("firefox", "Firefox")]);
        hub.refresh();
        crate::addons::until("the list is read", || !hub.lock().listing);
        let unchecked = hub.lock().unchecked.clone();
        unchecked
    }

    #[test]
    fn without_checkupdates_the_page_is_told_that_update_checks_need_pacman_contrib() {
        let why = "update checks need pacman-contrib (checkupdates is not installed)";
        assert_eq!(unchecked_with(None), [Unread { source: Source::Pacman, why: why.into() }]);
    }

    #[test]
    fn with_checkupdates_there_is_no_note() {
        assert_eq!(unchecked_with(Some((2, ""))), [], "nothing newer");
        assert_eq!(unchecked_with(Some((0, "firefox 133.0-1 -> 134.0-1\n"))), []);
    }

    #[test]
    fn updating_pacman_rows_upgrades_through_pkexec_in_one_command() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(crate::platform::When::Arg("-Syu".into()), 0, "");
        let with_update = |package: &str, name: &str| App { available: "2".into(), ..pacman_row(package, name) };
        let hub = hub_of(ctx, vec![with_update("firefox", "Firefox"), with_update("gimp", "GIMP")]);
        hub.update(vec!["pacman\\firefox".into(), "pacman\\gimp".into()]);
        until_idle(&hub);
        assert_eq!(commands(&runner)[0], words(&["/usr/bin/pkexec", "/usr/bin/pacman", "-Syu", "--needed", "--noconfirm", "--", "firefox", "gimp"]));
        assert_eq!(hub.lock().message.clone(), Some(("Updated Firefox and GIMP.".into(), false)));
    }

    /// Reads this PC's pacman database (read-only, no command).
    #[test]
    #[ignore]
    fn real_linux_lists_its_pacman_packages() {
        let t = std::time::Instant::now();
        let apps = read_apps(&FsRoot::system(), &crate::platform::SystemRunner).apps;
        println!("{} packages in {:?}, {} desktop apps", apps.len(), t.elapsed(), apps.iter().filter(|a| a.desktop_app).count());
        for a in apps.iter().filter(|a| a.desktop_app) {
            println!("{:<40} {:<24} {:<10} {:>12} {:<28} {}", a.name, a.version, a.installed, a.size_reported, a.publisher, a.package);
        }
        assert!(!apps.is_empty(), "this test runs on a pacman system");
        assert!(apps.iter().all(|a| a.source == Source::Pacman && !a.version.is_empty()));
    }

    #[test]
    fn a_dbpath_set_in_pacman_conf_is_where_the_packages_are_read() {
        let apps = read_apps(&fixture("installed-pacman-dbpath"), &crate::platform::RecordingRunner::default()).apps;
        let nano = row("pacman\\nano", "nano", "8.2-1", "Levente Polyak", 2_600_000, "2023-07-22");
        assert_eq!(rows(&apps), [nano], "the database under DBPath, not the default one");
    }

    #[test]
    fn without_dbpath_in_pacman_conf_the_default_database_is_read() {
        // Its pacman.conf comments DBPath out, and sets one only outside [options].
        let root = fixture("installed-pacman");
        assert!(root.probe("etc/pacman.conf"));
        let apps = read_apps(&root, &crate::platform::RecordingRunner::default()).apps;
        assert_eq!(apps.iter().filter(|a| a.source == Source::Pacman).count(), 5, "the packages of var/lib/pacman/local");
    }

    #[test]
    fn no_pacman_database_lists_nothing() {
        let runner = crate::platform::RecordingRunner::default();
        assert!(read_apps(&fixture("pkg-dpkg"), &runner).apps.is_empty());
        assert!(read_apps(&fixture("desktop"), &runner).apps.is_empty());
    }
}
