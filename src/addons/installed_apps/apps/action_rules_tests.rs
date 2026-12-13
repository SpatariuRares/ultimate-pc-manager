//! The pure rules behind the actions and their outcomes (issue #76).

use super::*;
use crate::platform::uninstaller::missing_program;

fn app(name: &str) -> App {
    App { key: format!("HKLM\\{name}"), name: name.into(), ..Default::default() }
}

/// A real, app-specific folder under the temp directory.
fn temp_app_folder(tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("upcm-ia76-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.to_string_lossy().trim_end_matches('\\').to_string()
}

#[test]
fn an_app_windows_marks_as_not_removable_is_blocked() {
    let a = App { no_remove: true, uninstall: "C:\\X\\uninst.exe".into(), ..app("Edge") };
    assert_eq!(a.uninstall_blocker().as_deref(), Some("Windows marks Edge as an application that cannot be uninstalled."));
}

#[test]
fn an_app_without_an_uninstaller_is_blocked() {
    let a = App { uninstall: "   ".into(), ..app("Orphan") };
    assert_eq!(a.uninstall_blocker().as_deref(), Some("Orphan did not register an uninstaller with Windows."));
}

#[test]
fn an_msi_product_or_store_app_needs_no_uninstall_string() {
    assert_eq!(App { msi_code: "{1234}".into(), ..app("Msi") }.uninstall_blocker(), None);
    assert_eq!(App { source: Source::Msix, ..app("Store") }.uninstall_blocker(), None);
    assert_eq!(App { uninstall: "C:\\X\\uninst.exe /S".into(), ..app("Plain") }.uninstall_blocker(), None);
}

#[test]
fn a_registered_uninstaller_that_is_gone_is_reported_missing() {
    assert_eq!(
        missing_program("\"C:\\Definitely\\Not\\Here\\uninst.exe\" /S").as_deref(),
        Some("The uninstaller %1 registered is missing (C:\\Definitely\\Not\\Here\\uninst.exe).")
    );
    // A bare program name is found through PATH, not checked here.
    assert_eq!(missing_program("MsiExec.exe /X{1234}"), None);
    let dir = temp_app_folder("uninst");
    let exe = format!("{dir}\\uninst.exe");
    std::fs::write(&exe, b"").unwrap();
    assert_eq!(missing_program(&format!("\"{exe}\" /S")), None);
}

#[test]
fn modify_needs_a_change_command_or_an_msi_product() {
    assert!(App { modify: "C:\\X\\setup.exe /modify".into(), ..app("A") }.can_modify());
    assert!(App { msi_code: "{1234}".into(), ..app("B") }.can_modify());
    assert!(!app("C").can_modify());
    assert!(!App { msi_code: "{1234}".into(), no_modify: true, ..app("D") }.can_modify());
    assert!(!App { modify: "x.exe".into(), source: Source::Msix, ..app("E") }.can_modify());
}

#[test]
fn repair_needs_an_msi_product_that_allows_it() {
    assert!(App { msi_code: "{1234}".into(), ..app("A") }.can_repair());
    assert!(!App { msi_code: "{1234}".into(), no_repair: true, ..app("B") }.can_repair());
    assert!(!App { modify: "setup.exe".into(), ..app("C") }.can_repair());
}

#[test]
fn an_update_needs_both_a_newer_version_and_a_winget_id() {
    assert!(App { available: "2.0".into(), winget_id: "Vendor.App".into(), ..app("A") }.has_update());
    assert!(!App { available: "2.0".into(), ..app("B") }.has_update());
    assert!(!App { winget_id: "Vendor.App".into(), ..app("C") }.has_update());
}

// Windows only: a registry location and icon on a drive.
#[cfg(windows)]
#[test]
fn the_folder_comes_from_the_location_then_the_icon() {
    let dir = temp_app_folder("folder");
    assert_eq!(App { location: format!("\"{dir}\""), ..app("A") }.folder(), Some(dir.clone()));
    assert_eq!(App { icon: format!("\"{dir}\\app.exe\",0"), ..app("B") }.folder(), Some(dir.clone()));
    // A shared root is not the app's own folder.
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    assert_eq!(App { location: windir.clone(), icon: format!("{windir}\\System32\\shell32.dll,3"), ..app("C") }.folder(), None);
    assert_eq!(App { location: "C:\\".into(), ..app("D") }.folder(), None);
    assert_eq!(app("E").folder(), None);
}

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn update_summaries() {
    assert_eq!(update_summary(&names(&["Foo"]), &[]), ("Updated Foo.".into(), false));
    assert_eq!(update_summary(&names(&["A", "B", "C"]), &[]), ("Updated A, B and C.".into(), false));
    assert_eq!(update_summary(&[], &names(&["Foo (the installer failed)"])), ("Not updated: Foo (the installer failed).".into(), true));
    assert_eq!(
        update_summary(&names(&["A", "B"]), &names(&["C (no package found)", "D (restart Windows to finish)"])),
        ("Updated A and B. Not updated: C (no package found); D (restart Windows to finish).".into(), true)
    );
}

#[test]
fn uninstall_summaries() {
    assert_eq!(uninstall_summary(1, &names(&["Foo"]), &[]), ("Foo was uninstalled.".into(), false));
    assert_eq!(uninstall_summary(1, &[], &names(&["Foo did not register an uninstaller with Windows."])), ("Foo did not register an uninstaller with Windows.".into(), true));
    assert_eq!(uninstall_summary(3, &names(&["A", "B", "C"]), &[]), ("3 of 3 applications were uninstalled.".into(), false));
    assert_eq!(
        uninstall_summary(3, &names(&["A"]), &names(&["B is still installed after its uninstaller closed.", "Stopped waiting for the uninstaller of C."])),
        ("1 of 3 applications were uninstalled. B is still installed after its uninstaller closed. Stopped waiting for the uninstaller of C.".into(), true)
    );
}
