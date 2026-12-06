//! The rpm database (Fedora, openSUSE, RHEL…), shared by dnf and zypper. It
//! is not a plain file: rpm's own query command reads it, through the
//! process runner.

use super::*;
use crate::platform::ProcessRunner;

/// Where the rpm database lives: its old place, then the one Fedora 36+ and
/// openSUSE use (the same probe as the signature concern's package database).
const DATABASES: [&str; 2] = ["var/lib/rpm", "usr/lib/sysimage/rpm"];

/// One line per installed package, tab-separated: name, version-release,
/// arch, vendor, packager, installed size (bytes), install time (seconds).
const QUERY_FORMAT: &str = "%{NAME}\\t%{VERSION}-%{RELEASE}\\t%{ARCH}\\t%{VENDOR}\\t%{PACKAGER}\\t%{SIZE}\\t%{INSTALLTIME}\\n";

/// The packages of the rpm database under `root`; nothing when the system
/// has none or rpm cannot be asked.
pub(super) fn rpm(root: &FsRoot, runner: &dyn ProcessRunner) -> Vec<App> {
    if !DATABASES.iter().any(|d| root.probe(d)) {
        return Vec::new();
    }
    let Some(text) = ask(runner, &["-qa", "--queryformat", QUERY_FORMAT]) else { return Vec::new() };
    // The signing keys rpm imported are listed as "gpg-pubkey" packages.
    let packages: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect::<Vec<_>>()).filter(|f| f.len() == 7 && !f[0].is_empty() && f[0] != "gpg-pubkey").collect();
    let entries = owned_entries(root, runner);
    let mut apps = Vec::new();
    for fields in &packages {
        let [name, version, arch, vendor, packager, size, time] = fields[..] else { continue };
        // rpm prints "(none)" for a tag the package does not set.
        let set = |v: &str| if v == "(none)" { String::new() } else { v.trim().to_string() };
        // A multilib package is installed once per arch: its id then names the arch.
        let package = if packages.iter().filter(|f| f[0] == name).count() > 1 { format!("{name}.{arch}") } else { name.to_string() };
        let vendor = set(vendor);
        let entry = entries.iter().find(|(owner, _)| owner == name).map(|(_, e)| e);
        apps.push(App {
            key: format!("rpm\\{package}"),
            name: entry.map(|e| e.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| name.to_string()),
            desktop_app: entry.is_some(),
            version: version.to_string(),
            publisher: if vendor.is_empty() { without_email(&set(packager)) } else { vendor },
            size_reported: size.parse().unwrap_or(0),
            installed: time.parse::<i64>().map(ymd).unwrap_or_default(),
            source: Source::Rpm,
            package,
            // Its entries are its own, not hand-installed ones.
            entries: entries.iter().filter(|(owner, _)| owner == name).map(|(_, e)| e.path.clone()).collect(),
            ..Default::default()
        });
    }
    apps
}

/// Gives each rpm row the newer version its front end finds in the
/// metadata already cached, without root and without refreshing it: dnf's
/// `check-update --cacheonly`, else zypper's `list-updates --no-refresh`.
/// Whether either could check.
pub(super) fn updates(ctx: &AddonContext, apps: &mut [App]) -> bool {
    use crate::addons::package_manager::readiness::{ask, Answer};
    if !apps.iter().any(|a| a.source == Source::Rpm) {
        return false;
    }
    let stop = std::sync::atomic::AtomicBool::new(false);
    // Each newer package as (name.arch, name, version).
    let newer: Vec<(String, String, String)> = match ask(ctx, "dnf", &["check-update", "--cacheonly", "--quiet"], &stop) {
        // 100: newer versions listed; 0: none.
        Some(Answer::Exited(0 | 100, text)) => text
            .lines()
            // The packages that replace others are listed again after this.
            .take_while(|l| !l.starts_with("Obsoleting"))
            .filter_map(|l| match l.split_whitespace().collect::<Vec<_>>()[..] {
                [package, version, _repo] => Some((package.to_string(), package.rsplit_once('.')?.0.to_string(), version.to_string())),
                _ => None,
            })
            .collect(),
        Some(Answer::NotStarted) => match ask(ctx, "zypper", &["--non-interactive", "--no-refresh", "list-updates"], &stop) {
            // "v | Main | firefox | 133.0-1.1 | 134.0-1.1 | x86_64"
            Some(Answer::Exited(0, text)) => text
                .lines()
                .filter_map(|l| match l.split('|').map(str::trim).collect::<Vec<_>>()[..] {
                    ["v", _repo, name, _current, version, arch] => Some((format!("{name}.{arch}"), name.to_string(), version.to_string())),
                    _ => None,
                })
                .collect(),
            _ => return false,
        },
        _ => return false,
    };
    for a in apps.iter_mut().filter(|a| a.source == Source::Rpm) {
        let found = newer.iter().find(|(full, name, _)| *full == a.package || *name == a.package);
        a.available = found.map(|(_, _, v)| v.clone()).unwrap_or_default();
    }
    true
}

/// The visible desktop entries of the system's application folders, each
/// with the package that owns it, asked of rpm in one command.
fn owned_entries(root: &FsRoot, runner: &dyn ProcessRunner) -> Vec<(String, DesktopEntry)> {
    // A package installs its entries in the specification's default
    // folders, never in a user's own folder.
    let dirs = application_dirs(&|_| None);
    let entries: Vec<DesktopEntry> = desktop_entries_in(root, &dirs).filter(DesktopEntry::visible).collect();
    if entries.is_empty() {
        return Vec::new();
    }
    let paths: Vec<String> = entries.iter().map(|e| format!("/{}", e.path)).collect();
    let mut args = vec!["-qf", "--queryformat", "%{NAME}\\n"];
    args.extend(paths.iter().map(String::as_str));
    let Some(text) = ask(runner, &args) else { return Vec::new() };
    // One line per file: its owner, or a sentence when none owns it. A file
    // two packages own gives two lines: the pairing is then unknown.
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    if lines.len() != entries.len() {
        return Vec::new();
    }
    lines.into_iter().zip(entries).filter(|(owner, _)| !owner.is_empty() && !owner.contains(char::is_whitespace)).map(|(owner, e)| (owner.to_string(), e)).collect()
}

/// rpm's output for `args`, whatever its exit code (a file no package owns
/// ends it with 1); None when it did not start.
fn ask(runner: &dyn ProcessRunner, args: &[&str]) -> Option<String> {
    let output = crate::addons::package_manager::readiness::temp_output();
    let ran = runner.run("rpm", args, &output, &std::sync::atomic::AtomicBool::new(false), &mut |_| {});
    let text = std::fs::read(&output).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let _ = std::fs::remove_file(&output);
    matches!(ran, crate::platform::Ran::Exited(_)).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_root::fixture;
    use crate::platform::{RecordingRunner, When};

    /// `rpm -qa`'s reply on the fixture system: name, version-release,
    /// arch, vendor, packager, size and install time, tab-separated.
    const PACKAGES: &str = "firefox\t133.0-1.fc41\tx86_64\tFedora Project\tFedora Project\t250000000\t1733011200\n\
        glibc\t2.40-9.fc41\tx86_64\tFedora Project\tFedora Project\t6800000\t1690000000\n\
        glibc\t2.40-9.fc41\ti686\tFedora Project\tFedora Project\t6900000\t1690000000\n\
        helper-tool\t1.0-1\tnoarch\t(none)\tJane Doe <jane@example.org>\t12000\t1700000000\n\
        gpg-pubkey\te99d6ad1-64d2612a\t(none)\t(none)\t(none)\t0\t1690000000\n";

    /// `rpm -qf`'s reply for the fixture's visible desktop entries, in
    /// folder order: firefox.desktop, then some-appimage.desktop.
    const OWNERS: &str = "firefox\nfile /usr/share/applications/some-appimage.desktop is not owned by any package\n";

    fn runner() -> RecordingRunner {
        let runner = RecordingRunner::default();
        runner.prepare(When::Arg("-qa".into()), 0, PACKAGES);
        runner.prepare(When::Arg("-qf".into()), 1, OWNERS);
        runner
    }

    /// The package rows of `apps`: hand-installed desktop entries are
    /// another source's.
    fn packages(apps: Vec<App>) -> Vec<App> {
        apps.into_iter().filter(|a| a.source != Source::DesktopEntry).collect()
    }

    fn of<'a>(apps: &'a [App], key: &str) -> &'a App {
        apps.iter().find(|a| a.key == key).unwrap_or_else(|| panic!("no row {key}: {:?}", apps.iter().map(|a| &a.key).collect::<Vec<_>>()))
    }

    #[test]
    fn the_rpm_reader_lists_every_installed_package_with_its_details() {
        let apps = packages(read_apps(&fixture("installed-rpm"), &runner()));
        let firefox = of(&apps, "rpm\\firefox");
        assert_eq!(
            (firefox.package.as_str(), firefox.version.as_str(), firefox.publisher.as_str(), firefox.size_reported, firefox.installed.as_str(), firefox.source, firefox.user_scope),
            ("firefox", "133.0-1.fc41", "Fedora Project", 250_000_000, "2024-12-01", Source::Rpm, false)
        );
        let tool = of(&apps, "rpm\\helper-tool");
        assert_eq!(tool.publisher, "Jane Doe", "no vendor: the packager, without the e-mail");
        assert_eq!(apps.len(), 4, "the signing keys are not packages: {:?}", apps.iter().map(|a| &a.key).collect::<Vec<_>>());
        let both: Vec<_> = apps.iter().filter(|a| a.name == "glibc").map(|a| (a.key.as_str(), a.package.as_str())).collect();
        assert_eq!(both, [("rpm\\glibc.x86_64", "glibc.x86_64"), ("rpm\\glibc.i686", "glibc.i686")], "a multilib package: one row per arch");
    }

    #[test]
    fn a_package_owning_a_visible_desktop_entry_is_a_desktop_app_named_after_it() {
        let runner = runner();
        let apps = read_apps(&fixture("installed-rpm"), &runner);
        let shown = |key: &str| (of(&apps, key).name.clone(), of(&apps, key).desktop_app);
        assert_eq!(shown("rpm\\firefox"), ("Firefox".into(), true));
        assert_eq!(shown("rpm\\helper-tool"), ("helper-tool".into(), false), "its only entry has NoDisplay=true");
        assert_eq!(shown("rpm\\glibc.x86_64"), ("glibc".into(), false), "no desktop entry: the package name");
        let asked: Vec<Vec<String>> = runner
            .launches()
            .into_iter()
            .filter_map(|l| match l {
                crate::platform::Launch::Run { program, args, .. } => Some(std::iter::once(program).chain(args).collect()),
                _ => None,
            })
            .collect();
        assert_eq!(
            asked[1],
            ["rpm", "-qf", "--queryformat", "%{NAME}\\n", "/usr/share/applications/firefox.desktop", "/usr/share/applications/some-appimage.desktop"],
            "the owners of the visible entries, asked in one command"
        );
        assert_eq!(asked.len(), 2, "two commands in all: {asked:?}");
    }

    #[test]
    fn an_entry_rpm_owns_is_not_listed_as_a_hand_installed_desktop_entry() {
        let root = fixture("installed-rpm");
        let apps = read_apps(&root, &runner());
        assert_eq!(of(&apps, "rpm\\firefox").entries, ["usr/share/applications/firefox.desktop"], "the package records its entry");
        let hand: Vec<&str> = apps.iter().filter(|a| a.source == Source::DesktopEntry).map(|a| a.package.as_str()).collect();
        let appimage = root.path("usr/share/applications/some-appimage.desktop").display().to_string();
        assert_eq!(hand, [appimage.as_str()], "only the entry no package owns");
    }

    #[test]
    fn without_an_rpm_database_the_source_is_skipped_and_the_others_still_list() {
        let runner = runner();
        let apps = packages(read_apps(&fixture("installed-pacman"), &runner));
        assert!(runner.launches().is_empty(), "rpm is not asked: {:?}", runner.launches());
        assert_eq!(apps.len(), 5, "the pacman rows are all there");
        assert!(apps.iter().all(|a| a.source == Source::Pacman));
    }

    #[test]
    fn an_rpm_command_that_does_not_start_lists_nothing() {
        let apps = read_apps(&fixture("installed-rpm"), &RecordingRunner::default());
        assert!(apps.is_empty(), "{:?}", apps.iter().map(|a| &a.key).collect::<Vec<_>>());
    }

    fn rpm_row(package: &str, name: &str) -> App {
        App { key: format!("rpm\\{package}"), name: name.into(), package: package.into(), source: Source::Rpm, desktop_app: true, ..Default::default() }
    }

    /// The program and arguments of each command run.
    fn commands(runner: &RecordingRunner) -> Vec<Vec<String>> {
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

    /// Runs `act` on the hub of `apps` (dnf installed when `dnf` is set),
    /// with `prepare` answering the commands: the commands run and the
    /// message.
    fn job(apps: Vec<App>, dnf: bool, prepare: &[(&str, i32, &str)], act: impl FnOnce(&Hub)) -> (Vec<Vec<String>>, Option<(String, bool)>) {
        let (ctx, runner) = AddonContext::recording();
        if dnf {
            runner.prepare(When::Arg("--version".into()), 0, "4.21.1\n");
        }
        for (arg, code, output) in prepare {
            runner.prepare(When::Arg(arg.to_string()), *code, output);
        }
        let listed = apps.clone();
        let hub = Hub::new(ctx).with_registry(move || listed.clone());
        hub.lock().apps = apps;
        act(&hub);
        crate::addons::until("the job ends", || hub.lock().busy.is_none() && !hub.running());
        let message = hub.lock().message.clone();
        (commands(&runner), message)
    }

    fn uninstall(dnf: bool, keys: &[&str], code: i32, output: &str) -> (Vec<Vec<String>>, Option<(String, bool)>) {
        let apps = vec![rpm_row("firefox", "Firefox"), rpm_row("gimp", "GIMP")];
        let keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
        job(apps, dnf, &[("remove", code, output)], |hub| hub.uninstall(keys))
    }

    #[test]
    fn with_dnf_ticked_rpm_rows_are_removed_by_dnf_through_pkexec_in_one_command() {
        let (commands, message) = uninstall(true, &["rpm\\firefox", "rpm\\gimp"], 0, "");
        assert_eq!(commands[0], words(&["dnf", "--version"]), "which front end is installed");
        assert_eq!(commands[1], words(&["pkexec", "dnf", "remove", "-y", "firefox", "gimp"]));
        assert_eq!(commands.iter().filter(|c| c[0] == "pkexec").count(), 1, "one command: {commands:?}");
        assert_eq!(message, Some(("2 of 2 applications were uninstalled.".into(), false)));
    }

    #[test]
    fn with_only_zypper_the_rpm_row_is_removed_by_zypper_through_pkexec() {
        let (commands, message) = uninstall(false, &["rpm\\firefox"], 0, "");
        assert_eq!(commands[1], words(&["pkexec", "zypper", "--non-interactive", "remove", "firefox"]));
        assert_eq!(message, Some(("Firefox was uninstalled.".into(), false)));
    }

    #[test]
    fn a_refused_password_prompt_leaves_the_rpm_row_and_says_so() {
        let (_, message) = uninstall(true, &["rpm\\firefox"], 126, "");
        assert_eq!(message, Some(("Firefox was not uninstalled: the password prompt was closed.".into(), true)));
    }

    #[test]
    fn the_front_end_refusing_is_said_in_plain_words() {
        let protected = "Error: \n Problem: The operation would result in removing the following protected packages: systemd\n";
        let (_, message) = uninstall(true, &["rpm\\firefox"], 1, protected);
        assert_eq!(message, Some(("Firefox was not uninstalled: the system protects systemd.".into(), true)));
        let (_, message) = uninstall(false, &["rpm\\firefox"], 104, "Loading repository data...\nReading installed packages...\nNo provider of 'firefox' found.\n");
        assert_eq!(message, Some(("zypper did not uninstall Firefox: No provider of 'firefox' found.".into(), true)));
    }

    /// Reads the list of two rpm rows with `prepare` answering the
    /// commands: each row's newer version, whether a source could check,
    /// and the commands run.
    fn listed_with_updates(prepare: &[(&str, i32, &str)]) -> (Vec<(String, String)>, bool, Vec<Vec<String>>) {
        let (ctx, runner) = AddonContext::recording();
        for (arg, code, output) in prepare {
            runner.prepare(When::Arg(arg.to_string()), *code, output);
        }
        let apps = vec![rpm_row("firefox", "Firefox"), rpm_row("glibc.i686", "glibc")];
        let listed = apps.clone();
        let hub = Hub::new(ctx).with_registry(move || listed.clone());
        hub.lock().apps = apps;
        hub.refresh();
        crate::addons::until("the list is read", || !hub.lock().listing);
        let st = hub.lock();
        (st.apps.iter().map(|a| (a.package.clone(), a.available.clone())).collect(), st.sources_checked, commands(&runner))
    }

    fn newer(firefox: &str, glibc: &str) -> Vec<(String, String)> {
        vec![("firefox".into(), firefox.into()), ("glibc.i686".into(), glibc.into())]
    }

    #[test]
    fn newer_versions_come_from_dnfs_cached_metadata_without_root() {
        let reply = "firefox.x86_64    134.0-1.fc41    updates\nglibc.i686    2.40-10.fc41    updates\nglibc.x86_64    2.40-10.fc41    updates\n\nObsoleting Packages\nold.x86_64    1-1    updates\n";
        let (rows, checked, commands) = listed_with_updates(&[("check-update", 100, reply)]);
        assert_eq!(rows, newer("134.0-1.fc41", "2.40-10.fc41"));
        assert!(checked, "the Updates group is shown");
        assert_eq!(commands, [words(&["dnf", "check-update", "--cacheonly", "--quiet"])], "no pkexec, no refresh of the metadata");
        let (rows, checked, _) = listed_with_updates(&[("check-update", 0, "")]);
        assert_eq!((rows, checked), (newer("", ""), true), "nothing newer is a check too");
    }

    #[test]
    fn with_only_zypper_newer_versions_come_from_its_cached_metadata() {
        let reply = "Loading repository data...\nReading installed packages...\nS | Repository | Name    | Current Version | Available Version | Arch\n--+------------+---------+-----------------+-------------------+-------\nv | Main       | firefox | 133.0-1.1       | 134.0-1.1         | x86_64\n";
        let (rows, checked, commands) = listed_with_updates(&[("list-updates", 0, reply)]);
        assert_eq!(rows, newer("134.0-1.1", ""));
        assert!(checked);
        assert_eq!(commands[1], words(&["zypper", "--non-interactive", "--no-refresh", "list-updates"]));
    }

    #[test]
    fn a_front_end_that_cannot_check_leaves_the_updates_unknown() {
        let (rows, checked, _) = listed_with_updates(&[]);
        assert_eq!((rows, checked), (newer("", ""), false), "neither dnf nor zypper: the Updates group stays hidden");
        let (rows, checked, _) = listed_with_updates(&[("check-update", 1, "Error: Cache-only enabled but no cache for 'fedora'\n")]);
        assert_eq!((rows, checked), (newer("", ""), false), "no cached metadata");
    }

    #[test]
    fn updating_rpm_rows_upgrades_them_through_pkexec_in_one_command() {
        let with_update = |package: &str, name: &str| App { available: "2".into(), ..rpm_row(package, name) };
        let apps = vec![with_update("firefox", "Firefox"), with_update("gimp", "GIMP")];
        let (commands, message) = job(apps.clone(), true, &[("upgrade", 0, "")], |hub| hub.update(vec!["rpm\\firefox".into(), "rpm\\gimp".into()]));
        assert_eq!(commands[1], words(&["pkexec", "dnf", "upgrade", "-y", "firefox", "gimp"]));
        assert_eq!(message, Some(("Updated Firefox and GIMP.".into(), false)));
        let (commands, _) = job(apps, false, &[("update", 0, "")], |hub| hub.update(vec!["rpm\\firefox".into()]));
        assert_eq!(commands[1], words(&["pkexec", "zypper", "--non-interactive", "update", "firefox"]));
    }

    /// Reads this PC's rpm database through rpm (read-only); a system
    /// without one has nothing to read and the test says so.
    #[test]
    #[ignore]
    fn real_linux_lists_its_rpm_packages() {
        let root = FsRoot::system();
        if !DATABASES.iter().any(|d| root.probe(d)) {
            println!("no rpm database on this PC: nothing to read");
            return;
        }
        let t = std::time::Instant::now();
        let apps = rpm(&root, &crate::platform::SystemRunner);
        println!("{} packages in {:?}, {} desktop apps", apps.len(), t.elapsed(), apps.iter().filter(|a| a.desktop_app).count());
        for a in apps.iter().filter(|a| a.desktop_app) {
            println!("{:<40} {:<28} {:<10} {:>12} {:<24} {}", a.name, a.version, a.installed, a.size_reported, a.publisher, a.package);
        }
        assert!(!apps.is_empty(), "an rpm database lists its packages");
        assert!(apps.iter().all(|a| a.source == Source::Rpm && !a.version.is_empty()));
    }
}
