//! dpkg's database (Debian, Ubuntu, Mint…): the packages apt installed,
//! read from dpkg's status file and file lists; removed and updated with apt.

use super::*;

/// dpkg's status file: one paragraph per package it knows.
const STATUS: &str = "var/lib/dpkg/status";
/// dpkg's file lists: `<package>.list` (`<package>:<arch>.list` for a
/// package installed for several architectures).
const INFO: &str = "var/lib/dpkg/info";

/// The packages dpkg installed; nothing when there is no dpkg database.
pub(super) fn read(root: &FsRoot) -> Vec<App> {
    let Some(status) = root.read(STATUS) else { return Vec::new() };
    let dirs = application_dirs(&|_| None);
    let entries: Vec<DesktopEntry> = desktop_entries_in(root, &dirs).collect();
    let entries: HashMap<&str, &DesktopEntry> = entries.iter().map(|e| (e.path.as_str(), e)).collect();
    let mut apps = Vec::new();
    for paragraph in status.split("\n\n") {
        let fields = fields(paragraph);
        let field = |key: &str| fields.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| *v).unwrap_or_default();
        let name = field("Package");
        // Removed packages whose configuration is kept, and packages dpkg
        // did not finish installing, are not installed.
        if name.is_empty() || field("Status") != "install ok installed" {
            continue;
        }
        // A package installed for several architectures is one per
        // architecture, and apt names each "<package>:<arch>".
        let arch = field("Architecture");
        let package = if field("Multi-Arch") == "same" && !arch.is_empty() { format!("{name}:{arch}") } else { name.to_string() };
        let list = format!("{INFO}/{package}.list");
        let list = if root.probe(&list) { list } else { format!("{INFO}/{name}:{arch}.list") };
        let files = root.read(&list).unwrap_or_default();
        let owned: Vec<String> = files.lines().map(|f| f.trim().trim_start_matches('/')).filter(|f| f.ends_with(".desktop")).map(String::from).collect();
        let entry = owned.iter().filter_map(|f| entries.get(f.as_str())).find(|e| e.visible());
        // dpkg records no install date: its file list is written when the
        // package is unpacked.
        let installed = std::fs::metadata(root.path(&list)).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| ymd(d.as_secs() as i64)).unwrap_or_default();
        apps.push(App {
            key: format!("dpkg\\{package}"),
            name: entry.map(|e| e.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| name.to_string()),
            desktop_app: entry.is_some(),
            version: field("Version").to_string(),
            publisher: without_email(field("Maintainer")),
            // dpkg records KiB.
            size_reported: field("Installed-Size").parse::<u64>().unwrap_or(0) * 1024,
            installed,
            no_remove: field("Essential") == "yes",
            source: Source::Dpkg,
            package,
            // Its entries are its own, not hand-installed ones.
            entries: owned,
            ..Default::default()
        });
    }
    apps
}

/// Gives the dpkg rows the newer versions of the package lists apt already
/// downloaded: apt simulates the upgrade, without root and without
/// downloading. Whether it could check.
pub(super) fn updates(ctx: &AddonContext, apps: &mut [App]) -> bool {
    use crate::addons::package_manager::readiness::{ask, Answer};
    if !apps.iter().any(|a| a.source == Source::Dpkg) {
        return false;
    }
    let stop = std::sync::atomic::AtomicBool::new(false);
    let Some(Answer::Exited(0, text)) = ask(ctx, "apt-get", &["--simulate", "dist-upgrade"], &stop) else { return false };
    // "Inst gimp [2.10.34-1+deb12u2] (2.10.34-1+deb12u3 Debian:12.8/stable [amd64])";
    // a package new to the system has no installed version in brackets.
    let newer: HashMap<&str, &str> = text
        .lines()
        .filter_map(|l| {
            let mut words = l.split_whitespace();
            let (inst, package, installed, version) = (words.next()?, words.next()?, words.next()?, words.next()?);
            (inst == "Inst" && installed.starts_with('[')).then_some((package, version.strip_prefix('(')?))
        })
        .collect();
    for a in apps.iter_mut().filter(|a| a.source == Source::Dpkg) {
        let newer = newer.get(a.package.as_str()).or_else(|| a.package.split_once(':').and_then(|(name, _)| newer.get(name)));
        a.available = newer.map(|v| v.to_string()).unwrap_or_default();
    }
    true
}

/// The `Key: value` fields of a status paragraph (continuation lines left out).
fn fields(paragraph: &str) -> Vec<(&str, &str)> {
    paragraph.lines().filter(|l| !l.starts_with([' ', '\t'])).filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim(), v.trim())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_root::fixture;

    /// Every row of the fixture, its user's environment empty.
    fn all_rows() -> Vec<App> {
        let runner = crate::platform::RecordingRunner::default();
        let apps = read_apps_in(&fixture("installed-dpkg"), &runner, &|_| None);
        let others: Vec<_> = runner.launches().into_iter().filter(|l| !matches!(l, crate::platform::Launch::Run { program, .. } if program == "snap" || program == "rpm")).collect();
        assert!(others.is_empty(), "read from the files, no command: {others:?}");
        apps
    }

    /// The dpkg rows of the fixture.
    fn listed() -> Vec<App> {
        all_rows().into_iter().filter(|a| a.source == Source::Dpkg).collect()
    }

    fn the<'a>(apps: &'a [App], key: &str) -> &'a App {
        apps.iter().find(|a| a.key == key).unwrap_or_else(|| panic!("no row {key}: {:?}", apps.iter().map(|a| &a.key).collect::<Vec<_>>()))
    }

    #[test]
    fn the_dpkg_reader_lists_only_installed_packages() {
        let mut keys: Vec<String> = listed().into_iter().map(|a| a.key).collect();
        keys.sort();
        assert_eq!(keys, ["dpkg\\bash", "dpkg\\firefox-esr", "dpkg\\gimp", "dpkg\\helper-tool", "dpkg\\libc6:amd64", "dpkg\\libc6:i386"], "\"deinstall ok config-files\" and a half-configured package are not listed");
    }

    #[test]
    fn a_dpkg_row_carries_its_version_maintainer_and_size_in_bytes() {
        let apps = listed();
        let gimp = the(&apps, "dpkg\\gimp");
        assert_eq!((gimp.version.as_str(), gimp.publisher.as_str(), gimp.source, gimp.package.as_str()), ("2.10.34-1+deb12u2", "Debian GNOME Maintainers", Source::Dpkg, "gimp"));
        assert_eq!(gimp.size_reported, 19_876 * 1024, "dpkg records KiB");
        assert!(!gimp.user_scope, "a system package");
        let i386 = the(&apps, "dpkg\\libc6:i386");
        assert_eq!((i386.name.as_str(), i386.package.as_str(), i386.size_reported), ("libc6", "libc6:i386", 12_425 * 1024), "apt names each architecture's copy");
    }

    #[test]
    fn a_package_owning_a_visible_desktop_entry_is_a_desktop_app_named_after_it() {
        let apps = listed();
        let shown = |key: &str| (the(&apps, key).name.clone(), the(&apps, key).desktop_app);
        assert_eq!(shown("dpkg\\firefox-esr"), ("Firefox ESR".into(), true));
        assert_eq!(shown("dpkg\\gimp"), ("GNU Image Manipulation Program".into(), true));
        assert_eq!(shown("dpkg\\helper-tool"), ("helper-tool".into(), false), "its only entry has NoDisplay=true");
        assert_eq!(shown("dpkg\\bash"), ("bash".into(), false), "no desktop entry: the package name");
    }

    #[test]
    fn a_dpkg_packages_desktop_entries_are_not_hand_installed_ones() {
        let apps = all_rows();
        let gimp = the(&apps, "dpkg\\gimp");
        assert_eq!(gimp.entries, ["usr/share/applications/gimp.desktop"], "the entries dpkg's file list records");
        let entry_rows: Vec<&str> = apps.iter().filter(|a| a.source == Source::DesktopEntry).map(|a| a.name.as_str()).collect();
        assert_eq!(entry_rows, ["Tool"], "only the entry no dpkg package owns; dpkg's rows open the system folders");
    }

    #[test]
    fn an_essential_package_says_why_it_cannot_be_uninstalled() {
        let apps = listed();
        assert_eq!(the(&apps, "dpkg\\bash").uninstall_blocker().as_deref(), Some("bash is essential to the system: apt does not remove it."));
        assert_eq!(the(&apps, "dpkg\\gimp").uninstall_blocker(), None);
    }

    #[test]
    fn the_install_date_is_when_dpkg_wrote_the_package_file_list() {
        let dir = std::env::temp_dir().join(format!("upcm-dpkg-{}-{:?}", std::process::id(), std::thread::current().id()));
        let info = dir.join("var/lib/dpkg/info");
        std::fs::create_dir_all(&info).unwrap();
        std::fs::write(dir.join("var/lib/dpkg/status"), "Package: tool\nStatus: install ok installed\nVersion: 1\n").unwrap();
        let list = std::fs::File::create(info.join("tool.list")).unwrap();
        // 2023-07-22 12:00 UTC.
        list.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_690_027_200)).unwrap();
        let apps = read_apps(&FsRoot::at(&dir), &crate::platform::RecordingRunner::default());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(apps.iter().map(|a| a.installed.as_str()).collect::<Vec<_>>(), ["2023-07-22"]);
    }

    #[test]
    fn no_dpkg_database_lists_no_dpkg_row() {
        let runner = crate::platform::RecordingRunner::default();
        assert!(read_apps(&fixture("installed-pacman"), &runner).iter().all(|a| a.source != Source::Dpkg));
        assert!(read_apps(&fixture("desktop"), &runner).iter().all(|a| a.source != Source::Dpkg));
    }

    fn dpkg_row(package: &str, name: &str) -> App {
        App { key: format!("dpkg\\{package}"), name: name.into(), package: package.into(), source: Source::Dpkg, desktop_app: true, ..Default::default() }
    }

    /// The hub listing `apps` (read again as they are after a job).
    fn hub_of(ctx: AddonContext, apps: Vec<App>) -> Hub {
        let listed = apps.clone();
        let hub = Hub::new(ctx).with_registry(move || listed.clone());
        hub.lock().apps = apps;
        hub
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

    /// Runs `job` on the hub of `apps`, the commands answering `replies`
    /// (an argument they carry, exit code, output): the commands run, the
    /// message and the rows left.
    fn job(apps: Vec<App>, replies: &[(&str, i32, &str)], job: impl FnOnce(&Hub)) -> (Vec<Vec<String>>, Option<(String, bool)>, usize) {
        let (ctx, runner) = AddonContext::recording();
        for (arg, code, output) in replies {
            runner.prepare(crate::platform::When::Arg(arg.to_string()), *code, output);
        }
        let hub = hub_of(ctx, apps);
        job(&hub);
        crate::addons::until("the job ends", || hub.lock().busy.is_none() && !hub.running());
        let st = hub.lock();
        (commands(&runner), st.message.clone(), st.apps.len())
    }

    fn uninstall(apps: Vec<App>, keys: &[&str], replies: &[(&str, i32, &str)]) -> (Vec<Vec<String>>, Option<(String, bool)>, usize) {
        job(apps, replies, |hub| hub.uninstall(keys.iter().map(|k| k.to_string()).collect()))
    }

    #[test]
    fn uninstalling_dpkg_rows_removes_them_with_apt_through_pkexec_in_one_command() {
        let apps = vec![dpkg_row("firefox-esr", "Firefox ESR"), dpkg_row("gimp", "GIMP")];
        let simulated = "NOTE: This is only a simulation!\nRemv firefox-esr [128.5.0esr-1~deb12u1]\nRemv gimp [2.10.34-1+deb12u2]\n";
        let (commands, message, _) = uninstall(apps, &["dpkg\\firefox-esr", "dpkg\\gimp"], &[("--simulate", 0, simulated), ("--yes", 0, "")]);
        assert_eq!(commands[0], words(&["apt-get", "--simulate", "remove", "firefox-esr", "gimp"]), "first what apt would remove, without root");
        assert_eq!(commands[1], words(&["pkexec", "apt-get", "remove", "--yes", "firefox-esr", "gimp"]));
        assert_eq!(commands.iter().filter(|c| c[0] == "pkexec").count(), 1, "one command: {commands:?}");
        assert_eq!(message, Some(("2 of 2 applications were uninstalled.".into(), false)));
    }

    #[test]
    fn apt_removing_packages_that_need_the_ticked_one_is_refused_in_plain_words() {
        let simulated = "Remv firefox-esr [128.5.0esr-1~deb12u1] [libgtk-3-0:amd64 ]\nRemv gimp [2.10.34-1+deb12u2] [libgtk-3-0:amd64 ]\nRemv libgtk-3-0:amd64 [3.24.38-2~deb12u3]\n";
        let (commands, message, left) = uninstall(vec![dpkg_row("libgtk-3-0:amd64", "libgtk-3-0")], &["dpkg\\libgtk-3-0:amd64"], &[("--simulate", 0, simulated)]);
        assert!(commands.iter().all(|c| c[0] != "pkexec"), "nothing is removed: {commands:?}");
        assert_eq!(message, Some(("libgtk-3-0 was not uninstalled: firefox-esr and gimp need it.".into(), true)));
        assert_eq!(left, 1, "the row stays");
    }

    #[test]
    fn apts_refusal_is_said_in_plain_words() {
        let refusal = "Reading package lists...\nE: Unable to locate package ghost\n";
        let (_, message, left) = uninstall(vec![dpkg_row("ghost", "Ghost")], &["dpkg\\ghost"], &[("--simulate", 100, refusal)]);
        assert_eq!(message, Some(("apt did not uninstall Ghost: Unable to locate package ghost.".into(), true)));
        assert_eq!(left, 1);
        let (_, message, _) = uninstall(vec![dpkg_row("gimp", "GIMP")], &["dpkg\\gimp"], &[("--simulate", 0, "Remv gimp [2]\n"), ("--yes", 100, "E: Could not get lock /var/lib/dpkg/lock-frontend. It is held by process 4242 (unattended-upgr)\n")]);
        assert_eq!(message, Some(("apt did not uninstall GIMP: Could not get lock /var/lib/dpkg/lock-frontend. It is held by process 4242 (unattended-upgr).".into(), true)));
    }

    #[test]
    fn a_refused_password_prompt_leaves_the_dpkg_row_and_says_so() {
        let (_, message, left) = uninstall(vec![dpkg_row("gimp", "GIMP")], &["dpkg\\gimp"], &[("--simulate", 0, "Remv gimp [2]\n"), ("--yes", 126, "")]);
        assert_eq!(message, Some(("GIMP was not uninstalled: the password prompt was closed.".into(), true)));
        assert_eq!(left, 1);
    }

    #[test]
    fn an_essential_package_is_not_handed_to_apt() {
        let bash = App { no_remove: true, ..dpkg_row("bash", "bash") };
        let (commands, message, _) = uninstall(vec![bash], &["dpkg\\bash"], &[]);
        assert!(commands.iter().all(|c| c[0] != "pkexec" && !c.contains(&"remove".to_string())), "nothing is removed: {commands:?}");
        assert_eq!(message, Some(("bash is essential to the system: apt does not remove it.".into(), true)));
    }

    #[test]
    fn newer_dpkg_versions_come_from_the_downloaded_package_lists_without_root() {
        let (ctx, runner) = AddonContext::recording();
        let simulated = "NOTE: This is only a simulation!\nInst gimp [2.10.34-1+deb12u2] (2.10.34-1+deb12u3 Debian:12.8/stable [amd64])\nInst libnew (1.0 Debian:12.8/stable [amd64])\nInst libc6:i386 [2.36-9+deb12u8] (2.36-9+deb12u9 Debian-Security:12/stable-security [i386])\nConf gimp (2.10.34-1+deb12u3 Debian:12.8/stable [amd64])\n";
        runner.prepare(crate::platform::When::Arg("dist-upgrade".into()), 0, simulated);
        let hub = hub_of(ctx, vec![dpkg_row("firefox-esr", "Firefox ESR"), dpkg_row("gimp", "GIMP"), dpkg_row("libc6:i386", "libc6")]);
        hub.refresh();
        crate::addons::until("the list is read", || !hub.lock().listing);
        let st = hub.lock();
        let newer: Vec<(String, String)> = st.apps.iter().map(|a| (a.package.clone(), a.available.clone())).collect();
        assert_eq!(newer, [("firefox-esr".to_string(), String::new()), ("gimp".to_string(), "2.10.34-1+deb12u3".to_string()), ("libc6:i386".to_string(), "2.36-9+deb12u9".to_string())]);
        assert!(st.sources_checked, "the Updates group is shown");
        assert_eq!(commands(&runner), [words(&["apt-get", "--simulate", "dist-upgrade"])], "no pkexec, no download");
    }

    #[test]
    fn without_apt_no_dpkg_update_is_checked() {
        let (ctx, _runner) = AddonContext::recording();
        let hub = hub_of(ctx, vec![dpkg_row("gimp", "GIMP")]);
        hub.refresh();
        crate::addons::until("the list is read", || !hub.lock().listing);
        assert!(!hub.lock().sources_checked, "the Updates group stays hidden");
    }

    #[test]
    fn updating_dpkg_rows_upgrades_them_with_apt_through_pkexec_in_one_command() {
        let with_update = |package: &str, name: &str| App { available: "2".into(), ..dpkg_row(package, name) };
        let apps = vec![with_update("firefox-esr", "Firefox ESR"), with_update("gimp", "GIMP")];
        let (commands, message, _) = job(apps, &[("--only-upgrade", 0, "")], |hub| hub.update(vec!["dpkg\\firefox-esr".into(), "dpkg\\gimp".into()]));
        assert_eq!(commands[0], words(&["pkexec", "apt-get", "install", "--only-upgrade", "--yes", "firefox-esr", "gimp"]));
        assert_eq!(message, Some(("Updated Firefox ESR and GIMP.".into(), false)));
    }

    /// Reads this PC's dpkg database (read-only, no command); skipped
    /// where there is none.
    #[test]
    #[ignore]
    fn real_linux_lists_its_dpkg_packages() {
        let root = FsRoot::system();
        if !root.probe(STATUS) {
            println!("no dpkg database on this PC: skipped");
            return;
        }
        let t = std::time::Instant::now();
        let apps: Vec<App> = read_apps(&root, &crate::platform::SystemRunner).into_iter().filter(|a| a.source == Source::Dpkg).collect();
        println!("{} dpkg packages in {:?}, {} desktop apps", apps.len(), t.elapsed(), apps.iter().filter(|a| a.desktop_app).count());
        for a in apps.iter().filter(|a| a.desktop_app) {
            println!("{:<40} {:<24} {:<10} {:>12} {:<28} {}", a.name, a.version, a.installed, a.size_reported, a.publisher, a.package);
        }
        assert!(!apps.is_empty(), "a dpkg database lists its packages");
        assert!(apps.iter().all(|a| !a.version.is_empty()));
    }
}
