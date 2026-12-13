//! Tests for `crate::platform::winget`.

use super::*;

const LIST: &str = "   - \r   \\ \rName                       Id                               Version   Available Source\n\
-------------------------------------------------------------------------------------------\n\
AMD Chipset Software       ARP\\Machine\\X86\\AMD_Chipse       7.06.24\n\
Antigravity 2.5.0          Google.Antigravity               2.5.0     2.32.1    winget\n\
Canva                      XP8K17RNMM8MTN                   1.119.0   1.128.0   msstore\n\
Xbox TCUI                  MSIX\\Xbox.TCUI_1.24_x64__8       1.24.1\n";

/// The add-ons' sources (src/addons and below), without their tests.
fn addon_sources() -> Vec<(std::path::PathBuf, String)> {
    fn walk(dir: &std::path::Path, out: &mut Vec<(std::path::PathBuf, String)>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            // A module's tests in their own file (`tests.rs`, `tests/`) are not shipped.
            if path.file_name().is_some_and(|f| f == "tests" || f == "tests.rs") {
                continue;
            }
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                let production = text.split("#[cfg(test)]\nmod tests").next().unwrap_or_default().split("#[cfg(test)]\r\nmod tests").next().unwrap_or_default().to_string();
                out.push((path, production));
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
    walk(&root.join("addons"), &mut out);
    out.push((root.join("addons.rs"), std::fs::read_to_string(root.join("addons.rs")).unwrap().split("#[cfg(test)]").next().unwrap().to_string()));
    out
}

#[test]
fn no_addon_reads_winget_tables_or_names_its_exit_codes_itself() {
    let sources = addon_sources();
    assert!(sources.len() > 20, "the add-ons' sources were found");
    for (path, text) in sources {
        for (pattern, what) in [("0x8A15", "a winget exit code"), ("0x8a15", "a winget exit code"), ("c == '-')", "winget's table header line")] {
            assert!(!text.contains(pattern), "{} has {what} of its own ({pattern:?}): use platform::winget", path.display());
        }
    }
}

#[test]
fn the_source_list_gives_the_registered_catalogs() {
    let three = "Name    Argument                                      Explicit\r\n\
--------------------------------------------------------------\r\n\
msstore https://storeedgefd.dsx.mp.microsoft.com/v9.0 false\r\n\
winget  https://cdn.winget.microsoft.com/cache        false\r\n";
    assert_eq!(parse_source_list(three), ["msstore", "winget"]);
    let two = "Name   Argument\n----------------------------------------\nwinget https://cdn.winget.microsoft.com/cache\n";
    assert_eq!(parse_source_list(two), ["winget"], "older winget prints no Explicit column");
    assert!(parse_source_list("There are no sources configured.").is_empty());
}

#[test]
fn reads_the_list_table() {
    let rows = parse_winget_table(LIST);
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[1], WingetRow { name: "Antigravity 2.5.0".into(), id: "Google.Antigravity".into(), version: "2.5.0".into(), available: "2.32.1".into(), source: "winget".into() });
    assert_eq!(rows[2].source, "msstore");
    assert_eq!(rows[0].available, "");
}

// `winget search vlc` in English: the Match column appears because some
// rows matched by tag or moniker; long ids end with "…".
const SEARCH_EN: &str = "\r   - \r   \\ \rName                           Id                               Version     Match           Source\n\
-------------------------------------------------------------------------------------------------------\n\
VLC media player               VideoLAN.VLC                     3.0.21      Moniker: vlc    winget\n\
VLC Skins Pack                 SomeVendor.VeryLongPackageName.…  1.2         Tag: vlc        winget\n\
VLC UWP                        9NBLGGH4VVNH                     Unknown                     msstore\n";

#[test]
fn reads_the_search_table_in_english_with_match_and_truncated_ids() {
    let rows = parse_search_table(SEARCH_EN);
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows[0],
        SearchRow { name: "VLC media player".into(), id: "VideoLAN.VLC".into(), version: "3.0.21".into(), matched: "Moniker: vlc".into(), source: "winget".into(), truncated: false }
    );
    assert_eq!(rows[1].id, "SomeVendor.VeryLongPackageName.\u{2026}");
    assert!(rows[1].truncated);
    assert_eq!(rows[1].matched, "Tag: vlc");
    assert_eq!((rows[2].matched.as_str(), rows[2].source.as_str(), rows[2].truncated), ("", "msstore", false));
}

// The same search in Italian, from one source only: no Source column.
const SEARCH_IT: &str = "Nome                Id                  Versione    Corrispondenza\n\
---------------------------------------------------------------------\n\
VLC media player    VideoLAN.VLC        3.0.21      Moniker: vlc\n\
Lettore VLC Pro     Contoso.VlcPlayerP\u{2026}  2.0         Tag: vlc\n";

#[test]
fn reads_the_search_table_in_italian_without_a_source_column() {
    let rows = parse_search_table(SEARCH_IT);
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0].id.as_str(), rows[0].version.as_str(), rows[0].matched.as_str(), rows[0].source.as_str()), ("VideoLAN.VLC", "3.0.21", "Moniker: vlc", ""));
    assert_eq!(rows[1].name, "Lettore VLC Pro");
    assert!(rows[1].truncated);
}

#[test]
fn a_search_without_a_match_column_reads_the_source() {
    let text = "Nome             ID              Versione  Origine\n\
---------------------------------------------------\n\
7-Zip            7zip.7zip       24.09     winget\n";
    let rows = parse_search_table(text);
    assert_eq!(rows, vec![SearchRow { name: "7-Zip".into(), id: "7zip.7zip".into(), version: "24.09".into(), source: "winget".into(), ..Default::default() }]);
}

#[test]
fn wide_characters_take_two_columns() {
    // "微信" is four columns wide: the cells after it start where the
    // header says, not two characters later.
    let text = "Name        Id                Version  Source\n\
---------------------------------------------\n\
\u{5FAE}\u{4FE1}        Tencent.WeChat    3.9.12   winget\n\
\u{4E2D}\u{6587}\u{8F93}\u{5165}\u{6CD5}    Sogou.\u{2026}           13.0     winget\n";
    let rows = parse_search_table(text);
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0].name.as_str(), rows[0].id.as_str(), rows[0].version.as_str(), rows[0].source.as_str()), ("\u{5FAE}\u{4FE1}", "Tencent.WeChat", "3.9.12", "winget"));
    assert_eq!((rows[1].id.as_str(), rows[1].version.as_str(), rows[1].truncated), ("Sogou.\u{2026}", "13.0", true));
}

#[test]
fn a_header_in_wide_characters_gives_display_columns() {
    let text = "\u{540D}\u{79F0}        ID                \u{7248}\u{672C}\n\
------------------------------------------\n\
\u{5FAE}\u{4FE1}        Tencent.WeChat    3.9.12\n";
    let rows = parse_winget_table(text);
    assert_eq!((rows[0].name.as_str(), rows[0].id.as_str(), rows[0].version.as_str()), ("\u{5FAE}\u{4FE1}", "Tencent.WeChat", "3.9.12"));
}

#[test]
fn rows_match_apps_by_key_then_by_name_and_version() {
    let apps = [
        InstalledEntry { key: "HKLM32\\AMD_Chipset_IODrivers", name: "AMD Chipset Software", version: "" },
        InstalledEntry { key: "HKCU\\Antigravity", name: "Antigravity 2.5.0", version: "2.5.0" },
        InstalledEntry { key: "MSIX\\Xbox.TCUI_1.24_x64__8", name: "Xbox TCUI", version: "1.24.1" },
        InstalledEntry { key: "HKLM\\Dup1", name: "Dup", version: "1.0" },
        InstalledEntry { key: "HKLM\\Dup2", name: "Dup", version: "2.0" },
    ];
    let rows = vec![
        WingetRow { name: "AMD Chipset Software".into(), id: "ARP\\Machine\\X86\\AMD_Chipset_IODrivers".into(), ..Default::default() },
        WingetRow { name: "Antigravity 2.5.0".into(), id: "Google.Antigravity".into(), version: "2.5.0".into(), ..Default::default() },
        WingetRow { name: "Xbox TCUI".into(), id: "MSIX\\Xbox.TCUI_1.24_x64__8".into(), ..Default::default() },
        WingetRow { name: "Dup".into(), id: "V.Dup".into(), version: "2.0".into(), ..Default::default() },
        WingetRow { name: "Dup".into(), id: "V.Dup".into(), version: "9.9".into(), ..Default::default() },
        WingetRow { name: "Nobody".into(), id: "V.Nobody".into(), ..Default::default() },
    ];
    assert_eq!(match_rows(&apps, &rows), vec![Some(0), Some(1), Some(2), Some(4), Some(3), None]);
}

#[test]
fn output_keeps_the_last_real_lines() {
    let text = "Found Foo [Vendor.Foo] Version 2.0\r\n   - \r   \\ \r\n  \u{2588}\u{2588}\u{2588}\u{2592}\u{2592}  1.00 MB / 2.00 MB\r  \u{2588}\u{2588}\u{2588}\u{2588}\u{2588}  2.00 MB / 2.00 MB\r\n\nSuccessfully verified installer hash\nStarting package install...\nSuccessfully installed\n";
    assert_eq!(last_lines(text, 12), "Found Foo [Vendor.Foo] Version 2.0\nSuccessfully verified installer hash\nStarting package install...\nSuccessfully installed");
    assert_eq!(last_lines(text, 2), "Starting package install...\nSuccessfully installed");
    assert_eq!(last_lines("", 5), "");
}

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn names_join_with_commas_and_and() {
    assert_eq!(join_names(&[]), "");
    assert_eq!(join_names(&names(&["A"])), "A");
    assert_eq!(join_names(&names(&["A", "B", "C"])), "A, B and C");
}

/// A winget HRESULT as the exit code a process returns.
fn hresult(code: u32) -> i32 {
    code as i32
}

#[test]
fn exit_codes_fall_into_classes() {
    assert_eq!(classify(0), ExitClass::Installed);
    assert_eq!(classify(3010), ExitClass::InstalledRestart);
    assert_eq!(classify(1641), ExitClass::InstalledRestart);
    assert_eq!(classify(hresult(0x8A15_0109)), ExitClass::InstalledRestart);
    assert_eq!(classify(1602), ExitClass::Cancelled);
    assert_eq!(classify(hresult(0x8A15_010C)), ExitClass::Cancelled);
    assert_eq!(classify(hresult(0x8A15_002B)), ExitClass::Skipped("no applicable update found"));
    assert_eq!(classify(hresult(0x8A15_0061)), ExitClass::Skipped("a version of the package is already installed"));
    assert_eq!(classify(hresult(0x8A15_0068)), ExitClass::Skipped("the package has a pin that prevents upgrade"));
    assert_eq!(classify(1618), ExitClass::Failed);
    assert_eq!(classify(hresult(0x8A15_0102)), ExitClass::Failed);
    assert_eq!(classify(hresult(0x8A15_0010)), ExitClass::Failed);
    assert_eq!(classify(1), ExitClass::Failed);
}

#[test]
fn exit_codes_read_as_words_with_the_raw_code() {
    assert_eq!(describe(hresult(0x8A15_0101)), "the app is running; close it and try again (0x8A150101)");
    assert_eq!(describe(hresult(0x8A15_002B)), "no applicable update found (0x8A15002B)");
    // The two labels checked against winget's table.
    assert_eq!(describe(hresult(0x8A15_0061)), "a version of the package is already installed (0x8A150061)");
    assert_eq!(describe(hresult(0x8A15_0010)), "no installer of the package fits this PC (0x8A150010)");
    // A code only the full table knows, words as winget documents them.
    assert_eq!(describe(hresult(0x8A15_0105)), "there's no more space on your PC. Make space, then try again (0x8A150105)");
    assert_eq!(describe(1618), "another installation is in progress (1618)");
    assert_eq!(describe(3010), "restart Windows to finish (3010)");
}

#[test]
fn an_unknown_winget_code_reads_as_a_winget_code_in_hex() {
    assert_eq!(describe(hresult(0x8A15_0FFF)), "winget code 0x8A150FFF");
    assert_eq!(classify(hresult(0x8A15_0FFF)), ExitClass::Failed);
}

#[test]
fn an_unknown_code_outside_winget_reads_as_a_plain_exit_code() {
    assert_eq!(describe(1603), "exit code 1603");
    assert_eq!(describe(1), "exit code 1");
    assert_eq!(describe(-1), "exit code -1");
    assert_eq!(classify(1603), ExitClass::Failed);
}

#[test]
fn an_upgrade_with_a_different_install_technology_is_skipped() {
    assert_eq!(classify(hresult(0x8A15_008E)), ExitClass::Skipped("an upgrade is available but uses a different install technology than the current installation"));
}

#[test]
fn every_documented_code_has_words_once() {
    assert!(CODES.len() > 200);
    assert!(CODES.iter().all(|(_, w)| !w.is_empty()));
    let unique: std::collections::HashSet<u32> = CODES.iter().map(|(c, _)| *c).collect();
    assert_eq!(unique.len(), CODES.len(), "every code once");
}

#[test]
fn descriptions_start_lower_case_unless_with_an_acronym() {
    for (code, w) in CODES {
        let first = w.split(' ').next().unwrap_or_default();
        let acronym = first.len() > 1 && first.chars().all(|c| c.is_ascii_uppercase());
        assert!(acronym || !w.starts_with(|c: char| c.is_uppercase()), "0x{code:08X}: {w}");
    }
}
