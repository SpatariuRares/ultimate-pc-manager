//! Search and install, and the settings.

use super::*;

// ------------------------------------------------ search and install

const SEARCH: &str = "Name                           Id                               Version     Match           Source\n\
-------------------------------------------------------------------------------------------------------\n\
VLC media player               VideoLAN.VLC                     3.0.21      Moniker: vlc    winget\n\
VLC Skins Pack                 SomeVendor.VeryLongPackageName.\u{2026}  1.2         Tag: vlc        winget\n\
VLC Remote                     Other.VeryLongRemoteNameForVlc.\u{2026}  4.0        Tag: vlc        winget\n\
VLC UWP                        9NBLGGH4VVNH                     Unknown                     msstore\n";

const EXPORT: &str = r#"{ "Sources": [ { "Packages": [ { "PackageIdentifier": "VideoLAN.VLC", "Version": "3.0.21" } ], "SourceDetails": { "Name": "winget" } } ] }"#;

#[test]
fn on_a_mac_the_page_searches_homebrew_formulae_then_casks() {
    let logs = scratch("mac-search");
    let (mut host, runner, view, commands) = host_with_logs_for(&logs, System::MacOs, Availability::everything());
    runner.prepare(When::Arg("--formula".into()), 0, "==> Formulae\nripgrep\nripgrep-all\n");
    runner.prepare(When::Arg("--cask".into()), 1, "Error: No formulae or casks found for \"ripgrep\".\n");
    act(&mut host, &commands, Command::Search("ripgrep".into()));
    until("found", || found_of(&view).is_some());
    let named: Vec<(String, String)> = found_of(&view).unwrap().into_iter().map(|f| (f.id, f.catalog)).collect();
    assert_eq!(named, [("ripgrep".to_string(), "formula".to_string()), ("ripgrep-all".to_string(), "formula".to_string())]);
    let searches: Vec<Vec<String>> = runner
        .launches()
        .into_iter()
        .filter_map(|l| match l {
            Launch::Run { args, .. } if args.first().map(String::as_str) == Some("search") => Some(args),
            _ => None,
        })
        .collect();
    assert_eq!(searches, [strings(&["search", "--formula", "ripgrep"]), strings(&["search", "--cask", "ripgrep"])], "Homebrew, never winget");
    assert!(winget_runs(&runner, "search").is_empty());
}

#[test]
fn opening_the_page_never_searches_and_enter_searches_the_catalogs() {
    let logs = scratch("enter");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    open_page(&mut host);
    open_page(&mut host);
    std::thread::sleep(Duration::from_millis(30));
    assert!(winget_runs(&runner, "search").is_empty(), "{:?}", runner.launches());
    runner.prepare(When::Arg("--query".into()), 0, SEARCH);
    act(&mut host, &commands, Command::Search("  vlc ".into()));
    until("searched", || !matches!(lock_state(&view).search, Search::Searching(_)));
    assert_eq!(winget_runs(&runner, "search")[0], strings(&["search", "--query", "vlc", "--disable-interactivity", "--accept-source-agreements"]));
    act(&mut host, &commands, Command::Search("   ".into()));
    assert_eq!(winget_runs(&runner, "search").len(), 3, "an empty query searches nothing (the other two re-ask shortened ids)");
}

#[test]
fn a_search_shows_name_id_version_catalog_and_which_are_installed() {
    let logs = scratch("marks");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    runner.prepare(When::Arg("--query".into()), 0, SEARCH);
    runner.prepare_file(When::Arg("export".into()), "--output", 0, EXPORT);
    act(&mut host, &commands, Command::Search("vlc".into()));
    until("found", || found_of(&view).is_some());
    let packages = found_of(&view).unwrap();
    assert_eq!(packages[0], found("VLC media player", "VideoLAN.VLC", "3.0.21", "winget", true));
    assert_eq!(packages.last(), Some(&found("VLC UWP", "9NBLGGH4VVNH", "Unknown", "msstore", false)));
    let export = &winget_runs(&runner, "export")[0];
    assert_eq!((export[1].as_str(), export[3..].to_vec()), ("--output", strings(&["--include-versions", "--disable-interactivity", "--accept-source-agreements"])));
}

#[test]
fn a_shortened_id_is_asked_again_and_otherwise_left_out_never_installable() {
    let logs = scratch("short");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    runner.prepare(When::Arg("--query".into()), 0, SEARCH);
    let whole = "Name            Id                                    Version  Source\n\
------------------------------------------------------------------------\n\
VLC Skins Pack  SomeVendor.VeryLongPackageName.Skins  1.2      winget\n";
    runner.prepare(When::Arg("SomeVendor.VeryLongPackageName.".into()), 0, whole);
    runner.prepare(When::Arg("Other.VeryLongRemoteNameForVlc.".into()), crate::platform::winget::NO_PACKAGE_FOUND, "No package found matching input criteria.");
    act(&mut host, &commands, Command::Search("vlc".into()));
    until("found", || found_of(&view).is_some());
    let packages = found_of(&view).unwrap();
    assert_eq!(packages.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["VideoLAN.VLC", "SomeVendor.VeryLongPackageName.Skins", "9NBLGGH4VVNH"]);
    assert_eq!(
        winget_runs(&runner, "search")[1],
        strings(&["search", "--id", "SomeVendor.VeryLongPackageName.", "--source", "winget", "--disable-interactivity", "--accept-source-agreements"])
    );
    assert!(packages.iter().all(|p| !p.id.ends_with(crate::platform::winget::ELLIPSIS)));
}

#[test]
fn a_search_finding_nothing_or_failing_says_so() {
    let logs = scratch("none");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    runner.prepare(When::Arg("--query".into()), crate::platform::winget::NO_PACKAGE_FOUND, "No package found matching input criteria.");
    act(&mut host, &commands, Command::Search("zzz".into()));
    until("found", || found_of(&view).is_some());
    assert_eq!(found_of(&view), Some(vec![]));
    assert_eq!(search_text(&lock_state(&view).search).as_deref(), Some("No package matches \u{201c}zzz\u{201d}."));
    runner.prepare(When::Arg("--query".into()), 0x8A15_0003_u32 as i32, "");
    act(&mut host, &commands, Command::Search("vlc".into()));
    until("failed", || matches!(lock_state(&view).search, Search::Failed(_)));
    let Search::Failed(why) = lock_state(&view).search.clone() else { unreachable!() };
    assert!(why.contains("0x8A150003"), "{why}");
}

/// Installs VLC with the install's exit code and output and the
/// verification's reply prepared; returns the install's state.
fn install_vlc(tag: &str, prepare: impl FnOnce(&RecordingRunner)) -> (Install, Arc<RecordingRunner>, std::path::PathBuf) {
    let logs = scratch(tag);
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    prepare(&runner);
    act(&mut host, &commands, Command::Install(vlc()));
    until("installed", || outcome_of(&view).is_some());
    let install = lock_state(&view).install.clone().unwrap();
    (install, runner, logs)
}

const LISTED: &str = "Name              Id            Version  Source\n\
-----------------------------------------------------\n\
VLC media player  VideoLAN.VLC  3.0.21   winget\n";

#[test]
fn installing_runs_winget_with_the_fixed_arguments_then_checks_the_package_is_there() {
    let (install, runner, logs) = install_vlc("args", |runner| {
        runner.prepare(When::Arg("install".into()), 0, "Found VLC media player [VideoLAN.VLC]\n  \u{2588}\u{2588}\u{2588}\u{2592}\u{2592}  40%\nStarting package install...\nSuccessfully installed\n");
        runner.prepare(When::Arg("list".into()), 0, LISTED);
    });
    let log = install.log.to_string_lossy().into_owned();
    assert!(install.log.starts_with(&logs) && log.ends_with(".log"), "{log}");
    assert_eq!(
        winget_runs(&runner, "install"),
        [strings(&[
            "install",
            "--id",
            "VideoLAN.VLC",
            "--exact",
            "--source",
            "winget",
            "--silent",
            "--disable-interactivity",
            "--no-upgrade",
            "--log",
            &log,
            "--accept-package-agreements",
            "--accept-source-agreements"
        ])]
    );
    assert_eq!(winget_runs(&runner, "list"), [strings(&["list", "--id", "VideoLAN.VLC", "--exact", "--disable-interactivity", "--accept-source-agreements"])]);
    assert_eq!(install.outcome, Some(Outcome::Exited { code: 0, found: Some(true) }));
    assert_eq!(install.outcome.as_ref().unwrap().text(WINDOWS.primary(), "VLC media player"), "VLC media player was installed (exit code 0).");
    assert_eq!(install.last_lines(WINDOWS), "Found VLC media player [VideoLAN.VLC]\nStarting package install...\nSuccessfully installed", "no progress bar");
}

#[test]
fn installed_but_not_found_is_told_apart() {
    let (install, ..) = install_vlc("missing", |runner| {
        runner.prepare(When::Arg("install".into()), 0, "Successfully installed");
        runner.prepare(When::Arg("list".into()), crate::platform::winget::NO_PACKAGE_FOUND, "No installed package found matching input criteria.");
    });
    let outcome = install.outcome.unwrap();
    assert_eq!(outcome, Outcome::Exited { code: 0, found: Some(false) });
    assert_eq!(outcome.text(WINDOWS.primary(), "VLC"), "VLC was installed according to winget (exit code 0), but it is not found among the installed packages.");
}

#[test]
fn each_class_of_exit_code_reads_in_words_with_the_raw_code_and_is_not_checked() {
    for (code, words) in [
        (0x8A15_0061_u32 as i32, "VLC was skipped: a version of the package is already installed (0x8A150061)."),
        (1602, "VLC was cancelled: the installation was cancelled (1602)."),
        (3010, "VLC was installed; restart Windows to finish (3010)."),
        (1603, "VLC started installing but failed: exit code 1603."),
    ] {
        let (install, runner, _) = install_vlc("classes", |runner| {
            runner.prepare(When::Arg("install".into()), code, "");
            runner.prepare(When::Arg("list".into()), 0, LISTED);
        });
        assert_eq!(install.outcome.as_ref().unwrap().text(WINDOWS.primary(), "VLC"), words);
        let checked = winget_runs(&runner, "list").len();
        assert_eq!(checked, usize::from(code == 3010), "only an install is checked ({code})");
    }
}

#[test]
fn each_exit_class_reads_as_one_literal_sentence() {
    let cases = [
        (1603, "VLC started installing but failed: exit code 1603."),
        (3010, "VLC was installed; restart Windows to finish (3010)."),
        (1602, "VLC was cancelled: the installation was cancelled (1602)."),
    ];
    for (code, text) in cases {
        let (install, _, _) = install_vlc(&format!("literal-{code}"), |runner| {
            runner.prepare(When::Arg("install".into()), code, "");
            runner.prepare(When::Arg("list".into()), 0, LISTED);
        });
        assert_eq!(install.outcome.as_ref().unwrap().text(WINDOWS.primary(), "VLC"), text);
    }
}

#[test]
fn winget_not_starting_is_told_apart_from_starting_and_failing() {
    let (install, runner, _) = install_vlc("notstarted", |_| {});
    let outcome = install.outcome.unwrap();
    assert!(matches!(outcome, Outcome::NotStarted(_)));
    assert!(outcome.text(WINDOWS.primary(), "VLC").starts_with("VLC was not started: "), "{}", outcome.text(WINDOWS.primary(), "VLC"));
    assert!(winget_runs(&runner, "list").is_empty());
}

#[test]
fn an_install_waits_for_the_install_queue() {
    let logs = scratch("queue");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    let request = crate::platform::install_queue::Request { addon: "installed-apps", name: "Installed Apps", work: crate::platform::install_queue::Work::Update, items: vec![] };
    let held = host.context().install_queue().enter(request, |_| {}).unwrap();
    runner.prepare(When::Arg("install".into()), 0, "Successfully installed");
    runner.prepare(When::Arg("list".into()), 0, LISTED);
    act(&mut host, &commands, Command::Install(vlc()));
    until("waiting", || lock_state(&view).busy.as_deref().is_some_and(|b| b.starts_with("Installed Apps is updating")));
    assert!(winget_runs(&runner, "install").is_empty());
    assert_eq!(host.context().install_queue().waiting(), 1);
    drop(held);
    until("installed", || outcome_of(&view).is_some());
    assert_eq!(winget_runs(&runner, "install").len(), 1);
    assert_eq!(host.context().install_queue().take_finished(), ["installed-apps", ID]);
}

#[test]
fn a_successful_install_marks_its_search_result_installed() {
    let logs = scratch("mark");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    runner.prepare(When::Arg("--query".into()), 0, SEARCH);
    act(&mut host, &commands, Command::Search("vlc".into()));
    until("found", || found_of(&view).is_some());
    assert!(!found_of(&view).unwrap()[0].installed);
    runner.prepare(When::Arg("install".into()), 0, "Successfully installed");
    runner.prepare(When::Arg("list".into()), 0, LISTED);
    act(&mut host, &commands, Command::Install(found_of(&view).unwrap()[0].clone()));
    until("installed", || outcome_of(&view).is_some());
    assert!(found_of(&view).unwrap()[0].installed);
}

#[test]
fn the_install_log_opens() {
    let logs = scratch("log");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    runner.prepare(When::Arg("install".into()), 1603, "");
    act(&mut host, &commands, Command::Install(vlc()));
    until("done", || outcome_of(&view).is_some());
    act(&mut host, &commands, Command::OpenLog);
    let log = lock_state(&view).install.as_ref().unwrap().log.to_string_lossy().into_owned();
    // The page's winget check runs beside it, so the Open need not be
    // the last launch.
    assert!(runner.launches().contains(&Launch::Open(log)));
    assert!(logs.is_dir(), "the log folder is made before winget runs");
    let _ = std::fs::remove_dir_all(&logs);
}

#[test]
fn turned_off_during_an_install_it_finishes_and_the_page_follows_it() {
    let logs = scratch("off");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    runner.hold();
    act(&mut host, &commands, Command::Install(vlc()));
    until("installing", || !winget_runs(&runner, "install").is_empty());
    host.set_enabled(ID, false);
    assert!(host.is_stopping(ID));
    runner.prepare(When::Arg("install".into()), 0, "Successfully installed");
    runner.prepare(When::Arg("list".into()), 0, LISTED);
    runner.release();
    until("installed", || outcome_of(&view).is_some());
    assert_eq!(outcome_of(&view), Some(Outcome::Exited { code: 0, found: Some(true) }), "the install was not cut short");
    until("off", || host.settle() == [ID]);
}

// ------------------------------------------------------------ settings

/// A host holding only Package Manager (on, its logs in `logs`) with
/// `settings` saved under its id.
fn host_with_settings(logs: &std::path::Path, settings: serde_json::Value) -> (AddonHost, Arc<RecordingRunner>, Arc<Mutex<State>>, Commands) {
    let mut pm = PackageManager::on(System::Windows);
    pm.logs = logs.to_path_buf();
    let (view, commands) = (pm.view(), pm.commands());
    let (host, runner) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(pm))], &json!({ ID: { "enabled": true, "settings": settings } }));
    (host, runner, view, commands)
}

#[test]
fn with_agreements_turned_off_no_accept_flag_is_passed() {
    let logs = scratch("noaccept");
    let (mut host, runner, view, commands) = host_with_settings(&logs, json!({ "acceptAgreements": false }));
    runner.prepare(When::Arg("--query".into()), 0, SEARCH);
    act(&mut host, &commands, Command::Search("vlc".into()));
    until("found", || found_of(&view).is_some());
    runner.prepare(When::Arg("install".into()), 0, "Successfully installed");
    runner.prepare(When::Arg("list".into()), 0, LISTED);
    act(&mut host, &commands, Command::Install(vlc()));
    until("installed", || outcome_of(&view).is_some());
    let runs: Vec<Vec<String>> = ["search", "export", "install", "list"].iter().flat_map(|verb| winget_runs(&runner, verb)).collect();
    assert!(runs.iter().any(|a| a[0] == "install"), "{runs:?}");
    for args in &runs {
        assert!(!args.iter().any(|a| a.starts_with("--accept-")), "no agreement accepted: {args:?}");
    }
}

#[test]
fn the_page_says_winget_is_ready_or_why_it_is_not_in_words() {
    let logs = scratch("readiness-text");
    let (mut host, runner, view, _) = host_with_logs(&logs);
    runner.prepare(When::Arg("--version".into()), 0, "v1.9.25200");
    open_page(&mut host);
    until("ready", || matches!(check_of(&view), Check::Known(Readiness::Ready(_))));
    let text = page_text(|ui, pc| host.ui(ID, ui, pc));
    assert!(text.contains("winget 1.9.25200 is ready"), "{text}");
    assert!(text.contains("You can search and install programs from the winget catalogs."), "{text}");

    let (mut host, runner, view, _) = host_with_logs(&logs);
    runner.prepare(When::Arg("--version".into()), 0, "v1.2.10271");
    open_page(&mut host);
    until("too old", || matches!(check_of(&view), Check::Known(Readiness::TooOld(_))));
    let text = page_text(|ui, pc| host.ui(ID, ui, pc));
    assert!(text.contains("winget 1.2.10271 is too old"), "{text}");
    assert!(text.contains("Update in the Microsoft Store"), "{text}");
}

#[test]
fn the_catalogs_are_updated_before_a_search_and_a_failed_update_says_why() {
    let logs = scratch("source-update");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    runner.prepare(When::Arg("--version".into()), 0, "v1.9.25200");
    runner.prepare(When::Arg("source".into()), 1, "");
    open_page(&mut host);
    until("ready", || matches!(check_of(&view), Check::Known(Readiness::Ready(_))));
    open_page(&mut host);
    until("update failed", || matches!(lock_state(&view).catalogs, Catalogs::Failed(_)));
    assert_eq!(lock_state(&view).catalogs, Catalogs::Failed("exit code 1".into()));
    assert!(page_text(|ui, pc| host.ui(ID, ui, pc)).contains("Could not update the catalogs: exit code 1"), "{}", page_text(|ui, pc| host.ui(ID, ui, pc)));

    runner.prepare(When::Arg("--query".into()), 0, SEARCH);
    act(&mut host, &commands, Command::Search("vlc".into()));
    until("searched", || found_of(&view).is_some());
    let launches = runner.launches();
    let position = |verb: &str| launches.iter().position(|l| matches!(l, Launch::Run { program, args, .. } if program == "winget" && args.first().map(String::as_str) == Some(verb)));
    assert!(position("source") < position("search"), "the catalogs come first: {launches:?}");
}

#[test]
fn a_note_about_the_agreements_shows_until_the_first_install() {
    let note = "License agreements are accepted automatically";
    let logs = scratch("note");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    runner.prepare(When::Arg("--version".into()), 0, "v1.9.25200");
    open_page(&mut host);
    until("ready", || matches!(check_of(&view), Check::Known(Readiness::Ready(_))));
    assert!(page_text(|ui, pc| host.ui(ID, ui, pc)).contains(note), "{}", page_text(|ui, pc| host.ui(ID, ui, pc)));

    runner.prepare(When::Arg("install".into()), 0, "Successfully installed");
    runner.prepare(When::Arg("list".into()), 0, LISTED);
    act(&mut host, &commands, Command::Install(vlc()));
    until("installed", || outcome_of(&view).is_some());
    assert_eq!(host.settings(ID), Some(json!({ "agreementsNoted": true })), "the note was seen before an install");
    host.set_enabled(ID, false);
    host.set_enabled(ID, true);
    runner.prepare(When::Arg("--version".into()), 0, "v1.9.25200");
    open_page(&mut host);
    until("ready", || matches!(check_of(&view), Check::Known(Readiness::Ready(_))));
    assert!(!page_text(|ui, pc| host.ui(ID, ui, pc)).contains(note), "not after the first install");

    let (mut host, runner, view, _) = host_with_settings(&logs, json!({ "acceptAgreements": false }));
    runner.prepare(When::Arg("--version".into()), 0, "v1.9.25200");
    open_page(&mut host);
    until("ready", || matches!(check_of(&view), Check::Known(Readiness::Ready(_))));
    assert!(!page_text(|ui, pc| host.ui(ID, ui, pc)).contains(note), "nothing is accepted automatically");
}

#[test]
fn the_three_settings_are_saved_and_found_again_after_turning_it_off_and_on_and_restarting() {
    let logs = scratch("restart");
    let (mut host, _, _, commands) = host_with_logs(&logs);
    act(&mut host, &commands, Command::AcceptAgreements(false));
    act(&mut host, &commands, Command::BundleFolder(Some(r"D:\Bundles".into())));
    act(&mut host, &commands, Command::Sort(Column::Version));
    let saved = json!({ "acceptAgreements": false, "bundleFolder": r"D:\Bundles", "sort": "version" });
    assert_eq!(host.settings(ID), Some(saved.clone()));
    host.set_enabled(ID, false);
    assert_eq!(host.settings(ID), Some(saved.clone()), "kept while off");
    host.set_enabled(ID, true);
    assert_eq!(host.settings(ID), Some(saved.clone()), "and on again");

    let mut section = json!({});
    host.write_section(&mut section);
    let (restarted, _) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(PackageManager::on(System::Windows)))], &section);
    assert_eq!(restarted.settings(ID), Some(saved), "read back at the next start");

    act(&mut host, &commands, Command::BundleFolder(None));
    act(&mut host, &commands, Command::AcceptAgreements(true));
    assert_eq!(host.settings(ID), Some(json!({ "sort": "version" })), "defaults are not written");
}

#[test]
fn bundles_go_to_documents_unless_another_folder_was_chosen() {
    let mut pm = PackageManager::on(System::Windows);
    assert!(pm.bundle_folder().ends_with("Documents"), "{}", pm.bundle_folder().display());
    pm.load_settings(&json!({ "bundleFolder": r"D:\Bundles" }));
    assert_eq!(pm.bundle_folder(), std::path::PathBuf::from(r"D:\Bundles"));
}

fn ids_of(view: &Mutex<State>) -> Vec<String> {
    found_of(view).unwrap_or_default().into_iter().map(|p| p.id).collect()
}

#[test]
fn the_results_keep_the_catalog_order_until_a_heading_is_clicked_and_the_sort_comes_back() {
    let logs = scratch("sort");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    runner.prepare(When::Arg("--query".into()), 0, SEARCH);
    act(&mut host, &commands, Command::Search("vlc".into()));
    until("found", || found_of(&view).is_some());
    assert_eq!(ids_of(&view), ["VideoLAN.VLC", "9NBLGGH4VVNH"], "the catalog's order");
    assert_eq!(host.settings(ID), Some(serde_json::Value::Null), "nothing chosen, nothing saved");

    act(&mut host, &commands, Command::Sort(Column::Id));
    assert_eq!(ids_of(&view), ["9NBLGGH4VVNH", "VideoLAN.VLC"], "A to Z");
    act(&mut host, &commands, Command::Sort(Column::Id));
    assert_eq!(ids_of(&view), ["VideoLAN.VLC", "9NBLGGH4VVNH"], "the same heading again: Z to A");
    assert_eq!(host.settings(ID), Some(json!({ "sort": "id", "sortDesc": true })));

    host.set_enabled(ID, false);
    host.set_enabled(ID, true);
    assert_eq!(host.settings(ID), Some(json!({ "sort": "id", "sortDesc": true })), "kept while off and on again");
    runner.prepare(When::Arg("--query".into()), 0, SEARCH);
    act(&mut host, &commands, Command::Search("vlc".into()));
    until("found", || found_of(&view).is_some());
    assert_eq!(ids_of(&view), ["VideoLAN.VLC", "9NBLGGH4VVNH"], "a new search is sorted the same way");
    act(&mut host, &commands, Command::Sort(Column::Catalog));
    assert_eq!(ids_of(&view), ["9NBLGGH4VVNH", "VideoLAN.VLC"], "msstore before winget");
    assert_eq!(host.settings(ID), Some(json!({ "sort": "catalog" })), "another heading starts A to Z");
}
