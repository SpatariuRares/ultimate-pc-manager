//! The page on Linux, whose rows come from its sources (spec #271).

use super::*;
use crate::platform::uninstaller::Installation;

fn package(package: &str, name: &str, desktop_app: bool) -> App {
    App { key: format!("pacman\\{package}"), name: name.into(), package: package.into(), version: "1.0-1".into(), source: Source::Pacman, desktop_app, ..Default::default() }
}

/// The words of one frame of the page over `apps`, after `set` (the
/// hub's state and the page's choices).
fn words_of_page(apps: Vec<App>, set: impl FnOnce(&mut AppsPage)) -> Vec<String> {
    let (ctx, _) = AddonContext::recording();
    let ctx = ctx.on(crate::availability::Availability::this_system());
    let hub = Hub::new(ctx.clone());
    hub.lock().apps = apps;
    hub.lock().listed_at = "now".into();
    let mut page = AppsPage::new(hub, ctx);
    page.apps_ui.started = true;
    set(&mut page);
    let ui_ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    crate::test_ui::texts(&crate::test_ui::run(&ui_ctx, (1500.0, 900.0), vec![], |ui| page.ui(ui)))
}

fn has(words: &[String], text: &str) -> bool {
    words.iter().any(|w| w.contains(text))
}

#[test]
fn by_default_only_desktop_apps_are_listed_and_the_note_counts_the_others() {
    let apps = || vec![package("firefox", "Firefox", true), package("glibc", "glibc", false), package("helper-tool", "helper-tool", false)];
    let words = words_of_page(apps(), |_| {});
    assert!(has(&words, "Firefox"), "{words:?}");
    assert!(!has(&words, "glibc") && !has(&words, "helper-tool"), "{words:?}");
    assert!(has(&words, "2 packages hidden"), "{words:?}");

    let words = words_of_page(apps(), |p| p.all_packages = true);
    assert!(has(&words, "Firefox") && has(&words, "glibc") && has(&words, "helper-tool"), "{words:?}");
    assert!(!has(&words, "hidden"), "{words:?}");
}

#[test]
fn modify_repair_last_opened_and_launches_are_not_shown() {
    let words = words_of_page(vec![package("firefox", "Firefox", true)], |p| p.apps_ui.selected = Some("pacman\\firefox".into()));
    assert!(has(&words, "Uninstall"), "the row's actions are there: {words:?}");
    for hidden in ["Last opened", "opened", "Modify", "Repair", "launches"] {
        assert!(!has(&words, hidden), "{hidden:?} is not shown: {words:?}");
    }
    assert!(has(&words, "pacman"), "its source is: {words:?}");
    assert!(!has(&words, "Registry key") && !has(&words, "winget"), "no Windows facts: {words:?}");
}

#[test]
fn the_updates_group_shows_only_when_a_source_can_check() {
    let newer = || vec![App { available: "2.0-1".into(), ..package("firefox", "Firefox", true) }, package("gimp", "GIMP", true)];
    let words = words_of_page(vec![package("firefox", "Firefox", true)], |_| {});
    assert!(!words.iter().any(|w| w.starts_with("Updates")), "no source can check: {words:?}");

    let words = words_of_page(newer(), |p| {
        p.apps.lock().sources_checked = true;
        p.apps_ui.list_group = Some(ListGroup::Updates);
    });
    assert!(words.iter().any(|w| w.starts_with("Updates")), "{words:?}");
    assert!(has(&words, "Firefox") && !has(&words, "GIMP"), "only the row with a newer version: {words:?}");
    assert!(has(&words, "2.0-1"), "{words:?}");
}

#[test]
fn the_updates_group_follows_whether_a_source_could_check_not_the_rows() {
    let newer = || vec![App { available: "2.0-1".into(), ..package("firefox", "Firefox", true) }];
    let updates = |words: &[String]| words.iter().any(|w| w.starts_with("Updates"));
    let words = words_of_page(newer(), |p| p.apps.lock().sources_checked = false);
    assert!(!updates(&words), "hidden when no source could check, even with a newer version: {words:?}");
    let words = words_of_page(newer(), |p| p.apps.lock().sources_checked = true);
    assert!(updates(&words), "shown beside All apps when one could: {words:?}");
    let words = words_of_page(vec![package("firefox", "Firefox", true)], |p| p.apps.lock().sources_checked = true);
    assert!(updates(&words), "shown when one could, even with nothing newer: {words:?}");
}

#[test]
fn snap_rows_are_store_apps() {
    let snap = App { key: "snap\\firefox".into(), name: "Firefox".into(), package: "firefox".into(), version: "134.0".into(), source: Source::Snap, desktop_app: true, ..Default::default() };
    let words = words_of_page(vec![snap, package("gimp", "GIMP", true)], |p| p.apps_ui.list_group = Some(ListGroup::Store));
    assert!(has(&words, "Firefox") && !has(&words, "GIMP"), "the Snap, not the pacman row: {words:?}");
    assert!(words.iter().any(|w| w.starts_with("Store apps") && w.contains('1')), "counted under Store apps: {words:?}");
}

fn flatpak(id: &str, name: &str, runtime: bool) -> App {
    App { key: format!("flatpak\\system\\{id}"), name: name.into(), package: id.into(), version: "1".into(), source: Source::Flatpak, desktop_app: !runtime, ..Default::default() }
}

#[test]
fn flatpak_apps_are_store_apps_and_runtimes_only_packages() {
    let apps = || vec![flatpak("org.mozilla.firefox", "Firefox", false), flatpak("org.gnome.Platform", "GNOME Platform", true), package("gimp", "GIMP", true)];
    let words = words_of_page(apps(), |p| p.apps_ui.list_group = Some(ListGroup::Store));
    assert!(has(&words, "Firefox") && !has(&words, "GIMP"), "the Flatpak app, not the pacman one: {words:?}");
    assert!(!has(&words, "GNOME Platform"), "a runtime is hidden among desktop apps: {words:?}");
    assert!(has(&words, "1 package hidden"), "{words:?}");

    let words = words_of_page(apps(), |p| p.all_packages = true);
    assert!(has(&words, "GNOME Platform") && has(&words, "Firefox"), "{words:?}");
}

#[test]
fn the_empty_list_says_why_in_linux_words() {
    let words = words_of_page(Vec::new(), |p| p.apps.lock().no_source = true);
    assert!(has(&words, "No installed applications were reported"), "{words:?}");
    assert!(has(&words, "No package source was found on this PC"), "{words:?}");
    assert!(!has(&words, "list no package"), "{words:?}");

    let words = words_of_page(Vec::new(), |_| {});
    assert!(has(&words, "The package sources on this PC list no package"), "{words:?}");
    assert!(!has(&words, "No package source was found"), "{words:?}");
}

#[test]
fn a_source_that_could_not_be_read_is_named_under_the_list() {
    let unread = vec![apps::Unread { source: Source::Pacman, why: "its local database could not be read (Permission denied)".into() }];
    let words = words_of_page(vec![package("firefox", "Firefox", true)], |p| p.apps.lock().unread = unread);
    assert!(has(&words, "Firefox"), "the other rows stay: {words:?}");
    assert!(has(&words, "pacman: its local database could not be read (Permission denied)"), "{words:?}");

    let words = words_of_page(vec![package("firefox", "Firefox", true)], |_| {});
    assert!(!has(&words, "could not be read"), "{words:?}");
}

#[test]
fn a_source_that_could_not_check_for_newer_versions_is_named_under_the_list() {
    let unchecked = vec![apps::Unchecked { source: Source::Pacman, why: "update checks need pacman-contrib (checkupdates is not installed)".into() }];
    let words = words_of_page(vec![package("firefox", "Firefox", true)], |p| p.apps.lock().unchecked = unchecked);
    assert!(has(&words, "pacman: update checks need pacman-contrib (checkupdates is not installed)."), "{words:?}");
    assert!(!has(&words, "The list is incomplete"), "every row was read: {words:?}");

    let words = words_of_page(vec![package("firefox", "Firefox", true)], |_| {});
    assert!(!has(&words, "pacman-contrib (checkupdates is not installed)"), "{words:?}");
}

#[test]
fn a_held_package_says_so_on_its_row_and_in_the_side_panel() {
    let vlc = App { key: "dpkg\\vlc".into(), name: "VLC media player".into(), package: "vlc".into(), publisher: "Debian Multimedia Maintainers".into(), version: "3.0.21".into(), source: Source::Dpkg, desktop_app: true, held: true, ..Default::default() };
    let words = words_of_page(vec![vlc.clone()], |_| {});
    assert!(has(&words, "Debian Multimedia Maintainers \u{00b7} held"), "the row: {words:?}");
    let words = words_of_page(vec![vlc], |p| p.apps_ui.selected = Some("dpkg\\vlc".into()));
    assert!(has(&words, "Held") && has(&words, "apt-mark hold"), "the side panel: {words:?}");

    let words = words_of_page(vec![package("gimp", "GIMP", true)], |p| p.apps_ui.selected = Some("pacman\\gimp".into()));
    assert!(!has(&words, "held") && !has(&words, "Held"), "{words:?}");
}

#[test]
fn updating_one_pacman_row_asks_first_because_it_upgrades_the_whole_system() {
    let (ctx, runner) = AddonContext::recording();
    let hub = Hub::new(ctx.clone());
    let gimp = App { available: "2.0-1".into(), ..package("gimp", "GIMP", true) };
    hub.lock().apps = vec![gimp.clone()];
    let mut page = AppsPage::new(hub, ctx);
    page.update_one(&gimp);
    assert_eq!(page.apps_ui.confirm_update, Some(vec!["pacman\\gimp".to_string()]));
    assert!(!page.apps.running() && runner.launches().is_empty(), "nothing starts before the confirmation");

    let words = words_of_page(vec![gimp], |p| p.apps_ui.confirm_update = Some(vec!["pacman\\gimp".into()]));
    assert!(has(&words, "upgrades the whole system"), "{words:?}");
}

#[test]
fn the_sources_band_offers_update_all_when_rows_have_a_newer_version() {
    let newer = || vec![App { available: "2.0-1".into(), ..package("firefox", "Firefox", true) }, App { available: "3.0-1".into(), ..package("gimp", "GIMP", true) }, package("vlc", "VLC", true)];
    let words = words_of_page(newer(), |p| p.apps.lock().sources_checked = true);
    assert!(has(&words, "Update all (2)"), "the rows with a newer version: {words:?}");

    let words = words_of_page(newer(), |p| p.apps.lock().sources_checked = false);
    assert!(!has(&words, "Update all"), "no source could check: {words:?}");
    let words = words_of_page(vec![package("vlc", "VLC", true)], |p| p.apps.lock().sources_checked = true);
    assert!(!has(&words, "Update all"), "nothing is newer: {words:?}");
    let words = words_of_page(newer(), |p| {
        let mut st = p.apps.lock();
        st.sources_checked = true;
        st.busy = Some("Updating Firefox".into());
    });
    assert!(!has(&words, "Update all"), "a job is running: {words:?}");
}

#[test]
fn while_the_list_is_read_the_sources_band_says_it_is_checking_not_that_nothing_can_check() {
    let words = words_of_page(vec![package("firefox", "Firefox", true)], |p| p.apps.lock().listing = true);
    assert!(has(&words, "Checking for newer versions"), "{words:?}");
    assert!(!has(&words, "Newer versions are not checked") && !has(&words, "install pacman-contrib"), "{words:?}");

    let words = words_of_page(vec![package("firefox", "Firefox", true)], |p| p.apps.lock().listing = false);
    assert!(has(&words, "Newer versions are not checked on this PC"), "once read, no source could check: {words:?}");
}

#[test]
fn update_all_asks_first_for_every_listed_row_with_a_newer_version() {
    let (ctx, runner) = AddonContext::recording();
    let hub = Hub::new(ctx.clone());
    let firefox = App { available: "2.0-1".into(), ..package("firefox", "Firefox", true) };
    let gimp = App { available: "3.0-1".into(), ..package("gimp", "GIMP", true) };
    let list = vec![firefox, package("vlc", "VLC", true), gimp];
    hub.lock().apps = list.clone();
    let mut page = AppsPage::new(hub, ctx);
    page.update_all(&list);
    assert_eq!(page.apps_ui.confirm_update, Some(vec!["pacman\\firefox".to_string(), "pacman\\gimp".into()]));
    assert!(!page.apps.running() && runner.launches().is_empty(), "nothing starts before the confirmation");
}

#[test]
fn confirming_updates_from_several_sources_says_what_each_source_does() {
    let maps = App { key: "flatpak\\org.gnome.Maps".into(), name: "Maps".into(), package: "org.gnome.Maps".into(), version: "46".into(), available: "47".into(), source: Source::Flatpak, desktop_app: true, ..Default::default() };
    let gimp = App { available: "3.0-1".into(), ..package("gimp", "GIMP", true) };
    // The side panel shows Maps, whose note is not pacman's.
    let words = words_of_page(vec![maps, gimp], |p| {
        p.apps_ui.selected = Some("flatpak\\org.gnome.Maps".into());
        p.apps_ui.confirm_update = Some(vec!["flatpak\\org.gnome.Maps".into(), "pacman\\gimp".into()]);
    });
    assert!(has(&words, "upgrades the whole system"), "pacman's note, though its row is not first: {words:?}");
    assert!(has(&words, "Their source updates them"), "the other source's note: {words:?}");
}

#[test]
fn a_job_running_as_root_says_it_cant_be_stopped_and_offers_no_stop() {
    let busy = |as_root: bool, waiting: bool| {
        words_of_page(vec![package("firefox", "Firefox", true)], move |p| {
            let mut st = p.apps.lock();
            st.busy = Some("Uninstalling Firefox".into());
            (st.as_root, st.waiting) = (as_root, waiting);
        })
    };
    let words = busy(true, false);
    assert!(has(&words, "administrator rights") && has(&words, "can't be stopped"), "{words:?}");
    assert!(!words.iter().any(|w| w == "Stop"), "{words:?}");

    let words = busy(false, true);
    assert!(words.iter().any(|w| w == "Stop"), "the user's own job can be stopped: {words:?}");
    assert!(!has(&words, "can't be stopped"), "{words:?}");
}

#[test]
fn the_side_panel_names_the_package_id_and_the_desktop_entry() {
    let gimp = App { entry: "/usr/share/applications/gimp.desktop".into(), ..package("gimp", "GNU Image Manipulation Program", true) };
    let words = words_of_page(vec![gimp], |p| p.apps_ui.selected = Some("pacman\\gimp".into()));
    assert!(has(&words, "Package") && words.iter().any(|w| w == "gimp"), "{words:?}");
    assert!(has(&words, "Desktop entry") && has(&words, "/usr/share/applications/gimp.desktop"), "{words:?}");

    let words = words_of_page(vec![package("glibc", "glibc", true)], |p| p.apps_ui.selected = Some("pacman\\glibc".into()));
    assert!(!has(&words, "Desktop entry"), "none recorded: {words:?}");
}

#[test]
fn a_flatpak_of_another_installation_names_it_on_its_row_and_in_the_side_panel() {
    let key = "flatpak\\installation=sdcard\\org.mozilla.firefox";
    let sd = App { key: key.into(), publisher: "flathub".into(), installation: Installation::Named { id: "sdcard".into(), name: "SD card".into() }, ..flatpak("org.mozilla.firefox", "Firefox", false) };
    let words = words_of_page(vec![sd.clone()], |_| {});
    assert!(has(&words, "flathub \u{00b7} SD card"), "the row: {words:?}");
    let words = words_of_page(vec![sd], |p| p.apps_ui.selected = Some(key.into()));
    assert!(words.iter().any(|w| w == "Installation") && words.iter().any(|w| w == "SD card"), "the side panel: {words:?}");

    let words = words_of_page(vec![flatpak("org.gimp.GIMP", "GIMP", false)], |p| p.apps_ui.selected = Some("flatpak\\system\\org.gimp.GIMP".into()));
    assert!(!words.iter().any(|w| w == "Installation"), "the default installations as before: {words:?}");
}

#[test]
fn search_matches_the_package_id_too() {
    let apps = || vec![flatpak("org.mozilla.firefox", "Firefox", false), package("gimp", "GIMP", true)];
    let words = words_of_page(apps(), |p| p.apps_ui.search = "mozilla".into());
    assert!(has(&words, "Firefox") && !has(&words, "GIMP"), "found by its package id: {words:?}");
    let words = words_of_page(apps(), |p| p.apps_ui.search = "gim".into());
    assert!(has(&words, "GIMP") && !has(&words, "Firefox"), "still by its name: {words:?}");
}
