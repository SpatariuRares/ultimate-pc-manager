//! Readiness: the sources of each system, the winget check and the repairs.

use super::*;

#[test]
fn without_its_source_the_page_says_it_is_not_available_and_runs_nothing() {
    let (mut host, runner, _) = host_on(Availability::everything_without(&[words::SOURCE]));
    let text = crate::test_ui::page_text(|ui, pc| host.ui(ID, ui, pc));
    assert_eq!(text.trim(), crate::availability::unavailable_error(words::SOURCE), "only the availability wording");
    host.refresh(ID);
    std::thread::sleep(Duration::from_millis(30));
    assert!(runner.launches().is_empty(), "launched {:?}", runner.launches());
}

#[test]
fn on_this_system_the_page_says_it_is_not_available_exactly_where_its_source_is_not_declared() {
    let (mut host, _, _) = host_on(Availability::this_system());
    let text = crate::test_ui::page_text(|ui, pc| host.ui(ID, ui, pc));
    // Its source may be another owner's facility (winget is the platform's), so what counts is
    // whether this system has it, not whether the Package Manager declares it.
    let declared = Availability::this_system().is_available(words::SOURCE);
    assert_eq!(text.trim() == crate::availability::unavailable_error(words::SOURCE), !declared, "{text}");
}

#[cfg(windows)]
#[test]
fn on_windows_its_requirements_name_the_internet_winget_and_admin_only_through_uac() {
    let d = listed_requirements();
    assert_eq!(d.requirements, ["Asks for administrator rights for some actions", "Uses the internet", "Runs winget (App Installer)", "Runs PowerShell"]);
    let note = d.note.expect("a note under the requirements");
    for words in ["internet", "winget", "UAC", "not start as administrator"] {
        assert!(note.contains(words), "the note says {words:?}: {note}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn on_macos_its_requirements_name_homebrew_and_the_internet_without_admin() {
    let d = listed_requirements();
    assert_eq!(d.requirements, ["Uses the internet", "Runs Homebrew"], "Homebrew never runs as administrator");
    let note = d.note.expect("a note under the requirements");
    assert!(note.contains("Homebrew") && note.contains("internet"), "{note}");
}

#[cfg(target_os = "linux")]
#[test]
fn on_linux_its_requirements_name_every_source_the_internet_and_pkexec_for_system_changes() {
    let d = listed_requirements();
    assert_eq!(
        d.requirements,
        ["Asks for administrator rights for some actions", "Uses the internet", "Runs Flatpak", "Runs PackageKit", "Runs Snap", "Runs paru or yay (AUR)", "Runs pkexec"]
    );
    for words in ["Flatpak", "distribution's packages", "Snap", "AUR"] {
        assert!(crate::i18n::t(words::DESCRIPTION).contains(words), "{words:?}: {}", crate::i18n::t(words::DESCRIPTION));
    }
    let note = d.note.expect("a note under the requirements");
    for words in ["internet", "Flatpak", "pkexec", "your own", "PackageKit", "the system asks", "Snap", "paru or yay", "PKGBUILD"] {
        assert!(note.contains(words), "the note says {words:?}: {note}");
    }
}

/// On Linux the page searches Flatpak through the install queue's
/// add-on and shows each result with its catalog and remotes.
#[test]
fn on_linux_the_page_searches_flatpak_and_marks_each_result_with_its_remotes() {
    let logs = scratch("linux-search");
    let (mut host, runner, view, commands) = host_with_logs_for(&logs, System::Linux, Availability::everything());
    runner.prepare(When::Arg("--version".into()), 0, "Flatpak 1.14.4\n");
    open_page(&mut host);
    until("ready", || matches!(check_of(&view), Check::Known(Readiness::FlatpakReady(_))));
    runner.prepare(When::Arg("search".into()), 0, "Firefox\torg.mozilla.firefox\t134.0\tflathub\n");
    runner.prepare(When::Arg("list".into()), 0, "Firefox\torg.mozilla.firefox\t133.0\tsystem\n");
    act(&mut host, &commands, Command::Search("firefox".into()));
    until("found", || found_of(&view).is_some());
    let found = found_of(&view).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].catalog.as_str(), found[0].remote.as_str(), found[0].installed), ("flatpak", "flathub", true));
    let text = page_text(|ui, pc| host.ui(ID, ui, pc));
    assert!(text.contains("flatpak \u{b7} flathub"), "the result names its source and remote: {text}");
}

/// On Linux the band shows every source's readiness: Flatpak's and
/// Snap's. A source that is not on the PC is explained in plain words
/// (what it would add, how to get it), never shown as an error, and the
/// page stays usable with the other.
#[test]
fn on_linux_the_band_shows_every_sources_readiness_and_explains_an_absent_one() {
    let logs = scratch("linux-band");
    let (mut host, runner, view, _) = host_with_logs_for(&logs, System::Linux, Availability::everything());
    runner.prepare(When::Arg("--version".into()), 0, "Flatpak 1.14.4\n");
    runner.prepare(When::Arg("--version".into()), 0, SNAP_VERSION);
    open_page(&mut host);
    until("checked", || matches!(check_of(&view), Check::Known(_)));
    assert_eq!(lock_state(&view).others, [Readiness::PackageKitMissing, Readiness::SnapReady("2.66.1".into())]);
    let text = page_text(|ui, pc| host.ui(ID, ui, pc));
    for words in ["Flatpak 1.14.4 is ready", "Snap 2.66.1 is ready"] {
        assert!(text.contains(words), "the band says {words:?}: {text}");
    }

    // Without snap: Snap is explained, the page is still ready.
    let logs = scratch("linux-band-no-snap");
    let (mut host, runner, view, _) = host_with_logs_for(&logs, System::Linux, Availability::everything());
    runner.prepare(When::Arg("--version".into()), 0, "Flatpak 1.14.4\n");
    open_page(&mut host);
    until("checked", || matches!(check_of(&view), Check::Known(_)));
    assert_eq!(lock_state(&view).others, [Readiness::PackageKitMissing, Readiness::SnapMissing]);
    let text = page_text(|ui, pc| host.ui(ID, ui, pc));
    for words in ["Flatpak 1.14.4 is ready", "Snap is not installed", "Snap apps are not offered", "\"snapd\" package"] {
        assert!(text.contains(words), "the band says {words:?}: {text}");
    }
    assert!(!text.contains("Not available on this system"), "an absent Snap is not an error: {text}");
    assert!(!text.contains(&page::waiting_note("Flatpak")), "the page is usable: {text}");
}

/// With Italian active the band, the scopes and the notes are drawn in
/// Italian.
#[test]
fn with_italian_active_the_page_draws_its_words_in_italian() {
    let logs = scratch("italian");
    let (mut host, runner, view, _) = host_with_logs_for(&logs, System::Linux, Availability::everything());
    runner.prepare(When::Arg("--version".into()), 0, "Flatpak 1.14.4\n");
    open_page(&mut host);
    until("checked", || matches!(check_of(&view), Check::Known(_)));
    crate::i18n::apply_choice("it");
    let text = page_text(|ui, pc| host.ui(ID, ui, pc));
    crate::i18n::apply_choice("");
    for words in ["Flatpak 1.14.4 è pronto", "Snap non è installato", "Risultati della ricerca", "Pacchetti installati", "Controlla aggiornamenti", "Scrivi un nome e premi Invio"] {
        assert!(text.contains(words), "the page says {words:?}: {text}");
    }
    assert!(!text.contains("Search results"), "no English left: {text}");
}

/// On Linux a search shows Snap's results beside Flatpak's, each marked
/// with its source (a classic snap says so), and installing a snap goes
/// through the install queue with snap run as root by pkexec.
#[test]
#[cfg(target_os = "linux")]
fn on_linux_snaps_are_found_beside_flatpaks_and_installed_through_the_install_queue() {
    let logs = scratch("linux-snap");
    let (mut host, runner, view, commands) = host_with_logs_for(&logs, System::Linux, Availability::everything());
    runner.prepare(When::Arg("--version".into()), 0, "Flatpak 1.14.4\n");
    runner.prepare(When::Arg("--version".into()), 0, SNAP_VERSION);
    open_page(&mut host);
    until("ready", || matches!(check_of(&view), Check::Known(Readiness::FlatpakReady(_))));
    runner.prepare(When::Arg("search".into()), 0, "jq\tio.github.jq\t1.7\tflathub\n");
    runner.prepare(When::Arg("find".into()), 0, "Name  Version  Publisher  Notes    Summary\njq    1.5      mvo*       -        Command-line JSON processor\ncode  e170252f vscode**  classic  Code editing. Redefined.\n");
    runner.prepare(When::Arg("--app".into()), 0, "");
    runner.prepare(When::Arg("list".into()), 0, "No snaps are installed yet.\n");
    act(&mut host, &commands, Command::Search("jq".into()));
    until("found", || found_of(&view).is_some());
    let found = found_of(&view).unwrap();
    let rows: Vec<(String, String)> = found.iter().map(|f| (f.id.clone(), f.origin())).collect();
    let row = |id: &str, origin: &str| (id.to_string(), origin.to_string());
    assert_eq!(rows.len(), 3, "{rows:?}");
    for expected in [row("io.github.jq", "flatpak \u{b7} flathub"), row("jq", "snap"), row("code", "snap \u{b7} classic confinement")] {
        assert!(rows.contains(&expected), "{expected:?} in {rows:?}");
    }
    let text = page_text(|ui, pc| host.ui(ID, ui, pc));
    assert!(text.contains("snap \u{b7} classic confinement"), "a classic snap says so: {text}");

    let jq = found.iter().find(|f| f.catalog == "snap" && f.id == "jq").cloned().unwrap();
    // The first catalog update (`flatpak update --appstream`) runs on its
    // own thread once Flatpak is ready: let it end so its run is not
    // taken for the install's.
    until("the catalog update ends", || !matches!(lock_state(&view).catalogs, Catalogs::NotUpdated | Catalogs::Updating));
    let before = runner.launches().len();
    act(&mut host, &commands, Command::Install(jq));
    until("installed", || outcome_of(&view).is_some());
    let runs: Vec<(String, Vec<String>)> = runner.launches()[before..]
        .iter()
        .filter_map(|l| match l {
            Launch::Run { program, args, .. } => Some((program.clone(), args.clone())),
            _ => None,
        })
        .collect();
    // pkexec may pass the session's display variables on through `env` first.
    let (program, args) = runs.first().cloned().unwrap_or_default();
    assert_eq!(program, "/usr/bin/pkexec", "{runs:?}");
    assert!(args.ends_with(&strings(&["/usr/bin/snap", "install", "--", "jq"])), "{runs:?}");
    let Some(Outcome::NotStarted(_)) = outcome_of(&view) else { panic!("the test executor starts nothing: {:?}", outcome_of(&view)) };
    let _ = std::fs::remove_dir_all(&logs);
}

/// A series never lists the same AUR package twice (a bundle naming it
/// twice, "Update all" given it twice): it is asked about once.
#[cfg(target_os = "linux")]
#[test]
fn on_linux_a_series_lists_an_aur_package_once_however_often_it_is_asked() {
    let logs = scratch("linux-aur-twice");
    let (mut host, _runner, view, commands) = host_with_logs_for(&logs, System::Linux, Availability::everything());
    let aur = |id: &str| found(id, id, "1.0-1", "aur", false);
    act(&mut host, &commands, Command::InstallAll(vec![aur("aurtest-a"), aur("aurtest-a"), aur("aurtest-b"), aur("aurtest-a")]));
    until("the series ends", || series_done(&view));
    assert_eq!(batch_of(&view).unwrap().items.iter().map(|i| i.package.id.clone()).collect::<Vec<_>>(), ["aurtest-a", "aurtest-b"]);
    act(&mut host, &commands, Command::UpdateAll(vec![aur("aurtest-a"), aur("aurtest-a")]));
    until("the update ends", || batch_of(&view).is_some_and(|b| b.done && b.kind == Kind::Update));
    assert_eq!(batch_of(&view).unwrap().items.len(), 1);
    let _ = std::fs::remove_dir_all(&logs);
}

/// The explicit confirmation of an AUR package's review is a single
/// action of its own: it enters the install queue with that package
/// and goes to the AUR (on the test system, which has no helper, it
/// says so).
#[cfg(target_os = "linux")]
#[test]
fn on_linux_confirming_an_aur_review_builds_that_package_through_the_install_queue() {
    let logs = scratch("linux-aur-confirm");
    let (mut host, _runner, view, commands) = host_with_logs_for(&logs, System::Linux, Availability::everything());
    let package = found("aurtest-confirm", "aurtest-confirm", "1.0-1", "aur", false);
    let review = aur::Review { name: "aurtest-confirm".into(), version: "1.0-1".into(), last_modified: "Mon 02 Nov 2026".into(), base: "aurtest-confirm".into() };
    act(&mut host, &commands, Command::BuildAur(package, review));
    until("built", || outcome_of(&view).is_some());
    assert_eq!(outcome_of(&view), Some(Outcome::NotStarted("no AUR helper (paru or yay) is installed.".into())));
    assert_eq!(host.context().install_queue().take_finished(), [ID]);
    let _ = std::fs::remove_dir_all(&logs);
}

/// The page offers the confirmation only for an AUR package whose
/// install or update stopped for review, with the review it asked for.
#[test]
fn the_page_offers_the_confirmation_only_for_an_aur_package_waiting_for_review() {
    let review = aur::Review { name: "aurtest-offer".into(), version: "3-1".into(), last_modified: "Mon 02 Nov 2026".into(), base: "aurtest-offer".into() };
    aur::ask_review(&review);
    let package = found("aurtest-offer", "aurtest-offer", "3-1", "aur", false);
    assert_eq!(page::review_offer(&package, &review.text()), Some(review.clone()));
    assert_eq!(review.confirm_label(), "I have read the PKGBUILD \u{2014} build aurtest-offer 3-1");
    assert_eq!(page::review_offer(&package, "it was stopped."), None, "another reason offers nothing");
    assert_eq!(page::review_offer(&found("aurtest-offer", "aurtest-offer", "3-1", "flatpak", false), &review.text()), None);
    assert_eq!(page::review_offer(&found("other", "other", "1", "aur", false), "needs review: x"), None, "no review was asked for it");
}

/// On Linux a failing source does not hide what the other found: the
/// page shows PackageKit's results, each marked with its catalog and
/// repository, and says why Flatpak's are missing; only when every
/// source fails is the search failed.
#[test]
fn on_linux_one_failing_source_does_not_hide_the_others_results() {
    let logs = scratch("linux-one-fails");
    let (mut host, runner, view, commands) = host_with_logs_for(&logs, System::Linux, Availability::everything());
    runner.prepare(When::Arg("--version".into()), 0, "Flatpak 1.14.4\n");
    open_page(&mut host);
    until("ready", || matches!(check_of(&view), Check::Known(Readiness::FlatpakReady(_))));
    runner.prepare(When::Arg("--columns=name,application,version,remotes".into()), 1, "error: No remote refs found\n");
    runner.prepare(When::Arg("SearchNames".into()), 0, "Package\t2\thtop;3.3.0-4.fc41;x86_64;updates\tInteractive process viewer\n");
    runner.prepare(When::Arg("--app".into()), 0, "");
    runner.prepare(When::Arg("GetPackages".into()), 0, "");
    act(&mut host, &commands, Command::Search("htop".into()));
    until("found", || found_of(&view).is_some());
    let found = found_of(&view).unwrap();
    let rows: Vec<(&str, &str, &str, &str)> = found.iter().map(|f| (f.name.as_str(), f.id.as_str(), f.catalog.as_str(), f.remote.as_str())).collect();
    assert_eq!(rows, [("htop", "htop;3.3.0-4.fc41;x86_64;updates", "packagekit", "updates")]);
    let Search::Found { note, .. } = lock_state(&view).search.clone() else { unreachable!() };
    assert_eq!(note.as_deref(), Some("Flatpak: The search failed (exit code 1). error: No remote refs found"));
    let text = page_text(|ui, pc| host.ui(ID, ui, pc));
    assert!(text.contains("packagekit \u{b7} updates"), "the result names its source and repository: {text}");

    // Both fail: the search failed, saying why for each.
    runner.prepare(When::Nth(runner.launches().len()), 1, "error: boom\n");
    runner.prepare(When::Nth(runner.launches().len() + 1), 0, "ErrorCode\t18\tThe package cache is not present\nFinished\t2\n");
    act(&mut host, &commands, Command::Search("jq".into()));
    until("failed", || matches!(lock_state(&view).search, Search::Failed(_)));
    let Search::Failed(why) = lock_state(&view).search.clone() else { unreachable!() };
    assert_eq!(why, "Flatpak: The search failed (exit code 1). error: boom\nPackageKit: The search failed: The package cache is not present");
}

#[test]
fn turned_on_it_asks_for_nothing_until_its_page_opens() {
    let (host, runner, view) = host();
    assert!(host.is_enabled(ID));
    std::thread::sleep(Duration::from_millis(30));
    assert!(runner.launches().is_empty(), "starting launched {:?}", runner.launches());
    assert_eq!(check_of(&view), Check::NotChecked);
}

#[test]
fn turned_off_its_page_asks_for_nothing() {
    let (mut host, runner, view) = host();
    host.set_enabled(ID, false);
    open_page(&mut host);
    assert!(!host.refresh(ID));
    std::thread::sleep(Duration::from_millis(30));
    assert!(runner.launches().is_empty());
    assert_eq!(check_of(&view), Check::NotChecked);
}

#[test]
fn opening_the_page_finds_winget_ready() {
    let (r, launches) = readiness_with(|runner| runner.prepare(When::Arg("--version".into()), 0, "v1.9.25200\r\n"));
    assert_eq!(r, Readiness::Ready("1.9.25200".into()));
    assert_eq!(run_args(&launches[0]), ("winget".into(), vec!["--version".into()]));
}

#[test]
fn opening_the_page_finds_winget_too_old() {
    let (r, _) = readiness_with(|runner| runner.prepare(When::Arg("--version".into()), 0, "v1.2.10271"));
    assert_eq!(r, Readiness::TooOld("1.2.10271".into()));
}

#[test]
fn opening_the_page_finds_winget_not_registered_when_app_installer_is_there() {
    let (r, launches) = readiness_with(|runner| runner.prepare(When::Nth(1), 0, "1.21.3482.0\r\n"));
    assert_eq!(r, Readiness::NotRegistered);
    let (program, args) = run_args(&launches[1]);
    assert_eq!(program, "powershell.exe");
    assert!(args.iter().any(|a| a.contains("Get-AppxPackage") && a.contains("Microsoft.DesktopAppInstaller")), "{args:?}");
}

#[test]
fn opening_the_page_finds_winget_missing_when_nothing_answers() {
    let (r, launches) = readiness_with(|_| {});
    assert_eq!(r, Readiness::Missing);
    assert_eq!(launches.len(), 2, "winget, then PowerShell: {launches:?}");
}

#[test]
fn the_first_catalog_update_shows_that_it_runs() {
    let (mut host, runner, view) = host();
    runner.prepare(When::Arg("--version".into()), 0, "v1.9.25200");
    open_page(&mut host);
    until("ready", || matches!(check_of(&view), Check::Known(Readiness::Ready(_))));
    runner.hold();
    open_page(&mut host);
    runner.wait_for(2);
    assert_eq!(run_args(&runner.launches()[1]), ("winget".into(), vec!["source".into(), "update".into()]));
    assert_eq!(lock_state(&view).catalogs, Catalogs::Updating);
    assert!(catalogs_text(&Catalogs::Updating).unwrap().starts_with("Updating the catalogs"));
    runner.prepare(When::Arg("source".into()), 0, "Done");
    runner.release();
    until("updated", || lock_state(&view).catalogs == Catalogs::Updated);
    open_page(&mut host);
    let updates = winget_runs(&runner, "source").iter().filter(|a| a[1] == "update").count();
    assert_eq!(updates, 1, "updated once");
}

#[test]
fn turning_it_off_during_the_check_ends_it_and_drops_its_answer() {
    let (mut host, runner, view) = host();
    runner.hold();
    open_page(&mut host);
    runner.wait_for(1);
    host.set_enabled(ID, false);
    until("the run is ended", || runner.stopped() == 1);
    runner.release();
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(*lock_state(&view), State { sources: catalog::Sources::on(System::Windows), ..State::default() }, "nothing kept but the sources it was made with");
    assert_eq!(runner.launches().len(), 1);
}

#[test]
fn not_registered_is_repaired_by_registering_app_installer_then_checking_again() {
    let (mut pm, runner) = checked(|runner| runner.prepare(When::Nth(1), 0, "1.21.3482.0"));
    assert_eq!(pm.state().check, Check::Known(Readiness::NotRegistered));
    runner.prepare(When::Nth(2), 0, "");
    runner.prepare(When::Nth(3), 0, "v1.9.25200");
    pm.repair();
    until("checked again", || pm.state().check == Check::Known(Readiness::Ready("1.9.25200".into())));
    let (program, args) = run_args(&runner.launches()[2]);
    assert_eq!(program, "powershell.exe");
    assert!(args.iter().any(|a| a.contains("Add-AppxPackage -RegisterByFamilyName") && a.contains("Microsoft.DesktopAppInstaller_8wekyb3d8bbwe")), "{args:?}");
    assert_eq!(pm.state().repair_error, None);
}

#[test]
fn a_failed_registration_says_so() {
    let (mut pm, runner) = checked(|runner| runner.prepare(When::Nth(1), 0, "1.21.3482.0"));
    runner.prepare(When::Nth(2), 1, "Deployment failed");
    runner.prepare(When::Nth(4), 0, "1.21.3482.0");
    pm.repair();
    until("checked again", || pm.state().check == Check::Known(Readiness::NotRegistered));
    let error = pm.state().repair_error.expect("an error");
    assert!(error.contains("exit code 1") && error.contains("Deployment failed"), "{error}");
}

#[test]
fn missing_and_too_old_open_where_to_get_or_update_app_installer() {
    let (mut pm, runner) = checked(|_| {});
    pm.repair();
    assert_eq!(runner.launches().last(), Some(&Launch::Open(readiness::GET_WINGET.into())));
    let (mut pm, runner) = checked(|runner| runner.prepare(When::Arg("--version".into()), 0, "v1.2.10271"));
    pm.repair();
    assert_eq!(runner.launches().last(), Some(&Launch::Open(readiness::STORE_PAGE.into())));
}

#[test]
fn another_source_missing_offers_its_setup_like_the_first_one() {
    let (mut pm, runner) = checked(|_| {});
    lock_state(&pm.state).others = vec![Readiness::SnapReady("2.66".into()), Readiness::SnapMissing];
    let before = runner.launches().len();
    pm.set_up_other(0);
    assert_eq!(runner.launches().len(), before, "a ready source offers no setup");
    pm.set_up_other(1);
    assert_eq!(runner.launches().last(), Some(&Launch::Open(readiness::GET_SNAP.into())), "\"Set up Snap\" opens where to get it");
    pm.set_up_other(7);
    assert_eq!(runner.launches().len(), before + 1, "no such source: nothing");
}

#[test]
fn ready_offers_no_repair() {
    let (mut pm, runner) = checked(|runner| runner.prepare(When::Arg("--version".into()), 0, "v1.9.25200"));
    let before = runner.launches().len();
    pm.repair();
    assert_eq!(runner.launches().len(), before);
}
