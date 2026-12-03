//! The Windows Drivers adapter's pure listing helpers: matching a driver's
//! image to the loaded-module list, decoding the service manager's types,
//! start types and dependency lists, and filling in Windows' defaults for
//! the two security settings. They hold no system call, so they are also
//! compiled for tests and checked on every system; only the Windows
//! adapter (`windows.rs`) uses them.

use super::engine::{KernelKind, Reading};

/// Shipped with Windows: the maker is Microsoft, in any case. Driver store
/// packages from any other maker, an unnamed one included, are third party.
pub fn shipped_with_windows(maker: &str) -> bool {
    maker.trim().to_lowercase().starts_with("microsoft")
}

/// A device or kernel driver of a named maker other than Microsoft: third
/// party. One without a maker is not counted as third party.
pub fn third_party_on_windows(maker: &str) -> bool {
    !maker.is_empty() && !shipped_with_windows(maker)
}

/// One image of the loaded-module list: its full path, size and load order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedModule {
    pub path: String,
    pub size: u64,
    pub index: u32,
}

/// A path as compared: lowercase, without the `\??\` prefix, `\SystemRoot`
/// spelled out as the Windows folder.
pub fn normal_path(path: &str, windir: &str) -> String {
    let p = path.trim().to_lowercase().replace('/', "\\");
    let p = p.strip_prefix(r"\??\").unwrap_or(&p);
    match p.strip_prefix(r"\systemroot") {
        Some(rest) => format!("{}{rest}", windir.to_lowercase()),
        None => p.to_string(),
    }
}

/// The loaded module of a driver image: matched by full path; by file name
/// only when the image path has no folder and one module has that name, so
/// two files with one name in different folders never share a size.
pub fn find_module<'a>(modules: &'a [LoadedModule], image_path: &str, windir: &str) -> Option<&'a LoadedModule> {
    let want = normal_path(image_path, windir);
    if let Some(m) = modules.iter().find(|m| normal_path(&m.path, windir) == want) {
        return Some(m);
    }
    if want.contains('\\') {
        return None;
    }
    let mut same = modules.iter().filter(|m| normal_path(&m.path, windir).rsplit('\\').next() == Some(want.as_str()));
    match (same.next(), same.next()) {
        (Some(m), None) => Some(m),
        _ => None,
    }
}

/// The kind of a driver service from its service type bits.
pub fn kernel_kind_from_type(service_type: u32) -> KernelKind {
    match service_type {
        t if t & 2 != 0 => KernelKind::FileSystem,
        t if t & 1 != 0 => KernelKind::Kernel,
        t if t & 8 != 0 => KernelKind::Other("Recognizer"),
        t if t & 4 != 0 => KernelKind::Other("Adapter"),
        _ => KernelKind::Kernel,
    }
}

/// Splits a service's dependency list (UTF-16 strings, each ended by a nul, the list
/// ended by an empty string) into (services, load order groups). A group
/// is written with the prefix '+' (SC_GROUP_IDENTIFIER).
pub fn parse_dependencies(units: &[u16]) -> (Vec<String>, Vec<String>) {
    let (mut services, mut groups) = (Vec::new(), Vec::new());
    for entry in units.split(|&u| u == 0) {
        if entry.is_empty() {
            break;
        }
        let text = String::from_utf16_lossy(entry);
        match text.strip_prefix('+') {
            Some(group) => groups.push(group.to_string()),
            None => services.push(text),
        }
    }
    (services, groups)
}

/// The start type shown for a service start code; "Unknown" when the configuration was not read.
pub fn start_type_name(code: Option<u32>) -> &'static str {
    match code {
        Some(0) => "Boot",
        Some(1) => "System",
        Some(2) => "Automatic",
        Some(3) => "Manual",
        Some(4) => "Disabled",
        _ => "Unknown",
    }
}

/// Memory integrity with Windows' own default filled in: as Windows
/// Security shows it, a missing value (or key, `None`) means it was never
/// turned on, so it is off.
pub fn memory_integrity_reading(raw: Option<Reading>) -> Reading {
    raw.unwrap_or(Reading::Value(0))
}

/// The first Windows build (11 22H2) on which Microsoft turns the
/// vulnerable-driver blocklist on by default.
pub const BLOCKLIST_ON_BY_DEFAULT_FROM_BUILD: u32 = 22621;

/// The blocklist's reading with Windows' own default filled in: a missing
/// value (`None`) means On from build 22621 and Off before it. `build` is
/// only asked when the value is missing; a build that cannot be read leaves
/// the value unreadable rather than guessed.
pub fn blocklist_reading(raw: Option<Reading>, build: impl FnOnce() -> Result<u32, String>) -> Reading {
    match raw {
        None => match build() {
            Ok(b) if b >= BLOCKLIST_ON_BY_DEFAULT_FROM_BUILD => Reading::Value(1),
            Ok(_) => Reading::Value(0),
            Err(why) => Reading::Failed(format!("The Windows build could not be read: {why}")),
        },
        Some(read) => read,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::drivers::engine::{setting_of, Setting};

    #[test]
    fn microsoft_in_any_case_is_shipped_with_windows_and_every_other_maker_is_third_party() {
        assert!(shipped_with_windows("Microsoft") && shipped_with_windows("MICROSOFT WINDOWS") && shipped_with_windows("microsoft corporation"));
        assert!(!shipped_with_windows("Realtek") && !shipped_with_windows(""), "an unnamed store package is not Microsoft's");
        assert!(!third_party_on_windows("") && !third_party_on_windows("Microsoft Corporation"));
        assert!(third_party_on_windows("Oracle Corporation") && third_party_on_windows("Apple Inc."));
    }

    #[test]
    fn same_file_name_in_two_folders_gets_its_own_module() {
        let m = |path: &str, size, index| LoadedModule { path: path.into(), size, index };
        let mods = [m(r"\SystemRoot\system32\drivers\a.sys", 10, 1), m(r"\??\D:\other\a.sys", 20, 2)];
        let win = r"C:\Windows";
        assert_eq!(find_module(&mods, r"C:\Windows\System32\drivers\a.sys", win).map(|m| (m.size, m.index)), Some((10, 1)));
        assert_eq!(find_module(&mods, r"D:\Other\a.sys", win).map(|m| (m.size, m.index)), Some((20, 2)));
        assert_eq!(find_module(&mods, r"E:\x\a.sys", win), None, "no guess by name when the folder differs");
    }

    #[test]
    fn a_lone_module_is_found_by_name_when_the_path_has_no_folder() {
        let mods = [LoadedModule { path: r"\SystemRoot\system32\ntoskrnl.exe".into(), size: 9, index: 0 }];
        assert_eq!(find_module(&mods, "ntoskrnl.exe", r"C:\Windows").map(|m| m.size), Some(9));
    }

    #[test]
    fn an_unread_configuration_shows_unknown() {
        assert_eq!(start_type_name(None), "Unknown");
        assert_eq!(start_type_name(Some(3)), "Manual");
        assert_eq!(start_type_name(Some(2)), "Automatic");
    }

    #[test]
    fn every_service_type_has_its_own_kind() {
        assert_eq!(kernel_kind_from_type(1).label(), "Kernel");
        assert_eq!(kernel_kind_from_type(2).label(), "File system");
        assert_eq!(kernel_kind_from_type(8).label(), "Recognizer");
        assert_eq!(kernel_kind_from_type(4).label(), "Adapter");
        assert_eq!(kernel_kind_from_type(2 | 8).label(), "File system");
    }

    #[test]
    fn dependencies_split_into_services_and_groups() {
        // '#' stands for the nul that ends each string; the list ends with an empty string.
        let units: Vec<u16> = "+Base#Tcpip#Ndis##".encode_utf16().map(|u| if u == 0x23 { 0 } else { u }).collect();
        let (s, g) = parse_dependencies(&units);
        assert_eq!(s, ["Tcpip", "Ndis"]);
        assert_eq!(g, ["Base"]);
        assert_eq!(parse_dependencies(&[0, 0]), (vec![], vec![]));
        assert_eq!(parse_dependencies(&[]), (vec![], vec![]));
    }

    #[test]
    fn a_missing_memory_integrity_value_is_off_as_windows_security_shows_it() {
        assert_eq!(setting_of(&memory_integrity_reading(None)), Setting::Off);
        assert_eq!(setting_of(&memory_integrity_reading(Some(Reading::Value(1)))), Setting::On);
        assert_eq!(setting_of(&memory_integrity_reading(Some(Reading::Value(0)))), Setting::Off);
        assert_eq!(setting_of(&memory_integrity_reading(Some(Reading::Value(7)))), Setting::Unreadable, "an unknown value is not guessed");
        assert_eq!(
            setting_of(&memory_integrity_reading(Some(Reading::Failed("access is denied".into())))),
            Setting::Unreadable,
            "a failed read is not off"
        );
    }

    #[test]
    fn a_missing_blocklist_value_is_on_from_windows_11_22h2_and_off_before() {
        let missing = |build: Result<u32, String>| blocklist_reading(None, || build);
        assert_eq!(setting_of(&missing(Ok(22621))), Setting::On);
        assert_eq!(setting_of(&missing(Ok(26100))), Setting::On);
        assert_eq!(setting_of(&missing(Ok(22000))), Setting::Off, "Windows 11 21H2");
        assert_eq!(setting_of(&missing(Ok(19045))), Setting::Off, "Windows 10");
    }

    #[test]
    fn a_missing_blocklist_value_with_an_unreadable_build_is_not_guessed() {
        let raw = blocklist_reading(None, || Err("access is denied".into()));
        assert_eq!(raw, Reading::Failed("The Windows build could not be read: access is denied".into()));
        assert_eq!(setting_of(&raw), Setting::Unreadable);
    }

    #[test]
    fn a_blocklist_value_that_exists_never_asks_for_the_build() {
        for raw in [Reading::Value(1), Reading::Value(0), Reading::Value(7), Reading::Failed("denied".into())] {
            assert_eq!(blocklist_reading(Some(raw.clone()), || panic!("the build is not needed")), raw);
        }
    }
}
