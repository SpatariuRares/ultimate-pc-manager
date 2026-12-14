//! Tests for `crate::addons::installed_apps`.

use super::apps::App;
use super::*;
use crate::addons::until;
use crate::platform::Launch;

#[test]
fn with_italian_active_its_system_words_in_settings_are_italian() {
    let (host, _) = crate::addons::AddonHost::for_tests(&serde_json::json!({ "installed-apps": { "enabled": false } }));
    let detail = |code: &str| {
        crate::i18n::apply_choice(code);
        let d = crate::addons::overview::Overview::of(&host, Some(ID)).detail.expect("listed in Settings › Add-ons");
        (d.description.to_string(), d.note.map(str::to_string), d.requirements.clone())
    };
    let (english, italian) = (detail("en"), detail("it"));
    crate::i18n::apply_choice("");
    assert!(!english.0.contains("installedApps."), "a key leaked: {}", english.0);
    assert_ne!(english.0, italian.0, "the description follows the language");
    assert_ne!(english.1, italian.1, "the note follows the language");
    assert!(italian.1.is_some_and(|n| !n.contains("installedApps.")), "the note is text");
    assert!(english.2.iter().chain(&italian.2).all(|r| !r.contains("installedApps.")), "{:?}", italian.2);
}

fn tool(key: &str) -> App {
    App { key: key.into(), name: key.into(), uninstall: format!("{key}.exe /S"), ..Default::default() }
}

fn at(key: &str, location: &str) -> App {
    App { location: location.into(), ..tool(key) }
}

#[test]
fn it_reloads_its_list_when_another_addon_changed_the_installed_packages() {
    let (ctx, _) = AddonContext::recording();
    let mut addon = InstalledApps::default();
    addon.start(&ctx);
    let listed = std::sync::Arc::new(std::sync::Mutex::new(vec![tool("old")]));
    let source = listed.clone();
    let hub = addon.page().unwrap().apps.clone().with_registry(move || source.lock().unwrap().clone());
    addon.page().unwrap().apps = hub.clone();
    addon.refresh();
    until("the list is read", || !hub.lock().listing && hub.lock().apps.len() == 1);

    *listed.lock().unwrap() = vec![tool("old"), tool("new")];
    addon.packages_changed("installed-apps");
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(hub.lock().apps.len(), 1, "its own jobs re-read the list themselves");
    addon.packages_changed("drivers");
    until("the list is read again", || hub.lock().apps.len() == 2);
}

#[test]
fn an_unavailable_listing_reports_it_and_reads_nothing() {
    use crate::availability::{Availability, SystemFacility};
    let (ctx, _) = AddonContext::recording();
    let ctx = ctx.on(Availability::everything_without(&[SystemFacility::UninstallRegistry]));
    let mut addon = InstalledApps::default();
    addon.start(&ctx);
    let hub = addon.page().unwrap().apps.clone().with_registry(|| vec![tool("a")]);
    addon.page().unwrap().apps = hub.clone();
    addon.refresh();
    until("the listing ends", || !hub.lock().listing);
    let st = hub.lock();
    assert_eq!(st.message, Some(("Not available on this system.".to_string(), true)), "shown as unavailable");
    assert!(st.apps.is_empty(), "the registry is not read");
}

#[test]
fn on_this_system_the_listing_says_not_available_exactly_where_the_list_is_not_declared() {
    use crate::availability::{Availability, SystemFacility};
    let (ctx, _) = AddonContext::recording();
    let mut addon = InstalledApps::default();
    addon.start(&ctx.on(Availability::this_system()));
    let hub = addon.page().unwrap().apps.clone().with_registry(|| vec![tool("a")]);
    addon.page().unwrap().apps = hub.clone();
    addon.refresh();
    until("the listing ends", || !hub.lock().listing);
    let declared = apps::FACILITIES.contains(&SystemFacility::UninstallRegistry);
    let said_unavailable = hub.lock().message.as_ref().is_some_and(|(m, _)| m == "Not available on this system.");
    assert_eq!(said_unavailable, !declared);
}

#[test]
fn a_list_never_read_is_not_read_when_packages_change() {
    let (ctx, runner) = AddonContext::recording();
    let mut addon = InstalledApps::default();
    addon.start(&ctx);
    addon.packages_changed("drivers");
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(runner.launches().is_empty(), "the list is read when the page opens");
    assert!(!addon.page().unwrap().apps.lock().listing);
}

/// The requirements and note the running system shows before the
/// add-on is turned on.
fn shown_requirements() -> (Vec<String>, Option<String>) {
    let (host, _) = crate::addons::AddonHost::for_tests(&serde_json::json!({ "installed-apps": { "enabled": false } }));
    let d = crate::addons::overview::Overview::of(&host, Some("installed-apps")).detail.unwrap();
    (d.requirements.iter().map(|r| r.to_string()).collect(), d.note.map(|n| n.to_string()))
}

#[cfg(windows)]
#[test]
fn its_requirements_name_winget_powershell_and_admin_only_through_uac() {
    let (requirements, note) = shown_requirements();
    assert_eq!(
        requirements,
        ["Asks for administrator rights for some actions", "Uses the internet", "Runs winget (App Installer)", "Runs PowerShell"],
        "shown before turning it on"
    );
    let note = note.expect("a note under the requirements");
    for words in ["winget", "Store apps", "UAC", "not start this app as administrator"] {
        assert!(note.contains(words), "the note says {words:?}: {note}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn on_macos_its_requirements_name_homebrew_spotlight_and_the_finder() {
    let (requirements, note) = shown_requirements();
    assert_eq!(requirements, ["Runs Homebrew (for casks)", "Runs Spotlight (mdls)", "Runs Finder"], "no internet; the Finder asks for a password itself");
    let note = note.expect("a note under the requirements");
    for words in ["/Applications", "Homebrew", "Spotlight", "Trash"] {
        assert!(note.contains(words), "the note says {words:?}: {note}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn on_linux_its_requirements_name_its_sources_pkexec_and_checkupdates() {
    let (requirements, note) = shown_requirements();
    assert_eq!(
        requirements,
        [
            "Asks for administrator rights for some actions",
            "Uses the internet",
            "Runs pacman",
            "Runs apt (dpkg systems)",
            "Runs flatpak",
            "Runs snap",
            "Runs rpm, dnf, yum or zypper",
            "Runs pkexec (polkit)",
            "Runs checkupdates (pacman-contrib, for updates)",
            "Runs gio (to move hand-installed desktop entries to the trash)"
        ]
    );
    let note = note.expect("a note under the requirements");
    for words in ["pacman", "dpkg", "apt", "Flatpak", "snap", "rpm", "dnf", "zypper", "pkexec", "checkupdates", "not start this app as root", "AppImage", "trash"] {
        assert!(note.contains(words), "the note says {words:?}: {note}");
    }
    assert!(!note.contains("winget") && !note.contains("PowerShell"), "{note}");
}

#[cfg(target_os = "linux")]
#[test]
fn the_desktop_apps_or_all_packages_choice_is_saved_and_restored() {
    let (ctx, _) = AddonContext::recording();
    let mut addon = InstalledApps::default();
    addon.load_settings(&serde_json::Value::Null);
    addon.start(&ctx);
    assert!(!addon.page().unwrap().all_packages, "desktop apps by default");
    assert_eq!(addon.settings(), serde_json::Value::Null, "the default is not saved");
    addon.page().unwrap().all_packages = true;
    addon.stop();
    let saved = addon.settings();
    assert_eq!(saved, serde_json::json!({ "allPackages": true }));
    addon.start(&ctx);
    assert!(addon.page().unwrap().all_packages, "back once on again");

    let mut next_run = InstalledApps::default();
    next_run.load_settings(&saved);
    next_run.start(&ctx);
    assert!(next_run.page().unwrap().all_packages, "read from the saved settings");
}

#[test]
fn the_group_and_sort_chosen_come_back_after_turning_it_off_and_on() {
    use page::{ListGroup, Sort, SortOrder};
    let (ctx, _) = AddonContext::recording();
    let mut addon = InstalledApps::default();
    addon.load_settings(&serde_json::Value::Null);
    addon.start(&ctx);
    assert_eq!(addon.settings(), serde_json::Value::Null, "nothing chosen, nothing saved");
    let ui = &mut addon.page().unwrap().apps_ui;
    ui.list_group = Some(ListGroup::Store);
    ui.click_heading(Sort::Size);
    addon.stop();
    let saved = addon.settings();
    assert_eq!(saved, serde_json::json!({ "group": "store", "sort": "size" }), "saved under its id while off; biggest first is Size's own direction");
    addon.start(&ctx);
    let ui = &addon.page().unwrap().apps_ui;
    assert_eq!((ui.list_group, ui.sort), (Some(ListGroup::Store), SortOrder { column: Sort::Size, desc: true }), "back once on again");

    let mut next_run = InstalledApps::default();
    next_run.load_settings(&serde_json::json!({ "group": "updates", "sort": "last-used", "fromANewerVersion": 1 }));
    next_run.start(&ctx);
    let ui = &next_run.page().unwrap().apps_ui;
    assert_eq!((ui.list_group, ui.sort), (Some(ListGroup::Updates), SortOrder { column: Sort::LastUsed, desc: true }), "read from the saved settings");
    assert_eq!(next_run.settings()["fromANewerVersion"], 1, "fields it does not know are kept");
}

#[test]
fn the_sort_direction_comes_back_after_turning_it_off_and_on() {
    use page::{Sort, SortOrder};
    let (ctx, _) = AddonContext::recording();
    let mut addon = InstalledApps::default();
    addon.start(&ctx);
    let ui = &mut addon.page().unwrap().apps_ui;
    ui.click_heading(Sort::Size);
    ui.click_heading(Sort::Size);
    addon.stop();
    assert_eq!(addon.settings(), serde_json::json!({ "sort": "size", "sortDesc": false }), "smallest first is saved");
    addon.start(&ctx);
    assert_eq!(addon.page().unwrap().apps_ui.sort, SortOrder { column: Sort::Size, desc: false }, "and comes back");

    addon.page().unwrap().apps_ui.click_heading(Sort::Name);
    addon.page().unwrap().apps_ui.click_heading(Sort::Name);
    assert_eq!(addon.settings(), serde_json::json!({ "sortDesc": true }), "names Z to A");
    addon.stop();
    addon.start(&ctx);
    assert_eq!(addon.page().unwrap().apps_ui.sort, SortOrder { column: Sort::Name, desc: true });

    // Settings saved before the direction was: each column's own direction.
    for (saved, column, desc) in [("size", Sort::Size, true), ("last-used", Sort::LastUsed, true), ("version", Sort::Version, false), ("name", Sort::Name, false)] {
        let mut old = InstalledApps::default();
        old.load_settings(&serde_json::json!({ "sort": saved }));
        old.start(&ctx);
        assert_eq!(old.page().unwrap().apps_ui.sort, SortOrder { column, desc }, "{saved}");
    }
}

// Windows only: the list is read through the registry and PowerShell.
#[cfg(windows)]
#[test]
fn checking_for_updates_when_the_page_opens_is_off_by_default() {
    let asks_winget = |runner: &crate::platform::RecordingRunner| runner.launches().iter().any(|l| matches!(l, Launch::Run { program, .. } if program == "winget"));
    for (settings, checks) in [(serde_json::Value::Null, false), (serde_json::json!({ "checkOnOpen": true }), true)] {
        let (ctx, runner) = AddonContext::recording();
        let mut addon = InstalledApps::default();
        addon.load_settings(&settings);
        addon.start(&ctx);
        assert!(runner.launches().is_empty(), "turning on launches nothing");
        addon.page().unwrap().opened();
        until("the list is read", || runner.launches().iter().any(|l| matches!(l, Launch::Run { program, .. } if program == "powershell.exe")));
        if checks {
            until("winget is asked", || asks_winget(&runner));
        } else {
            std::thread::sleep(std::time::Duration::from_millis(100));
            assert!(!asks_winget(&runner), "no check unless asked for");
        }
        addon.stop();
        assert_eq!(addon.settings(), settings, "saved only when turned on");
    }
}

#[test]
fn the_summary_tile_shows_only_after_a_check_by_hand_and_only_when_turned_on() {
    let newer = |key: &str| App { available: "2.0".into(), version: "1.0".into(), winget_id: format!("Vendor.{key}"), ..tool(key) };
    let (ctx, runner) = AddonContext::recording();
    let mut addon = InstalledApps::default();
    assert_eq!(addon.summary_lines(), None, "off: no tile");
    addon.load_settings(&serde_json::json!({ "summaryTile": true }));
    addon.start(&ctx);
    assert_eq!(addon.summary_lines(), None, "no check yet, and none is started for the tile");
    assert!(runner.launches().is_empty());

    let hub = addon.page().unwrap().apps.clone();
    let mut st = hub.lock();
    st.apps = vec![newer("a"), newer("b"), tool("c")];
    st.winget = Some(Vec::new());
    st.checked_at = "14:03".into();
    drop(st);
    assert_eq!(addon.summary_lines(), None, "a check made when the page opened does not count");
    hub.lock().checked_by_hand = true;
    assert_eq!(addon.summary_lines(), Some(vec!["2 apps have a newer version".to_string(), "Last checked at 14:03".to_string()]));
    hub.lock().apps.truncate(1);
    assert_eq!(addon.summary_lines().unwrap()[0], "1 app has a newer version");

    addon.load_settings(&serde_json::Value::Null);
    assert_eq!(addon.summary_lines(), None, "the tile is off by default");
}

/// A folder measure that counts its calls and holds each one until
/// the gate opens; every folder weighs 42 bytes. The registry lists
/// the apps given.
#[derive(Clone, Default)]
struct SlowMeasure {
    calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    gate: std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
}

impl SlowMeasure {
    fn hub(&self, ctx: &AddonContext, apps: Vec<App>) -> Hub {
        let me = self.clone();
        Hub::new(ctx.clone()).with_registry(move || apps.clone()).with_measure(move |_, _| {
            me.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let (open, cv) = &*me.gate;
            let mut open = open.lock().unwrap();
            while !*open {
                open = cv.wait(open).unwrap();
            }
            42
        })
    }
    fn calls(&self) -> usize {
        self.calls.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn open(&self) {
        *self.gate.0.lock().unwrap() = true;
        self.gate.1.notify_all();
    }
}

/// Two app folders that exist (an app's folder counts only then).
fn two_app_folders(tag: &str) -> (std::path::PathBuf, Vec<App>) {
    let root = std::env::temp_dir().join(format!("upm-measure-{tag}-{}", std::process::id()));
    let apps = ["One", "Two"]
        .iter()
        .map(|sub| {
            std::fs::create_dir_all(root.join(sub)).unwrap();
            at(&sub.to_lowercase(), &root.join(sub).display().to_string())
        })
        .collect();
    (root, apps)
}

// Windows only: an app folder is a registry location on a drive.
#[cfg(windows)]
#[test]
fn turning_off_stops_a_slow_folder_measure_and_drops_its_results() {
    let (root, apps) = two_app_folders("stop");
    let (ctx, runner) = AddonContext::recording();
    let mut addon = InstalledApps::default();
    addon.start(&ctx);
    let fake = SlowMeasure::default();
    let hub = fake.hub(&ctx, apps);
    addon.page().unwrap().apps = hub.clone();
    addon.refresh();
    until("the first folder is being measured", || fake.calls() == 1);
    assert!(hub.lock().measuring.is_some());
    assert_eq!(hub.lock().apps.len(), 2, "the refresh listed both apps");
    let launched = runner.launches();

    addon.stop();
    assert!(addon.page().is_none());
    assert!(hub.lock().measuring.is_none() && hub.lock().apps.is_empty(), "dropped at once");
    fake.open();
    std::thread::sleep(std::time::Duration::from_millis(100));
    let _ = std::fs::remove_dir_all(root);
    assert_eq!(fake.calls(), 1, "the next folder is not measured");
    let st = hub.lock();
    assert!(st.apps.is_empty() && st.measuring.is_none(), "the late size is dropped");
    assert_eq!(runner.launches(), launched, "nothing is launched once off");
}

#[test]
fn turned_off_it_asks_for_no_program_nor_measure() {
    let (mut host, runner) = crate::addons::AddonHost::for_tests(&serde_json::json!({ "installed-apps": { "enabled": false, "settings": { "checkOnOpen": true, "summaryTile": true } } }));
    assert!(!host.refresh("installed-apps"), "no page to refresh");
    assert!(runner.launches().is_empty(), "off from the start: nothing is launched");

    let (root, apps) = two_app_folders("off");
    let (ctx, runner) = AddonContext::recording();
    let mut addon = InstalledApps::default();
    addon.start(&ctx);
    let fake = SlowMeasure::default();
    fake.open();
    let hub = fake.hub(&ctx, apps);
    addon.page().unwrap().apps = hub.clone();
    addon.stop();
    hub.refresh();
    hub.check_updates();
    std::thread::sleep(std::time::Duration::from_millis(100));
    let _ = std::fs::remove_dir_all(root);
    assert_eq!(runner.launches(), Vec::<Launch>::new(), "no winget, no PowerShell");
    assert_eq!(fake.calls(), 0, "no folder is measured");
    assert!(addon.summary_lines().is_none());
}

// Windows only: an app folder is a registry location on a drive.
#[cfg(windows)]
#[test]
fn a_file_in_an_apps_folder_is_owned_by_that_app_and_revealed_on_its_row() {
    // An app's folder counts only when it exists.
    let games = std::env::temp_dir().join(format!("upm-owner-{}", std::process::id())).join("Games");
    for sub in ["Tool", "Toolbox"] {
        std::fs::create_dir_all(games.join(sub)).unwrap();
    }
    let text = |p: &std::path::Path| p.display().to_string();
    let (ctx, _) = AddonContext::recording();
    let mut addon = InstalledApps::default();
    let file = games.join("Tool").join("Data").join("big.pak");
    assert_eq!(addon.owner_of(&file), None, "off: no page, no owner");
    addon.start(&ctx);
    let hub = addon.page().unwrap().apps.clone();
    let tool_dir = format!("{}\\", text(&games.join("Tool")).to_uppercase());
    hub.lock().apps = vec![at("games", &text(&games)), at("tool", &tool_dir), at("toolbox", &text(&games.join("Toolbox")))];
    assert_eq!(addon.owner_of(&file), Some("tool".into()), "the deepest folder, case and trailing \\ aside");
    assert_eq!(addon.owner_of(&games.join("Tools.txt")), Some("games".into()), "a name sharing a prefix is not inside");
    assert_eq!(addon.owner_of(std::path::Path::new(r"Q:\other.bin")), None);

    let page = addon.page().unwrap();
    page.apps_ui.search = "zzz".into();
    addon.reveal(&file);
    let _ = std::fs::remove_dir_all(games.parent().unwrap());
    let page = addon.page().unwrap();
    assert_eq!(page.apps_ui.selected.as_deref(), Some("tool"));
    assert!(page.apps_ui.search.is_empty(), "the search would hide its row");
}

#[test]
fn turning_off_during_an_uninstall_keeps_its_page_to_follow_it_and_shows_nothing_of_it_later() {
    let (ctx, runner) = AddonContext::recording();
    let mut addon = InstalledApps::default();
    addon.start(&ctx);
    let hub = addon.page().unwrap().apps.clone();
    hub.lock().apps = vec![tool("first"), tool("second")];
    runner.hold();
    hub.uninstall(vec!["first".into(), "second".into()]);
    runner.wait_for(1);
    assert!(addon.uninterruptible(), "an uninstaller is running");

    addon.stop();
    assert!(addon.uninterruptible(), "turning off does not cut the uninstall short");
    let page = addon.page().expect("the page stays to follow the uninstall");
    assert!(page.apps.lock().busy.as_deref().is_some_and(|b| b.contains("first")), "it shows the running uninstall");
    assert_eq!(page.apps.lock().apps.len(), 2, "and the list it was started from");
    runner.release();
    until("the uninstall ends", || !addon.uninterruptible());
    assert_eq!(runner.launches(), vec![Launch::StartAndWait { program: "first.exe".into(), args: vec!["/S".into()] }], "no further app is uninstalled, the list is not read again");
    let st = addon.page().unwrap().apps.lock();
    assert!(st.busy.is_none() && st.message.is_some(), "the page shows how the uninstall ended");
    drop(st);

    addon.start(&ctx);
    let st = addon.page().unwrap().apps.lock();
    assert!(st.apps.is_empty() && st.message.is_none() && st.busy.is_none(), "nothing of the old uninstall is shown");
}

// Windows only: updates are winget's.
#[cfg(windows)]
#[test]
fn an_update_that_fails_in_the_middle_of_a_series_does_not_stop_the_apps_after_it() {
    let (ctx, runner) = AddonContext::recording();
    let mut addon = InstalledApps::default();
    addon.start(&ctx);
    let hub = addon.page().unwrap().apps.clone();
    let newer = |key: &str| App { winget_id: format!("Vendor.{key}"), available: "2.0".into(), ..tool(key) };
    hub.lock().apps = vec![newer("first"), newer("second"), newer("third")];
    let when = |key: &str| crate::platform::When::Arg(format!("Vendor.{key}"));
    runner.prepare(when("first"), 0, "Successfully installed");
    runner.prepare(when("second"), 1603, "Installer failed");
    runner.prepare(when("third"), 0, "Successfully installed");

    hub.update(vec!["first".into(), "second".into(), "third".into()]);
    until("the updates end", || hub.lock().message.is_some());

    let upgraded: Vec<String> = runner
        .launches()
        .into_iter()
        .filter_map(|l| match l {
            Launch::Run { program, args, .. } if program == "winget" && args[0] == "upgrade" => Some(args[2].clone()),
            _ => None,
        })
        .collect();
    assert_eq!(upgraded, ["Vendor.first", "Vendor.second", "Vendor.third"], "every app is updated, in order");
    let (text, error) = hub.lock().message.clone().unwrap();
    assert!(error, "a failure is an error: {text}");
    assert!(text.contains("first") && text.contains("third") && text.contains("Not updated: second ("), "{text}");
}

#[test]
fn opening_an_app_folder_goes_through_the_context() {
    let (ctx, runner) = AddonContext::recording();
    let mut addon = InstalledApps::default();
    addon.start(&ctx);
    let page = addon.page().unwrap();
    page.open_folder(r"C:\Program Files\Tool");
    assert_eq!(runner.launches(), vec![Launch::Open(r"C:\Program Files\Tool".into())]);
    assert_eq!(page.said.len(), 1, "the failure is told in the status bar");
}

// Windows only: updates are winget's.
#[cfg(windows)]
#[test]
fn turning_off_stops_asking_winget_at_once() {
    let (ctx, runner) = AddonContext::recording();
    let mut addon = InstalledApps::default();
    addon.start(&ctx);
    runner.hold();
    addon.page().unwrap().apps.check_updates();
    runner.wait_for(1);
    assert!(!addon.uninterruptible(), "asking winget can be stopped");

    let old = addon.page().unwrap().apps.clone();
    addon.stop();
    assert!(addon.page().is_none(), "with nothing to wait for, the page goes at once");
    runner.release();
    until("the old check ends", || old.lock().busy.is_none());
    addon.start(&ctx);
    let st = addon.page().unwrap().apps.lock();
    assert!(st.message.is_none() && st.winget.is_none(), "the late winget answer is dropped");
}

// Windows only: Store apps are listed through PowerShell.
#[cfg(windows)]
#[test]
fn turning_off_stops_reading_the_list_at_once() {
    let (ctx, runner) = AddonContext::recording();
    let mut addon = InstalledApps::default();
    addon.start(&ctx);
    runner.hold();
    addon.refresh();
    runner.wait_for(1); // Store apps are asked from PowerShell
    assert!(!addon.uninterruptible());
    let old = addon.page().unwrap().apps.clone();
    addon.stop();
    assert!(old.lock().apps.is_empty(), "the partial list is dropped at once");
    runner.release();
    until("the old listing ends", || !old.lock().listing);
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(old.lock().apps.is_empty(), "the old listing publishes nothing");
    addon.start(&ctx);
    assert!(addon.page().unwrap().apps.lock().apps.is_empty());
}
