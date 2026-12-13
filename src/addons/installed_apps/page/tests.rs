//! The page's tests: grouping, sorting, notes, sizes and its words.

use super::*;
use crate::platform::uninstaller::Installation;

#[test]
fn the_store_group_holds_microsoft_store_and_mac_app_store_apps() {
    let store: Vec<apps::Source> = [apps::Source::Registry, apps::Source::Msi, apps::Source::Msix, apps::Source::Bundle, apps::Source::AppStore, apps::Source::Cask]
        .into_iter()
        .filter(|s| s.is_store())
        .collect();
    assert_eq!(store, [apps::Source::Msix, apps::Source::AppStore]);
}

#[test]
fn a_store_app_is_not_said_to_run_its_own_uninstaller() {
    let store = App { source: apps::Source::Msix, ..Default::default() };
    let desktop = App { source: apps::Source::Registry, ..Default::default() };
    assert!(single_uninstall_note(&store).starts_with("Windows removes this Store app"));
    assert!(single_uninstall_note(&desktop).starts_with("The app's own uninstaller will start"));
}

#[test]
fn the_confirmation_names_the_files_a_desktop_entry_moves_to_the_trash() {
    let files = vec!["/home/me/.local/share/applications/some.desktop".to_string(), "/home/me/Apps/Some.AppImage".to_string()];
    let entry = App { source: apps::Source::DesktopEntry, installation: Installation::User, files, ..Default::default() };
    let note = single_uninstall_note(&entry);
    assert!(note.contains("moved to the trash") && note.contains("no password"), "{note}");
    let listed = trash_list(&[&entry]).expect("the files are named");
    assert!(listed.contains("/home/me/.local/share/applications/some.desktop") && listed.contains("/home/me/Apps/Some.AppImage"), "{listed}");
    assert_eq!(trash_list(&[&App { source: apps::Source::Pacman, ..Default::default() }]), None, "a package names no files");
}

#[test]
fn a_system_desktop_entry_goes_to_roots_trash_not_the_users() {
    let entry = App { source: apps::Source::DesktopEntry, installation: Installation::System, ..Default::default() };
    let note = single_uninstall_note(&entry);
    assert!(note.contains("root's trash") && note.contains("password"), "{note}");
    assert!(!note.contains("You can put them back from the trash"), "your own trash does not hold them: {note}");
}

#[test]
fn a_mac_bundle_goes_to_the_trash_and_a_cask_through_homebrew() {
    for source in [apps::Source::Bundle, apps::Source::AppStore] {
        assert!(single_uninstall_note(&App { source, ..Default::default() }).starts_with("The app is moved to the Trash"), "{source:?}");
    }
    assert!(single_uninstall_note(&App { source: apps::Source::Cask, ..Default::default() }).starts_with("Homebrew uninstalls this cask"));
}

/// Installed Apps must keep working with Drivers turned off.
#[test]
fn installed_apps_uses_nothing_from_the_drivers_add_on() {
    for (file, src) in [
        ("apps.rs", include_str!("../apps.rs")),
        ("apps/hub.rs", include_str!("../apps/hub.rs")),
        ("apps/model.rs", include_str!("../apps/model.rs")),
        ("apps/paths.rs", include_str!("../apps/paths.rs")),
        ("apps/usage.rs", include_str!("../apps/usage.rs")),
        ("page.rs", include_str!("../page.rs")),
        ("page/dialogs.rs", include_str!("dialogs.rs")),
        ("page/format.rs", include_str!("format.rs")),
        ("page/layout.rs", include_str!("layout.rs")),
        ("page/list.rs", include_str!("list.rs")),
        ("page/side.rs", include_str!("side.rs")),
        ("installed_apps.rs", include_str!("../../installed_apps.rs")),
    ] {
        assert!(!src.contains(concat!("crate::", "drivers")), "{file} uses the Drivers module");
        assert!(!src.contains(concat!("crate::", "page_drivers")), "{file} uses the Drivers page");
        assert!(!src.contains(concat!("addons::", "drivers")) && !src.contains(concat!("super::", "drivers")), "{file} uses the Drivers add-on");
    }
}

#[test]
fn size_shading_grows_with_the_app_against_the_largest_shown() {
    let gb = 1 << 30;
    // The largest app shown gets the full shade.
    assert_eq!(size_shade(4 * gb, 4 * gb), 1.0);
    // Halfway and a quarter of the way read in proportion.
    assert_eq!(size_shade(2 * gb, 4 * gb), 0.5);
    assert_eq!(size_shade(gb, 4 * gb), 0.25);
    // The smallest app still gets a faint shade, never more than its share.
    let tiny = size_shade(1, 4 * gb);
    assert!(tiny > 0.0 && tiny < 0.01, "tiny app shade {tiny}");
    // No size: no shade, even when nothing else has a size either.
    assert_eq!(size_shade(0, 4 * gb), 0.0);
    assert_eq!(size_shade(0, 0), 0.0);
}

#[test]
fn ages_read_well() {
    let n = 1_000 * 86_400;
    assert_eq!(ago(n, n), "Today");
    assert_eq!(ago(n - 86_400, n), "Yesterday");
    assert_eq!(ago(n - 10 * 86_400, n), "10 days ago");
    assert_eq!(ago(n - 200 * 86_400, n), "7 months ago");
    assert_eq!(ago(n - 800 * 86_400, n), "2 years ago");
}

#[test]
fn names_lose_the_version_they_repeat() {
    assert_eq!(display_name("Audacity 3.7.8", "3.7.8"), "Audacity");
    assert_eq!(display_name("LocalSend versione 1.17.0", "1.17.0"), "LocalSend");
    assert_eq!(display_name("Anaconda3 2025.06-1 (Python 3.13.5 64-bit)", "2025.06-1"), "Anaconda3 2025.06-1 (Python 3.13.5 64-bit)");
    assert_eq!(display_name("7-Zip", ""), "7-Zip");
}

#[test]
fn updates_split_by_use() {
    let n = 1_000 * 86_400;
    let a = |last: Option<i64>| App { last_used: last, ..Default::default() };
    assert_eq!(group_of(&a(Some(n - 5 * 86_400)), n), Group::Recent);
    assert_eq!(group_of(&a(Some(n - 400 * 86_400)), n), Group::Unused);
    assert_eq!(group_of(&a(None), n), Group::Tools);
}

#[test]
fn versions_compare_by_numeric_parts() {
    use std::cmp::Ordering::*;
    assert_eq!(compare_versions("3.10.0", "3.9.2"), Greater);
    assert_eq!(compare_versions("3.9.2", "3.10.0"), Less);
    assert_eq!(compare_versions("10.0", "9.99.99"), Greater);
    assert_eq!(compare_versions("1.2", "1.2.1"), Less);
    assert_eq!(compare_versions("2.5.0", "2.5.0"), Equal);
    assert_eq!(compare_versions("2025.06-1", "2025.06-2"), Less);
}

#[test]
fn non_numeric_versions_come_after_numeric_ones() {
    use std::cmp::Ordering::*;
    assert_eq!(compare_versions("N-125365-g9a01c1cb6a-20260630", "99.0"), Greater);
    assert_eq!(compare_versions("1.0", "beta"), Less);
    assert_eq!(compare_versions("alpha", "Beta"), Less);
}

#[test]
fn missing_versions_come_last() {
    use std::cmp::Ordering::*;
    assert_eq!(compare_versions("", "1.0"), Greater);
    assert_eq!(compare_versions("  ", "unknown"), Greater);
    assert_eq!(compare_versions("1.0", ""), Less);
    assert_eq!(compare_versions("", ""), Equal);
}

#[test]
fn version_sort_goes_both_ways_with_missing_last() {
    let app = |key: &str, v: &str| App { key: key.into(), name: key.into(), version: v.into(), ..Default::default() };
    let all = [app("a", ""), app("b", "3.9.2"), app("c", "beta"), app("d", "3.10.0")];
    let mut apps: Vec<&App> = all.iter().collect();
    let keys = |apps: &[&App]| apps.iter().map(|a| a.key.clone()).collect::<Vec<_>>().join("");
    sort_shown(&mut apps, Sort::Version, false);
    assert_eq!(keys(&apps), "bdca");
    sort_shown(&mut apps, Sort::Version, true);
    assert_eq!(keys(&apps), "cdba");
}

#[test]
fn clicking_the_active_heading_flips_the_direction() {
    let mut ui = AppsUi::default();
    let order = |column, desc| SortOrder { column, desc };
    assert_eq!(ui.sort, order(Sort::Name, false));
    ui.click_heading(Sort::Version);
    assert_eq!(ui.sort, order(Sort::Version, false));
    ui.click_heading(Sort::Version);
    assert_eq!(ui.sort, order(Sort::Version, true));
    ui.click_heading(Sort::Size);
    assert_eq!(ui.sort, order(Sort::Size, true), "size starts biggest first");
    ui.click_heading(Sort::Size);
    assert_eq!(ui.sort, order(Sort::Size, false));
    ui.click_heading(Sort::LastUsed);
    assert_eq!(ui.sort, order(Sort::LastUsed, true), "last opened starts newest first");
    ui.click_heading(Sort::Name);
    ui.click_heading(Sort::Name);
    assert_eq!(ui.sort, order(Sort::Name, true), "names Z to A");
}

#[test]
fn button_versions_stay_short() {
    assert_eq!(short_version("4.0.2.263060742"), "4.0.2");
    assert_eq!(short_version("13.827.2.6342"), "13.827.2.6342");
    assert_eq!(name_list(&["A".into(), "B".into(), "C".into()], 2), "A, B and 1 more");
    assert_eq!(name_list(&["A".into(), "B".into()], 4), "A and B");
}

#[test]
fn empty_list_says_why_it_is_empty() {
    let reading = ListNote::Instead("Scanning", Some("Reading the machine and current-user application inventory."));
    // Why the running system reported nothing, in its own words.
    #[cfg(windows)]
    let why = Some("Windows did not publish any visible uninstall entries.");
    #[cfg(target_os = "macos")]
    let why = Some("No app bundle or Homebrew cask was found in the application folders.");
    #[cfg(target_os = "linux")]
    let why = Some("The package sources on this PC list no package.");
    let nothing = ListNote::Instead("No installed applications were reported", why);
    let no_match = ListNote::Instead("No app or publisher matches what you typed.", None);
    let no_update = ListNote::Instead("No app has a newer version.", None);
    let note = |listing, total, search, group| list_note(listing, 0, total, search, group, false);

    // Reading wins over everything else, even with a search typed.
    assert_eq!(note(true, 0, "zip", ListGroup::Updates), Some(reading));
    assert_eq!(note(true, 12, "", ListGroup::All), Some(reading));
    // The system reported nothing: not a filter problem.
    assert_eq!(note(false, 0, "", ListGroup::All), Some(nothing));
    assert_eq!(note(false, 0, "zip", ListGroup::Updates), Some(nothing));
    // Apps exist but the search hides them.
    assert_eq!(note(false, 12, "  zip ", ListGroup::Updates), Some(no_match));
    assert_eq!(note(false, 12, "zip", ListGroup::All), Some(no_match));
    // Apps exist, no search, none has an update.
    assert_eq!(note(false, 12, "   ", ListGroup::Updates), Some(no_update));
}

#[test]
fn a_read_in_progress_shows_above_the_apps_of_the_last_read() {
    // Refresh: the apps of the last read stay listed, the scan is told above them.
    let above = ListNote::Above("Scanning", "Reading the machine and current-user application inventory.");
    assert_eq!(list_note(true, 30, 30, "", ListGroup::All, false), Some(above));
    assert_eq!(list_note(true, 2, 30, "zip", ListGroup::Updates, false), Some(above));
    // Read: the rows alone.
    assert_eq!(list_note(false, 30, 30, "", ListGroup::All, false), None);
}
