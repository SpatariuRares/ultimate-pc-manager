//! Tests for `crate::addons::package_manager::packagekit`.

use super::super::catalog::Pin;
use super::bus::recorded::PROGRAM;
use super::*;
use crate::platform::{Launch, When};

fn never() -> AtomicBool {
    AtomicBool::new(false)
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

/// The words of every recorded transaction, in order (each also ran in
/// the fixed locale and named PackageKit's service).
fn calls(runner: &crate::platform::RecordingRunner) -> Vec<Vec<String>> {
    runner
        .launches()
        .into_iter()
        .map(|l| match l {
            Launch::Run { program, args, untranslated, .. } => {
                assert_eq!((program.as_str(), untranslated), (PROGRAM, true));
                args
            }
            other => panic!("expected only transactions, got {other:?}"),
        })
        .collect()
}

/// A call's words: the method, the hints every transaction gets, then
/// the rest.
fn call(method: &str, rest: &[&str]) -> Vec<String> {
    let mut words = strings(&[method, "hints=interactive=true,locale=C"]);
    words.extend(strings(rest));
    words
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("upcm-packagekit-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("package.log")
}

fn target<'a>(id: &'a str, pin: &'a Pin, log: &'a std::path::Path) -> Target<'a> {
    Target { catalog: CATALOG, id, log, accept_agreements: true, pin }
}

/// A Package signal line of the recorded bus.
fn package(info: u32, id: &str, summary: &str) -> String {
    format!("Package\t{info}\t{id}\t{summary}\n")
}

const INSTALLED: u32 = 1;
const AVAILABLE: u32 = 2;
const LOW: u32 = 3;
const NORMAL: u32 = 5;
const BUGFIX: u32 = 6;
const BLOCKED: u32 = 9;
const REMOVING: u32 = 13;

#[test]
fn a_search_keeps_each_packages_exact_id_and_marks_its_source_and_repository() {
    let (ctx, runner) = AddonContext::recording();
    let found = [
        package(INSTALLED, "gcc-13;13.2.0-25ubuntu1;amd64;installed:ubuntu-noble-main", "GNU C compiler"),
        package(AVAILABLE, "openjdk-17-jre;17.0.13+11-2;amd64;ubuntu-noble-updates", "OpenJDK Java runtime"),
        package(AVAILABLE, "llvm-17;1:17.0.6-9;amd64;ubuntu-noble-main", "Modular compiler"),
        package(AVAILABLE, "libgtk-3-0;3.24.41-4;amd64;ubuntu-noble-main", "GTK graphical user interface library"),
        package(AVAILABLE, "java-17-openjdk;1:17.0.13.0.11-3.fc41;x86_64;updates", "OpenJDK 17 Runtime Environment"),
        "Finished\t1\n".to_string(),
    ]
    .concat();
    runner.prepare(When::Arg("SearchNames".into()), 0, &found);
    let found = PackageKit.search(&ctx, "-17 x", true, &never()).unwrap().unwrap();
    assert_eq!(calls(&runner), [call("SearchNames", &["filter=newest,arch", "--", "-17 x"])]);
    let rows: Vec<(&str, &str, &str, &str, bool)> = found.iter().map(|f| (f.name.as_str(), f.id.as_str(), f.version.as_str(), f.remote.as_str(), f.installed)).collect();
    assert_eq!(
        rows,
        [
            ("gcc-13", "gcc-13;13.2.0-25ubuntu1;amd64;installed:ubuntu-noble-main", "13.2.0-25ubuntu1", "ubuntu-noble-main", true),
            ("openjdk-17-jre", "openjdk-17-jre;17.0.13+11-2;amd64;ubuntu-noble-updates", "17.0.13+11-2", "ubuntu-noble-updates", false),
            ("llvm-17", "llvm-17;1:17.0.6-9;amd64;ubuntu-noble-main", "1:17.0.6-9", "ubuntu-noble-main", false),
            ("libgtk-3-0", "libgtk-3-0;3.24.41-4;amd64;ubuntu-noble-main", "3.24.41-4", "ubuntu-noble-main", false),
            ("java-17-openjdk", "java-17-openjdk;1:17.0.13.0.11-3.fc41;x86_64;updates", "1:17.0.13.0.11-3.fc41", "updates", false),
        ]
    );
    assert!(found.iter().all(|f| f.catalog == "packagekit"));
    assert_eq!(found[1].origin(), "packagekit \u{b7} ubuntu-noble-updates");
}

#[test]
fn without_packagekit_the_source_is_absent_not_an_error() {
    let (ctx, _) = AddonContext::recording();
    assert_eq!(PackageKit.search(&ctx, "vim", true, &never()), Some(Ok(Vec::new())));
    assert_eq!(PackageKit.list_packages(&ctx, true, &never()), Some(Ok((Vec::new(), 0))));
    assert_eq!(PackageKit.list_installed(&ctx, true, &never()), Some(Ok(Vec::new())));
    let r = PackageKit.availability(&ctx, &never()).unwrap();
    assert_eq!(r, Readiness::PackageKitMissing);
    assert!(!r.is_ready());
}

#[test]
fn with_packagekit_the_source_is_ready_with_its_version() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("Version".into()), 0, "1.2.8\n");
    let r = PackageKit.availability(&ctx, &never()).unwrap();
    assert_eq!(r, Readiness::PackageKitReady("1.2.8".into()));
    assert_eq!(r.headline(), "PackageKit 1.2.8 is ready");
    assert!(r.is_ready());
}

#[test]
fn a_failing_search_gives_the_daemons_words() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("SearchNames".into()), 0, "ErrorCode\t18\tThe package cache is not present\nFinished\t2\n");
    assert_eq!(PackageKit.search(&ctx, "vim", true, &never()), Some(Err("The search failed: The package cache is not present".into())));
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("SearchNames".into()), 1, "org.freedesktop.DBus.Error.Timeout: no reply");
    assert_eq!(PackageKit.search(&ctx, "vim", true, &never()), Some(Err("The search failed: org.freedesktop.DBus.Error.Timeout: no reply".into())));
}

#[test]
fn the_installed_applications_are_listed_with_every_kind_of_update_but_blocked_ones() {
    let (ctx, runner) = AddonContext::recording();
    let installed = [
        package(INSTALLED, "firefox;133.0-1.fc41;x86_64;installed:updates", "Web browser"),
        package(INSTALLED, "gimp;2:2.10.38-3.fc41;x86_64;installed:fedora", "Image editor"),
        package(INSTALLED, "gcc-13;13.2.0-25;x86_64;installed:fedora", "Compiler"),
        package(INSTALLED, "vlc;1:3.0.21-1.fc41;x86_64;installed:rpmfusion", "Media player"),
    ]
    .concat();
    runner.prepare(When::Arg("GetPackages".into()), 0, &installed);
    let updates = [
        package(NORMAL, "firefox;134.0-1.fc41;x86_64;updates", ""),
        package(LOW, "gimp;2:2.10.38-4.fc41;x86_64;updates", ""),
        package(BUGFIX, "gcc-13;13.2.0-26;x86_64;updates", ""),
        package(BLOCKED, "vlc;1:3.0.22-1.fc41;x86_64;rpmfusion", ""),
    ]
    .concat();
    runner.prepare(When::Arg("GetUpdates".into()), 0, &updates);
    let (packages, shortened) = PackageKit.list_packages(&ctx, true, &never()).unwrap().unwrap();
    assert_eq!(calls(&runner), [call("GetPackages", &["filter=installed,application", "--"]), call("GetUpdates", &["filter=none", "--"])]);
    assert_eq!(shortened, 0);
    let rows: Vec<(&str, &str, &str, &str)> = packages.iter().map(|p| (p.name.as_str(), p.version.as_str(), p.available.as_str(), p.catalog.as_str())).collect();
    assert_eq!(
        rows,
        [
            ("firefox", "133.0-1.fc41", "134.0-1.fc41", "packagekit"),
            ("gimp", "2:2.10.38-3.fc41", "2:2.10.38-4.fc41", "packagekit"),
            ("gcc-13", "13.2.0-25", "13.2.0-26", "packagekit"),
            ("vlc", "1:3.0.21-1.fc41", "", "packagekit"),
        ]
    );
    assert_eq!(packages[0].id, "firefox;133.0-1.fc41;x86_64;installed:updates");
}

#[test]
fn the_installed_list_for_bundles_names_packages_portably_and_a_failing_one_says_why() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("GetPackages".into()), 0, &package(INSTALLED, "libgtk-3-0;3.24.41-4;amd64;installed:ubuntu-noble-main", ""));
    assert_eq!(PackageKit.list_installed(&ctx, true, &never()), Some(Ok(vec![InstalledPackage { catalog: CATALOG.into(), id: "libgtk-3-0".into(), version: "3.24.41-4".into() }])));
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("GetPackages".into()), 0, "ErrorCode\t4\tbackend crashed\nFinished\t2\n");
    assert_eq!(PackageKit.list_installed(&ctx, true, &never()), Some(Err("PackageKit could not list the installed packages: backend crashed".into())));
}

#[test]
fn the_installed_version_is_resolved_by_name_from_an_id_or_a_name() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Nth(0), 0, &package(INSTALLED, "llvm-17;1:17.0.6-9;amd64;installed:ubuntu-noble-main", ""));
    runner.prepare(When::Nth(1), 0, "Finished\t1\n");
    assert_eq!(PackageKit.installed_version(&ctx, CATALOG, "llvm-17;1:17.0.6-9;amd64;ubuntu-noble-main", true, &never()), Some(Some("1:17.0.6-9".into())));
    assert_eq!(PackageKit.installed_version(&ctx, CATALOG, "inkscape", true, &never()), Some(None));
    assert_eq!(calls(&runner)[0], call("Resolve", &["filter=installed", "--", "llvm-17"]));
}

#[test]
fn an_install_names_the_exact_package_only_trusted_and_logs_what_packagekit_did() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("InstallPackages".into()), 0, &[package(12, "gcc-13;13.2.0-25;amd64;ubuntu-noble-main", ""), "Finished\t1\n".into()].concat());
    let (log, pin) = (scratch("install"), Pin::default());
    let mut said = Vec::new();
    let ran = PackageKit.install(&ctx, &target("gcc-13;13.2.0-25;amd64;ubuntu-noble-main", &pin, &log), &never(), &mut |l| said.push(l.to_string()));
    assert_eq!(ran, Ran::Exited(0));
    assert_eq!(calls(&runner), [call("InstallPackages", &["flags=only-trusted", "--", "gcc-13;13.2.0-25;amd64;ubuntu-noble-main"])]);
    assert_eq!(said, ["Installing gcc-13 13.2.0-25 (amd64)"]);
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "Installing gcc-13 13.2.0-25 (amd64)\n");
    assert_eq!(PackageKit.classify(0), ExitClass::Installed);
}

#[test]
fn a_bundles_package_name_is_resolved_to_the_newest_available_package_first() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Nth(0), 0, &package(AVAILABLE, "openjdk-17-jre;17.0.13+11-2;amd64;ubuntu-noble-updates", ""));
    runner.prepare(When::Nth(1), 0, "Finished\t1\n");
    let (log, pin) = (scratch("bundle"), Pin::default());
    assert_eq!(PackageKit.install(&ctx, &target("openjdk-17-jre", &pin, &log), &never(), &mut |_| {}), Ran::Exited(0));
    assert_eq!(
        calls(&runner),
        [
            call("Resolve", &["filter=not-installed,newest,arch", "--", "openjdk-17-jre"]),
            call("InstallPackages", &["flags=only-trusted", "--", "openjdk-17-jre;17.0.13+11-2;amd64;ubuntu-noble-updates"]),
        ]
    );
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Nth(0), 0, "Finished\t1\n");
    assert_eq!(PackageKit.install(&ctx, &target("nosuchpackage", &pin, &log), &never(), &mut |_| {}), Ran::NotStarted("nosuchpackage is not in your distribution's repositories.".into()));
    assert_eq!(calls(&runner).len(), 1);
}

#[test]
fn an_update_installs_the_update_of_the_same_package_and_architecture() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(
        When::Nth(0),
        0,
        &[package(BUGFIX, "gcc-13;13.2.0-26;i386;updates", ""), package(LOW, "gcc-13;13.2.0-26;amd64;updates", ""), package(NORMAL, "gcc;4:13.2.0-7;amd64;updates", "")].concat(),
    );
    runner.prepare(When::Nth(1), 0, "Finished\t1\n");
    let (log, pin) = (scratch("update"), Pin::default());
    assert_eq!(PackageKit.update(&ctx, &target("gcc-13;13.2.0-25;amd64;installed:ubuntu-noble-main", &pin, &log), &never(), &mut |_| {}), Ran::Exited(0));
    assert_eq!(calls(&runner), [call("GetUpdates", &["filter=none", "--"]), call("UpdatePackages", &["flags=only-trusted", "--", "gcc-13;13.2.0-26;amd64;updates"])]);
    // No update for it: nothing to do.
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Nth(0), 0, "Finished\t1\n");
    let ran = PackageKit.update(&ctx, &target("gcc-13;13.2.0-25;amd64;installed:ubuntu-noble-main", &pin, &log), &never(), &mut |_| {});
    assert_eq!(ran, Ran::Exited(10));
    assert_eq!(PackageKit.classify(10), ExitClass::Skipped);
    assert_eq!(PackageKit.describe(10), "there was nothing to do (exit code 10)");
    assert_eq!(calls(&runner).len(), 1);
}

#[test]
fn a_removal_is_simulated_first_and_never_takes_other_packages_with_it() {
    let id = "libgtk-3-0;3.24.41-4;amd64;installed:ubuntu-noble-main";
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Nth(0), 0, &[package(REMOVING, id, ""), "Finished\t1\n".into()].concat());
    runner.prepare(When::Nth(1), 0, "Finished\t1\n");
    let (log, pin) = (scratch("remove"), Pin::default());
    assert_eq!(PackageKit.uninstall(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), Ran::Exited(0));
    assert_eq!(
        calls(&runner),
        [
            call("RemovePackages", &["flags=only-trusted,simulate", "allow_deps=true", "autoremove=false", "--", id]),
            call("RemovePackages", &["flags=only-trusted", "allow_deps=false", "autoremove=false", "--", id]),
        ]
    );
    // Packages depend on it: they are named, and nothing is removed.
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(
        When::Nth(0),
        0,
        &[package(REMOVING, id, ""), package(REMOVING, "gimp;2.10.36-3;amd64;installed:ubuntu-noble-main", ""), package(REMOVING, "inkscape;1.2.2-2;amd64;installed:ubuntu-noble-main", "")].concat(),
    );
    let ran = PackageKit.uninstall(&ctx, &target(id, &pin, &log), &never(), &mut |_| {});
    assert_eq!(ran, Ran::NotStarted("other packages depend on it: gimp and inkscape. Nothing was changed.".into()));
    assert_eq!(calls(&runner).len(), 1, "only the simulation ran");
}

#[test]
fn a_refused_or_dismissed_permission_changed_nothing() {
    let (log, pin) = (scratch("refused"), Pin::default());
    let id = "gcc-13;13.2.0-25;amd64;ubuntu-noble-main";
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Nth(0), 0, "ErrorCode\t48\tFailed to obtain authentication.\nFinished\t2\n");
    assert_eq!(PackageKit.install(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), Ran::Exited(3));
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Nth(0), 1, "refused: org.freedesktop.PackageKit.Transaction.RefusedByPolicy");
    assert_eq!(PackageKit.install(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), Ran::Exited(3));
    assert_eq!(PackageKit.classify(3), ExitClass::Cancelled);
    assert_eq!(PackageKit.describe(3), "permission was not given, nothing was changed (exit code 3)");
}

#[test]
fn a_signing_key_or_licence_to_accept_is_never_answered_and_changes_nothing() {
    let (log, pin) = (scratch("confirm"), Pin::default());
    let id = "steam;1:1.0.0.81-2;i386;multiverse";
    for (signal, code) in [("RepoSignatureRequired\tsteam;1:1.0.0.81-2;i386;multiverse\tmultiverse\nFinished\t4\n", 4), ("EulaRequired\tsteam;1:1.0.0.81-2;i386;multiverse\nFinished\t5\n", 5)] {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, signal);
        assert_eq!(PackageKit.install(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), Ran::Exited(code));
        assert_eq!(calls(&runner).len(), 1, "nothing is accepted on the user's behalf");
        assert_eq!(PackageKit.classify(code), ExitClass::Cancelled);
        assert_eq!(PackageKit.describe(code), format!("needs your confirmation in the system's software tool, nothing was changed (exit code {code})"));
    }
}

#[test]
fn another_failure_gives_the_daemons_message() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Nth(0), 0, "ErrorCode\t13\tpackage libfoo-2 conflicts with libfoo-1\nFinished\t2\n");
    let (log, pin) = (scratch("failed"), Pin::default());
    let mut said = Vec::new();
    let ran = PackageKit.install(&ctx, &target("libfoo-2;2.0-1;amd64;main", &pin, &log), &never(), &mut |l| said.push(l.to_string()));
    assert_eq!(ran, Ran::Exited(2));
    assert_eq!(said, ["package libfoo-2 conflicts with libfoo-1"]);
    assert_eq!(PackageKit.classify(2), ExitClass::Failed);
    assert_eq!(PackageKit.describe(2), "PackageKit could not do it (exit code 2)");
    assert_eq!(PackageKit.last_lines("Installing a 1 (x)\npackage libfoo-2 conflicts with libfoo-1\n", 1), "package libfoo-2 conflicts with libfoo-1");
}

#[test]
fn an_id_or_name_packagekit_cannot_take_never_reaches_it() {
    for id in ["-y", ".hidden", "/tmp/evil.rpm", "evil.deb", "two words", "", "a;b", "gcc;1.0;amd64;main\n", "gcc;;amd64;main", "-gcc;1.0;amd64;main", "gcc;1.0;amd64;main;extra;more"] {
        let (ctx, runner) = AddonContext::recording();
        let (log, pin) = (scratch("invalid"), Pin { version: Some("1.0".into()), scope: None });
        let refused = Ran::NotStarted(format!("\"{id}\" is not a package of your distribution."));
        assert_eq!(PackageKit.install(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id:?}");
        assert_eq!(PackageKit.update(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id:?}");
        assert_eq!(PackageKit.uninstall(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id:?}");
        assert!(runner.launches().is_empty(), "{id:?}: {:?}", runner.launches());
    }
    for name in ["htop", "gcc-13", "g++", "python3.12", "lib32-glibc", "libgtk-3-0", "font@x"] {
        assert!(valid_name(name), "{name}");
    }
}

#[test]
fn a_version_pin_packagekit_cannot_apply_is_said_not_ignored() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Nth(0), 0, "Finished\t1\n");
    let pinned = Pin { version: Some("3.2.0".into()), ..Default::default() };
    let mut said = Vec::new();
    drop(PackageKit.install(&ctx, &target("htop;3.3.0-4;amd64;main", &pinned, &scratch("pin")), &never(), &mut |l| said.push(l.to_string())));
    assert_eq!(said.first().map(String::as_str), Some("PackageKit installs the version its repositories have: the bundle's version 3.2.0 is not applied."));
    assert_eq!(calls(&runner).len(), 1, "it installs all the same");
}
