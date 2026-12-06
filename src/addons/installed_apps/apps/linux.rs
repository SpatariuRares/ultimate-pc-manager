//! Linux: the software of every source present on the PC (spec #271), read
//! from the sources' own records on disk through an [`FsRoot`]. pacman's
//! local database is read so far. There is no Store package, UserAssist or
//! last-opened record here.

use super::*;
use crate::fs_root::FsRoot;

/// The sources' records stand for the uninstall registry on Linux.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::UninstallRegistry];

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
pub fn read_apps(root: &FsRoot, _runner: &dyn crate::platform::ProcessRunner) -> Vec<App> {
    pacman(root)
}

/// pacman's local database: one folder per installed package, its `desc`
/// file holding the package's details.
const PACMAN_LOCAL: &str = "var/lib/pacman/local";

/// The packages of pacman's local database, AUR packages among them.
fn pacman(root: &FsRoot) -> Vec<App> {
    if !root.probe(PACMAN_LOCAL) {
        return Vec::new();
    }
    let entries = desktop_entries(root);
    let entries: HashMap<&str, &DesktopEntry> = entries.iter().map(|e| (e.path.as_str(), e)).collect();
    let mut apps = Vec::new();
    for dir in root.list_dir(PACMAN_LOCAL) {
        let Some(desc) = root.read(&format!("{PACMAN_LOCAL}/{dir}/desc")) else { continue };
        // The package's files, as pacman recorded them when it installed it.
        let files = root.read(&format!("{PACMAN_LOCAL}/{dir}/files")).unwrap_or_default();
        let entry = files.lines().map(str::trim).filter(|f| f.ends_with(".desktop")).filter_map(|f| entries.get(f)).find(|e| e.visible);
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
            ..Default::default()
        });
    }
    apps
}

/// The system's XDG application folders packages install desktop entries
/// into (relative to the root).
const APPLICATION_DIRS: [&str; 2] = ["usr/local/share/applications", "usr/share/applications"];

/// A desktop entry of an application folder.
struct DesktopEntry {
    /// Relative to the root, as a package's file list names it
    /// ("usr/share/applications/firefox.desktop").
    path: String,
    /// Its `Name`.
    name: String,
    /// Shown in the application menu: not `NoDisplay=true`, not `Hidden=true`.
    visible: bool,
}

/// The desktop entries of the system's application folders.
fn desktop_entries(root: &FsRoot) -> Vec<DesktopEntry> {
    let mut entries = Vec::new();
    for dir in APPLICATION_DIRS {
        for file in root.list_dir(dir).into_iter().filter(|f| f.ends_with(".desktop")) {
            let path = format!("{dir}/{file}");
            let Some(text) = root.read(&path) else { continue };
            let (mut name, mut visible, mut inside) = (String::new(), true, false);
            for line in text.lines().map(str::trim) {
                if line.starts_with('[') {
                    inside = line == "[Desktop Entry]";
                    continue;
                }
                let Some((key, value)) = line.split_once('=').filter(|_| inside) else { continue };
                match key.trim() {
                    "Name" => name = value.trim().to_string(),
                    "NoDisplay" | "Hidden" if value.trim() == "true" => visible = false,
                    _ => {}
                }
            }
            entries.push(DesktopEntry { path, name, visible });
        }
    }
    entries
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_root::fixture;

    /// (key, name, version, publisher, size, installed, source, user scope) of each row, by key.
    fn rows(apps: &[App]) -> Vec<(String, String, String, String, u64, String, Source, bool)> {
        let mut v: Vec<_> = apps.iter().map(|a| (a.key.clone(), a.name.clone(), a.version.clone(), a.publisher.clone(), a.size_reported, a.installed.clone(), a.source, a.user_scope)).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }

    fn row(key: &str, name: &str, version: &str, publisher: &str, size: u64, installed: &str) -> (String, String, String, String, u64, String, Source, bool) {
        (key.into(), name.into(), version.into(), publisher.into(), size, installed.into(), Source::Pacman, false)
    }

    #[test]
    fn the_pacman_reader_lists_every_installed_package_with_its_details() {
        let runner = crate::platform::RecordingRunner::default();
        let apps = read_apps(&fixture("installed-pacman"), &runner);
        assert!(runner.launches().is_empty(), "read from the files, no command: {:?}", runner.launches());
        let glibc = row("pacman\\glibc", "glibc", "2.40-1", "Frederik Schwan", 48_000_000, "2023-07-22");
        assert!(rows(&apps).contains(&glibc), "{:?}", rows(&apps));
        assert_eq!(apps.len(), 5, "one row per installed package");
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
        assert_eq!(apps.len(), 5, "an entry no package owns adds no pacman row");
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
        assert_eq!(commands, [words(&["pkexec", "pacman", "-R", "--noconfirm", "firefox"])]);
        assert_eq!(message, Some(("Firefox was uninstalled.".into(), false)));
    }

    #[test]
    fn two_ticked_pacman_rows_are_removed_in_one_command() {
        let apps = vec![pacman_row("firefox", "Firefox"), pacman_row("gimp", "GIMP")];
        let (commands, message, _) = uninstall(apps, &["pacman\\firefox", "pacman\\gimp"], 0, "");
        assert_eq!(commands, [words(&["pkexec", "pacman", "-R", "--noconfirm", "firefox", "gimp"])]);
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
        crate::addons::until("the uninstall ends", || hub.lock().busy.is_none());
        runner.release();
        assert_eq!(runner.stopped(), 1, "the command was ended");
        assert_eq!(hub.lock().message.clone(), Some(("Stopped uninstalling Firefox.".into(), true)));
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
