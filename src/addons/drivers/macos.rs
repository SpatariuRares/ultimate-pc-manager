//! The macOS Drivers adapter: what extends the system.
//!
//! - Devices: the hardware profile (`system_profiler -json`) of the USB,
//!   Thunderbolt and PCI buses. The Mac's own buses and controllers are
//!   built in; a device from another maker is a third-party one.
//! - Kernel: the loaded kernel extensions (`kmutil showloaded`) and the
//!   installed system extensions (`systemextensionsctl list`), with their
//!   bundle id, version and state. Each one's bundle is looked up in the
//!   extension folders, so its signer can be checked.
//! - Security: System Integrity Protection and Gatekeeper, from their
//!   status tools (the System Info facts' reader).
//! - Signatures: the Security framework's static-code check of the bundle.
//!
//! The driver store and the file-system minifilters are Windows facilities:
//! the adapter answers them explicitly as unavailable, which the page hides.
//!
//! Every tool runs through the program runner taken from the add-on
//! context, read-only and with normal rights, so the conversions are tested
//! on captured output.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use super::action::{Offered, Outcome, PackageRuns, Search, Told, UpdatesInstalled};
use super::engine::{DeviceAction, DeviceDriver, KernelDriver, KernelKind, Reading, SecurityReading};
use super::filters::FilterRead;
use super::signature::Signature;
use super::store::StorePackage;
use super::DriversAdapter;
use crate::availability::{declares, unavailable_error, SystemFacility};
use crate::system_info::macos::run_text;
use crate::platform::{AddonContext, ProcessRunner};

/// The system facilities the Drivers adapter implements on a Mac: none (it
/// lists the devices from the hardware profile, which every Mac has; a Mac
/// has no driver store and no file-system minifilters).
pub const FACILITIES: &[SystemFacility] = &[];

/// The reasons the adapter names for a missing system facility here: none.
pub const REASONS: &[(SystemFacility, &str)] = &[];

/// The Drivers adapter on a Mac: it runs its tools through the runner it
/// is handed, the add-on context's in the app.
pub struct SystemAdapter {
    runner: Arc<dyn ProcessRunner>,
}

impl SystemAdapter {
    /// A Mac offers no driver action, and reads the driver store and the
    /// file-system minifilters only where [`FACILITIES`] declares them.
    pub const OFFERED: Offered = Offered {
        reads_store: declares(FACILITIES, SystemFacility::DriverStore),
        reads_filters: declares(FACILITIES, SystemFacility::FilterDrivers),
        ..Offered::NONE
    };

    /// The adapter over the add-on context's program runner.
    pub fn from_context(ctx: &AddonContext) -> Self {
        SystemAdapter { runner: ctx.runner() }
    }
}

impl DriversAdapter for SystemAdapter {
    fn offers(&self) -> Offered {
        Self::OFFERED
    }
    fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
        read_devices(self.runner.as_ref())
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        read_kernel(self.runner.as_ref(), &Folders::system())
    }
    fn security(&self) -> SecurityReading {
        read_security(self.runner.as_ref())
    }
    // A Mac has no driver store and no file-system minifilters: both are
    // answered as unavailable, which the page already hides.
    fn store(&self) -> Result<Vec<StorePackage>, String> {
        Err(unavailable_error(SystemFacility::DriverStore))
    }
    fn filters(&self) -> FilterRead {
        FilterRead::Failed(unavailable_error(SystemFacility::FilterDrivers))
    }
    fn signature(&self, path: &str) -> Signature {
        super::signature::check(path)
    }
    // A Mac offers no driver updates and this add-on changes nothing on it:
    // every action is answered as unsupported, and nothing is run.
    fn search_updates(&self, _halt: &AtomicBool) -> Search {
        Search::Unsupported
    }
    fn install_updates(&self, _ids: &[String], _restore_point: bool) -> Outcome<UpdatesInstalled> {
        Outcome::Unsupported
    }
    fn install_package(&self, _path: &str, _restore_point: bool) -> Outcome<Told> {
        Outcome::Unsupported
    }
    fn remove_packages(&self, _names: &[String], _force: bool, _restore_point: bool) -> Outcome<PackageRuns> {
        Outcome::Unsupported
    }
    fn export_packages(&self, _names: &[String], _folder: &str) -> Outcome<PackageRuns> {
        Outcome::Unsupported
    }
    fn device_action(&self, _action: DeviceAction, _instance_id: &str, _restore_point: bool) -> Outcome<Told> {
        Outcome::Unsupported
    }
    fn scan_hardware(&self) -> Outcome<Told> {
        Outcome::Unsupported
    }
    fn unload(&self, _service: &str) -> Outcome<Told> {
        Outcome::Unsupported
    }
}

// What the add-on says on macOS: a Mac has no driver updates to offer, so
// its line names what it lists.

/// What the add-on does.
pub const DESCRIPTION: &str = "Devices, kernel and system extensions, their versions and signatures.";

/// The note under its requirements in Settings › Add-ons.
pub const NEEDS: &str = "Reading the devices (the hardware profile), the loaded kernel extensions, the system extensions, \
their signatures and the security settings (SIP and Gatekeeper) needs normal rights only; nothing is changed. \
\nThe internet is used only by \"Look up on VirusTotal\", which is off by default and sends only a file's SHA-256.";

/// The hardware profile and the extension and security tools, without
/// administrator rights.
pub fn requirements() -> crate::addons::Requirements {
    crate::addons::Requirements {
        admin: false,
        network: true,
        programs: &["system_profiler", "kmutil", "systemextensionsctl", "csrutil", "spctl"],
        note: Some(NEEDS),
        ..crate::addons::Requirements::default()
    }
}

/// The tab of the drivers that come with the system.
pub const BUILTIN_TAB: &str = "Built into the Mac";

/// The Drivers page's words on macOS. A Mac has no driver store, no driver
/// updates and no placeholder date: those words are never drawn here.
pub const WORDS: super::page::PageWords = super::page::PageWords {
    kernel_drivers_tile: "Kernel and system extensions",
    kernel_third_party_tile: "Not from Apple",
    kernel_reading: "Reading the kernel and system extensions on this Mac\u{2026}",
    nothing_reported: "macOS reported no devices or extensions.",
    store_nothing_reported: "macOS reported no driver packages.",
    store_inbox_note: "Package of macOS: not offered for removal.",
    store_strip_note: "Read without administrator rights. Packages of macOS are never offered for removal.",
    shipped_with_system: None,
    driver_row: "Service",
    no_driver: None,
    update_column: "Updates",
    restart_to_finish: "Restart the Mac to finish installing drivers.",
    admin_prompt: "macOS asks for administrator permission",
    unload_asked: "macOS will be asked to stop \"{0}\".",
    updates: super::page::UpdateWords {
        check_on_open: "Check for driver updates when the page opens",
        select_hint: "Select a driver to see its details and the update offered for it.",
        all_up_to_date: "All drivers are up to date",
        check_explained: "Checking compares every driver with the updates offered. It takes up to a minute and needs no administrator rights.",
        searches: "Searches for driver updates",
        download_from: "From {0}, released {1}. {2} download.",
        also_offers: "Also offered: {0} {1}, {2}",
        older_offer: "An older {0} is offered",
        not_compared: "Not checked for updates yet.",
        newer_available: "A newer driver is offered",
        older_than_this: "The update offered, {0}, is older than this one.",
        nothing_newer: "Nothing newer is offered",
        offered_column: "Offered",
        maker_first: "Graphics drivers usually reach {0}'s site before the system's updates.",
        maker_may: "This driver is from {0}. Nothing newer is offered; the maker's site may.",
        older_confirm: "Offered: {0} ({1}).",
        install_confirm: "{0} will be downloaded and installed.",
        details_line: "Update offered: {0} ({1}, {2})",
        not_checked: "Drivers have not been checked for updates yet",
        ready_noun: "newer driver",
        update_noun: "driver update",
        install_title: "Install driver updates?",
        install_warning: None,
    },
};

/// The engine's words on macOS. A Mac offers no driver action here: only
/// the unload note can be drawn, and none names another system.
pub const ENGINE: super::engine::EngineWords = super::engine::EngineWords {
    searching: "Checking for driver updates\u{2026}",
    search_failed: "Could not check for driver updates",
    confirm_prompt: "confirm the administrator prompt",
    started_at_boot: "Not offered: macOS loaded it at boot, and the kernel refuses to stop a driver it started itself.",
    unload_asks_rights: "Needs administrator rights (macOS will ask); most drivers refuse the request while the system runs.",
    enable_consequence: "macOS starts the device again.",
    rollback_consequence: "macOS goes back to the previous driver it kept for this device.",
    system_restarts: "the Mac restarts",
    ships_with_system: "it ships with macOS",
};

/// The Security band: System Integrity Protection and Gatekeeper.
pub const SECURITY: super::engine::SecurityWords = super::engine::SecurityWords {
    first: "System Integrity Protection",
    second: "Gatekeeper",
    both_unreadable: "macOS did not tell us these settings, so we do not guess.",
    first_unreadable: "macOS did not tell us whether System Integrity Protection is on, so we do not guess.",
    second_unreadable: "macOS did not tell us whether Gatekeeper is on, so we do not guess.",
    first_off: "System Integrity Protection is off: macOS does not protect its own files and kernel from changes.",
    second_off: "Gatekeeper is off: apps from anywhere open without a check.",
    link: Some(("Open Privacy & Security", "x-apple.systempreferences:com.apple.preference.security")),
    read_only: "Read-only: change them in System Settings (SIP only from macOS Recovery).",
};

/// The hardware profile's data types the device list is read from.
const PROFILE_TYPES: [&str; 3] = ["SPUSBHostDataType", "SPThunderboltDataType", "SPPCIDataType"];

/// The connected devices, read through `runner`.
pub fn read_devices(runner: &dyn ProcessRunner) -> Result<Vec<DeviceDriver>, String> {
    let mut args = vec!["-json"];
    args.extend(PROFILE_TYPES);
    let text = run_text(runner, "system_profiler", &args).ok_or("The hardware profile (system_profiler) could not be run.")?;
    parse_devices(&text)
}

/// The kernel extensions then the system extensions, read through
/// `runner`; the bundles are looked up in `folders`. One list that cannot
/// be read does not hide the other; both failing is an error.
pub fn read_kernel(runner: &dyn ProcessRunner, folders: &Folders) -> Result<Vec<KernelDriver>, String> {
    let kexts = run_text(runner, "kmutil", &["showloaded", "--list-only", "--no-kernel-components"]).map(|t| parse_kexts(&t));
    let sysexts = run_text(runner, "systemextensionsctl", &["list"]).map(|t| parse_system_extensions(&t));
    if kexts.is_none() && sysexts.is_none() {
        return Err("The extension tools (kmutil, systemextensionsctl) could not be run.".into());
    }
    let mut rows: Vec<KernelDriver> = kexts.into_iter().chain(sysexts).flatten().collect();
    let bundles = folders.bundles();
    for row in &mut rows {
        // The same id and version: a bundle on disk may be another version
        // than the loaded one, and its signature would not be the loaded code's.
        if let Some(b) = bundles.iter().find(|b| b.id == row.service && !row.version.is_empty() && b.version == row.version) {
            row.path = b.path.to_string_lossy().into_owned();
        }
    }
    Ok(rows)
}

/// System Integrity Protection (in the first setting's place) and
/// Gatekeeper (in the second's), read through `runner`.
pub fn read_security(runner: &dyn ProcessRunner) -> SecurityReading {
    let status = crate::system_info::macos::read_security(runner);
    let reading = |on: Option<bool>, tool: &str| match on {
        Some(true) => Reading::Value(1),
        Some(false) => Reading::Value(0),
        None => Reading::Failed(format!("{tool} did not say whether it is on")),
    };
    SecurityReading { kernel_isolation: reading(status.sip, "csrutil"), signing_policy: reading(status.gatekeeper, "spctl") }
}

/// The hardware profile's devices: every entry under the USB, Thunderbolt
/// and PCI data types, nested ones included (a hub's devices).
pub fn parse_devices(json: &str) -> Result<Vec<DeviceDriver>, String> {
    let root: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("The hardware profile could not be read: {e}"))?;
    let mut out = Vec::new();
    for (kind, class) in [("SPUSBHostDataType", "USB"), ("SPThunderboltDataType", "Thunderbolt"), ("SPPCIDataType", "PCI")] {
        for item in root.get(kind).and_then(|v| v.as_array()).into_iter().flatten() {
            collect_device(item, class, &mut out);
        }
    }
    Ok(out)
}

/// The maker named for the Mac's own buses and controllers.
const APPLE: &str = "Apple";

/// Shipped with the Mac: Apple's, named "Apple" or "Apple Inc.".
fn apple(maker: &str) -> bool {
    maker.trim().to_lowercase().starts_with("apple")
}

/// An extension of Apple's own: its bundle id is under `com.apple.`.
fn apple_bundle(id: &str) -> bool {
    id.starts_with("com.apple.")
}

fn collect_device(item: &serde_json::Value, class: &str, out: &mut Vec<DeviceDriver>) {
    let text = |key: &str| item.get(key).and_then(|v| v.as_str()).map(str::trim).unwrap_or_default().to_string();
    let first = |keys: &[&str]| keys.iter().map(|k| text(k)).find(|v| !v.is_empty()).unwrap_or_default();
    let name = first(&["_name", "device_name_key", "sppci_name"]);
    let built_in = text("USBKeyHardwareType").eq_ignore_ascii_case("Built-in") || text("_name").starts_with("thunderbolt");
    let maker = first(&["USBDeviceKeyVendorName", "vendor_name_key", "sppci_vendor-name"]);
    let maker = if built_in && maker.is_empty() { APPLE.to_string() } else { maker };
    let vendor_id = first(&["USBDeviceKeyVendorID", "vendor_id_key", "sppci_vendor-id"]);
    let product_id = first(&["USBDeviceKeyProductID", "device_id_key", "sppci_device-id"]);
    let location = first(&["USBKeyLocationID", "switch_uid_key", "route_string_key", "sppci_slot_name"]);
    let driver = text("Driver");
    let hardware_id = match (vendor_id.is_empty(), product_id.is_empty()) {
        (false, false) => Some(format!("{class}\\VID_{vendor_id}&PID_{product_id}")),
        _ => None,
    };
    let pci_driver = text("sppci_driver_installed");
    out.push(DeviceDriver {
        instance_id: format!("{class}\\{}", if location.is_empty() { &name } else { &location }),
        name,
        class: class.into(),
        // Another maker's device is third party; one without a maker is not counted.
        third_party: !maker.is_empty() && !apple(&maker),
        provider: maker.clone(),
        manufacturer: maker,
        version: first(&["USBDeviceKeyProductVersion", "device_revision_key", "sppci_revision-id"]),
        service: driver,
        hardware_ids: hardware_id.into_iter().collect(),
        present: true,
        started: !pci_driver.eq_ignore_ascii_case("no"),
        ..Default::default()
    });
    for child in item.get("_items").and_then(|v| v.as_array()).into_iter().flatten() {
        collect_device(child, class, out);
    }
}

/// The loaded kernel extensions from `kmutil showloaded --list-only`: one
/// line each, `index refs address size wired bundle-id (version) uuid
/// <linked>`. Other lines (a note on the kernel variant) are skipped.
pub fn parse_kexts(text: &str) -> Vec<KernelDriver> {
    text.lines()
        .filter_map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let index: u32 = words.first()?.parse().ok()?;
            let size = u64::from_str_radix(words.get(3)?.trim_start_matches("0x"), 16).ok();
            let id = words.get(5)?.to_string();
            let version = words.get(6).and_then(|v| v.strip_prefix('(')?.strip_suffix(')')).unwrap_or_default().to_string();
            Some(KernelDriver {
                display: id.clone(),
                running: true,
                start_type: "Loaded",
                kind: if id.contains(".filesystems.") { KernelKind::FileSystem } else { KernelKind::Kernel },
                version,
                // Apple's are built in; another maker is named by its signer.
                vendor: if apple_bundle(&id) { APPLE.to_string() } else { String::new() },
                third_party: !apple_bundle(&id),
                group: "Kernel extension".into(),
                image_size: size.filter(|s| *s > 0),
                load_index: Some(index),
                service: id,
                ..Default::default()
            })
        })
        .collect()
}

/// The installed system extensions from `systemextensionsctl list`: a
/// `---` line names the category, then one tab-separated row each,
/// `enabled active team bundle-id (version) name [state]`.
pub fn parse_system_extensions(text: &str) -> Vec<KernelDriver> {
    let mut category = String::new();
    let mut out = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("---") {
            let id = rest.split_whitespace().next().unwrap_or_default();
            category = category_name(id.rsplit('.').next().unwrap_or_default());
            continue;
        }
        let cols: Vec<&str> = line.split('\t').map(str::trim).collect();
        if cols.len() < 6 || cols[2] == "teamID" {
            continue;
        }
        let Some((id, version)) = cols[3].split_once(" (") else { continue };
        let id = id.trim();
        let state = cols[5].trim_start_matches('[').trim_end_matches(']').to_string();
        out.push(KernelDriver {
            service: id.to_string(),
            display: cols[4].to_string(),
            running: cols[0] == "*" && cols[1] == "*",
            start_type: "System extension",
            kind: KernelKind::Kernel,
            version: version.trim_end_matches(')').to_string(),
            vendor: if apple_bundle(id) { APPLE.to_string() } else if cols[2] == "-" { String::new() } else { cols[2].to_string() },
            third_party: !apple_bundle(id),
            group: if category.is_empty() { state } else { format!("{category} · {state}") },
            ..Default::default()
        });
    }
    out
}

/// The shown name of a system extension category (the last word of
/// `com.apple.system_extension.<kind>`).
fn category_name(kind: &str) -> String {
    match kind {
        "endpoint_security" => "Endpoint Security".into(),
        "network_extension" => "Network".into(),
        "driver_extension" => "Driver".into(),
        "cmio" => "Camera".into(),
        other => other.replace('_', " "),
    }
}

/// One extension bundle found on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bundle {
    pub id: String,
    /// "4.22.1", or "10.16.0/384" for a system extension (as its tool says it).
    pub version: String,
    pub path: PathBuf,
}

/// Where the extension bundles are: kernel extensions directly in each
/// `kexts` folder, system extensions one folder down in `system`.
pub struct Folders {
    pub kexts: Vec<PathBuf>,
    pub system: Option<PathBuf>,
}

impl Folders {
    /// The Mac's own folders.
    pub fn system() -> Self {
        Folders { kexts: vec!["/Library/Extensions".into(), "/System/Library/Extensions".into()], system: Some("/Library/SystemExtensions".into()) }
    }

    /// Every bundle found, with its id and version from its Info.plist.
    pub fn bundles(&self) -> Vec<Bundle> {
        let mut out = Vec::new();
        for folder in &self.kexts {
            for path in children(folder).filter(|p| p.extension().is_some_and(|e| e == "kext")) {
                out.extend(bundle(&path, false));
            }
        }
        for sub in self.system.iter().flat_map(|f| children(f)) {
            for path in children(&sub).filter(|p| p.extension().is_some_and(|e| e == "systemextension")) {
                out.extend(bundle(&path, true));
            }
        }
        out
    }
}

fn children(folder: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path())
}

/// The bundle at `path`; a system extension's version also carries its
/// build. A bundle without its executable is left out: Apple's own kernel
/// extensions keep their code in the signed kernel collection, and their
/// stub bundle would read as unsigned.
fn bundle(path: &Path, with_build: bool) -> Option<Bundle> {
    let info = crate::plist::parse(&std::fs::read(path.join("Contents/Info.plist")).ok()?)?;
    let text = |key: &str| info.get(key).and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let executable = text("CFBundleExecutable");
    if executable.is_empty() || !path.join("Contents/MacOS").join(&executable).is_file() {
        return None;
    }
    let id = text("CFBundleIdentifier");
    let short = text("CFBundleShortVersionString");
    let version = if with_build { format!("{short}/{}", text("CFBundleVersion")) } else { short };
    (!id.is_empty()).then(|| Bundle { id, version, path: path.to_path_buf() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Launch, RecordingRunner, When};

    #[test]
    fn its_requirements_name_the_macos_tools_and_no_windows_one() {
        let r = requirements();
        assert_eq!((r.admin, r.network, r.programs), (false, true, &["system_profiler", "kmutil", "systemextensionsctl", "csrutil", "spctl"][..]));
        let note = r.note.expect("a note under the requirements");
        for words in ["normal rights only", "kernel extensions", "system extensions", "SIP", "Gatekeeper", "VirusTotal"] {
            assert!(note.contains(words), "the note says {words:?}: {note}");
        }
        for windows in ["PowerShell", "pnputil", "UAC", "Windows"] {
            assert!(!note.contains(windows), "no {windows:?} on a Mac: {note}");
        }
        assert_eq!(DESCRIPTION, "Devices, kernel and system extensions, their versions and signatures.", "no updates on a Mac");
        assert_eq!(BUILTIN_TAB, "Built into the Mac");
    }

    #[test]
    fn the_kernel_tiles_say_from_apple_or_not_and_no_page_word_names_windows() {
        assert_eq!((WORDS.kernel_drivers_tile, WORDS.kernel_third_party_tile), ("Kernel and system extensions", "Not from Apple"));
        assert_eq!(WORDS.shipped_with_system, None, "a Mac's own drivers keep their date");
        let w = WORDS;
        let u = w.updates;
        let update_words = [u.check_on_open, u.select_hint, u.all_up_to_date, u.check_explained, u.searches, u.download_from, u.also_offers, u.older_offer, u.not_compared, u.newer_available, u.older_than_this, u.nothing_newer, u.offered_column, u.maker_first, u.maker_may, u.older_confirm, u.install_confirm, u.details_line];
        let page_words = [w.kernel_drivers_tile, w.kernel_third_party_tile, w.kernel_reading, w.nothing_reported, w.store_nothing_reported, w.store_inbox_note, w.store_strip_note, w.update_column, w.restart_to_finish, w.admin_prompt, w.unload_asked];
        for text in page_words.into_iter().chain(update_words) {
            for windows in ["Windows", "Microsoft", "service control manager"] {
                assert!(!text.contains(windows), "no {windows:?} on a Mac: {text}");
            }
        }
    }

    #[test]
    fn the_engine_words_name_no_windows_facility() {
        let e = ENGINE;
        for text in [e.searching, e.search_failed, e.confirm_prompt, e.started_at_boot, e.unload_asks_rights, e.enable_consequence, e.rollback_consequence, e.system_restarts, e.ships_with_system] {
            for windows in ["Windows", "Microsoft", "UAC", "PowerShell"] {
                assert!(!text.contains(windows), "no {windows:?} on a Mac: {text}");
            }
        }
    }

    #[test]
    fn the_band_names_sip_and_gatekeeper_and_says_what_off_means() {
        use super::super::engine::{security_view, Reading, Setting};
        let view = |sip: Reading, gatekeeper: Reading| security_view(Some(&SecurityReading { kernel_isolation: sip, signing_policy: gatekeeper }));
        let v = view(Reading::Value(1), Reading::Value(1));
        assert_eq!(v.items, [("System Integrity Protection", Some(Setting::On)), ("Gatekeeper", Some(Setting::On))]);
        assert_eq!(v.note, "");
        assert_eq!(
            view(Reading::Value(0), Reading::Value(0)).note,
            "System Integrity Protection is off: macOS does not protect its own files and kernel from changes. \
Gatekeeper is off: apps from anywhere open without a check."
        );
        let v = view(Reading::Failed("x".into()), Reading::Value(1));
        assert_eq!(v.items[0].1, Some(Setting::Unreadable), "an unreadable value is not guessed");
        assert_eq!(v.note, "macOS did not tell us whether System Integrity Protection is on, so we do not guess.");
        assert_eq!(SECURITY.link, Some(("Open Privacy & Security", "x-apple.systempreferences:com.apple.preference.security")));
        assert_eq!(SECURITY.read_only, "Read-only: change them in System Settings (SIP only from macOS Recovery).");
    }

    /// `kmutil showloaded --list-only --no-kernel-components` on a MacBook
    /// Air M4 (macOS 26), a few of its lines, plus one third-party kext.
    const KMUTIL: &str = "No variant specified, falling back to release
   10   22 0xfffffe0007ccb560 0x1e9b0    0x1e9b0    com.apple.kec.corecrypto (26.0) 6F8A08D8-BAF9-3914-A73B-C93A72D692DB <9 8 7 6 5 3>
  207    3 0xfffffe0007c67010 0x56841    0x56841    com.apple.filesystems.apfs (2811.160.7) 3DF839AD-4FB4-3196-A7C0-A9BC8B3FC1E5 <47 22 19 18 10 9 8 7 6 5 4 3>
  216    0 0xfffffe0007436880 0x895      0x895      com.apple.driver.AppleFileSystemDriver (3.0.1) 8F56FD3D-EFBF-38C5-A726-548585EC8D04 <22 6 5>
  270    0 0xfffffe0007d30000 0x2a000    0x2a000    com.highpoint-tech.kext.HighPointRR (4.22.1) 0B1C2D3E-0000-1111-2222-333344445555 <9 8 7 6 5 3>
";

    /// `systemextensionsctl list` on the same Mac.
    const SYSEXT: &str = "4 extension(s)
--- com.apple.system_extension.cmio (Go to 'System Settings > General > Login Items & Extensions > Camera Extensions' to modify these system extension(s))
enabled\tactive\tteamID\tbundleID (version)\tname\t[state]
\t*\t2MMRE5MTB8\tcom.obsproject.obs-studio.mac-camera-extension (32.0.4/20197751539)\tOBS Virtual Camera\t[activated waiting for user]
--- com.apple.system_extension.endpoint_security (Go to 'System Settings > General > Login Items & Extensions > Endpoint Security Extensions' to modify these system extension(s))
enabled\tactive\tteamID\tbundleID (version)\tname\t[state]
\t\tW5W395V82Y\tcom.nordvpn.macos.Shield (10.15.1/383)\tNordVPN protection\t[terminated waiting to uninstall on reboot]
*\t*\tW5W395V82Y\tcom.nordvpn.macos.Shield (10.16.0/384)\tNordVPN protection\t[activated enabled]
";

    /// `system_profiler -json SPUSBHostDataType SPThunderboltDataType
    /// SPPCIDataType` on the same Mac (the two buses and the Thunderbolt
    /// peer are captured; the keyboard under the first bus is added with
    /// the reporter's own keys).
    const PROFILE: &str = r#"{
  "SPPCIDataType" : [ ],
  "SPThunderboltDataType" : [
    {
      "_items" : [
        {
          "_name" : "Windows USB4(TM) Connection Manager",
          "device_id_key" : "0x83F",
          "device_name_key" : "Windows USB4(TM) Connection Manager",
          "vendor_id_key" : "0x045E",
          "vendor_name_key" : "Microsoft Corporation"
        }
      ],
      "_name" : "thunderboltusb4_bus_1",
      "device_name_key" : "MacBook Air",
      "route_string_key" : "0",
      "switch_uid_key" : "0x05ACFFDF7FE439D1",
      "vendor_name_key" : "Apple Inc."
    }
  ],
  "SPUSBHostDataType" : [
    {
      "_items" : [
        {
          "_name" : "Magic Keyboard",
          "USBDeviceKeyProductID" : "0x029C",
          "USBDeviceKeyProductVersion" : "2.07",
          "USBDeviceKeyVendorID" : "0x05AC",
          "USBDeviceKeyVendorName" : "Apple Inc.",
          "USBKeyLocationID" : "0x00100000"
        }
      ],
      "_name" : "USB 3.1 Bus",
      "Driver" : "AppleT8132USBXHCI",
      "USBKeyHardwareType" : "Built-in",
      "USBKeyLocationID" : "0x00000000"
    }
  ]
}"#;

    #[test]
    fn loaded_kernel_extensions_have_their_bundle_id_version_size_and_maker() {
        let rows = parse_kexts(KMUTIL);
        let ids: Vec<&str> = rows.iter().map(|r| r.service.as_str()).collect();
        assert_eq!(ids, ["com.apple.kec.corecrypto", "com.apple.filesystems.apfs", "com.apple.driver.AppleFileSystemDriver", "com.highpoint-tech.kext.HighPointRR"]);
        let apfs = &rows[1];
        assert_eq!((apfs.version.as_str(), apfs.image_size, apfs.load_index), ("2811.160.7", Some(0x56841), Some(207)));
        assert_eq!(apfs.kind, KernelKind::FileSystem, "a file system extension");
        assert_eq!(rows[2].kind, KernelKind::Kernel, "a driver named after file systems is not one");
        assert!(rows.iter().all(|r| r.is_loaded() && r.state_label() == "Running"));
        assert_eq!(apfs.vendor, "Apple", "Apple's own shows its maker");
        assert!(!apfs.third_party(), "Apple's own is built in");
        assert!(rows[3].vendor.is_empty(), "a third-party maker is named by its signature, not guessed");
        assert!(rows[3].third_party(), "another maker's kernel extension is third party");
    }

    #[test]
    fn system_extensions_have_their_team_version_category_and_state() {
        let rows = parse_system_extensions(SYSEXT);
        assert_eq!(rows.len(), 3);
        let obs = &rows[0];
        assert_eq!((obs.service.as_str(), obs.display.as_str()), ("com.obsproject.obs-studio.mac-camera-extension", "OBS Virtual Camera"));
        assert_eq!((obs.version.as_str(), obs.vendor.as_str()), ("32.0.4/20197751539", "2MMRE5MTB8"));
        assert_eq!(obs.group, "Camera · activated waiting for user");
        assert!(!obs.is_loaded(), "active but not enabled");
        assert!(obs.third_party());
        let (old, new) = (&rows[1], &rows[2]);
        assert_eq!(old.group, "Endpoint Security · terminated waiting to uninstall on reboot");
        assert!(!old.is_loaded() && new.is_loaded());
        assert_eq!(new.version, "10.16.0/384");
    }

    #[test]
    fn devices_come_from_the_usb_thunderbolt_and_pci_buses_nested_ones_included() {
        let rows = parse_devices(PROFILE).unwrap();
        let names: Vec<(&str, &str)> = rows.iter().map(|d| (d.class.as_str(), d.name.as_str())).collect();
        assert_eq!(names, [("USB", "USB 3.1 Bus"), ("USB", "Magic Keyboard"), ("Thunderbolt", "thunderboltusb4_bus_1"), ("Thunderbolt", "Windows USB4(TM) Connection Manager")]);
        let bus = &rows[0];
        assert_eq!((bus.manufacturer.as_str(), bus.provider.as_str(), bus.service.as_str()), ("Apple", "Apple", "AppleT8132USBXHCI"));
        assert!(!bus.third_party(), "the Mac's own bus is built in");
        let keyboard = &rows[1];
        assert_eq!((keyboard.version.as_str(), keyboard.hardware_ids.as_slice()), ("2.07", &["USB\\VID_0x05AC&PID_0x029C".to_string()][..]));
        assert_eq!(keyboard.instance_id, "USB\\0x00100000");
        assert_eq!(keyboard.provider, "Apple Inc.", "Apple's own keyboard shows its maker");
        assert!(!keyboard.third_party(), "Apple's own keyboard is built in");
        assert!(!rows[2].third_party(), "the Mac's own Thunderbolt bus");
        assert_eq!((rows[3].provider.as_str(), rows[3].version.as_str()), ("Microsoft Corporation", ""), "another maker's device keeps its maker");
        assert!(rows[3].third_party(), "another maker's device is third party, Microsoft's included");
        assert!(rows.iter().all(|d| d.present && d.started && d.status() == "Working"));
        assert!(parse_devices("not json").is_err(), "an unreadable profile is an error, not an empty list");
    }

    fn command_lines(runner: &RecordingRunner) -> Vec<String> {
        runner
            .launches()
            .into_iter()
            .map(|l| match l {
                Launch::Run { program, args, .. } => format!("{program} {}", args.join(" ")),
                other => panic!("only programs run: {other:?}"),
            })
            .collect()
    }

    fn no_folders() -> Folders {
        Folders { kexts: Vec::new(), system: None }
    }

    #[test]
    fn the_lists_are_read_through_the_process_runner_with_these_command_lines() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Arg("SPUSBHostDataType".into()), 0, PROFILE);
        runner.prepare(When::Arg("showloaded".into()), 0, KMUTIL);
        runner.prepare(When::Arg("list".into()), 0, SYSEXT);
        assert_eq!(read_devices(&runner).unwrap().len(), 4);
        assert_eq!(read_kernel(&runner, &no_folders()).unwrap().len(), 7, "kernel then system extensions");
        assert_eq!(
            command_lines(&runner),
            [
                "system_profiler -json SPUSBHostDataType SPThunderboltDataType SPPCIDataType",
                "kmutil showloaded --list-only --no-kernel-components",
                "systemextensionsctl list"
            ]
        );
    }

    #[test]
    fn one_extension_tool_failing_keeps_the_other_list_and_both_failing_is_an_error() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Arg("list".into()), 0, SYSEXT);
        assert_eq!(read_kernel(&runner, &no_folders()).unwrap().len(), 3);
        let runner = RecordingRunner::default();
        assert!(read_kernel(&runner, &no_folders()).unwrap_err().contains("kmutil"));
        assert!(read_devices(&runner).unwrap_err().contains("system_profiler"));
    }

    #[test]
    fn the_security_band_reads_sip_and_gatekeeper() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Arg("status".into()), 0, "System Integrity Protection status: enabled.\n");
        runner.prepare(When::Arg("--status".into()), 1, "assessments disabled\n");
        let r = read_security(&runner);
        assert_eq!((r.kernel_isolation, r.signing_policy), (Reading::Value(1), Reading::Value(0)));
        assert_eq!(command_lines(&runner), ["csrutil status", "spctl --status"]);
        let r = read_security(&RecordingRunner::default());
        assert!(matches!(r.kernel_isolation, Reading::Failed(_)) && matches!(r.signing_policy, Reading::Failed(_)), "never guessed");
    }

    #[test]
    fn each_extension_gets_the_path_of_its_bundle_for_the_signature_check() {
        let root = std::env::temp_dir().join(format!("upcm-drivers-{}", std::process::id()));
        let plist = |id: &str, short: &str, build: &str| {
            format!(r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleExecutable</key><string>bin</string><key>CFBundleIdentifier</key><string>{id}</string><key>CFBundleShortVersionString</key><string>{short}</string><key>CFBundleVersion</key><string>{build}</string></dict></plist>"#)
        };
        let write = |dir: PathBuf, text: String| {
            std::fs::create_dir_all(dir.join("Contents/MacOS")).unwrap();
            std::fs::write(dir.join("Contents/Info.plist"), text).unwrap();
            std::fs::write(dir.join("Contents/MacOS/bin"), "").unwrap();
        };
        write(root.join("Extensions/HighPointRR.kext"), plist("com.highpoint-tech.kext.HighPointRR", "4.22.1", "1"));
        write(root.join("SystemExtensions/AAAA/com.nordvpn.macos.Shield.systemextension"), plist("com.nordvpn.macos.Shield", "10.15.1", "383"));
        write(root.join("SystemExtensions/BBBB/com.nordvpn.macos.Shield.systemextension"), plist("com.nordvpn.macos.Shield", "10.16.0", "384"));
        // Apple's stub bundle: no executable, so no path (its code is in the kernel collection).
        let stub = root.join("Extensions/apfs.kext/Contents");
        std::fs::create_dir_all(&stub).unwrap();
        std::fs::write(stub.join("Info.plist"), plist("com.apple.filesystems.apfs", "2811.160.7", "1")).unwrap();
        let runner = RecordingRunner::default();
        runner.prepare(When::Arg("showloaded".into()), 0, KMUTIL);
        runner.prepare(When::Arg("list".into()), 0, SYSEXT);
        let rows = read_kernel(&runner, &Folders { kexts: vec![root.join("Extensions")], system: Some(root.join("SystemExtensions")) }).unwrap();
        let path = |id: &str, version: &str| rows.iter().find(|r| r.service == id && r.version == version).unwrap().path.clone();
        assert_eq!(path("com.highpoint-tech.kext.HighPointRR", "4.22.1"), root.join("Extensions/HighPointRR.kext").to_string_lossy());
        assert_eq!(path("com.nordvpn.macos.Shield", "10.16.0/384"), root.join("SystemExtensions/BBBB/com.nordvpn.macos.Shield.systemextension").to_string_lossy());
        assert_eq!(path("com.nordvpn.macos.Shield", "10.15.1/383"), root.join("SystemExtensions/AAAA/com.nordvpn.macos.Shield.systemextension").to_string_lossy());
        assert_eq!(path("com.apple.filesystems.apfs", "2811.160.7"), "", "a stub bundle without its code: no path");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_bundle_without_a_version_is_not_taken_for_the_loaded_extension() {
        let root = std::env::temp_dir().join(format!("upcm-drivers-noversion-{}", std::process::id()));
        let dir = root.join("Extensions/HighPointRR.kext");
        std::fs::create_dir_all(dir.join("Contents/MacOS")).unwrap();
        std::fs::write(
            dir.join("Contents/Info.plist"),
            r#"<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleExecutable</key><string>bin</string><key>CFBundleIdentifier</key><string>com.highpoint-tech.kext.HighPointRR</string></dict></plist>"#,
        )
        .unwrap();
        std::fs::write(dir.join("Contents/MacOS/bin"), "").unwrap();
        let runner = RecordingRunner::default();
        runner.prepare(When::Arg("showloaded".into()), 0, KMUTIL);
        let rows = read_kernel(&runner, &Folders { kexts: vec![root.join("Extensions")], system: None }).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        let row = rows.iter().find(|r| r.service == "com.highpoint-tech.kext.HighPointRR").unwrap();
        assert_eq!(row.path, "", "the bundle on disk may be another version than the loaded one");
    }

    #[test]
    fn the_adapter_runs_its_tools_through_the_add_on_contexts_runner() {
        let (ctx, runner) = crate::platform::AddonContext::recording();
        runner.prepare(When::Arg("SPUSBHostDataType".into()), 0, PROFILE);
        runner.prepare(When::Arg("showloaded".into()), 0, KMUTIL);
        runner.prepare(When::Arg("list".into()), 0, SYSEXT);
        runner.prepare(When::Arg("status".into()), 0, "System Integrity Protection status: enabled.\n");
        runner.prepare(When::Arg("--status".into()), 0, "assessments enabled\n");
        let adapter = SystemAdapter::from_context(&ctx);
        assert_eq!(adapter.devices().unwrap().len(), 4);
        assert!(adapter.kernel().unwrap().len() >= 7, "kernel then system extensions");
        let s = adapter.security();
        assert_eq!((s.kernel_isolation, s.signing_policy), (Reading::Value(1), Reading::Value(1)));
        assert_eq!(
            command_lines(&runner),
            [
                "system_profiler -json SPUSBHostDataType SPThunderboltDataType SPPCIDataType",
                "kmutil showloaded --list-only --no-kernel-components",
                "systemextensionsctl list",
                "csrutil status",
                "spctl --status"
            ]
        );
    }

    #[test]
    fn the_store_and_the_filters_are_unavailable_on_a_mac() {
        let (ctx, runner) = crate::platform::AddonContext::recording();
        let adapter = SystemAdapter::from_context(&ctx);
        assert_eq!(adapter.store().unwrap_err(), unavailable_error(SystemFacility::DriverStore));
        assert!(matches!(adapter.filters(), FilterRead::Failed(e) if e == unavailable_error(SystemFacility::FilterDrivers)));
        assert!(runner.launches().is_empty(), "nothing is run for them");
    }

    #[test]
    fn every_driver_action_is_unsupported_on_a_mac_and_nothing_is_run() {
        let (ctx, runner) = crate::platform::AddonContext::recording();
        crate::addons::drivers::action::assert_every_action_unsupported(&SystemAdapter::from_context(&ctx));
        assert!(runner.launches().is_empty(), "nothing is run for them");
    }

    #[test]
    fn real_mac_lists_loaded_apple_kernel_extensions_devices_and_security() {
        let real = SystemAdapter { runner: Arc::new(crate::platform::SystemRunner) };
        let kernel = real.kernel().expect("the extension tools run with normal rights");
        assert!(kernel.iter().any(|k| k.service.starts_with("com.apple.") && k.is_loaded()), "{kernel:?}");
        real.devices().expect("the hardware profile is readable");
        let s = real.security();
        assert!(matches!(s.kernel_isolation, Reading::Value(_)), "csrutil status is readable: {s:?}");
    }
}
