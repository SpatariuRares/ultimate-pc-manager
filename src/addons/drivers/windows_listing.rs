//! The Windows Drivers adapter's pure listing helpers: matching a driver's
//! image to the loaded-module list, decoding the service manager's types,
//! start types and dependency lists, filling in Windows' defaults for the
//! two security settings, and reading the driver store from pnputil's XML. They hold no system call, so they are also
//! compiled for tests and checked on every system; only the Windows
//! adapter (`windows.rs`) uses them.

use super::engine::{KernelKind, Reading};
use super::store::{StoreDevice, StorePackage};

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
        t if t & 8 != 0 => KernelKind::Other("drivers.kind.recognizer"),
        t if t & 4 != 0 => KernelKind::Other("drivers.kind.adapter"),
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
        Some(0) => "drivers.startType.boot",
        Some(1) => "drivers.startType.system",
        Some(2) => "drivers.startType.automatic",
        Some(3) => "drivers.startType.manual",
        Some(4) => "drivers.startType.disabled",
        _ => "drivers.startType.unknown",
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

// ---------------------------------------------------------- driver store

/// Reads the driver store from `pnputil /enum-drivers /devices /format xml`
/// into packages, in the tool's order: parsed from the XML, never from
/// localised text. Reading needs no administrator rights.
pub fn parse_store(xml: &str) -> Result<Vec<StorePackage>, String> {
    let root = parse_xml(xml).map_err(|e| format!("pnputil did not return the driver store as XML ({e})"))?;
    if root.name != "PnpUtil" {
        return Err(format!("pnputil did not return the driver store as XML (found <{}>)", root.name));
    }
    let mut out = Vec::new();
    for d in root.children.iter().filter(|c| c.name == "Driver") {
        let published = d.attr("DriverName").ok_or("a driver package has no name in pnputil's output")?;
        let text = |name: &str| d.child(name).map(|c| c.text.trim().to_string()).unwrap_or_default();
        let (date, version) = split_version(&text("DriverVersion"));
        let devices = d
            .child("Devices")
            .map(|devs| {
                devs.children
                    .iter()
                    .filter(|c| c.name == "Device")
                    .map(|dev| StoreDevice {
                        instance_id: dev.attr("InstanceId").unwrap_or_default().to_string(),
                        name: dev.child("DeviceDescription").map(|c| c.text.trim().to_string()).unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.push(StorePackage {
            published: published.to_string(),
            original: text("OriginalName"),
            third_party: !shipped_with_windows(&text("ProviderName")),
            provider: text("ProviderName"),
            class: text("ClassName"),
            version,
            date,
            signer: text("SignerName"),
            devices,
            size: None,
        });
    }
    Ok(out)
}

/// "10/28/2024 24.30.0.2" -> ("2024-10-28", "24.30.0.2"). The tool writes
/// month/day/year; a first number above 12 can only be a day. A date that
/// cannot be read leaves the date empty and the text as the version.
fn split_version(s: &str) -> (String, String) {
    let Some((date, version)) = s.split_once(' ') else { return (String::new(), s.to_string()) };
    let parts: Vec<u32> = date.split('/').filter_map(|p| p.parse().ok()).collect();
    match parts[..] {
        [a, b, y] if date.matches('/').count() == 2 && y >= 1000 => {
            let (m, d) = if a > 12 { (b, a) } else { (a, b) };
            if (1..=12).contains(&m) && (1..=31).contains(&d) {
                return (format!("{y:04}-{m:02}-{d:02}"), version.trim().to_string());
            }
            (String::new(), s.to_string())
        }
        _ => (String::new(), s.to_string()),
    }
}

// ----------------------------------------------------- pnputil's XML

/// An element of the tool's XML: the part of the format the tool writes.
#[derive(Debug, Default)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    text: String,
    children: Vec<Node>,
}

impl Node {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }
}

/// `&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;` and numeric references.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let decoded = rest.find(';').and_then(|end| {
            let name = &rest[1..end];
            let ch = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => name
                    .strip_prefix("#x")
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            };
            ch.map(|c| (c, end))
        });
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The attributes of a start tag's text after the element name.
fn parse_attrs(mut s: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    loop {
        s = s.trim_start();
        if s.is_empty() {
            return Ok(out);
        }
        let eq = s.find('=').ok_or("an attribute has no value")?;
        let name = s[..eq].trim().to_string();
        let after = s[eq + 1..].trim_start();
        let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'').ok_or("an attribute value is not quoted")?;
        let end = after[1..].find(quote).ok_or("an attribute value is not closed")?;
        out.push((name, unescape(&after[1..1 + end])));
        s = &after[end + 2..];
    }
}

fn parse_xml(src: &str) -> Result<Node, String> {
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;
    let mut rest = src.trim_start_matches('\u{feff}');
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            if stack.is_empty() && rest.trim().is_empty() {
                break;
            }
            return Err(if stack.is_empty() { "the text is not XML".into() } else { "the document ends early".into() });
        };
        let (text, tail) = rest.split_at(lt);
        match stack.last_mut() {
            Some(top) => top.text.push_str(&unescape(text)),
            None if !text.trim().is_empty() => return Err("the text is not XML".into()),
            None => {}
        }
        rest = tail;
        if let Some(r) = rest.strip_prefix("<?") {
            rest = &r[r.find("?>").ok_or("a declaration is not closed")? + 2..];
        } else if let Some(r) = rest.strip_prefix("<!--") {
            rest = &r[r.find("-->").ok_or("a comment is not closed")? + 3..];
        } else if let Some(r) = rest.strip_prefix("<![CDATA[") {
            let end = r.find("]]>").ok_or("a CDATA section is not closed")?;
            if let Some(top) = stack.last_mut() {
                top.text.push_str(&r[..end]);
            }
            rest = &r[end + 3..];
        } else if let Some(r) = rest.strip_prefix("</") {
            let end = r.find('>').ok_or("an end tag is not closed")?;
            let node = stack.pop().ok_or("an end tag has no start tag")?;
            if node.name != r[..end].trim() {
                return Err(format!("<{}> is closed by </{}>", node.name, r[..end].trim()));
            }
            rest = &r[end + 1..];
            match stack.last_mut() {
                Some(parent) => parent.children.push(node),
                None => root = Some(node),
            }
        } else {
            let r = &rest[1..];
            let end = r.find('>').ok_or("a tag is not closed")?;
            let (inner, empty) = match r[..end].strip_suffix('/') {
                Some(i) => (i, true),
                None => (&r[..end], false),
            };
            let name_end = inner.find(char::is_whitespace).unwrap_or(inner.len());
            let node = Node { name: inner[..name_end].to_string(), attrs: parse_attrs(&inner[name_end..])?, ..Node::default() };
            rest = &r[end + 1..];
            if empty {
                match stack.last_mut() {
                    Some(parent) => parent.children.push(node),
                    None => root = Some(node),
                }
            } else {
                stack.push(node);
            }
        }
    }
    if !stack.is_empty() {
        return Err("the document ends early".into());
    }
    root.ok_or_else(|| "the text is not XML".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::drivers::engine::{setting_of, Setting};

    /// `pnputil /enum-drivers /devices /format xml` on a real PC, cut down to
    /// 16 packages and with the devices' serial numbers replaced.
    const REAL: &str = include_str!("fixtures/pnputil-enum-drivers.xml");

    fn real() -> Vec<StorePackage> {
        parse_store(REAL).expect("the recorded output parses")
    }

    fn package<'a>(list: &'a [StorePackage], published: &str) -> &'a StorePackage {
        list.iter().find(|p| p.published == published).unwrap_or_else(|| panic!("{published} is in the recording"))
    }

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
        assert_eq!(crate::i18n::t(start_type_name(None)), "Unknown");
        assert_eq!(crate::i18n::t(start_type_name(Some(3))), "Manual");
        assert_eq!(crate::i18n::t(start_type_name(Some(2))), "Automatic");
    }

    #[test]
    fn every_service_type_has_its_own_kind() {
        assert_eq!(crate::i18n::t(kernel_kind_from_type(1).label()), "Kernel");
        assert_eq!(crate::i18n::t(kernel_kind_from_type(2).label()), "File system");
        assert_eq!(crate::i18n::t(kernel_kind_from_type(8).label()), "Recognizer");
        assert_eq!(crate::i18n::t(kernel_kind_from_type(4).label()), "Adapter");
        assert_eq!(crate::i18n::t(kernel_kind_from_type(2 | 8).label()), "File system");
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

    #[test]
    fn the_recorded_output_reads_every_column_of_a_package() {
        let list = real();
        assert_eq!(list.len(), 16);
        let p = package(&list, "oem50.inf");
        assert_eq!(p.original, "axusbeth.inf");
        assert_eq!(p.provider, "ASIX");
        assert_eq!(p.class, "Net");
        assert_eq!(p.version, "4.20.2.0");
        assert_eq!(p.date, "2026-10-12");
        assert_eq!(p.signer, "Microsoft Windows Hardware Compatibility Publisher");
        assert_eq!(p.devices, vec![StoreDevice { instance_id: r"USB\VID_0B95&PID_1790\0".into(), name: "ASIX USB to Gigabit Ethernet Family Adapter".into() }]);
    }

    #[test]
    fn a_package_without_devices_has_none_and_one_with_several_has_them_all() {
        let list = real();
        assert!(package(&list, "oem185.inf").devices.is_empty());
        assert_eq!(package(&list, "oem176.inf").devices.len(), 4);
    }

    #[test]
    fn text_that_is_not_xml_is_an_error_not_an_empty_store() {
        let usage = "PNPUTIL [/add-driver <...> | /delete-driver <...> |\n         /export-driver <...>]\n";
        assert!(parse_store(usage).unwrap_err().contains("did not return the driver store as XML"));
        assert!(parse_store("").is_err());
        assert!(parse_store("<PnpUtil><Driver DriverName=\"oem1.inf\"></PnpUtil>").is_err(), "mismatched tags");
        assert!(parse_store("<Other/>").is_err(), "another document");
    }

    #[test]
    fn an_empty_store_is_an_empty_list() {
        assert_eq!(parse_store(r#"<?xml version="1.0" encoding="utf-8"?><PnpUtil Version="10"/>"#).unwrap(), Vec::new());
        assert_eq!(parse_store("<PnpUtil></PnpUtil>").unwrap(), Vec::new());
    }

    #[test]
    fn entities_comments_and_cdata_are_read() {
        let xml = "<PnpUtil><!-- c --><Driver DriverName=\"oem1.inf\"><ProviderName>A &amp; B &lt;C&gt; &#65;&#x42;</ProviderName><SignerName><![CDATA[x <y>]]></SignerName></Driver></PnpUtil>";
        let p = &parse_store(xml).unwrap()[0];
        assert_eq!(p.provider, "A & B <C> AB");
        assert_eq!(p.signer, "x <y>");
    }

    #[test]
    fn the_date_is_month_day_year_and_never_guessed_wrong() {
        assert_eq!(split_version("10/28/2024 24.30.0.2"), ("2024-10-28".into(), "24.30.0.2".into()));
        assert_eq!(split_version("28/10/2024 1.0"), ("2024-10-28".into(), "1.0".into()), "a first number above 12 is a day");
        assert_eq!(split_version("garbage"), (String::new(), "garbage".into()));
        assert_eq!(split_version("13/40/2024 1.0"), (String::new(), "13/40/2024 1.0".into()));
        assert_eq!(split_version(""), (String::new(), String::new()));
    }
}
