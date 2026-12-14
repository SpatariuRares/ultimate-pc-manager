//! The CSV export (issue #76).

use super::*;

#[test]
fn csv_has_the_main_columns_then_the_details() {
    let audacity = App {
        key: "HKLM\\Audacity_is1".into(),
        name: "Audacity 3.7.8".into(),
        publisher: "Audacity Team, \"Muse\"".into(),
        version: "3.7.8".into(),
        installed: "2026-01-02".into(),
        size_reported: 1000,
        size_measured: Some(2048),
        source: Source::Registry,
        winget_id: "Audacity.Audacity".into(),
        ..Default::default()
    };
    let csv = apps_csv(&[audacity]);
    let mut lines = csv.lines();
    let head: Vec<&str> = lines.next().unwrap().split(',').collect();
    assert_eq!(&head[..7], ["Application", "Publisher", "Version", "Installed", "Estimated size", "Scope", "Source"]);
    for ours in ["Newer version", "Last opened", "Size measured", "32-bit", "Registry key", "Folder", "winget id", "Uninstall"] {
        assert!(head.contains(&ours), "missing column {ours}");
    }
    let row = lines.next().unwrap();
    assert!(row.starts_with("Audacity 3.7.8,\"Audacity Team, \"\"Muse\"\"\",3.7.8,2026-01-02,1000,Machine,Registry,"), "{row}");
    assert!(row.contains(",2048,no,Audacity_is1,"), "{row}");
    assert!(lines.next().is_none());
}

#[test]
fn fields_with_commas_and_quotes_are_quoted() {
    let a = App {
        name: "Foo, the \"best\" app".into(),
        publisher: "Acme, Inc.".into(),
        version: "1.2".into(),
        size_reported: 2048,
        uninstall: "\"C:\\Program Files\\Foo\\uninst.exe\" /S".into(),
        ..Default::default()
    };
    let csv = apps_csv(&[a]);
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("Application,Publisher,Version,"));
    assert_eq!(lines[1], "\"Foo, the \"\"best\"\" app\",\"Acme, Inc.\",1.2,,2048,Machine,Registry,,,,no,,,,\"\"\"C:\\Program Files\\Foo\\uninst.exe\"\" /S\"");
}

#[test]
fn plain_fields_stay_bare() {
    let a = App { name: "Bar".into(), publisher: "Acme".into(), user_scope: true, size_measured: Some(10), source: apps::Source::Msix, ..Default::default() };
    assert_eq!(apps_csv(&[a]).lines().nth(1), Some("Bar,Acme,,,0,Current user,MSIX,,,10,no,,,,"));
}

#[test]
fn a_store_app_has_no_registry_key_and_is_uninstalled_by_its_package() {
    let calc = App {
        key: "MSIX\\Microsoft.WindowsCalculator_11.2502.2.0_x64__8wekyb3d8bbwe".into(),
        name: "Calculator".into(),
        user_scope: true,
        source: Source::Msix,
        package: "Microsoft.WindowsCalculator_11.2502.2.0_x64__8wekyb3d8bbwe".into(),
        ..Default::default()
    };
    let row = apps_csv(std::slice::from_ref(&calc));
    let row = row.lines().nth(1).unwrap();
    assert!(row.ends_with(",no,,,,Microsoft.WindowsCalculator_11.2502.2.0_x64__8wekyb3d8bbwe"), "no registry key; Uninstall is the package: {row}");
    let details = details_text(&calc);
    assert!(!details.contains("Registry key"), "no Registry key line: {details}");
    assert!(details.ends_with("Uninstall: Microsoft.WindowsCalculator_11.2502.2.0_x64__8wekyb3d8bbwe"), "{details}");

    let classic = App { key: "HKLM\\Audacity_is1".into(), uninstall: "unins000.exe".into(), ..Default::default() };
    assert!(details_text(&classic).contains("\nRegistry key: Audacity_is1\n"), "a classic program keeps its key");
}
