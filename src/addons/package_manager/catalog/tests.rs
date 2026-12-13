//! Tests for `crate::addons::package_manager::catalog`.

use super::*;

const EXPORT: &str = r#"{
        "$schema": "https://aka.ms/winget-packages.schema.2.0.json",
        "CreationDate": "2026-11-18T10:00:00.000-00:00",
        "Sources": [
            { "Packages": [ { "PackageIdentifier": "VideoLAN.VLC", "Version": "3.0.21" }, { "PackageIdentifier": "7zip.7zip" } ],
              "SourceDetails": { "Argument": "https://cdn.winget.microsoft.com/cache", "Identifier": "Microsoft.Winget.Source_8wekyb3d8bbwe", "Name": "winget", "Type": "Microsoft.PreIndexed.Package" } },
            { "Packages": [ { "PackageIdentifier": "9NBLGGH4VVNH" } ],
              "SourceDetails": { "Argument": "https://storeedgefd.dsx.mp.microsoft.com/v9.0", "Identifier": "StoreEdgeFD", "Name": "msstore", "Type": "Microsoft.Rest" } }
        ],
        "WinGetVersion": "1.9.25200"
    }"#;

#[test]
fn an_export_lists_the_packages_by_catalog() {
    let p = parse_export(EXPORT).unwrap();
    assert_eq!(
        p,
        vec![
            InstalledPackage { catalog: "winget".into(), id: "VideoLAN.VLC".into(), version: "3.0.21".into() },
            InstalledPackage { catalog: "winget".into(), id: "7zip.7zip".into(), version: "".into() },
            InstalledPackage { catalog: "msstore".into(), id: "9NBLGGH4VVNH".into(), version: "".into() },
        ]
    );
}

#[test]
fn an_export_that_is_not_json_is_an_error() {
    assert!(parse_export("Installed package is not available").is_err());
}

#[test]
fn installed_marks_need_the_same_catalog_and_id_in_any_case() {
    let mut found = vec![
        Found { id: "videolan.vlc".into(), catalog: "winget".into(), ..Default::default() },
        Found { id: "VideoLAN.VLC".into(), catalog: "msstore".into(), ..Default::default() },
        Found { id: "Git.Git".into(), catalog: "winget".into(), ..Default::default() },
    ];
    mark_installed(&mut found, &parse_export(EXPORT).unwrap());
    assert_eq!(found.iter().map(|f| f.installed).collect::<Vec<_>>(), [true, false, false]);
}

#[test]
fn an_absent_source_answering_nothing_never_hides_the_others_failures() {
    let failed = |e: &str| Err::<Vec<u8>, String>(e.into());
    assert_eq!(gathered(vec![("Flatpak", failed("boom")), ("Snap", Ok(vec![]))]), Err("Flatpak: boom".into()));
    assert_eq!(gathered(vec![("Flatpak", failed("boom")), ("Snap", Ok(vec![1]))]), Ok((vec![1], Some("Flatpak: boom".into()))));
    assert_eq!(gathered(vec![("Flatpak", Ok(vec![])), ("Snap", Ok(vec![]))]), Ok((Vec::<u8>::new(), None)));
    assert_eq!(gathered(vec![("winget", failed("boom"))]), Err("boom".into()), "one source's error is its own words");
}

#[test]
fn another_sources_installed_list_never_unmarks_a_package() {
    let mut found = vec![
        Found { id: "org.mozilla.firefox".into(), catalog: "flatpak".into(), ..Default::default() },
        Found { id: "vim-enhanced".into(), catalog: "packagekit".into(), installed: true, ..Default::default() },
        Found { id: "jq".into(), catalog: "snap".into(), ..Default::default() },
    ];
    mark_installed(&mut found, &[InstalledPackage { catalog: "flatpak".into(), id: "org.mozilla.firefox".into(), version: "133.0".into() }]);
    mark_installed(&mut found, &[InstalledPackage { catalog: "snap".into(), id: "jq".into(), version: "1.5".into() }]);
    mark_installed(&mut found, &[]);
    assert_eq!(found.iter().map(|f| f.installed).collect::<Vec<_>>(), [true, true, true]);
}

/// The arguments of the one winget run `act` makes.
fn winget_args(act: impl FnOnce(&AddonContext)) -> Vec<String> {
    let (ctx, runner) = AddonContext::recording();
    act(&ctx);
    match runner.launches().as_slice() {
        [crate::platform::Launch::Run { program, args, .. }] if program == "winget" => args.clone(),
        other => panic!("expected one winget run, got {other:?}"),
    }
}

#[test]
fn update_and_uninstall_name_the_package_exactly_and_log() {
    let never = AtomicBool::new(false);
    let log = std::env::temp_dir().join("upcm-pm-test.log");
    let target = Target { catalog: "msstore", id: "9NBLGGH4VVNH", log: &log, accept_agreements: false, pin: &Pin::default() };
    let l = log.to_string_lossy().into_owned();
    let update = winget_args(|ctx| drop(Winget.update(ctx, &target, &never, &mut |_| {})));
    assert_eq!(update, ["upgrade", "--id", "9NBLGGH4VVNH", "--exact", "--source", "msstore", "--silent", "--disable-interactivity", "--log", &l]);
    let uninstall = winget_args(|ctx| drop(Winget.uninstall(ctx, &target, &never, &mut |_| {})));
    assert_eq!(uninstall, ["uninstall", "--id", "9NBLGGH4VVNH", "--exact", "--source", "msstore", "--silent", "--disable-interactivity", "--log", &l]);
}

/// Tiny, well-known portable tools from the winget catalog, tried in
/// this order by the real-PC test.
const REAL_PACKAGES: [&str; 4] = ["jqlang.jq", "junegunn.fzf", "sharkdp.fd", "BurntSushi.ripgrep.MSVC"];

/// On a real PC with winget. A package that was installed before the
/// test is never uninstalled: installing the first one already there
/// must be skipped ("already installed"). The first one not installed
/// is searched for, installed, checked, uninstalled and checked gone.
/// Run by hand: `cargo test real_winget -- --ignored`.
#[test]
#[ignore = "installs and uninstalls a real package with winget"]
fn real_winget_searches_installs_and_uninstalls_a_small_package() {
    let ctx = AddonContext::system(crate::availability::Availability::this_system());
    let never = AtomicBool::new(false);
    let installed: Vec<(&str, bool)> = REAL_PACKAGES
        .iter()
        .map(|&id| (id, Winget.is_installed(&ctx, "winget", id, true, &never).unwrap_or_else(|| panic!("winget tells whether {id} is installed"))))
        .collect();
    let log = |id: &str| std::env::temp_dir().join(format!("upcm-pm-real-{}-{id}.log", std::process::id()));
    if let Some(&(id, _)) = installed.iter().find(|(_, on)| *on) {
        // Already there before the test: installing it is skipped, and it stays.
        let path = log(id);
        let target = Target { catalog: "winget", id, log: &path, accept_agreements: true, pin: &Pin::default() };
        let mut lines = Vec::new();
        let ran = Winget.install(&ctx, &target, &never, &mut |l| lines.push(l.to_string()));
        let Ran::Exited(code) = ran else { panic!("{id}: {ran:?} {lines:?}") };
        assert!(matches!(crate::platform::winget::classify(code), crate::platform::winget::ExitClass::Skipped(_)), "{id}: exit {code} {lines:?}");
        assert_eq!(Winget.is_installed(&ctx, "winget", id, true, &never), Some(true), "{id} stays installed");
        let _ = std::fs::remove_file(&path);
    }
    let Some(&(id, _)) = installed.iter().find(|(_, on)| !*on) else {
        eprintln!("every package of {REAL_PACKAGES:?} was already installed: the install and uninstall were not tried");
        return;
    };
    let found = Winget.search(&ctx, id, true, &never).unwrap().expect("the search runs");
    let package = found.iter().find(|f| f.id == id && f.catalog == "winget").unwrap_or_else(|| panic!("{id} is found"));
    assert!(!package.installed, "{id} is not installed before the test");
    let path = log(id);
    let target = Target { catalog: "winget", id, log: &path, accept_agreements: true, pin: &Pin::default() };
    let mut lines = Vec::new();
    assert_eq!(Winget.install(&ctx, &target, &never, &mut |l| lines.push(l.to_string())), Ran::Exited(0), "{lines:?}");
    assert_eq!(Winget.is_installed(&ctx, "winget", id, true, &never), Some(true));
    let listed = Winget.list_installed(&ctx, true, &never).unwrap().expect("the export runs");
    assert!(listed.iter().any(|p| p.id == id), "{id} is listed");
    assert_eq!(Winget.uninstall(&ctx, &target, &never, &mut |_| {}), Ran::Exited(0));
    assert_eq!(Winget.is_installed(&ctx, "winget", id, true, &never), Some(false));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn availability_is_winget_readiness() {
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(crate::platform::When::Arg("--version".into()), 0, "v1.9.25200");
    assert_eq!(Winget.availability(&ctx, &AtomicBool::new(false)), Some(Readiness::Ready("1.9.25200".into())));
}

#[test]
fn refreshing_the_catalogs_is_winget_source_update() {
    let stop = AtomicBool::new(false);
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(crate::platform::When::Arg("source".into()), 0, "Done");
    assert_eq!(Winget.refresh_catalogs(&ctx, &stop), Some(Ok(())));
    assert_eq!(runner.launches().len(), 1);
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(crate::platform::When::Arg("source".into()), 1, "boom");
    let Some(Err(why)) = Winget.refresh_catalogs(&ctx, &stop) else { panic!("a failed update is an error") };
    assert_eq!(why, crate::platform::winget::describe(1));
}

#[test]
fn the_registry_has_winget_serving_its_catalog_and_the_store() {
    let windows = Sources::on(System::Windows);
    assert_eq!(windows.all().len(), 1);
    assert!(windows.of("winget").is_some());
    assert!(windows.of("msstore").is_some());
    assert!(windows.of("scoop").is_none());
    assert_eq!(windows.of("winget").unwrap().needs_admin("Git.Git"), None);
    assert_eq!(windows.serving("scoop").name(), "winget", "the primary source stands in for a catalog nobody serves");
}

#[test]
fn the_registry_is_the_running_systems_unless_one_is_picked() {
    assert_eq!(Sources::default(), Sources::on(System::current()));
    assert_eq!(Sources::on(System::MacOs).primary().name(), "Homebrew");
    assert_eq!(Sources::on(System::MacOs).serving("winget").name(), "Homebrew");
}

#[test]
fn on_macos_the_registry_has_homebrew_serving_formulae_and_casks() {
    let mac = sources_on(System::MacOs);
    assert_eq!(mac.len(), 1);
    assert_eq!(mac[0].name(), "Homebrew");
    assert_eq!(mac[0].catalogs(), ["formula", "cask"]);
    assert_eq!(sources_on(System::Windows).iter().map(|s| s.name()).collect::<Vec<_>>(), ["winget"]);
}

#[test]
fn an_aur_package_packagekit_lists_too_is_one_row_marked_aur() {
    let row = |name: &str, catalog: &str| Package { name: name.into(), id: if catalog == "packagekit" { format!("{name};1-1;x86_64;installed") } else { name.into() }, version: "1-1".into(), available: String::new(), catalog: catalog.into() };
    let mut rows = vec![row("google-chrome", "packagekit"), row("htop", "packagekit"), row("google-chrome", "aur"), row("org.vlc", "flatpak")];
    one_row_per_aur_package(&mut rows, |p| (p.catalog.as_str(), p.name.as_str()));
    assert_eq!(rows.iter().map(|p| (p.name.as_str(), p.catalog.as_str())).collect::<Vec<_>>(), [("htop", "packagekit"), ("google-chrome", "aur"), ("org.vlc", "flatpak")]);
    let installed = |id: &str, catalog: &str| InstalledPackage { catalog: catalog.into(), id: id.into(), version: "1".into() };
    let mut bundle = vec![installed("yay", "packagekit"), installed("yay", "aur"), installed("git", "packagekit")];
    one_row_per_aur_package(&mut bundle, |p| (p.catalog.as_str(), p.id.as_str()));
    assert_eq!(bundle, [installed("yay", "aur"), installed("git", "packagekit")]);
}

#[test]
fn on_linux_the_registry_has_flatpak_packagekit_snap_and_the_aur_and_no_winget() {
    assert_eq!(sources_on(System::Linux).iter().map(|s| s.name()).collect::<Vec<_>>(), ["Flatpak", "PackageKit", "Snap", "AUR"]);
    assert_eq!(sources_on(System::Linux)[3].catalogs(), ["aur"]);
    // The app's tests run on a system without paru or yay: the AUR is absent.
    let linux = Sources::on(System::Linux);
    assert_eq!(linux.all().iter().map(|s| s.name()).collect::<Vec<_>>(), ["Flatpak", "PackageKit", "Snap"]);
    assert!(linux.of("aur").is_none());
    assert_eq!(linux.primary().name(), "Flatpak");
    assert_eq!(linux.of("flatpak").map(|s| s.name()), Some("Flatpak"));
    assert_eq!(linux.of("packagekit").map(|s| s.name()), Some("PackageKit"));
    assert_eq!(linux.of("snap").map(|s| s.name()), Some("Snap"));
    assert!(linux.of("winget").is_none() && linux.of("msstore").is_none());
}

#[test]
fn the_source_classifies_exit_codes_and_says_which_are_successes() {
    let w = &Winget as &dyn PackageSource;
    assert_eq!(w.classify(0), ExitClass::Installed);
    assert_eq!(w.classify(3010), ExitClass::InstalledRestart);
    assert_eq!(w.classify(1602), ExitClass::Cancelled);
    assert_eq!(w.classify(0x8A15_002B_u32 as i32), ExitClass::Skipped);
    assert_eq!(w.classify(1603), ExitClass::Failed);
    assert!(w.classify(0).is_success() && w.classify(3010).is_success());
    assert!(!w.classify(1602).is_success() && !w.classify(1603).is_success());
}

#[test]
fn the_source_describes_exits_and_formats_messages() {
    let w = &Winget as &dyn PackageSource;
    assert_eq!(w.describe(1603), "exit code 1603");
    assert!(w.uninstall_needs_admin(crate::platform::winget::UNINSTALL_COMMAND_FAILED));
    assert!(!w.uninstall_needs_admin(1603));
    assert_eq!(w.join_names(&["A".to_string(), "B".to_string()]), "A and B");
    assert_eq!(w.last_lines("one
two
three", 2), "two
three");
}

#[test]
fn registering_the_source_runs_powershell_and_reports_why_it_failed() {
    let stop = AtomicBool::new(false);
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(crate::platform::When::Arg("-NoProfile".into()), 0, "");
    assert_eq!(Winget.register(&ctx, &stop), Some(Ok(())));
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(crate::platform::When::Arg("-NoProfile".into()), 5, " denied ");
    assert_eq!(Winget.register(&ctx, &stop), Some(Err("Registering App Installer failed (exit code 5). denied".into())));
}
