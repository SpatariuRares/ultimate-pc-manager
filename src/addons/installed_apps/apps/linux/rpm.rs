//! The rpm database (Fedora, openSUSE, RHEL…), shared by dnf, yum and zypper. It
//! is not a plain file: rpm's own query command reads it, through the
//! process runner.

use super::*;
use crate::platform::uninstaller::{programs_root, RpmFrontEnd};
use crate::signature::Database;

/// One line per installed package, tab-separated: name, version-release,
/// arch, vendor, packager, installed size (bytes), install time (seconds).
const QUERY_FORMAT: &str = "%{NAME}\\t%{VERSION}-%{RELEASE}\\t%{ARCH}\\t%{VENDOR}\\t%{PACKAGER}\\t%{SIZE}\\t%{INSTALLTIME}\\n";

/// The packages of the rpm database; absent when the system has none, and
/// a failure when rpm cannot read it.
pub(super) fn read(reading: &Reading) -> Read {
    let (root, runner) = (reading.root, reading.runner);
    if !Database::Rpm.present(root) {
        return Read::Absent;
    }
    let text = match query(runner, "rpm", &["-qa", "--queryformat", QUERY_FORMAT]) {
        Ok(text) => text,
        Err(why) => return Read::failed(why),
    };
    // The signing keys rpm imported are listed as "gpg-pubkey" packages.
    let packages: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect::<Vec<_>>()).filter(|f| f.len() == 7 && !f[0].is_empty() && f[0] != "gpg-pubkey").collect();
    let entries = SystemEntries::read(reading);
    let (owners, unowned) = owners(&entries, runner);
    // Without a front end nothing can remove or update its packages.
    let front_end = RpmFrontEnd::of(root).is_some();
    let mut apps = Vec::new();
    for fields in &packages {
        let [name, version, arch, vendor, packager, size, time] = fields[..] else { continue };
        // rpm prints "(none)" for a tag the package does not set.
        let set = |v: &str| if v == "(none)" { String::new() } else { v.trim().to_string() };
        // A multilib package is installed once per arch: its id then names the arch.
        let package = if packages.iter().filter(|f| f[0] == name).count() > 1 { format!("{name}.{arch}") } else { name.to_string() };
        let vendor = set(vendor);
        let owned = owners.get(name).cloned().unwrap_or_default();
        let entry = entries.first_visible(&owned);
        let shown = row_name(entry, name);
        apps.push(App {
            key: Source::Rpm.row_key(&package),
            blocked: if front_end { String::new() } else { format!("No supported package manager (dnf, yum or zypper) was found: {shown} can't be uninstalled or updated here.") },
            name: shown,
            desktop_app: entry.is_some(),
            entry: entry_file(root, entry),
            version: version.to_string(),
            publisher: if vendor.is_empty() { without_email(&set(packager)) } else { vendor },
            size_reported: size.parse().unwrap_or(0),
            installed: time.parse::<i64>().map(ymd).unwrap_or_default(),
            source: Source::Rpm,
            package,
            // Its entries are its own, not hand-installed ones.
            entries: owned,
            ..Default::default()
        });
    }
    // Only an entry rpm says no package owns may be hand-installed: one it
    // gave no clear answer for may be a package's.
    let claimed = entries.visible().into_iter().map(|e| e.path.clone()).filter(|p| !unowned.contains(p)).collect();
    Read::Claiming(apps, claimed)
}

/// Gives each rpm row the newer version the installed front end (the one
/// its jobs run, by its full path) finds in the metadata already cached,
/// without root and without refreshing it: dnf's `check-update
/// --cacheonly`, yum's `-C check-update` or zypper's `list-updates
/// --no-refresh`. Whether it could check.
pub(super) fn updates(ctx: &AddonContext, apps: &mut [App]) -> bool {
    // Each newer package as (name.arch, name, version).
    let check = || -> Option<Vec<(String, String, String)>> {
        let (front_end, program) = RpmFrontEnd::of(&programs_root(ctx))?;
        // dnf's and yum's checks: 100, newer versions listed; 0, none.
        let listed = |code| code == 0 || code == 100;
        Some(match front_end {
            RpmFrontEnd::Dnf => check_update(&ctx_reply(ctx, &program, &["check-update", "--cacheonly", "--quiet"], listed).ok()?),
            RpmFrontEnd::Yum => check_update(&ctx_reply(ctx, &program, &["-C", "-q", "check-update"], listed).ok()?),
            RpmFrontEnd::Zypper => ctx_reply(ctx, &program, &["--non-interactive", "--no-refresh", "list-updates"], |code| code == 0).ok()?
                .lines()
                // "v | Main | firefox | 133.0-1.1 | 134.0-1.1 | x86_64"
                .filter_map(|l| match l.split('|').map(str::trim).collect::<Vec<_>>()[..] {
                    ["v", _repo, name, _current, version, arch] => Some((format!("{name}.{arch}"), name.to_string(), version.to_string())),
                    _ => None,
                })
                .collect(),
        })
    };
    let newer = |newer: &Vec<(String, String, String)>, a: &App| newer.iter().find(|(full, name, _)| *full == a.package || *name == a.package).map(|(_, _, v)| v.clone());
    give_newer(apps, |a| a.source == Source::Rpm, check, newer)
}

/// The newer packages dnf's or yum's `check-update` lists, as (name.arch,
/// name, version): "firefox.x86_64  134.0-1.fc41  updates". yum wraps a
/// long name, its version and repository then on the next line.
fn check_update(text: &str) -> Vec<(String, String, String)> {
    let mut newer = Vec::new();
    // A name alone on its line, waiting for its version.
    let mut wrapped: Option<&str> = None;
    // The packages that replace others are listed again after this.
    for line in text.lines().take_while(|l| !l.starts_with("Obsoleting")) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let (package, version) = match (wrapped.take(), &words[..]) {
            (None, [name]) => {
                wrapped = Some(name);
                continue;
            }
            (None, [package, version, _repo]) => (*package, *version),
            (Some(package), [version, _repo]) => (package, *version),
            _ => continue,
        };
        if let Some((name, _arch)) = package.rsplit_once('.') {
            newer.push((package.to_string(), name.to_string(), version.to_string()));
        }
    }
    newer
}

/// The visible desktop entries of the system's application folders by the
/// package that owns them, asked of rpm in one command, and the ones rpm
/// says no package owns (paths relative to the root). An entry in neither
/// got no clear answer.
fn owners(entries: &SystemEntries, runner: &dyn ProcessRunner) -> (HashMap<String, Vec<String>>, HashSet<String>) {
    let visible = entries.visible();
    let (mut owners, mut unowned): (HashMap<String, Vec<String>>, HashSet<String>) = Default::default();
    if visible.is_empty() {
        return (owners, unowned);
    }
    let paths: Vec<String> = visible.iter().map(|e| format!("/{}", e.path)).collect();
    // Every file of each owner, with the owner's name: each line names the
    // file it is about, so a file two packages own, or a warning, cannot
    // shift the answers.
    let mut args = vec!["-qf", "--queryformat", "[%{FILENAMES}\\t%{=NAME}\\n]"];
    args.extend(paths.iter().map(String::as_str));
    // Each file no package owns counts in rpm's exit code.
    let Ok(text) = reply(runner, "rpm", &args, |_| true) else { return (owners, unowned) };
    for line in text.lines() {
        if let Some((file, owner)) = line.rsplit_once('\t') {
            if let Some(e) = visible.iter().find(|e| file == format!("/{}", e.path)) {
                let owned = owners.entry(owner.trim().to_string()).or_default();
                if !owned.contains(&e.path) {
                    owned.push(e.path.clone());
                }
            }
        } else if let Some(file) = line.strip_prefix("file ").and_then(|l| l.strip_suffix(" is not owned by any package")) {
            if let Some(e) = visible.iter().find(|e| file == format!("/{}", e.path)) {
                unowned.insert(e.path.clone());
            }
        }
    }
    // A file some package owns is never hand-installed.
    for owned in owners.values().flatten() {
        unowned.remove(owned);
    }
    (owners, unowned)
}

#[cfg(test)]
mod tests {
    use super::super::testing::{commands, hub_of, words};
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

    /// `rpm -qf`'s reply for the fixture's visible desktop entries
    /// (firefox.desktop, some-appimage.desktop): every file of each owner
    /// with the owner's name, and a sentence for a file no package owns.
    const OWNERS: &str = "/usr/lib/firefox/firefox\tfirefox\n/usr/share/applications/firefox.desktop\tfirefox\nfile /usr/share/applications/some-appimage.desktop is not owned by any package\n";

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
        let apps = packages(read_apps(&fixture("installed-rpm"), &runner()).apps);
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
        // No locale: the plain names, whatever the locale running the tests.
        let apps = read_apps_in(&fixture("installed-rpm"), &runner, &|_| None).apps;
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
            ["rpm", "-qf", "--queryformat", "[%{FILENAMES}\\t%{=NAME}\\n]","/usr/share/applications/firefox.desktop", "/usr/share/applications/some-appimage.desktop"],
            "the owners of the visible entries, asked in one command"
        );
        assert_eq!(asked.len(), 2, "two commands in all: {asked:?}");
    }

    #[test]
    fn an_entry_rpm_owns_is_not_listed_as_a_hand_installed_desktop_entry() {
        let root = fixture("installed-rpm");
        let apps = read_apps(&root, &runner()).apps;
        assert_eq!(of(&apps, "rpm\\firefox").entries, ["usr/share/applications/firefox.desktop"], "the package records its entry");
        let hand: Vec<&str> = apps.iter().filter(|a| a.source == Source::DesktopEntry).map(|a| a.package.as_str()).collect();
        let appimage = root.path("usr/share/applications/some-appimage.desktop").display().to_string();
        assert_eq!(hand, [appimage.as_str()], "only the entry no package owns");
    }

    /// The rows read from the fixture with `owners` as `rpm -qf`'s reply
    /// (none: it does not start): the entries each package row records, and
    /// the hand-installed entries (relative to the root).
    fn owned_with(owners: Option<&str>) -> (HashMap<String, Vec<String>>, Vec<String>) {
        let root = fixture("installed-rpm");
        let runner = RecordingRunner::default();
        runner.prepare(When::Arg("-qa".into()), 0, PACKAGES);
        if let Some(owners) = owners {
            runner.prepare(When::Arg("-qf".into()), 1, owners);
        }
        let apps = read_apps(&root, &runner).apps;
        assert!(apps.iter().any(|a| a.source == Source::Rpm), "the packages are listed");
        let recorded = apps.iter().filter(|a| a.source == Source::Rpm && !a.entries.is_empty()).map(|a| (a.package.clone(), a.entries.clone())).collect();
        let prefix = root.path("usr").display().to_string();
        let hand = apps.iter().filter(|a| a.source == Source::DesktopEntry).map(|a| a.package.replace(&prefix, "usr")).collect();
        (recorded, hand)
    }

    fn recorded(pairs: &[(&str, &str)]) -> HashMap<String, Vec<String>> {
        pairs.iter().map(|(p, e)| (p.to_string(), vec![e.to_string()])).collect()
    }

    #[test]
    fn an_entry_two_packages_own_stays_package_owned_and_the_others_keep_their_owners() {
        let reply = "/usr/share/applications/firefox.desktop\tfirefox\n/usr/lib/firefox/firefox\tfirefox\n\
            /usr/share/applications/firefox.desktop\tfirefox-wayland\n\
            /usr/share/applications/some-appimage.desktop\thelper-tool\n/usr/share/applications/helper-tool.desktop\thelper-tool\n";
        let (entries, hand) = owned_with(Some(reply));
        assert_eq!(entries, recorded(&[("firefox", "usr/share/applications/firefox.desktop"), ("helper-tool", "usr/share/applications/some-appimage.desktop")]));
        assert!(hand.is_empty(), "no entry is hand-installed: {hand:?}");
    }

    #[test]
    fn a_warning_in_rpms_reply_never_makes_a_system_entry_hand_installed() {
        let warning = "warning: Found bdb_ro database while attempting sqlite backend: using bdb_ro backend.\n";
        let (entries, hand) = owned_with(Some(&format!("{warning}{OWNERS}")));
        assert_eq!(entries, recorded(&[("firefox", "usr/share/applications/firefox.desktop")]));
        assert_eq!(hand, ["usr/share/applications/some-appimage.desktop"], "the entry rpm says no package owns");
        let (_, hand) = owned_with(Some(&format!("/usr/share/applications/firefox.desktop\tfirefox\n{warning}")));
        assert!(hand.is_empty(), "rpm said nothing of some-appimage.desktop: it may be a package's: {hand:?}");
        let (_, hand) = owned_with(Some("il file /usr/share/applications/some-appimage.desktop non appartiene ad alcun pacchetto\n"));
        assert!(hand.is_empty(), "a sentence that is not rpm's own: {hand:?}");
    }

    #[test]
    fn when_rpm_cannot_tell_the_owners_no_system_entry_is_hand_installed() {
        let (entries, hand) = owned_with(None);
        assert!(entries.is_empty() && hand.is_empty(), "rpm -qf did not start: {entries:?} {hand:?}");
    }

    #[test]
    fn without_an_rpm_database_the_source_is_skipped_and_the_others_still_list() {
        let runner = runner();
        let apps = packages(read_apps(&fixture("installed-pacman"), &runner).apps);
        assert!(runner.launches().is_empty(), "rpm is not asked: {:?}", runner.launches());
        assert_eq!(apps.len(), 5, "the pacman rows are all there");
        assert!(apps.iter().all(|a| a.source == Source::Pacman));
    }

    #[test]
    fn an_rpm_command_that_does_not_start_lists_nothing() {
        // The fixture's files are the user's, not root's: its entries are
        // read as the user's own hand-installed ones, which are not rpm rows.
        let apps: Vec<App> = read_apps(&fixture("installed-rpm"), &RecordingRunner::default()).apps.into_iter().filter(|a| a.source != Source::DesktopEntry).collect();
        assert!(apps.is_empty(), "{:?}", apps.iter().map(|a| &a.key).collect::<Vec<_>>());
    }

    fn rpm_row(package: &str, name: &str) -> App {
        App { key: format!("rpm\\{package}"), name: name.into(), package: package.into(), source: Source::Rpm, desktop_app: true, ..Default::default() }
    }

    /// The context whose programs run as root are those of a system with
    /// the front end `installed` ("dnf" with yum and zypper too, "yum" or
    /// "zypper" alone, else none), and its runner.
    fn installed(installed: &str) -> (AddonContext, std::sync::Arc<RecordingRunner>) {
        let programs = match installed {
            "dnf" => "root-programs",
            "yum" => "root-programs-yum",
            "zypper" => "root-programs-zypper",
            _ => "root-programs-no-pkexec",
        };
        let (ctx, runner) = AddonContext::recording();
        (ctx.with_programs(fixture(programs)), runner)
    }

    /// Runs `act` on the hub of `apps` with the front end `installed`
    /// ([`installed`]), with `prepare` answering the commands: the commands
    /// run and the message.
    fn job(apps: Vec<App>, installed: &str, prepare: &[(&str, i32, &str)], act: impl FnOnce(&Hub)) -> (Vec<Vec<String>>, Option<(String, bool)>) {
        let (ctx, runner) = self::installed(installed);
        for (arg, code, output) in prepare {
            runner.prepare(When::Arg(arg.to_string()), *code, output);
        }
        let hub = hub_of(ctx, apps);
        act(&hub);
        crate::addons::until("the job ends", || hub.lock().busy.is_none() && !hub.running());
        let message = hub.lock().message.clone();
        (commands(&runner), message)
    }

    fn uninstall(installed: &str, keys: &[&str], code: i32, output: &str) -> (Vec<Vec<String>>, Option<(String, bool)>) {
        let apps = vec![rpm_row("firefox", "Firefox"), rpm_row("gimp", "GIMP")];
        let keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
        job(apps, installed, &[("--test", 0, ""), ("remove", code, output)], |hub| hub.uninstall(keys))
    }

    #[test]
    fn with_dnf_ticked_rpm_rows_are_removed_by_dnf_through_pkexec_in_one_command() {
        let (commands, message) = uninstall("dnf", &["rpm\\firefox", "rpm\\gimp"], 0, "");
        assert_eq!(commands[0], words(&["rpm", "--erase", "--test", "--", "firefox", "gimp"]), "first what the removal would break, without root");
        assert_eq!(commands[1], words(&["/usr/bin/pkexec", "/usr/bin/dnf", "remove", "-y", "--", "firefox", "gimp"]));
        assert_eq!(commands.iter().filter(|c| c[0] == "/usr/bin/pkexec").count(), 1, "one command: {commands:?}");
        assert_eq!(message, Some(("2 of 2 applications were uninstalled.".into(), false)));
    }

    #[test]
    fn with_only_zypper_the_rpm_row_is_removed_by_zypper_through_pkexec() {
        let (commands, message) = uninstall("zypper", &["rpm\\firefox"], 0, "");
        assert_eq!(commands[1], words(&["/usr/bin/pkexec", "/usr/sbin/zypper", "--non-interactive", "remove", "firefox"]));
        assert_eq!(message, Some(("Firefox was uninstalled.".into(), false)));
    }

    #[test]
    fn with_only_yum_the_rpm_row_is_removed_by_yum_through_pkexec() {
        let (commands, message) = uninstall("yum", &["rpm\\firefox"], 0, "");
        assert_eq!(commands[0], words(&["rpm", "--erase", "--test", "--", "firefox"]), "first what the removal would break, without root");
        assert_eq!(commands[1], words(&["/usr/bin/pkexec", "/usr/bin/yum", "remove", "-y", "--", "firefox"]));
        assert_eq!(message, Some(("Firefox was uninstalled.".into(), false)));
    }

    #[test]
    fn the_front_end_is_the_one_root_keeps_and_no_program_is_asked_which_it_is() {
        for installed in ["dnf", "yum", "zypper"] {
            let (commands, _) = uninstall(installed, &["rpm\\firefox"], 0, "");
            assert!(commands.iter().all(|c| !c.contains(&"--version".to_string())), "{installed}: nothing found through the PATH: {commands:?}");
            assert_eq!(commands[..2].iter().map(|c| c[0].as_str()).collect::<Vec<_>>(), ["rpm", "/usr/bin/pkexec"], "{installed}: the dry run, then the removal: {commands:?}");
        }
    }

    #[test]
    fn without_a_front_end_where_root_keeps_its_programs_nothing_runs() {
        let (commands, message) = uninstall("none", &["rpm\\firefox"], 0, "");
        assert!(commands.is_empty(), "no front end is guessed: {commands:?}");
        assert_eq!(message, Some(("Firefox was not uninstalled: no supported package manager (dnf, yum or zypper) was found.".into(), true)));
    }

    #[test]
    fn zypper_refuses_a_package_id_that_looks_like_an_option_and_runs_nothing() {
        let apps = vec![rpm_row("--root=/x", "X")];
        let (commands, message) = job(apps, "zypper", &[], |hub| hub.uninstall(vec!["rpm\\--root=/x".into()]));
        assert!(commands.iter().all(|c| !c.contains(&"--root=/x".to_string())), "nothing is checked or removed: {commands:?}");
        assert_eq!(message, Some(("X was not uninstalled: zypper can't take the package name \"--root=/x\".".into(), true)));
    }

    #[test]
    fn packages_that_need_the_ticked_one_refuse_its_removal_with_either_front_end() {
        let broken = "error: Failed dependencies:\n\tlibgtk-3.so.0()(64bit) is needed by (installed) gimp-2.10.38-1.fc41.x86_64\n\tgtk3 = 3.24.43-1.fc41 is needed by (installed) gnome-shell-extension-user-theme-47.0-1.fc41.noarch\n\tlibgtk-3.so.0()(64bit) is needed by (installed) firefox-134.0-1.fc41.x86_64\n";
        let apps = vec![rpm_row("gtk3", "gtk3"), rpm_row("firefox", "Firefox")];
        for installed in ["dnf", "yum", "zypper"] {
            let (commands, message) = job(apps.clone(), installed, &[("--test", 1, broken)], |hub| hub.uninstall(vec!["rpm\\gtk3".into(), "rpm\\firefox".into()]));
            assert!(commands.iter().all(|c| c[0] != "/usr/bin/pkexec"), "nothing is removed: {commands:?}");
            assert_eq!(message, Some(("0 of 2 applications were uninstalled. gtk3 and Firefox were not uninstalled: gimp and gnome-shell-extension-user-theme need them.".into(), true)));
        }
    }

    #[test]
    fn a_refused_password_prompt_leaves_the_rpm_row_and_says_so() {
        let (_, message) = uninstall("dnf", &["rpm\\firefox"], 126, "");
        assert_eq!(message, Some(("Firefox was not uninstalled: the password prompt was closed.".into(), true)));
    }

    #[test]
    fn the_front_end_refusing_is_said_in_plain_words() {
        let protected = "Error: \n Problem: The operation would result in removing the following protected packages: systemd\n";
        let (_, message) = uninstall("dnf", &["rpm\\firefox"], 1, protected);
        assert_eq!(message, Some(("Firefox was not uninstalled: the system protects systemd.".into(), true)));
        let (_, message) = uninstall("zypper", &["rpm\\firefox"], 104, "Loading repository data...\nReading installed packages...\nNo provider of 'firefox' found.\n");
        assert_eq!(message, Some(("zypper did not uninstall Firefox: No provider of 'firefox' found.".into(), true)));
    }

    /// Reads the list of two rpm rows with the front end `installed`
    /// ([`installed`]) and `prepare` answering the commands: each row's
    /// newer version, whether a source could check, and the commands run.
    fn listed_with_updates(installed: &str, prepare: &[(&str, i32, &str)]) -> (Vec<(String, String)>, bool, Vec<Vec<String>>) {
        let (ctx, runner) = self::installed(installed);
        for (arg, code, output) in prepare {
            runner.prepare(When::Arg(arg.to_string()), *code, output);
        }
        let apps = vec![rpm_row("firefox", "Firefox"), rpm_row("glibc.i686", "glibc")];
        let hub = hub_of(ctx, apps);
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
        let (rows, checked, commands) = listed_with_updates("dnf", &[("check-update", 100, reply)]);
        assert_eq!(rows, newer("134.0-1.fc41", "2.40-10.fc41"));
        assert!(checked, "the Updates group is shown");
        assert_eq!(commands, [words(&["/usr/bin/dnf", "check-update", "--cacheonly", "--quiet"])], "no pkexec, no refresh of the metadata");
        let (rows, checked, _) = listed_with_updates("dnf", &[("check-update", 0, "")]);
        assert_eq!((rows, checked), (newer("", ""), true), "nothing newer is a check too");
    }

    #[test]
    fn with_only_zypper_newer_versions_come_from_its_cached_metadata() {
        let reply = "Loading repository data...\nReading installed packages...\nS | Repository | Name    | Current Version | Available Version | Arch\n--+------------+---------+-----------------+-------------------+-------\nv | Main       | firefox | 133.0-1.1       | 134.0-1.1         | x86_64\n";
        let (rows, checked, commands) = listed_with_updates("zypper", &[("list-updates", 0, reply)]);
        assert_eq!(rows, newer("134.0-1.1", ""));
        assert!(checked);
        assert_eq!(commands, [words(&["/usr/sbin/zypper", "--non-interactive", "--no-refresh", "list-updates"])], "zypper's check alone");
    }

    #[test]
    fn with_only_yum_newer_versions_come_from_its_cached_metadata() {
        // yum wraps a long name: its version and repository go to the next line.
        let reply = "firefox.x86_64                     134.0-1.el7                    updates\n\
            glibc.i686\n                                   2.17-326.el7                   updates\n\
            \nObsoleting Packages\nold.x86_64    1-1    updates\n";
        let (rows, checked, commands) = listed_with_updates("yum", &[("-C", 100, reply)]);
        assert_eq!(rows, newer("134.0-1.el7", "2.17-326.el7"));
        assert!(checked);
        assert_eq!(commands, [words(&["/usr/bin/yum", "-C", "-q", "check-update"])], "yum's check alone: no pkexec, no refresh of the metadata");
    }

    #[test]
    fn without_dnf_yum_or_zypper_rpm_rows_offer_no_action_and_say_why() {
        let apps = packages(read_apps(&fixture("installed-rpm-no-front-end"), &runner()).apps);
        let firefox = of(&apps, "rpm\\firefox");
        assert_eq!(firefox.uninstall_blocker().as_deref(), Some("No supported package manager (dnf, yum or zypper) was found: firefox can't be uninstalled or updated here."));
        let with_dnf = packages(read_apps(&fixture("installed-rpm"), &runner()).apps);
        assert!(with_dnf.iter().all(|a| a.uninstall_blocker().is_none()), "dnf is installed");
    }

    #[test]
    fn a_front_end_that_cannot_check_leaves_the_updates_unknown() {
        let (rows, checked, commands) = listed_with_updates("none", &[]);
        assert_eq!((rows, checked), (newer("", ""), false), "no front end: the Updates group stays hidden");
        assert!(commands.is_empty(), "no front end is guessed: {commands:?}");
        let (rows, checked, _) = listed_with_updates("dnf", &[("check-update", 1, "Error: Cache-only enabled but no cache for 'fedora'\n")]);
        assert_eq!((rows, checked), (newer("", ""), false), "no cached metadata");
    }

    #[test]
    fn updating_rpm_rows_upgrades_them_through_pkexec_in_one_command() {
        let with_update = |package: &str, name: &str| App { available: "2".into(), ..rpm_row(package, name) };
        let apps = vec![with_update("firefox", "Firefox"), with_update("gimp", "GIMP")];
        let (commands, message) = job(apps.clone(), "dnf", &[("upgrade", 0, "")], |hub| hub.update(vec!["rpm\\firefox".into(), "rpm\\gimp".into()]));
        assert_eq!(commands[0], words(&["/usr/bin/pkexec", "/usr/bin/dnf", "upgrade", "-y", "--", "firefox", "gimp"]));
        assert_eq!(message, Some(("Updated Firefox and GIMP.".into(), false)));
        let (commands, _) = job(apps.clone(), "zypper", &[("update", 0, "")], |hub| hub.update(vec!["rpm\\firefox".into()]));
        assert_eq!(commands[0], words(&["/usr/bin/pkexec", "/usr/sbin/zypper", "--non-interactive", "update", "firefox"]));
        let (commands, message) = job(apps, "yum", &[("update", 0, "")], |hub| hub.update(vec!["rpm\\firefox".into()]));
        assert_eq!(commands[0], words(&["/usr/bin/pkexec", "/usr/bin/yum", "update", "-y", "--", "firefox"]), "with only yum");
        assert_eq!(message, Some(("Updated Firefox.".into(), false)));
    }

    /// Reads this PC's rpm database through rpm (read-only); a system
    /// without one has nothing to read and the test says so.
    #[test]
    #[ignore]
    fn real_linux_lists_its_rpm_packages() {
        let root = FsRoot::system();
        if !Database::Rpm.present(&root) {
            println!("no rpm database on this PC: nothing to read");
            return;
        }
        let t = std::time::Instant::now();
        let apps = read_apps(&root, &crate::platform::SystemRunner).apps.into_iter().filter(|a| a.source == Source::Rpm).collect::<Vec<_>>();
        println!("{} packages in {:?}, {} desktop apps", apps.len(), t.elapsed(), apps.iter().filter(|a| a.desktop_app).count());
        for a in apps.iter().filter(|a| a.desktop_app) {
            println!("{:<40} {:<28} {:<10} {:>12} {:<24} {}", a.name, a.version, a.installed, a.size_reported, a.publisher, a.package);
        }
        assert!(!apps.is_empty(), "an rpm database lists its packages");
        assert!(apps.iter().all(|a| a.source == Source::Rpm && !a.version.is_empty()));
    }
}
