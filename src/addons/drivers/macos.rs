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

/// What the add-on does, in English (the catalog's text of [`DESCRIPTION_KEY`]).
#[cfg(test)]
pub const DESCRIPTION: &str = "Devices, kernel and system extensions, their versions and signatures.";
/// What the add-on does: its catalog key.
pub const DESCRIPTION_KEY: &str = "drivers.description.macos";

/// The note under its requirements in Settings › Add-ons: its catalog key.
pub const NEEDS: &str = "drivers.needs.macos";

/// The hardware profile and the extension and security tools, without
/// administrator rights.
pub fn requirements() -> crate::addons::Requirements {
    crate::addons::Requirements {
        admin: false,
        network: true,
        programs: &["system_profiler", "kmutil", "systemextensionsctl", "csrutil", "spctl"],
        note: Some(crate::i18n::t(NEEDS)),
        ..crate::addons::Requirements::default()
    }
}

/// The Drivers page's words on macOS. A Mac has no driver store, no driver
/// updates and no placeholder date: those words are never drawn here.
pub const WORDS: super::page::PageWords = super::page::PageWords {
    builtin_tab: "drivers.sys.builtinTab.macos",
    ready_headline: "drivers.sys.readyHeadline.macos",
    install_confirm: "drivers.sys.installConfirm.macos",
    installing: "drivers.sys.installing.macos",
    kernel_drivers_tile: "drivers.sys.kernelDriversTile.macos",
    kernel_third_party_tile: "drivers.sys.kernelThirdPartyTile.macos",
    kernel_reading: "drivers.sys.kernelReading.macos",
    nothing_reported: "drivers.sys.nothingReported.macos",
    store_nothing_reported: "drivers.sys.storeNothingReported.macos",
    store_inbox_note: "drivers.sys.storeInboxNote.macos",
    store_strip_note: "drivers.sys.storeStripNote.macos",
    shipped_with_system: None,
    driver_row: "drivers.sys.driverRow.macos",
    no_driver: None,
    update_column: "drivers.sys.updateColumn.macos",
    restart_to_finish: "drivers.sys.restartToFinish.macos",
    admin_prompt: "drivers.sys.adminPrompt.macos",
    unload_asked: "drivers.sys.unloadAsked.macos",
    updates: super::page::UpdateWords {
        check_on_open: "drivers.sys.checkOnOpen.macos",
        select_hint: "drivers.sys.selectHint.macos",
        all_up_to_date: "drivers.sys.allUpToDate.macos",
        check_explained: "drivers.sys.checkExplained.macos",
        searches: "drivers.sys.searches.macos",
        download_from: "drivers.sys.downloadFrom.macos",
        also_offers: "drivers.sys.alsoOffers.macos",
        older_offer: "drivers.sys.olderOffer.macos",
        not_compared: "drivers.sys.notCompared.macos",
        newer_available: "drivers.sys.newerAvailable.macos",
        older_than_this: "drivers.sys.olderThanThis.macos",
        nothing_newer: "drivers.sys.nothingNewer.macos",
        offered_column: "drivers.sys.offeredColumn.macos",
        maker_first: "drivers.sys.makerFirst.macos",
        maker_may: "drivers.sys.makerMay.macos",
        older_confirm: "drivers.sys.olderConfirm.macos",
        details_line: "drivers.sys.detailsLine.macos",
        not_checked: "drivers.sys.notChecked.macos",
        install_title: "drivers.sys.installTitle.macos",
        install_warning: None,
    },
};

/// The engine's words on macOS. A Mac offers no driver action here: only
/// the unload note can be drawn, and none names another system.
pub const ENGINE: super::engine::EngineWords = super::engine::EngineWords {
    searching: "drivers.sys.searching.macos",
    search_failed: "drivers.sys.searchFailed.macos",
    confirm_prompt: "drivers.sys.confirmPrompt.macos",
    started_at_boot: "drivers.sys.startedAtBoot.macos",
    unload_asks_rights: "drivers.sys.unloadAsksRights.macos",
    enable_consequence: "drivers.sys.enableConsequence.macos",
    rollback_consequence: "drivers.sys.rollbackConsequence.macos",
    system_restarts: "drivers.sys.systemRestarts.macos",
    ships_with_system: "drivers.sys.shipsWithSystem.macos",
};

/// The Security band: System Integrity Protection and Gatekeeper.
pub const SECURITY: super::engine::SecurityWords = super::engine::SecurityWords {
    first: "drivers.sys.first.macos",
    second: "drivers.sys.second.macos",
    both_unreadable: "drivers.sys.bothUnreadable.macos",
    first_unreadable: "drivers.sys.firstUnreadable.macos",
    second_unreadable: "drivers.sys.secondUnreadable.macos",
    first_off: "drivers.sys.firstOff.macos",
    second_off: "drivers.sys.secondOff.macos",
    link: Some(("drivers.sys.link.macos", "x-apple.systempreferences:com.apple.preference.security")),
    read_only: "drivers.sys.readOnly.macos",
};

/// The hardware profile's data types the device list is read from.
const PROFILE_TYPES: [&str; 3] = ["SPUSBHostDataType", "SPThunderboltDataType", "SPPCIDataType"];

/// The connected devices, read through `runner`.
pub fn read_devices(runner: &dyn ProcessRunner) -> Result<Vec<DeviceDriver>, String> {
    let mut args = vec!["-json"];
    args.extend(PROFILE_TYPES);
    let text = run_text(runner, "system_profiler", &args).ok_or_else(|| crate::i18n::t("drivers.macos.profileNotRun").to_string())?;
    parse_devices(&text)
}

/// The kernel extensions then the system extensions, read through
/// `runner`; the bundles are looked up in `folders`. One list that cannot
/// be read does not hide the other; both failing is an error.
pub fn read_kernel(runner: &dyn ProcessRunner, folders: &Folders) -> Result<Vec<KernelDriver>, String> {
    let kexts = run_text(runner, "kmutil", &["showloaded", "--list-only", "--no-kernel-components"]).map(|t| parse_kexts(&t));
    let sysexts = run_text(runner, "systemextensionsctl", &["list"]).map(|t| parse_system_extensions(&t));
    if kexts.is_none() && sysexts.is_none() {
        return Err(crate::i18n::t("drivers.macos.toolsNotRun").into());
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
    let root: serde_json::Value = serde_json::from_str(json).map_err(|e| crate::i18n::tf("drivers.macos.profileUnreadable", &[("error", &e)]))?;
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
                start_type: "drivers.startType.loaded",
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
            start_type: "drivers.startType.systemExtension",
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
mod tests;
