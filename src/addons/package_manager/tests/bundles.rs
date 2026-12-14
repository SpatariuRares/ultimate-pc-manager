//! Bundles: made, opened, installed and exported.

use super::*;

// ------------------------------------------------------------ bundles

fn bundle_of(view: &Mutex<State>) -> Option<BundleView> {
    lock_state(view).bundle.clone()
}

/// The rows of the bundle on the page: (name, ticked).
fn bundle_rows(view: &Mutex<State>) -> Vec<(String, bool)> {
    match bundle_of(view) {
        Some(BundleView::Draft { rows, .. } | BundleView::Opened { rows, .. }) => rows.iter().map(|r| (r.entry.name().to_string(), r.ticked)).collect(),
        _ => Vec::new(),
    }
}

/// A host with Package Manager's page open and winget ready (bundles show
/// under the search).
fn ready_host(logs: &std::path::Path) -> (AddonHost, Arc<RecordingRunner>, Arc<Mutex<State>>, Commands) {
    let (mut host, runner, view, commands) = host_with_logs(logs);
    runner.prepare(When::Arg("--version".into()), 0, "v1.9.25200");
    open_page(&mut host);
    until("ready", || matches!(check_of(&view), Check::Known(Readiness::Ready(_))));
    open_page(&mut host);
    until("the catalog update ends", || !matches!(lock_state(&view).catalogs, Catalogs::Updating));
    (host, runner, view, commands)
}

const EXPORT_TWO: &str = r#"{ "Sources": [
        { "Packages": [ { "PackageIdentifier": "Git.Git", "Version": "2.47.0" } ], "SourceDetails": { "Name": "winget" } },
        { "Packages": [ { "PackageIdentifier": "9NBLGGH4VVNH", "Version": "1.0" } ], "SourceDetails": { "Name": "msstore" } } ] }"#;

/// On Linux a source that fails to list its apps does not stop the
/// bundle: the others' apps are in the draft, and its note names the
/// failing source and why. Only when every source fails is the bundle
/// not made.
#[test]
fn on_linux_a_failing_source_does_not_stop_the_bundle_and_is_named() {
    let logs = scratch("bundle-linux-one-fails");
    let (mut host, runner, view, commands) = host_with_logs_for(&logs, System::Linux, Availability::everything());
    runner.prepare(When::Arg("--version".into()), 0, "Flatpak 1.14.4\n");
    runner.prepare(When::Arg("--version".into()), 0, SNAP_VERSION);
    open_page(&mut host);
    until("ready", || matches!(check_of(&view), Check::Known(Readiness::FlatpakReady(_))));
    runner.prepare(When::Arg("--app".into()), 1, "error: boom\n");
    runner.prepare(When::Arg("list".into()), 0, "Name  Version  Rev  Tracking       Publisher  Notes\njq    1.5      6    latest/stable  mvo*       -\n");
    act(&mut host, &commands, Command::CreateBundle);
    until("the draft", || matches!(bundle_of(&view), Some(BundleView::Draft { .. })));
    assert_eq!(bundle_rows(&view), [("jq".to_string(), true)]);
    let Some(BundleView::Draft { note, .. }) = bundle_of(&view) else { unreachable!() };
    assert_eq!(note.as_deref(), Some("Flatpak's apps are not in the bundle: Flatpak could not list the installed apps (exit code 1). error: boom"));
    assert!(page_text(|ui, pc| host.ui(ID, ui, pc)).contains("Flatpak's apps are not in the bundle"));

    // Every source failing (PackageKit is absent here): no bundle, each
    // failure named.
    act(&mut host, &commands, Command::CloseBundle);
    runner.prepare(When::Arg("--app".into()), 1, "error: boom\n");
    runner.prepare(When::Arg("list".into()), 1, "error: snapd broke\n");
    act(&mut host, &commands, Command::CreateBundle);
    until("failed", || matches!(bundle_of(&view), Some(BundleView::Failed(_))));
    let Some(BundleView::Failed(why)) = bundle_of(&view) else { unreachable!() };
    assert_eq!(why, "Flatpak: Flatpak could not list the installed apps (exit code 1). error: boom\nSnap: Snap could not list the installed snaps (exit code 1). error: snapd broke");

    // Nothing installed anywhere, nothing failing: an empty draft, not a
    // failure with no reason.
    act(&mut host, &commands, Command::CloseBundle);
    runner.prepare(When::Arg("--app".into()), 0, "");
    runner.prepare(When::Arg("list".into()), 0, "");
    act(&mut host, &commands, Command::CreateBundle);
    until("the empty draft", || matches!(bundle_of(&view), Some(BundleView::Draft { .. }) | Some(BundleView::Failed(_))));
    assert!(matches!(bundle_of(&view), Some(BundleView::Draft { note: None, .. })), "{:?}", bundle_of(&view));
    assert!(bundle_rows(&view).is_empty());
    let _ = std::fs::remove_dir_all(&logs);
}

#[test]
fn a_bundle_is_made_from_the_installed_apps_with_a_manual_entry_and_saved() {
    let logs = scratch("bundlemake");
    let (mut host, runner, view, commands) = ready_host(&logs);
    runner.prepare_file(When::Arg("export".into()), "--output", 0, EXPORT_TWO);
    act(&mut host, &commands, Command::CreateBundle);
    until("the draft", || matches!(bundle_of(&view), Some(BundleView::Draft { .. })));
    assert_eq!(bundle_rows(&view), [("Git.Git".to_string(), true), ("9NBLGGH4VVNH".to_string(), true)]);
    act(&mut host, &commands, Command::TickBundleEntry(1, false));
    act(&mut host, &commands, Command::AddManualEntry { name: "Tool".into(), url: "https://example.com/tool".into() });
    act(&mut host, &commands, Command::AddManualEntry { name: "Bad".into(), url: "file:///C:/x.exe".into() });
    assert_eq!(bundle_rows(&view).len(), 3, "the bad link is not added");
    assert!(page_text(|ui, pc| host.ui(ID, ui, pc)).contains("not a web address"));
    std::fs::create_dir_all(&logs).unwrap();
    let path = logs.join("mine.upmbundle");
    act(&mut host, &commands, Command::SaveBundle(path.clone()));
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).expect("saved")).unwrap();
    assert_eq!(saved["schema_version"], json!(1));
    assert_eq!(saved["created"].as_str().map(str::len), Some("2026-11-18T09:30:00Z".len()));
    assert_eq!(saved["entries"], json!([{ "catalog": "winget", "id": "Git.Git" }, { "manual": true, "name": "Tool", "url": "https://example.com/tool" }]));
    assert!(page_text(|ui, pc| host.ui(ID, ui, pc)).contains("mine.upmbundle"), "the page says where it was saved");
    let _ = std::fs::remove_dir_all(&logs);
}

#[test]
fn an_opened_bundle_installs_its_ticked_entries_with_only_the_allowed_arguments() {
    let logs = scratch("bundleopen");
    let (mut host, runner, view, commands) = ready_host(&logs);
    std::fs::create_dir_all(&logs).unwrap();
    let path = logs.join("received.upmbundle");
    let file = json!({
        "schema_version": 1,
        "created": "2026-11-18T09:30:00Z",
        "entries": [
            { "catalog": "winget", "id": "Git.Git", "version": "2.47.0", "scope": "machine", "override": "/S", "args": ["--force"], "custom": "--location C:\\x" },
            { "catalog": "msstore", "id": "9NBLGGH4VVNH", "name": "Store app" },
            { "catalog": "winget", "id": "--override" },
            { "catalog": "scoop", "id": "git" },
            { "manual": true, "name": "Tool", "url": "https://example.com/tool" }
        ]
    });
    std::fs::write(&path, file.to_string()).unwrap();
    act(&mut host, &commands, Command::OpenBundle(path));
    let shown = ["Git.Git", "Store app", "git", "Tool"].map(String::from);
    assert_eq!(bundle_rows(&view), [(shown[0].clone(), true), (shown[1].clone(), true), (shown[2].clone(), false), (shown[3].clone(), true)]);
    let text = page_text(|ui, pc| host.ui(ID, ui, pc));
    for words in ["Entry 3 was skipped", "catalog not available", "https://example.com/tool", "2.47.0", "machine"] {
        assert!(text.contains(words), "the page shows {words:?}: {text}");
    }
    runner.prepare(When::Arg("Git.Git".into()), 0, "");
    runner.prepare(When::Arg("9NBLGGH4VVNH".into()), 0, "");
    act(&mut host, &commands, Command::InstallBundle);
    until("the series ends", || series_done(&view));
    let batch = batch_of(&view).unwrap();
    let log = |i: usize| batch.items[i].log.clone().unwrap().to_string_lossy().into_owned();
    let fixed = ["--silent", "--disable-interactivity", "--no-upgrade"];
    let agree = ["--accept-package-agreements", "--accept-source-agreements"];
    let mut git = strings(&["install", "--id", "Git.Git", "--exact", "--source", "winget"]);
    git.extend(strings(&fixed).into_iter().chain([String::from("--log"), log(0)]).chain(strings(&agree)).chain(strings(&["--version", "2.47.0", "--scope", "machine"])));
    let mut store = strings(&["install", "--id", "9NBLGGH4VVNH", "--exact", "--source", "msstore"]);
    store.extend(strings(&fixed).into_iter().chain([String::from("--log"), log(1)]).chain(strings(&agree)));
    assert_eq!(winget_runs(&runner, "install"), [git, store]);
    assert_eq!(statuses(&view), named(&[("Git.Git", Status::Ok), ("Store app", Status::Ok), ("Tool", Status::Manual("https://example.com/tool".into()))]));
    assert_eq!(batch.summary(WINDOWS), ["Installed: Git.Git and Store app.", "To install by hand: Tool (https://example.com/tool)."]);
    let _ = std::fs::remove_dir_all(&logs);
}

#[test]
fn a_package_to_install_by_hand_opens_its_site_from_the_series() {
    let logs = scratch("bundlemanual");
    let (mut host, runner, view, commands) = ready_host(&logs);
    std::fs::create_dir_all(&logs).unwrap();
    let path = logs.join("manual.upmbundle");
    let file = json!({ "schema_version": 1, "entries": [{ "manual": true, "name": "Tool", "url": "https://example.com/tool" }] });
    std::fs::write(&path, file.to_string()).unwrap();
    act(&mut host, &commands, Command::OpenBundle(path));
    act(&mut host, &commands, Command::InstallBundle);
    until("the series ends", || series_done(&view));
    let text = page_text(|ui, pc| host.ui(ID, ui, pc));
    assert!(text.contains("Open the site"), "the series row offers the site: {text}");
    act(&mut host, &commands, Command::OpenItemSite(0));
    assert_eq!(runner.launches().last(), Some(&Launch::Open("https://example.com/tool".into())));
    let _ =std::fs::remove_dir_all(&logs);
}

#[test]
fn closing_the_app_during_an_update_series_speaks_of_updates() {
    let logs = scratch("close-updates");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    runner.hold();
    act(&mut host, &commands, Command::UpdateAll(vec![pkg("A"), pkg("B")]));
    until("updating A", || winget_runs(&runner, "upgrade").len() == 1 && batch_of(&view).is_some());
    assert_eq!(
        host.close_questions(),
        ["A series of updates is running (0 of 2 done). Closing lets the current package finish and starts no other; the rest can be continued at the next start."]
    );
    runner.release();
    act(&mut host, &commands, Command::StopAfterCurrent);
    until("the series ends", || series_done(&view));
    let _ = std::fs::remove_dir_all(&logs);
}

/// `winget source list` on a PC where the Microsoft Store catalog was
/// removed.
const SOURCES_WITHOUT_STORE: &str = "Name   Argument                               Explicit\n\
-----------------------------------------------------------------\n\
winget https://cdn.winget.microsoft.com/cache false\n";

#[test]
fn bundle_entries_of_a_catalog_not_active_on_this_pc_are_flagged_and_not_installed() {
    let logs = scratch("bundlesources");
    let (mut host, runner, view, commands) = host_with_logs(&logs);
    runner.prepare(When::Arg("--version".into()), 0, "v1.9.25200");
    runner.prepare(When::Arg("list".into()), 0, SOURCES_WITHOUT_STORE);
    open_page(&mut host);
    until("ready", || matches!(check_of(&view), Check::Known(Readiness::Ready(_))));
    open_page(&mut host);
    until("the catalog update ends", || !matches!(lock_state(&view).catalogs, Catalogs::NotUpdated | Catalogs::Updating));
    assert!(winget_runs(&runner, "source").iter().any(|a| a[1] == "list"), "the catalogs registered on this PC are asked");

    std::fs::create_dir_all(&logs).unwrap();
    let path = logs.join("store.upmbundle");
    let entries = json!([{ "catalog": "winget", "id": "Vendor.A" }, { "catalog": "msstore", "id": "9NBLGGH4VVNH", "name": "Store app" }]);
    std::fs::write(&path, json!({ "schema_version": 1, "created": "2026-11-18T09:30:00Z", "entries": entries }).to_string()).unwrap();
    act(&mut host, &commands, Command::OpenBundle(path));
    assert_eq!(bundle_rows(&view), [("Vendor.A".to_string(), true), ("Store app".to_string(), false)]);
    assert!(page_text(|ui, pc| host.ui(ID, ui, pc)).contains("catalog not available"));
    act(&mut host, &commands, Command::TickBundleEntry(1, true));
    assert_eq!(bundle_rows(&view)[1], ("Store app".to_string(), false), "it cannot be ticked");
    exits(&runner, "A", 0);
    act(&mut host, &commands, Command::InstallBundle);
    until("the series ends", || series_done(&view));
    assert_eq!(installed_ids(&runner), ["Vendor.A"]);
    let _ = std::fs::remove_dir_all(&logs);
}

/// A bundle written on Windows and macOS, opened on Linux: each entry
/// is matched to its Flatpak equivalent or said to have none, and the
/// reinstall queues only the matched apps, with their Flatpak ids.
#[test]
fn on_linux_a_bundle_from_another_system_installs_only_its_matched_apps_through_flatpak() {
    let logs = scratch("bundle-linux");
    let (mut host, runner, view, commands) = host_with_logs_for(&logs, System::Linux, Availability::everything());
    runner.prepare(When::Arg("--version".into()), 0, "Flatpak 1.14.4\n");
    open_page(&mut host);
    until("ready", || matches!(check_of(&view), Check::Known(Readiness::FlatpakReady(_))));
    std::fs::create_dir_all(&logs).unwrap();
    let path = logs.join("from-windows.upmbundle");
    let entries = json!([
        { "catalog": "winget", "id": "Mozilla.Firefox", "version": "134.0", "scope": "machine" },
        { "catalog": "winget", "id": "Vendor.Unknown", "name": "Unknown app" },
        { "catalog": "cask", "id": "vlc" },
        { "manual": true, "name": "Tool", "url": "https://example.com/tool" }
    ]);
    std::fs::write(&path, json!({ "schema_version": 1, "created": "2026-11-18T09:30:00Z", "entries": entries }).to_string()).unwrap();
    act(&mut host, &commands, Command::OpenBundle(path));
    let rows = ["Mozilla.Firefox", "Unknown app", "vlc", "Tool"].map(String::from);
    assert_eq!(bundle_rows(&view), [(rows[0].clone(), true), (rows[1].clone(), false), (rows[2].clone(), true), (rows[3].clone(), true)]);
    let text = page_text(|ui, pc| host.ui(ID, ui, pc));
    for words in ["no equivalent on this system", "installs as flatpak org.mozilla.firefox", "installs as flatpak org.videolan.VLC"] {
        assert!(text.contains(words), "the page shows {words:?}: {text}");
    }
    act(&mut host, &commands, Command::TickBundleEntry(1, true));
    assert_eq!(bundle_rows(&view)[1], (rows[1].clone(), false), "an entry without equivalent cannot be ticked");
    act(&mut host, &commands, Command::InstallBundle);
    until("the series starts", || batch_of(&view).is_some());
    let queued: Vec<(String, String)> = batch_of(&view).unwrap().items.iter().map(|i| (i.package.catalog.clone(), i.package.id.clone())).collect();
    let pair = |c: &str, i: &str| (c.to_string(), i.to_string());
    assert_eq!(queued, [pair("flatpak", "org.mozilla.firefox"), pair("flatpak", "org.videolan.VLC"), pair("", "")]);
    let firefox = batch_of(&view).unwrap().items.iter().find(|i| i.package.id == "org.mozilla.firefox").map(|i| i.pin.clone());
    assert_eq!(firefox, Some(catalog::Pin::default()), "another system's version and scope do not carry over");
    until("the series ends", || series_done(&view));
    let _ = std::fs::remove_dir_all(&logs);
}

#[test]
fn a_bundle_installs_its_machine_wide_entries_first() {
    let logs = scratch("bundleadmin");
    let (mut host, runner, view, commands) = ready_host(&logs);
    std::fs::create_dir_all(&logs).unwrap();
    let path = logs.join("order.upmbundle");
    let entries = json!([
        { "catalog": "winget", "id": "Vendor.A" },
        { "catalog": "winget", "id": "Vendor.B", "scope": "user" },
        { "catalog": "winget", "id": "Vendor.C", "scope": "machine" },
        { "catalog": "winget", "id": "Vendor.D" },
        { "catalog": "winget", "id": "Vendor.E", "scope": "machine" }
    ]);
    std::fs::write(&path, json!({ "schema_version": 1, "created": "2026-11-18T09:30:00Z", "entries": entries }).to_string()).unwrap();
    act(&mut host, &commands, Command::OpenBundle(path));
    for name in ["A", "B", "C", "D", "E"] {
        exits(&runner, name, 0);
    }
    act(&mut host, &commands, Command::InstallBundle);
    until("the series ends", || series_done(&view));
    assert_eq!(installed_ids(&runner), ["Vendor.C", "Vendor.E", "Vendor.A", "Vendor.B", "Vendor.D"], "scope machine needs administrator rights: first, so every UAC prompt comes at the start");
    let _ = std::fs::remove_dir_all(&logs);
}

#[test]
fn a_file_that_is_not_a_bundle_says_so_and_installs_nothing() {
    let logs = scratch("bundlebad");
    let (mut host, runner, view, commands) = ready_host(&logs);
    std::fs::create_dir_all(&logs).unwrap();
    let path = logs.join("notes.json");
    std::fs::write(&path, "{ \"hello\": 1 }").unwrap();
    act(&mut host, &commands, Command::OpenBundle(path));
    assert!(matches!(bundle_of(&view), Some(BundleView::Failed(ref why)) if why.starts_with("This file is not a bundle")), "{:?}", bundle_of(&view));
    act(&mut host, &commands, Command::InstallBundle);
    std::thread::sleep(Duration::from_millis(30));
    assert!(winget_runs(&runner, "install").is_empty());
    assert_eq!(batch_of(&view), None);
    let _ = std::fs::remove_dir_all(&logs);
}

#[test]
fn a_bundle_series_is_journalled_and_its_resume_installs_with_the_same_pin() {
    let logs = scratch("bundleresume");
    let (mut host, runner, view, commands) = ready_host(&logs);
    std::fs::create_dir_all(&logs).unwrap();
    let path = logs.join("pinned.upmbundle");
    let file = json!({
        "schema_version": 1,
        "created": "2026-11-18T09:30:00Z",
        "entries": [
            { "catalog": "winget", "id": "Vendor.A", "scope": "machine" },
            { "catalog": "winget", "id": "Vendor.G", "version": "2.47.0", "scope": "user" },
            { "manual": true, "name": "Tool", "url": "https://example.com/tool" }
        ]
    });
    std::fs::write(&path, file.to_string()).unwrap();
    act(&mut host, &commands, Command::OpenBundle(path));
    runner.hold();
    act(&mut host, &commands, Command::InstallBundle);
    until("installing A", || installed_ids(&runner).len() == 1);
    act(&mut host, &commands, Command::StopAfterCurrent);
    exits(&runner, "A", 0);
    runner.release();
    until("the series ends", || series_done(&view));
    assert_eq!(journal_statuses(&logs), pairs(&[("Vendor.A", "ok"), ("Vendor.G", "not_started"), ("", "manual")]));
    let j = journal(&logs);
    assert_eq!(j["finished"], json!(false), "cut short: offered at the next start");
    assert_eq!((j["entries"][1]["pin_version"].clone(), j["entries"][1]["scope"].clone()), (json!("2.47.0"), json!("user")));
    assert_eq!((j["entries"][2]["name"].clone(), j["entries"][2]["why"].clone()), (json!("Tool"), json!("https://example.com/tool")));
    let (mut again, runner, view, commands) = host_with_logs(&logs);
    assert!(page_text(|ui, pc| again.ui(ID, ui, pc)).contains("The last run was interrupted: 1 of 2 done."), "the manual entry is not counted");
    exits(&runner, "G", 0);
    act(&mut again, &commands, Command::ContinueInterrupted);
    until("the resumed series ends", || series_done(&view));
    let runs = winget_runs(&runner, "install");
    assert_eq!(runs.len(), 1, "only the missing package, never the manual entry: {runs:?}");
    assert_eq!(runs[0][2], "Vendor.G");
    assert!(runs[0].ends_with(&strings(&["--version", "2.47.0", "--scope", "user"])), "the same pin: {:?}", runs[0]);
    assert_eq!(batch_of(&view).unwrap().items[0].pin, Pin { version: Some("2.47.0".into()), scope: Some(catalog::Scope::User) });
    assert_eq!(journal_statuses(&logs), pairs(&[("Vendor.G", "ok")]));
    assert_eq!(journal(&logs)["entries"][0]["pin_version"], json!("2.47.0"), "the resumed journal keeps the pin");
    let _ = std::fs::remove_dir_all(&logs);
}

/// The winget install runs of the series: each one's id and what follows
/// its agreement flags (the pin, if any).
fn pins_of_installs(runner: &RecordingRunner) -> Vec<(String, Vec<String>)> {
    winget_runs(runner, "install")
        .into_iter()
        .map(|args| {
            let after = args.iter().position(|a| a == "--accept-source-agreements").map_or(args.len(), |p| p + 1);
            (args[2].clone(), args[after..].to_vec())
        })
        .collect()
}

#[test]
fn a_winget_export_opens_as_a_bundle_and_installs_with_version_and_scope_only_when_given_and_valid() {
    let logs = scratch("wingetimport");
    let (mut host, runner, view, commands) = ready_host(&logs);
    std::fs::create_dir_all(&logs).unwrap();
    let path = logs.join("exported.json");
    let file = json!({
        "$schema": "https://aka.ms/winget-packages.schema.2.0.json",
        "CreationDate": "2026-11-18T10:00:00.000-00:00",
        "Sources": [
            { "Packages": [
                { "PackageIdentifier": "Git.Git", "Version": "2.47.0", "Scope": "machine", "InitialOverrideArguments": "/S /D=C:\\x" },
                { "PackageIdentifier": "Vendor.Bad", "Version": "1.0 --override /S" },
                { "PackageIdentifier": "Vendor.Odd", "Scope": "everyone" }
              ],
              "SourceDetails": { "Argument": "https://cdn.winget.microsoft.com/cache", "Identifier": "Microsoft.Winget.Source_8wekyb3d8bbwe", "Name": "winget", "Type": "Microsoft.PreIndexed.Package" } },
            { "Packages": [ { "PackageIdentifier": "9NBLGGH4VVNH" } ],
              "SourceDetails": { "Argument": "https://storeedgefd.dsx.mp.microsoft.com/v9.0", "Identifier": "StoreEdgeFD", "Name": "msstore", "Type": "Microsoft.Rest" } }
        ]
    });
    std::fs::write(&path, file.to_string()).unwrap();
    act(&mut host, &commands, Command::OpenBundle(path));
    assert_eq!(bundle_rows(&view), [("Git.Git".to_string(), true), ("9NBLGGH4VVNH".to_string(), true)]);
    let text = page_text(|ui, pc| host.ui(ID, ui, pc));
    for words in ["Package 2 was skipped", "Package 3 was skipped", "2.47.0", "machine", "latest"] {
        assert!(text.contains(words), "the page shows {words:?} before starting: {text}");
    }
    runner.prepare(When::Arg("Git.Git".into()), 0, "");
    runner.prepare(When::Arg("9NBLGGH4VVNH".into()), 0, "");
    act(&mut host, &commands, Command::InstallBundle);
    until("the series ends", || series_done(&view));
    assert_eq!(pins_of_installs(&runner), [("Git.Git".to_string(), strings(&["--version", "2.47.0", "--scope", "machine"])), ("9NBLGGH4VVNH".to_string(), vec![])]);
    let _ = std::fs::remove_dir_all(&logs);
}

#[test]
fn version_and_scope_are_edited_per_entry_validated_and_passed_only_when_set() {
    let logs = scratch("bundlepin");
    let (mut host, runner, view, commands) = ready_host(&logs);
    std::fs::create_dir_all(&logs).unwrap();
    let path = logs.join("plain.upmbundle");
    let file = json!({ "schema_version": 1, "created": "", "entries": [
        { "catalog": "winget", "id": "Vendor.A" },
        { "catalog": "winget", "id": "Vendor.B", "version": "9.9", "scope": "machine" },
        { "catalog": "winget", "id": "Vendor.C" }
    ] });
    std::fs::write(&path, file.to_string()).unwrap();
    act(&mut host, &commands, Command::OpenBundle(path));
    act(&mut host, &commands, Command::SetBundleVersion(0, "1.2.3".into()));
    act(&mut host, &commands, Command::SetBundleScope(0, Some(catalog::Scope::User)));
    act(&mut host, &commands, Command::SetBundleVersion(1, String::new()));
    act(&mut host, &commands, Command::SetBundleScope(1, None));
    act(&mut host, &commands, Command::SetBundleVersion(2, "1.0 --override /S".into()));
    let text = page_text(|ui, pc| host.ui(ID, ui, pc));
    for words in ["1.2.3", "user", "not allowed"] {
        assert!(text.contains(words), "the page shows {words:?} before starting: {text}");
    }
    for i in ["Vendor.A", "Vendor.B", "Vendor.C"] {
        runner.prepare(When::Arg(i.into()), 0, "");
    }
    act(&mut host, &commands, Command::InstallBundle);
    until("the series ends", || series_done(&view));
    assert_eq!(
        pins_of_installs(&runner),
        [("Vendor.A".to_string(), strings(&["--version", "1.2.3", "--scope", "user"])), ("Vendor.B".to_string(), vec![]), ("Vendor.C".to_string(), vec![])],
        "a cleared pin and a refused version pass nothing"
    );
    let _ = std::fs::remove_dir_all(&logs);
}

#[test]
fn a_bundle_is_exported_for_winget_without_its_manual_entries() {
    let logs = scratch("wingetexport");
    let (mut host, runner, view, commands) = ready_host(&logs);
    runner.prepare_file(When::Arg("export".into()), "--output", 0, EXPORT_TWO);
    act(&mut host, &commands, Command::CreateBundle);
    until("the draft", || matches!(bundle_of(&view), Some(BundleView::Draft { .. })));
    act(&mut host, &commands, Command::AddManualEntry { name: "Tool".into(), url: "https://example.com/tool".into() });
    act(&mut host, &commands, Command::SetBundleScope(0, Some(catalog::Scope::Machine)));
    act(&mut host, &commands, Command::TickBundleEntry(1, false));
    std::fs::create_dir_all(&logs).unwrap();
    let path = logs.join("for-winget.json");
    act(&mut host, &commands, Command::ExportWinget(path.clone()));
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).expect("exported")).unwrap();
    assert_eq!(saved["Sources"].as_array().map(Vec::len), Some(1), "{saved}");
    assert_eq!(saved["Sources"][0]["SourceDetails"]["Name"], json!("winget"));
    assert_eq!(saved["Sources"][0]["Packages"], json!([{ "PackageIdentifier": "Git.Git", "Scope": "machine" }]), "only the ticked packages");
    let text = page_text(|ui, pc| host.ui(ID, ui, pc));
    assert!(text.contains("for-winget.json") && text.contains("1 manual entry was left out"), "{text}");
    let _ = std::fs::remove_dir_all(&logs);
}
