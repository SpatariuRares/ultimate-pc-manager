//! Tests for `crate::addons::package_manager::flatpak`.

use super::super::catalog::Pin;
use super::*;
use crate::platform::{Launch, When};

const FLATPAK: Flatpak = Flatpak::with_env(|_| None);

fn never() -> AtomicBool {
    AtomicBool::new(false)
}

/// The program and arguments of every run, in order, and whether each
/// ran in the fixed locale.
fn runs(runner: &crate::platform::RecordingRunner) -> Vec<(String, Vec<String>, bool)> {
    runner
        .launches()
        .into_iter()
        .map(|l| match l {
            Launch::Run { program, args, untranslated, .. } => (program, args, untranslated),
            other => panic!("expected only runs, got {other:?}"),
        })
        .collect()
}

#[test]
fn without_flatpak_the_readiness_band_says_what_to_install() {
    let (ctx, runner) = AddonContext::recording();
    let r = FLATPAK.availability(&ctx, &never()).unwrap();
    assert_eq!(r, Readiness::FlatpakMissing);
    assert_eq!(r.headline(), "Not available on this system: needs Flatpak.");
    assert!(r.detail().contains("\"flatpak\" package"), "{}", r.detail());
    assert_eq!(r.repair(), Some((readiness::Repair::Open(readiness::GET_FLATPAK), "Set up Flatpak")));
    assert!(!r.is_ready());
    assert_eq!(runs(&runner), [("flatpak".into(), vec!["--version".to_string()], true)]);
}

#[test]
fn with_flatpak_the_source_is_ready_with_its_version() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("--version".into()), 0, "Flatpak 1.14.4\n");
    let r = FLATPAK.availability(&ctx, &never()).unwrap();
    assert_eq!(r, Readiness::FlatpakReady("1.14.4".into()));
    assert_eq!(r.headline(), "Flatpak 1.14.4 is ready");
    assert_eq!(r.repair(), None);
    assert!(r.is_ready());
}

#[test]
fn a_search_marks_each_result_with_the_flatpak_catalog_and_its_remotes() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(
        When::Arg("search".into()),
        0,
        "Firefox\torg.mozilla.firefox\t134.0\tflathub\nÉditeur de texte\torg.gnome.TextEditor\t47.1\tfedora,flathub\nVLC\torg.videolan.VLC\t\tflathub\n",
    );
    let found = FLATPAK.search(&ctx, "-fire fox", true, &never()).unwrap().unwrap();
    assert_eq!(runs(&runner), [("flatpak".into(), ["search", "--columns=name,application,version,remotes", "--", "-fire fox"].map(String::from).to_vec(), true)]);
    let rows: Vec<(&str, &str, &str, &str, &str, bool)> =
        found.iter().map(|f| (f.name.as_str(), f.id.as_str(), f.version.as_str(), f.catalog.as_str(), f.remote.as_str(), f.installed)).collect();
    assert_eq!(
        rows,
        [
            ("Firefox", "org.mozilla.firefox", "134.0", "flatpak", "flathub", false),
            ("Éditeur de texte", "org.gnome.TextEditor", "47.1", "flatpak", "fedora, flathub", false),
            ("VLC", "org.videolan.VLC", "", "flatpak", "flathub", false),
        ]
    );
}

#[test]
fn a_search_that_matches_nothing_finds_nothing() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("search".into()), 0, "No matches found\n");
    assert_eq!(FLATPAK.search(&ctx, "zzz", true, &never()), Some(Ok(Vec::new())));
}

#[test]
fn a_failing_search_says_why_and_a_missing_flatpak_that_it_did_not_start() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("search".into()), 1, "error: No remote refs found\n");
    assert_eq!(FLATPAK.search(&ctx, "jq", true, &never()), Some(Err("The search failed (exit code 1). error: No remote refs found".into())));
    let (ctx, _) = AddonContext::recording();
    assert_eq!(FLATPAK.search(&ctx, "jq", true, &never()), Some(Err("Flatpak did not start.".into())));
}

const LIST: &str = "Firefox\torg.mozilla.firefox\t133.0\tsystem\nText Editor\torg.gnome.TextEditor\t47.1\tuser\nVLC\torg.videolan.VLC\t3.0.21\tsystem\n";

#[test]
fn the_installed_apps_of_every_installation_are_listed_with_their_updates() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("list".into()), 0, LIST);
    // A newer version, and a rebuild of the same one.
    runner.prepare(When::Arg("remote-ls".into()), 0, "org.mozilla.firefox\t134.0\norg.videolan.VLC\t3.0.21\n");
    let (packages, shortened) = FLATPAK.list_packages(&ctx, true, &never()).unwrap().unwrap();
    assert_eq!(
        runs(&runner),
        [
            ("flatpak".into(), ["list", "--app", "--columns=name,application,version,installation"].map(String::from).to_vec(), true),
            ("flatpak".into(), ["remote-ls", "--updates", "--columns=application,version"].map(String::from).to_vec(), true),
        ]
    );
    assert_eq!(shortened, 0);
    let rows: Vec<(&str, &str, &str, &str, &str)> =
        packages.iter().map(|p| (p.name.as_str(), p.id.as_str(), p.version.as_str(), p.available.as_str(), p.catalog.as_str())).collect();
    assert_eq!(
        rows,
        [
            ("Firefox", "org.mozilla.firefox", "133.0", "134.0", "flatpak"),
            ("Text Editor", "org.gnome.TextEditor", "47.1", "", "flatpak"),
            ("VLC", "org.videolan.VLC", "3.0.21", "newer build", "flatpak"),
        ]
    );
    assert!(packages[0].has_update() && !packages[1].has_update() && packages[2].has_update());
}

#[test]
fn the_installed_list_marks_search_results_and_gives_the_installed_version() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Nth(0), 0, LIST);
    runner.prepare(When::Nth(1), 0, LIST);
    runner.prepare(When::Nth(2), 0, LIST);
    let installed = FLATPAK.list_installed(&ctx, true, &never()).unwrap().unwrap();
    assert_eq!(installed[1], InstalledPackage { catalog: "flatpak".into(), id: "org.gnome.TextEditor".into(), version: "47.1".into() });
    assert_eq!(FLATPAK.installed_version(&ctx, CATALOG, "org.videolan.VLC", true, &never()), Some(Some("3.0.21".into())));
    assert_eq!(FLATPAK.installed_version(&ctx, CATALOG, "org.gimp.GIMP", true, &never()), Some(None));
    assert_eq!(runs(&runner).len(), 3);
}

#[test]
fn a_failing_list_says_why_and_an_unknown_installed_version_is_none() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("list".into()), 1, "error: boom\n");
    assert_eq!(FLATPAK.list_packages(&ctx, true, &never()), Some(Err("Flatpak could not list the installed apps (exit code 1). error: boom".into())));
    assert_eq!(FLATPAK.installed_version(&ctx, CATALOG, "org.videolan.VLC", true, &never()), None);
}

/// A target for `id` pinned to `pin`, logged to `log`.
fn target<'a>(id: &'a str, pin: &'a Pin, log: &'a std::path::Path) -> Target<'a> {
    Target { catalog: CATALOG, id, log, accept_agreements: true, pin }
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

fn test_log() -> std::path::PathBuf {
    std::env::temp_dir().join("upcm-flatpak-test.log")
}

#[test]
#[cfg(target_os = "linux")]
fn update_and_uninstall_act_on_the_apps_installation_asking_through_pkexec_only_for_the_systems() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Nth(0), 0, LIST);
    runner.prepare(When::Nth(2), 0, LIST);
    let (log, pin) = (test_log(), Pin::default());
    drop(FLATPAK.update(&ctx, &target("org.mozilla.firefox", &pin, &log), &never(), &mut |_| {}));
    drop(FLATPAK.uninstall(&ctx, &target("org.gnome.TextEditor", &pin, &log), &never(), &mut |_| {}));
    let all = runs(&runner);
    assert_eq!((all[0].1.clone(), all[0].2), (strings(&["list", "--app", "--columns=name,application,version,installation"]), true));
    let package_runs: Vec<(String, Vec<String>)> = all.into_iter().filter(|(_, a, _)| a[0] != "list").map(|(p, a, _)| (p, a)).collect();
    assert_eq!(
        package_runs,
        [
            ("/usr/bin/pkexec".to_string(), strings(&["/usr/bin/flatpak", "update", "--system", "--noninteractive", "--", "org.mozilla.firefox"])),
            ("flatpak".to_string(), strings(&["uninstall", "--user", "--noninteractive", "--", "org.gnome.TextEditor"])),
        ]
    );
    let logged = runner.launches().iter().filter(|l| matches!(l, Launch::Run { output, .. } if *output == log)).count();
    assert_eq!(logged, 2, "each package's output goes to its log");
}

const REMOTES: &str = "fedora\tsystem,oci\nflathub\tsystem\nflathub\tuser\n";

/// The install run (after its questions) of `id` pinned to `pin`, with
/// the remotes the search finds it in.
fn install_run(id: &str, found_in: &str, pin: &Pin) -> (String, Vec<String>) {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Nth(0), 0, &format!("{id}\t{found_in}\nsomething.else\tflathub\n"));
    runner.prepare(When::Nth(1), 0, REMOTES);
    drop(FLATPAK.install(&ctx, &target(id, pin, &test_log()), &never(), &mut |_| {}));
    let mut all = runs(&runner);
    assert_eq!((all[0].1.clone(), all[0].2), (strings(&["search", "--columns=application,remotes", "--", id]), true));
    assert_eq!((all[1].1.clone(), all[1].2), (strings(&["remotes", "--columns=name,options"]), true));
    assert_eq!(all.len(), 3, "{all:?}");
    let (program, args, _) = all.remove(2);
    (program, args)
}

#[test]
fn an_install_goes_to_the_users_installation_when_it_has_the_apps_remote() {
    let run = install_run("org.mozilla.firefox", "flathub", &Pin::default());
    assert_eq!(run, ("flatpak".into(), strings(&["install", "--user", "--noninteractive", "--", "flathub", "org.mozilla.firefox"])));
}

#[test]
#[cfg(target_os = "linux")]
fn an_install_from_a_remote_only_the_system_has_asks_through_pkexec() {
    let run = install_run("org.gnome.TextEditor", "fedora", &Pin::default());
    assert_eq!(run, ("/usr/bin/pkexec".into(), strings(&["/usr/bin/flatpak", "install", "--system", "--noninteractive", "--", "fedora", "org.gnome.TextEditor"])));
}

#[test]
#[cfg(target_os = "linux")]
fn a_machine_pin_installs_in_the_system_installation() {
    let machine = Pin { scope: Some(Scope::Machine), ..Default::default() };
    let run = install_run("org.videolan.VLC", "flathub", &machine);
    assert_eq!(run, ("/usr/bin/pkexec".into(), strings(&["/usr/bin/flatpak", "install", "--system", "--noninteractive", "--", "flathub", "org.videolan.VLC"])));
}

#[test]
fn an_app_no_remote_has_is_installed_by_id_where_flatpak_finds_it() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Nth(0), 0, "No matches found\n");
    runner.prepare(When::Nth(1), 0, "flathub\tuser\n");
    drop(FLATPAK.install(&ctx, &target("org.videolan.VLC", &Pin::default(), &test_log()), &never(), &mut |_| {}));
    assert_eq!(runs(&runner)[2].1, strings(&["install", "--user", "--noninteractive", "--", "org.videolan.VLC"]));
}

#[test]
#[cfg(target_os = "linux")]
fn pkexec_passes_the_display_on() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("list".into()), 0, LIST);
    let with_display = Flatpak::with_env(|name| (name == "DISPLAY").then(|| ":0".to_string()));
    drop(with_display.uninstall(&ctx, &target("org.videolan.VLC", &Pin::default(), &test_log()), &never(), &mut |_| {}));
    let (program, args, _) = runs(&runner).pop().unwrap();
    assert_eq!((program.as_str(), args), ("/usr/bin/pkexec", strings(&["env", "DISPLAY=:0", "/usr/bin/flatpak", "uninstall", "--system", "--noninteractive", "--", "org.videolan.VLC"])));
}

#[test]
fn an_app_that_is_not_installed_is_not_updated_or_uninstalled() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("list".into()), 0, LIST);
    let ran = FLATPAK.uninstall(&ctx, &target("org.gimp.GIMP", &Pin::default(), &test_log()), &never(), &mut |_| {});
    assert_eq!(ran, Ran::NotStarted("org.gimp.GIMP is not installed.".into()));
    assert_eq!(runs(&runner).len(), 1, "only the list ran");
}

#[test]
fn exit_codes_say_a_closed_permission_prompt_changed_nothing() {
    assert_eq!(FLATPAK.classify(0), ExitClass::Installed);
    assert_eq!(FLATPAK.classify(126), ExitClass::Cancelled);
    assert_eq!(FLATPAK.classify(1), ExitClass::Failed);
    assert_eq!(FLATPAK.describe(126), "the permission prompt was closed, nothing was changed (exit code 126)");
    assert_eq!(FLATPAK.describe(127), "permission was not granted (exit code 127)");
    assert_eq!(FLATPAK.describe(1), "exit code 1");
    assert_eq!(FLATPAK.last_lines("Installing 1/2\u{2026}\n\nInstallation complete.\n", 1), "Installation complete.");
}

#[test]
fn refreshing_the_catalogs_updates_the_remotes_app_data() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("--appstream".into()), 0, "");
    assert_eq!(FLATPAK.refresh_catalogs(&ctx, &never()), Some(Ok(())));
    assert_eq!(runs(&runner)[0].1, strings(&["update", "--appstream", "--noninteractive"]));
}

#[test]
fn without_pkexec_a_system_change_does_not_start_and_says_what_to_install() {
    let (ctx, runner) = AddonContext::recording();
    let ctx = ctx.with_programs(crate::fs_root::fixture("root-programs-no-pkexec"));
    runner.prepare(When::Arg("list".into()), 0, LIST);
    let ran = FLATPAK.update(&ctx, &target("org.mozilla.firefox", &Pin::default(), &test_log()), &never(), &mut |_| {});
    assert_eq!(ran, Ran::NotStarted(format!("{}.", crate::platform::uninstaller::PKEXEC_MISSING)));
    assert_eq!(runs(&runner).len(), 1, "only the list ran");
}

#[test]
#[cfg(target_os = "linux")]
fn pkexec_without_an_authentication_agent_is_told_apart_from_a_refusal() {
    let update = |said: &str| {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, LIST);
        runner.prepare(When::Nth(1), 127, said);
        FLATPAK.update(&ctx, &target("org.mozilla.firefox", &Pin::default(), &test_log()), &never(), &mut |_| {})
    };
    assert_eq!(
        update("Error executing command as another user: No authentication agent found.\n"),
        Ran::NotStarted("no authentication agent could ask for the password.".into())
    );
    assert_eq!(update("Error executing command as another user: Not authorized\n"), Ran::Exited(127));
}

#[test]
fn an_id_that_is_not_a_flatpak_app_id_never_reaches_flatpak() {
    for id in ["x.flatpakref", "org.example.App.flatpakref", "org.example.App.flatpak", "org.example.Repo.flatpakrepo", "org.example", "1org.example.App", "org.2example.App", "-org.example.App", "org.example.My App", "org..App", "org.example.App/../x", ""] {
        let (ctx, runner) = AddonContext::recording();
        let (log, pin) = (test_log(), Pin::default());
        let refused = Ran::NotStarted(format!("\"{id}\" is not a Flatpak app id."));
        assert_eq!(FLATPAK.install(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id}");
        assert_eq!(FLATPAK.update(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id}");
        assert_eq!(FLATPAK.uninstall(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id}");
        assert!(runner.launches().is_empty(), "{id}: {:?}", runner.launches());
    }
    for id in ["org.mozilla.firefox", "com.github.some_user.My-App", "io.github.A1.b2"] {
        assert!(valid_app_id(id), "{id}");
    }
}

#[test]
fn a_version_pin_flatpak_cannot_apply_is_said_not_ignored() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Nth(0), 0, "org.videolan.VLC\tflathub\n");
    runner.prepare(When::Nth(1), 0, REMOTES);
    let pinned = Pin { version: Some("3.0.20".into()), ..Default::default() };
    let mut said = Vec::new();
    drop(FLATPAK.install(&ctx, &target("org.videolan.VLC", &pinned, &test_log()), &never(), &mut |l| said.push(l.to_string())));
    assert_eq!(said.first().map(String::as_str), Some("Flatpak installs the remote's current version: the bundle's version 3.0.20 is not applied."));
    assert_eq!(runs(&runner).len(), 3, "it installs all the same");
}
