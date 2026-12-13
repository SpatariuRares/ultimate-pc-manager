//! The bundle format's tests: reading, writing, checks and equivalents.

use super::*;
use serde_json::{json, Value};

fn opened(v: Value) -> Opened {
    read(&v.to_string()).expect("a bundle")
}

fn package(catalog: &str, id: &str) -> Entry {
    Entry::Package { catalog: catalog.into(), id: id.into(), pin: Pin::default(), name: None, rest: Rest::new() }
}

#[test]
fn a_bundle_reads_packages_with_version_scope_and_name_and_manual_entries() {
    let o = opened(json!({
        "schema_version": 1,
        "created": "2026-11-18T09:30:00Z",
        "entries": [
            { "catalog": "winget", "id": "VideoLAN.VLC", "version": "3.0.21", "scope": "machine", "name": "VLC" },
            { "catalog": "msstore", "id": "9NBLGGH4VVNH" },
            { "manual": true, "name": "Some tool", "url": "https://example.com/download" }
        ]
    }));
    assert_eq!(o.skipped, Vec::<String>::new());
    assert!(!o.newer);
    assert_eq!(o.bundle.created, "2026-11-18T09:30:00Z");
    assert_eq!(
        o.bundle.entries,
        [
            Entry::Package {
                catalog: "winget".into(),
                id: "VideoLAN.VLC".into(),
                pin: Pin { version: Some("3.0.21".into()), scope: Some(Scope::Machine) },
                name: Some("VLC".into()),
                rest: Rest::new()
            },
            package("msstore", "9NBLGGH4VVNH"),
            Entry::Manual { name: "Some tool".into(), url: "https://example.com/download".into(), rest: Rest::new() },
        ]
    );
}

#[test]
fn written_then_read_a_bundle_is_the_same() {
    let bundle = Bundle {
        schema_version: SCHEMA_VERSION,
        created: "2026-11-18T09:30:00Z".into(),
        entries: vec![
            Entry::Package { catalog: "winget".into(), id: "Git.Git".into(), pin: Pin { version: Some("2.47.0".into()), scope: Some(Scope::User) }, name: Some("Git".into()), rest: Rest::new() },
            package("msstore", "9NBLGGH4VVNH"),
            Entry::Manual { name: "Tool".into(), url: "https://example.com".into(), rest: Rest::new() },
        ],
        rest: Rest::new(),
    };
    let text = write(&bundle);
    assert_eq!(read(&text).unwrap(), Opened { bundle, skipped: vec![], newer: false });
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["schema_version"], json!(1));
    assert_eq!(v["entries"][1], json!({ "catalog": "msstore", "id": "9NBLGGH4VVNH" }), "absent optional fields are not written");
    assert_eq!(v["entries"][2], json!({ "manual": true, "name": "Tool", "url": "https://example.com" }));
}

#[test]
fn unknown_fields_are_kept_in_the_file_and_in_each_entry() {
    let o = opened(json!({
        "schema_version": 1,
        "created": "2026-11-18T09:30:00Z",
        "comment": "my PC",
        "entries": [
            { "catalog": "winget", "id": "Git.Git", "pinned": true },
            { "manual": true, "name": "Tool", "url": "https://example.com", "icon": "tool.png" }
        ]
    }));
    let v: Value = serde_json::from_str(&write(&o.bundle)).unwrap();
    assert_eq!(v["comment"], json!("my PC"));
    assert_eq!(v["entries"][0]["pinned"], json!(true));
    assert_eq!(v["entries"][1]["icon"], json!("tool.png"));
}

#[test]
fn an_invalid_entry_is_reported_and_skipped_and_the_rest_opens() {
    let o = opened(json!({
        "schema_version": 1,
        "created": "2026-11-18T09:30:00Z",
        "entries": [
            { "catalog": "winget", "id": "--override" },
            { "catalog": "winget", "id": "Git.Git" },
            { "catalog": "winget", "id": "Vendor App" },
            { "catalog": "winget", "id": "A".repeat(MAX_TOKEN_LEN + 1) },
            { "catalog": "winget", "id": "Git.Git", "version": "1.0 --override /S" },
            { "catalog": "winget", "id": "Git.Git", "scope": "everyone" },
            { "manual": true, "name": "Tool", "url": "file:///C:/Windows/System32/cmd.exe" },
            { "manual": true, "url": "https://example.com" },
            "not an entry",
            { "name": "nothing else" }
        ]
    }));
    assert_eq!(o.bundle.entries, [package("winget", "Git.Git")]);
    assert_eq!(o.skipped.len(), 9, "{:?}", o.skipped);
    assert!(o.skipped[0].starts_with("Entry 1 was skipped") && o.skipped[0].contains("--override"), "{}", o.skipped[0]);
    assert!(o.skipped[1].starts_with("Entry 3 was skipped"), "{}", o.skipped[1]);
    assert!(o.skipped[2].contains("too long"), "{}", o.skipped[2]);
}

#[test]
fn an_id_holds_only_the_allowed_characters_and_a_limited_length() {
    for id in ["VideoLAN.VLC", "9NBLGGH4VVNH", "Notepad++.Notepad++", "Some_Vendor.App-2", &"A".repeat(MAX_TOKEN_LEN)] {
        assert_eq!(check_token("id", id), Ok(()), "{id}");
    }
    for id in ["", "--override", "-x", "Vendor App", "a;b", "a&b", "a\"b", "C:\\x", "a/b", "é", &"A".repeat(MAX_TOKEN_LEN + 1)] {
        assert!(check_token("id", id).is_err(), "{id:?} is refused");
    }
}

#[test]
fn a_newer_bundle_opens_with_only_the_entries_this_version_knows() {
    let o = opened(json!({
        "schema_version": 3,
        "created": "2030-01-01T00:00:00Z",
        "entries": [
            { "catalog": "winget", "id": "Git.Git" },
            { "kind": "script", "run": "format c:" }
        ]
    }));
    assert!(o.newer);
    assert_eq!(o.bundle.entries, [package("winget", "Git.Git")]);
    assert_eq!(o.skipped.len(), 1);
}

#[test]
fn a_file_that_is_not_a_bundle_is_refused() {
    for text in ["", "[]", "not json", r#"{"entries": []}"#, r#"{"schema_version": 0, "entries": []}"#, r#"{"schema_version": 1, "entries": {}}"#] {
        assert!(read(text).is_err(), "{text:?}");
    }
}

#[test]
fn bundles_are_upmbundle_files_like_the_apps_other_files() {
    // As Flight Recorder's traces are `.upmtrace`.
    assert_eq!(BUNDLE_FILE.extension, "upmbundle");
}

#[test]
fn a_catalog_no_source_serves_leaves_the_entry_not_available() {
    let o = opened(json!({ "schema_version": 1, "created": "", "entries": [ { "catalog": "scoop", "id": "git" }, { "catalog": "winget", "id": "Git.Git" } ] }));
    assert_eq!(o.bundle.entries.len(), 2, "the entry is kept");
    let windows = Sources::on(crate::system::System::Windows);
    assert_eq!(o.bundle.entries[0].problem(windows, &[]), Some("catalog not available".to_string()));
    assert_eq!(o.bundle.entries[1].problem(windows, &[]), None);
    assert_eq!(o.bundle.entries[0].problem(Sources::on(crate::system::System::Linux), &[]), Some("catalog not available".to_string()), "no system serves scoop");
    assert_eq!(o.bundle.entries[1].problem(Sources::on(crate::system::System::MacOs), &[]), Some("no equivalent on this system".to_string()), "no Mac source serves winget, and Git is not in the table");
    assert_eq!(o.bundle.entries[1].problem(windows, &["winget".to_string()]), Some("catalog not available".to_string()), "a catalog removed on this PC");
}

#[test]
fn a_bundle_made_from_the_installed_packages_lists_each_of_them() {
    let installed = [
        InstalledPackage { catalog: "winget".into(), id: "Git.Git".into(), version: "2.47.0".into() },
        InstalledPackage { catalog: "msstore".into(), id: "9NBLGGH4VVNH".into(), version: "1.0".into() },
        InstalledPackage { catalog: "winget".into(), id: "Bad Id".into(), version: "1".into() },
    ];
    assert_eq!(from_installed(&installed), [package("winget", "Git.Git"), package("msstore", "9NBLGGH4VVNH")]);
}

#[test]
fn a_bundle_saved_on_linux_records_each_app_with_its_flatpak_source_and_reloads_the_same() {
    let installed = [
        InstalledPackage { catalog: "flatpak".into(), id: "org.mozilla.firefox".into(), version: "134.0".into() },
        InstalledPackage { catalog: "flatpak".into(), id: "org.gimp.GIMP".into(), version: "2.10.38".into() },
    ];
    let entries = from_installed(&installed);
    assert_eq!(entries, [package("flatpak", "org.mozilla.firefox"), package("flatpak", "org.gimp.GIMP")]);
    let bundle = Bundle { schema_version: SCHEMA_VERSION, created: "2026-12-08T10:00:00Z".into(), entries, rest: Rest::new() };
    let text = write(&bundle);
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["entries"][0], json!({ "catalog": "flatpak", "id": "org.mozilla.firefox" }));
    assert_eq!(read(&text).unwrap(), Opened { bundle, skipped: vec![], newer: false });
    let linux = Sources::on(crate::system::System::Linux);
    let reloaded = read(&text).unwrap().bundle.entries;
    assert!(reloaded.iter().all(|e| e.problem(linux, &[]).is_none()), "Flatpak installs them on Linux");
    assert_eq!(reloaded[0].installs_as(linux, &[]), Some(("flatpak", "org.mozilla.firefox")), "its own source and id");
}

/// A bundle written by the Windows (winget) and macOS (Homebrew) code
/// paths, opened with Linux's sources: pure data, so it runs on every
/// system.
#[test]
fn a_bundle_from_windows_or_macos_opens_on_linux_with_each_entry_matched_or_without_equivalent() {
    let windows = [
        InstalledPackage { catalog: "winget".into(), id: "Mozilla.Firefox".into(), version: "134.0".into() },
        InstalledPackage { catalog: "winget".into(), id: "Vendor.Unknown".into(), version: "1.0".into() },
        InstalledPackage { catalog: "msstore".into(), id: "9NBLGGH4VVNH".into(), version: "1.0".into() },
    ];
    let mac = [
        InstalledPackage { catalog: "cask".into(), id: "vlc".into(), version: "3.0.21".into() },
        InstalledPackage { catalog: "formula".into(), id: "wget".into(), version: "1.24.5".into() },
    ];
    let mut entries = from_installed(&windows);
    entries.extend(from_installed(&mac));
    entries.push(manual("Tool", "https://example.com/tool").unwrap());
    let text = write(&Bundle { schema_version: SCHEMA_VERSION, created: String::new(), entries, rest: Rest::new() });
    let opened = read(&text).unwrap().bundle.entries;
    let linux = Sources::on(crate::system::System::Linux);
    let marks: Vec<_> = opened.iter().map(|e| (e.problem(linux, &[]), e.installs_as(linux, &[]))).collect();
    let none = Some("no equivalent on this system".to_string());
    assert_eq!(
        marks,
        [
            (None, Some(("flatpak", "org.mozilla.firefox"))),
            (none.clone(), None),
            (none.clone(), None),
            (None, Some(("flatpak", "org.videolan.VLC"))),
            (none, None),
            (None, None),
        ]
    );
}

#[test]
fn windows_and_macos_match_another_systems_entries_through_the_same_table() {
    let (windows, mac) = (Sources::on(crate::system::System::Windows), Sources::on(crate::system::System::MacOs));
    let cask = package("cask", "firefox");
    assert_eq!((cask.problem(windows, &[]), cask.installs_as(windows, &[])), (None, Some(("winget", "Mozilla.Firefox"))));
    let flatpak = package("flatpak", "org.gimp.GIMP");
    assert_eq!((flatpak.problem(mac, &[]), flatpak.installs_as(mac, &[])), (None, Some(("cask", "gimp"))));
    let native = package("packagekit", "vlc");
    assert_eq!((native.problem(windows, &[]), native.installs_as(windows, &[])), (None, Some(("winget", "VideoLAN.VLC"))));
    let unknown = package("flatpak", "org.example.Tool");
    assert_eq!((unknown.problem(mac, &[]), unknown.installs_as(mac, &[])), (Some("no equivalent on this system".to_string()), None));
    let winget = package("winget", "Mozilla.Firefox");
    assert_eq!(winget.installs_as(windows, &[]), Some(("winget", "Mozilla.Firefox")), "its own catalog first");
}

#[test]
fn a_manual_entry_needs_a_name_and_a_web_link() {
    assert_eq!(manual(" Tool ", " https://example.com/x "), Ok(Entry::Manual { name: "Tool".into(), url: "https://example.com/x".into(), rest: Rest::new() }));
    assert!(manual("", "https://example.com").is_err());
    assert!(manual("Tool", "example.com").is_err());
    assert!(manual("Tool", "javascript:alert(1)").is_err());
    assert!(manual("Tool", "https://exa mple.com").is_err());
}

#[test]
fn the_creation_time_is_utc_and_sortable() {
    assert_eq!(timestamp(0), "1970-01-01T00:00:00Z");
    assert_eq!(timestamp(1_795_000_000), "2026-11-18T11:06:40Z");
}
