//! Linux: the software of every source present on the PC (spec #271), read
//! from the sources' own records on disk through an [`FsRoot`] (pacman's
//! local database, dpkg's status file, Flatpak's installations), or by their
//! own query command where the records are not plain files (rpm, snap).
//! There is no Store package, UserAssist or last-opened record here.

use super::*;
use crate::fs_root::FsRoot;
use crate::version_info::{application_dirs, desktop_entries_in, DesktopEntry};

mod dpkg;
mod flatpak;
mod rpm;
mod snap;

/// The sources' records stand for the uninstall registry on Linux.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::UninstallRegistry];
/// Linux records no last use or launch count of an app.
pub const USE_RECORDED: bool = false;
/// The sources list libraries and system packages too.
pub const PACKAGE_VIEW: bool = true;

/// The software of this PC's sources. In the app's tests it is empty: a
/// page test would otherwise list every package of the PC running them. The
/// readers are tested on fixture roots ([`read_apps`]) and on this PC by an
/// ignored `real_linux_` test.
pub fn list_registry() -> Vec<App> {
    if cfg!(test) {
        return Vec::new();
    }
    read_apps(&FsRoot::system(), &crate::platform::SystemRunner)
}

/// The rows of every source found under `root`; a source that is not there
/// lists nothing. `runner` answers what the records on disk do not.
pub fn read_apps(root: &FsRoot, runner: &dyn crate::platform::ProcessRunner) -> Vec<App> {
    read_apps_in(root, runner, &|name| std::env::var(name).ok())
}

/// [`read_apps`] for the user whose environment is `env` (their own
/// application folder).
pub fn read_apps_in(root: &FsRoot, runner: &dyn crate::platform::ProcessRunner, env: &dyn Fn(&str) -> Option<String>) -> Vec<App> {
    let mut apps = pacman(root);
    apps.extend(dpkg::read(root));
    apps.extend(rpm::rpm(root, runner));
    apps.extend(snap::read(root, runner));
    apps.extend(flatpak::apps(root, env));
    // Last: the package rows tell which entries are theirs.
    apps.extend(desktop_entries::read(root, env, &apps));
    apps
}

mod desktop_entries;

/// pacman's local database: one folder per installed package, its `desc`
/// file holding the package's details.
const PACMAN_LOCAL: &str = "var/lib/pacman/local";

/// The packages of pacman's local database, AUR packages among them.
fn pacman(root: &FsRoot) -> Vec<App> {
    if !root.probe(PACMAN_LOCAL) {
        return Vec::new();
    }
    // The application folders of the desktop specification's defaults: a
    // package installs its entries there, never in a user's own folder.
    let dirs = application_dirs(&|_| None);
    let entries: Vec<DesktopEntry> = desktop_entries_in(root, &dirs).collect();
    let entries: HashMap<&str, &DesktopEntry> = entries.iter().map(|e| (e.path.as_str(), e)).collect();
    let mut apps = Vec::new();
    for dir in root.list_dir(PACMAN_LOCAL) {
        let Some(desc) = root.read(&format!("{PACMAN_LOCAL}/{dir}/desc")) else { continue };
        // The package's files, as pacman recorded them when it installed it.
        let files = root.read(&format!("{PACMAN_LOCAL}/{dir}/files")).unwrap_or_default();
        let owned: Vec<String> = files.lines().map(str::trim).filter(|f| f.ends_with(".desktop")).map(String::from).collect();
        let entry = owned.iter().filter_map(|f| entries.get(f.as_str())).find(|e| e.visible());
        let fields = pacman_fields(&desc);
        let field = |key: &str| fields.iter().find(|(k, _)| *k == key).map(|(_, v)| v.as_str()).unwrap_or_default();
        let name = field("NAME");
        if name.is_empty() {
            continue;
        }
        apps.push(App {
            key: format!("pacman\\{name}"),
            name: entry.map(|e| e.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| name.to_string()),
            desktop_app: entry.is_some(),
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
    apps
}

/// The `%KEY%` sections of a pacman database file, each with its first line.
fn pacman_fields(text: &str) -> Vec<(&str, String)> {
    let mut fields = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if let Some(key) = line.trim().strip_prefix('%').and_then(|k| k.strip_suffix('%')) {
            fields.push((key, lines.next().unwrap_or_default().trim().to_string()));
        }
    }
    fields
}

/// "Jan Steffens <jan@example.org>" → "Jan Steffens".
fn without_email(packager: &str) -> String {
    packager.split('<').next().unwrap_or_default().trim().to_string()
}
pub fn list_msix_and_links(_: &AddonContext) -> (Vec<App>, Vec<Link>) {
    (Vec::new(), Vec::new())
}
pub fn user_assist() -> Vec<Opened> {
    Vec::new()
}
pub fn last_opened(_: &AddonContext, _: &mut [App]) {}

/// Gives each row the newer version its source reports, where the source
/// can tell without root and without syncing the system's databases:
/// pacman through `checkupdates` (pacman-contrib), which syncs a copy of
/// them; dpkg from the package lists apt already downloaded; rpm through
/// its front end's cached metadata; Flatpak from the metadata it already
/// fetched. Whether any source could check (else the Updates group is
/// hidden).
pub fn updates(ctx: &AddonContext, apps: &mut [App]) -> bool {
    // Every source is asked: `|`, not `||`.
    pacman_updates(ctx, apps) | dpkg::updates(ctx, apps) | rpm::updates(ctx, apps) | snap::updates(ctx, apps) | flatpak::updates(ctx, apps)
}

/// pacman's part of [`updates`].
fn pacman_updates(ctx: &AddonContext, apps: &mut [App]) -> bool {
    use crate::addons::package_manager::readiness::{ask, Answer};
    if !apps.iter().any(|a| a.source == Source::Pacman) {
        return false;
    }
    let stop = std::sync::atomic::AtomicBool::new(false);
    // 0: newer versions listed; 2: none; anything else: no check.
    let Some(Answer::Exited(0 | 2, text)) = ask(ctx, "checkupdates", &[], &stop) else { return false };
    // "firefox 133.0-1 -> 134.0-1"
    let newer: HashMap<&str, &str> = text
        .lines()
        .filter_map(|l| {
            let mut words = l.split_whitespace();
            let (name, _, arrow, version) = (words.next()?, words.next()?, words.next()?, words.next()?);
            (arrow == "->").then_some((name, version))
        })
        .collect();
    for a in apps.iter_mut().filter(|a| a.source == Source::Pacman) {
        a.available = newer.get(a.package.as_str()).map(|v| v.to_string()).unwrap_or_default();
    }
    true
}

#[cfg(test)]
mod tests {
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
        let apps = read_apps(&fixture("installed-pacman"), &runner);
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
        let apps = read_apps(&fixture("installed-pacman"), &crate::platform::RecordingRunner::default());
        assert_eq!(shown(&apps, "firefox"), ("Firefox".into(), true));
        assert_eq!(shown(&apps, "gimp"), ("GNU Image Manipulation Program".into(), true));
        assert_eq!(shown(&apps, "glibc"), ("glibc".into(), false), "no desktop entry: the package name");
        assert_eq!(shown(&apps, "helper-tool"), ("helper-tool".into(), false), "its only entry has NoDisplay=true");
        assert_eq!(shown(&apps, "ghost"), ("ghost".into(), false), "its only entry has Hidden=true");
        assert_eq!(apps.iter().filter(|a| a.source == Source::Pacman).count(), 5, "an entry no package owns adds no pacman row");
    }

    fn pacman_row(package: &str, name: &str) -> App {
        App { key: format!("pacman\\{package}"), name: name.into(), package: package.into(), source: Source::Pacman, desktop_app: true, ..Default::default() }
    }

    /// The hub listing `apps` (read again as they are after a job).
    fn hub_of(ctx: AddonContext, apps: Vec<App>) -> Hub {
        let listed = apps.clone();
        let hub = Hub::new(ctx).with_registry(move || listed.clone());
        hub.lock().apps = apps;
        hub
    }

    fn until_idle(hub: &Hub) {
        crate::addons::until("the job ends", || hub.lock().busy.is_none() && !hub.running());
    }

    /// The program and arguments of each command run.
    fn commands(runner: &crate::platform::RecordingRunner) -> Vec<Vec<String>> {
        runner
            .launches()
            .into_iter()
            .filter_map(|l| match l {
                crate::platform::Launch::Run { program, args, .. } => Some(std::iter::once(program).chain(args).collect()),
                _ => None,
            })
            .collect()
    }

    fn words(w: &[&str]) -> Vec<String> {
        w.iter().map(|s| s.to_string()).collect()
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
        assert_eq!(commands[0], words(&["pkexec", "pacman", "-R", "--noconfirm", "firefox"]));
        assert_eq!(commands[1..], [words(&["checkupdates"])], "then the list is read again");
        assert_eq!(message, Some(("Firefox was uninstalled.".into(), false)));
    }

    #[test]
    fn two_ticked_pacman_rows_are_removed_in_one_command() {
        let apps = vec![pacman_row("firefox", "Firefox"), pacman_row("gimp", "GIMP")];
        let (commands, message, _) = uninstall(apps, &["pacman\\firefox", "pacman\\gimp"], 0, "");
        assert_eq!(commands[0], words(&["pkexec", "pacman", "-R", "--noconfirm", "firefox", "gimp"]));
        assert_eq!(commands.iter().filter(|c| c[0] == "pkexec").count(), 1, "one command: {commands:?}");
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
    fn stop_ends_a_running_uninstall() {
        let (ctx, runner) = AddonContext::recording();
        runner.hold();
        let hub = hub_of(ctx, vec![pacman_row("firefox", "Firefox")]);
        hub.uninstall(vec!["pacman\\firefox".into()]);
        runner.wait_for(1);
        assert!(hub.lock().waiting, "the page offers Stop while pacman runs");
        hub.stop_waiting();
        crate::addons::until("the uninstall ends", || runner.stopped() == 1);
        // The list is read again afterwards (its check is held too).
        runner.release();
        until_idle(&hub);
        assert_eq!(runner.stopped(), 1, "the command was ended");
        assert_eq!(hub.lock().message.clone(), Some(("Stopped uninstalling Firefox.".into(), true)));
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

    #[test]
    fn updating_pacman_rows_upgrades_through_pkexec_in_one_command() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(crate::platform::When::Arg("-Syu".into()), 0, "");
        let with_update = |package: &str, name: &str| App { available: "2".into(), ..pacman_row(package, name) };
        let hub = hub_of(ctx, vec![with_update("firefox", "Firefox"), with_update("gimp", "GIMP")]);
        hub.update(vec!["pacman\\firefox".into(), "pacman\\gimp".into()]);
        until_idle(&hub);
        assert_eq!(commands(&runner)[0], words(&["pkexec", "pacman", "-Syu", "--needed", "--noconfirm", "firefox", "gimp"]));
        assert_eq!(hub.lock().message.clone(), Some(("Updated Firefox and GIMP.".into(), false)));
    }

    /// Reads this PC's pacman database (read-only, no command).
    #[test]
    #[ignore]
    fn real_linux_lists_its_pacman_packages() {
        let t = std::time::Instant::now();
        let apps = read_apps(&FsRoot::system(), &crate::platform::SystemRunner);
        println!("{} packages in {:?}, {} desktop apps", apps.len(), t.elapsed(), apps.iter().filter(|a| a.desktop_app).count());
        for a in apps.iter().filter(|a| a.desktop_app) {
            println!("{:<40} {:<24} {:<10} {:>12} {:<28} {}", a.name, a.version, a.installed, a.size_reported, a.publisher, a.package);
        }
        assert!(!apps.is_empty(), "this test runs on a pacman system");
        assert!(apps.iter().all(|a| a.source == Source::Pacman && !a.version.is_empty()));
    }

    #[test]
    fn no_pacman_database_lists_nothing() {
        let runner = crate::platform::RecordingRunner::default();
        assert!(read_apps(&fixture("pkg-dpkg"), &runner).is_empty());
        assert!(read_apps(&fixture("desktop"), &runner).is_empty());
    }
}
