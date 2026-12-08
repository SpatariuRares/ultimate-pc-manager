//! The Linux Drivers adapter and words: the devices with their bound driver and the loaded kernel modules are read, a module the owner's rule deems safe can be unloaded through pkexec, and the driver-update search and install are firmware updates through fwupd; every other list says it is not available yet.

use std::sync::atomic::AtomicBool;

use super::action::{Offered, Outcome, PackageRuns, Ran, Search, Told, UpdatesInstalled};
use crate::action_elevation::PkexecRefusal;
use crate::addons::package_manager::readiness::{run_reading, Locale};
use crate::platform::uninstaller;
use crate::platform::Ran as RunEnd;
use super::engine::{AfterInstall, DeviceAction, DeviceDriver, DriverUpdate, KernelDriver, SecurityReading};
use super::filters::FilterRead;
use super::store::StorePackage;
use super::DriversAdapter;
use crate::availability::{declares, not_read_on_this_system, SystemFacility};
use crate::fs_root::FsRoot;
use crate::system_info::linux::IdLists;

/// The system facilities the Drivers adapter implements on Linux: none yet
/// (no driver store nor filter drivers).
pub const FACILITIES: &[SystemFacility] = &[];

/// The reasons the adapter names for a missing system facility here: none.
pub const REASONS: &[(SystemFacility, &str)] = &[];

/// The Drivers adapter on Linux: it reads the kernel's device model and
/// loaded modules from `/sys` and `/proc` under its filesystem root, runs
/// `modprobe -r` through pkexec to unload a module, and checks for and
/// installs firmware updates through fwupd's `fwupdmgr`; every other read
/// answers "not available yet" explicitly.
#[derive(Clone)]
pub struct SystemAdapter {
    root: FsRoot,
    /// Where the programs run as root (pkexec, modprobe) and fwupdmgr are
    /// looked for.
    programs: FsRoot,
    ctx: crate::platform::AddonContext,
}

impl SystemAdapter {
    /// Unloading a module and firmware updates through fwupd are the
    /// driver actions on Linux; the driver store and the filter drivers are
    /// read only where [`FACILITIES`] declares them.
    pub const OFFERED: Offered = Offered {
        unload: true,
        search_updates: true,
        install_updates: true,
        reads_store: declares(FACILITIES, SystemFacility::DriverStore),
        reads_filters: declares(FACILITIES, SystemFacility::FilterDrivers),
        ..Offered::NONE
    };

    /// The adapter for the add-on context: it reads the running system and
    /// runs `modprobe` through the context's runner.
    pub fn from_context(ctx: &crate::platform::AddonContext) -> Self {
        Self { root: FsRoot::system(), programs: crate::platform::uninstaller::programs_root(ctx), ctx: ctx.clone() }
    }

    /// The adapter reading the system under `root` (a fixture tree), running
    /// nothing real.
    #[cfg(test)]
    pub fn at(root: FsRoot) -> Self {
        Self::from_context(&crate::platform::AddonContext::recording().0).reading(root)
    }

    /// The same adapter reading the system under `root` (a fixture tree).
    #[cfg(test)]
    fn reading(self, root: FsRoot) -> Self {
        Self { root, ..self }
    }
}

/// What the kernel list says when `/proc/modules` cannot be read.
const MODULES_UNREAD: &str = "The kernel's list of loaded modules could not be read.";

/// One line of `/proc/modules` (`name size refcount users state address
/// [taint]`, the users comma-ended or `-`), with the module's version and
/// taint from `/sys/module/<name>` when it has them. A module whose taint
/// says "out of tree" (`O`: built outside the kernel, as DKMS and vendor
/// modules are) is not shipped with the system. `mounted` are the file
/// system types mounted now.
fn loaded_module(root: &FsRoot, mounted: &[String], line: &str) -> Option<KernelDriver> {
    let mut words = line.split_whitespace();
    let name = words.next()?.to_string();
    let size = words.next()?.parse::<u64>().ok();
    let refcount = words.next()?;
    let used_by: Vec<String> = words.next()?.split(',').filter(|u| !u.is_empty() && *u != "-").map(str::to_string).collect();
    let state = words.next()?;
    let unload_verdict = Some(unload_verdict(root, mounted, &name, refcount, &used_by, state));
    let _address = words.next();
    let listed_taint = words.next().and_then(|t| t.strip_prefix('(')?.strip_suffix(')')).unwrap_or_default().to_string();
    let attribute = |file: &str| root.read(&format!("sys/module/{name}/{file}"));
    let taint = attribute("taint").unwrap_or(listed_taint);
    Some(KernelDriver {
        display: name.clone(),
        running: true,
        start_type: "Loaded",
        version: attribute("version").unwrap_or_default(),
        image_size: size.filter(|s| *s > 0),
        used_by,
        third_party: taint.contains('O'),
        service: name,
        unload_verdict,
        ..Default::default()
    })
}

// Why a module is not offered for unloading (#326).
const OTHER_MODULES_USE_IT: &str = "Not offered: other modules use it.";
const IN_USE: &str = "Not offered: it is in use.";
const CANNOT_UNLOAD: &str = "Not offered: the kernel cannot unload it.";
const NOT_SETTLED: &str = "Not offered: it is loading or unloading.";
const MOUNTED: &str = "Not offered: a mounted file system uses it.";
const STORAGE: &str = "Not offered: it drives a storage device.";
const GRAPHICS: &str = "Not offered: it drives a graphics card in use.";
const NETWORK: &str = "Not offered: it drives a network connection in use.";

/// The owner's rule for unloading a module (#326): offered only when no
/// one uses it (use count 0, no dependent module), it is settled (`Live`)
/// and it is in no critical class (a mounted file system, a storage device,
/// a graphics card in use, a network connection that is up). A module of
/// `/proc/modules` is never built into the kernel: built-in ones are not
/// listed there. A use count of `-` means the kernel cannot unload it.
fn unload_verdict(root: &FsRoot, mounted: &[String], name: &str, refcount: &str, used_by: &[String], state: &str) -> Result<(), &'static str> {
    if !used_by.is_empty() {
        return Err(OTHER_MODULES_USE_IT);
    }
    match refcount.parse::<u32>() {
        Err(_) => return Err(CANNOT_UNLOAD),
        Ok(n) if n > 0 => return Err(IN_USE),
        Ok(_) => {}
    }
    if state != "Live" {
        return Err(NOT_SETTLED);
    }
    if mounted.iter().any(|t| filesystem_module(t) == name) {
        return Err(MOUNTED);
    }
    let devices = driven_devices(root, name);
    if devices.iter().any(|(bus, dir)| is_storage(root, bus, dir)) {
        return Err(STORAGE);
    }
    if devices.iter().any(|(bus, dir)| bus == "pci" && pci_class(root, dir).as_deref() == Some("03")) {
        return Err(GRAPHICS);
    }
    let driven_up = devices.iter().any(|(_, dir)| root.list_dir(&format!("{dir}/net")).iter().any(|i| active(root, &format!("{dir}/net/{i}"))));
    if driven_up || owns_active_interface(root, name) {
        return Err(NETWORK);
    }
    Ok(())
}

/// Whether the network interface folder `dir` may carry traffic: its state
/// is `up`, `dormant`, or `unknown` (what tunnels such as WireGuard and
/// TUN report while they are in use).
fn active(root: &FsRoot, dir: &str) -> bool {
    matches!(root.read(&format!("{dir}/operstate")).as_deref(), Some("up" | "unknown" | "dormant"))
}

/// Whether the module `name` owns a network interface that may carry
/// traffic, virtual ones included (WireGuard, bridges, bonds, VLANs, TUN),
/// which no device of a bus links to: `modprobe -r` would delete them. An
/// interface is the module's when its type (`DEVTYPE` in its uevent) or its
/// device's driver names the module. The loopback interface names none.
/// Where nothing names an interface's module (a veth end, a macvlan…),
/// every virtual-link module counts as owning it.
fn owns_active_interface(root: &FsRoot, name: &str) -> bool {
    let virtual_link = VIRTUAL_LINK_MODULES.contains(&name);
    root.list_dir("sys/class/net").iter().any(|interface| {
        let dir = format!("sys/class/net/{interface}");
        if !active(root, &dir) || root.read(&format!("{dir}/type")).as_deref() == Some("772") {
            return false;
        }
        // Interface types whose module has another name.
        let by_type = uevent(root, &dir, "DEVTYPE").map(|t| match t.as_str() {
            "bond" => "bonding".to_string(),
            "vlan" => "8021q".to_string(),
            _ => t,
        });
        let tun = root.probe(&format!("{dir}/tun_flags")).then(|| "tun".to_string());
        let by_driver = std::fs::read_link(root.path(&format!("{dir}/device/driver/module"))).ok().and_then(|t| t.file_name().map(|n| n.to_string_lossy().into_owned()));
        let owner = by_type.or(tun).or(by_driver);
        match owner {
            Some(owner) => owner == name,
            None => virtual_link && !root.probe(&format!("{dir}/device")),
        }
    })
}

/// The modules that make virtual links whose interfaces name no module
/// (no DEVTYPE, no device): one of them may own any such interface.
const VIRTUAL_LINK_MODULES: &[&str] = &["veth", "macvlan", "macvtap", "ipvlan", "vxlan", "geneve", "dummy", "ifb", "nlmon", "vcan", "vrf"];

/// The file system types mounted now (the third word of each `/proc/mounts` line).
fn mounted_types(root: &FsRoot) -> Vec<String> {
    root.read("proc/mounts").unwrap_or_default().lines().filter_map(|l| l.split_whitespace().nth(2).map(str::to_string)).collect()
}

/// The module behind a mounted file system type: FUSE's types ("fuseblk",
/// "fuse.sshfs") are the `fuse` module's, the others their own.
fn filesystem_module(fstype: &str) -> &str {
    if fstype == "fuseblk" || fstype.starts_with("fuse.") {
        "fuse"
    } else {
        fstype
    }
}

/// The devices the module `name` drives, each with its bus and its folder:
/// its drivers are listed in `/sys/module/<name>/drivers` as `bus:driver`,
/// each folder holding the devices bound to it.
fn driven_devices(root: &FsRoot, name: &str) -> Vec<(String, String)> {
    let mut devices = Vec::new();
    for driver in root.list_dir(&format!("sys/module/{name}/drivers")) {
        let Some((bus, _)) = driver.split_once(':') else { continue };
        for device in root.list_dir(&format!("sys/module/{name}/drivers/{driver}")) {
            let dir = format!("sys/bus/{bus}/devices/{device}");
            if root.probe(&dir) {
                devices.push((bus.to_string(), dir));
            }
        }
    }
    devices
}

/// The PCI base class of the device folder `dir` ("01" storage, "02"
/// network, "03" display).
fn pci_class(root: &FsRoot, dir: &str) -> Option<String> {
    root.read(&format!("{dir}/class")).and_then(|c| c.trim_start_matches("0x").get(..2).map(str::to_string))
}

/// A storage device: a PCI mass storage controller, a USB mass storage
/// interface, a SCSI or MMC device, or a device holding block devices.
fn is_storage(root: &FsRoot, bus: &str, dir: &str) -> bool {
    let by_class = match bus {
        "pci" => pci_class(root, dir).as_deref() == Some("01"),
        "usb" => root.read(&format!("{dir}/bInterfaceClass")).as_deref() == Some("08"),
        "scsi" | "mmc" => true,
        _ => false,
    };
    by_class || root.probe(&format!("{dir}/block"))
}

/// What the firmware update check and install say when fwupd's command is
/// not on the PC.
const FWUPD_MISSING: &str = "Firmware updates need fwupd, which is not installed: install the \"fwupd\" package.";

// fwupd's error codes (FwupdError) and fwupdmgr's exit code the adapter
// tells apart.
/// FWUPD_ERROR_AUTH_FAILED: the permission prompt was dismissed or refused.
const FWUPD_AUTH_FAILED: i64 = 4;
/// FWUPD_ERROR_NOTHING_TO_DO.
const FWUPD_NOTHING_TO_DO: i64 = 9;
/// FWUPD_ERROR_PERMISSION_DENIED.
const FWUPD_PERMISSION_DENIED: i64 = 13;
/// fwupdmgr's exit code when there was nothing to do.
const EXIT_NOTHING_TO_DO: i32 = 2;

impl SystemAdapter {
    /// fwupdmgr's full path in a folder only root writes (never one the
    /// user's PATH finds first), or None when fwupd is not installed.
    fn fwupdmgr(&self) -> Option<String> {
        uninstaller::root_program(&self.programs, "fwupdmgr")
    }
}

/// The JSON object fwupdmgr printed (`--json`), if any: what lies between
/// its first `{` and its last `}`.
fn fwupd_json(said: &str) -> Option<serde_json::Value> {
    let (start, end) = (said.find('{')?, said.rfind('}')?);
    serde_json::from_str(said.get(start..=end)?).ok()
}

/// The error fwupdmgr reported: its code (when given as JSON) and message.
fn fwupd_error(said: &str) -> Option<(Option<i64>, String)> {
    if let Some(error) = fwupd_json(said).as_ref().and_then(|j| j.get("Error")) {
        let message = error.get("Message").and_then(|m| m.as_str()).unwrap_or_default().trim().to_string();
        return Some((error.get("Code").and_then(|c| c.as_i64()), message));
    }
    said.lines().map(str::trim).rev().find(|l| !l.is_empty()).map(|l| (None, l.to_string()))
}

/// fwupdmgr's message as a sentence, when it said one.
fn fwupd_message(said: &str) -> Option<String> {
    let (_, message) = fwupd_error(said)?;
    let message = message.trim_end_matches('.');
    (!message.is_empty()).then(|| format!("{message}."))
}

/// How a fwupdmgr run ended: Ok(true) when it did its work, Ok(false) when
/// there was nothing to do (its exit code or its error say so), or why it
/// failed (a refresh with nothing new to fetch has nothing to do).
fn fwupd_end(ran: RunEnd, said: &str) -> Result<bool, String> {
    match ran {
        RunEnd::Exited(0) => Ok(true),
        RunEnd::Exited(EXIT_NOTHING_TO_DO) => Ok(false),
        RunEnd::Exited(_) if fwupd_error(said).is_some_and(|(code, _)| code == Some(FWUPD_NOTHING_TO_DO)) => Ok(false),
        RunEnd::Exited(code) => {
            Err(fwupd_message(said).unwrap_or_else(|| format!("fwupdmgr exit code {code}.")))
        }
        RunEnd::NotStarted(why) => Err(format!("fwupdmgr did not start ({why}).")),
        RunEnd::Stopped => Err("it was stopped.".into()),
    }
}

/// Whether fwupd refused the install because its permission prompt was
/// dismissed or permission was not granted.
fn permission_dismissed(said: &str) -> bool {
    match fwupd_error(said) {
        Some((Some(code), _)) => code == FWUPD_AUTH_FAILED || code == FWUPD_PERMISSION_DENIED,
        Some((None, message)) => message.contains("Failed to obtain auth") || message.contains("Not authorized"),
        None => false,
    }
}

/// A fwupd device id: hexadecimal digits (a SHA-1), or a GUID; never
/// anything fwupdmgr could take as an option.
fn is_device_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f' | 'A'..='F' | '-')) && !id.starts_with('-')
}

// fwupd's update states (FwupdUpdateState) that show an install took.
/// FWUPD_UPDATE_STATE_PENDING: it will apply on the next start.
const UPDATE_PENDING: i64 = 1;
/// FWUPD_UPDATE_STATE_SUCCESS.
const UPDATE_SUCCESS: i64 = 2;
/// FWUPD_UPDATE_STATE_NEEDS_REBOOT.
const UPDATE_NEEDS_REBOOT: i64 = 4;

/// Each device's update state in fwupdmgr's `--json` output (None when it
/// has none).
fn update_states(said: &str) -> std::collections::HashMap<String, Option<i64>> {
    fwupd_devices(said).iter().filter_map(|d| Some((d.get("DeviceId")?.as_str()?.to_string(), d.get("UpdateState").and_then(|s| s.as_i64())))).collect()
}

/// The strings of the array `key` of the JSON object `v` (none when absent).
fn strings<'a>(v: &'a serde_json::Value, key: &str) -> Vec<&'a str> {
    v.get(key).and_then(|f| f.as_array()).map(|f| f.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default()
}

/// The devices of fwupdmgr's `--json` output (`get-updates`, `get-devices`).
fn fwupd_devices(said: &str) -> Vec<serde_json::Value> {
    fwupd_json(said).and_then(|j| j.get("Devices").and_then(|d| d.as_array()).cloned()).unwrap_or_default()
}

/// What the user can do about a problem fwupd reports for a device (its
/// FwupdDeviceProblem names), which keeps its update from installing now.
fn problem_reason(problem: &str) -> String {
    let why = match problem {
        "require-ac-power" => "connect the computer to AC power",
        "system-power-too-low" | "power-too-low" => "charge the battery first",
        "lid-is-closed" => "open the laptop's lid",
        "update-pending" => "an update already waits for the computer to restart",
        "update-in-progress" => "another update of it is in progress",
        "in-use" => "the device is in use",
        "display-required" => "connect a display",
        "unreachable" => "the device cannot be reached",
        "firmware-locked" => "its firmware is locked",
        "insecure-platform" => "the system's firmware settings are not secure",
        "lower-priority" => "another device installs this update",
        "missing-license" => "the device has no license for it",
        "is-emulated" => "the device is emulated",
        other => return format!("Not offered now: fwupd reports \"{other}\"."),
    };
    format!("Not offered now: {why}.")
}

/// The devices with a firmware update in `fwupdmgr get-updates --json`'s
/// output, each with its newest release (fwupd lists the newest first):
/// device, vendor, installed and new version, notes, date, size and what
/// the computer must do to finish. That output also lists devices that are
/// only supported: a device without a release or not updatable is left
/// out, and one with a problem is kept with the reason it cannot install
/// now (`fwupdmgr update` would skip it and still end well).
fn firmware_updates(said: &str) -> Vec<DriverUpdate> {
    let text = |v: &serde_json::Value, key: &str| v.get(key).and_then(|t| t.as_str()).unwrap_or_default().trim().to_string();
    fwupd_devices(said)
        .iter()
        .filter_map(|device| {
            let release = device.get("Releases")?.as_array()?.first()?;
            let flags = strings(device, "Flags");
            if !flags.contains(&"updatable") {
                return None;
            }
            let blocked = strings(device, "Problems").first().map(|p| problem_reason(p));
            let after = if flags.contains(&"needs-shutdown") {
                AfterInstall::Shutdown
            } else if flags.contains(&"needs-reboot") {
                AfterInstall::Restart
            } else {
                AfterInstall::Nothing
            };
            let (name, version) = (text(device, "Name"), text(release, "Version"));
            let vendor = Some(text(device, "Vendor")).filter(|v| !v.is_empty()).unwrap_or_else(|| text(release, "Vendor"));
            Some(DriverUpdate {
                id: text(device, "DeviceId"),
                title: format!("{name} ({version})"),
                model: name,
                provider: vendor,
                date: release.get("Created").and_then(|c| c.as_i64()).map(crate::addons::installed_apps::apps::ymd).unwrap_or_default(),
                size: release.get("Size").and_then(|s| s.as_f64()).unwrap_or_default(),
                version,
                current_version: text(device, "Version"),
                notes: plain_notes(&text(release, "Description")),
                after,
                blocked,
                ..Default::default()
            })
        })
        .collect()
}

/// Release notes in fwupd's markup (AppStream: paragraphs and lists) as
/// plain text: one line per paragraph, list items marked with a bullet.
fn plain_notes(markup: &str) -> String {
    let marked = markup.replace("<li>", "\n\u{2022} ").replace("</p>", "\n").replace("</li>", "\n");
    let mut text = String::new();
    let mut in_tag = false;
    for c in marked.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }
    let text = text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&");
    text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// What the device list says when the kernel's device model (`/sys/bus`)
/// cannot be read.
const DEVICES_UNREAD: &str = "The kernel's list of devices could not be read.";

/// A hardware bus of the kernel's device model whose devices are listed:
/// its folder under `/sys/bus` and the name the page shows.
struct Bus {
    dir: &'static str,
    label: &'static str,
}

/// The buses whose devices are hardware a person plugs in or the machine is
/// built from; the kernel's own buses (cpu, memory, workqueue…) are left out.
const BUSES: &[Bus] = &[
    Bus { dir: "pci", label: "PCI" },
    Bus { dir: "usb", label: "USB" },
    Bus { dir: "hid", label: "HID" },
    Bus { dir: "virtio", label: "Virtio" },
];

/// The driver bound to the device folder `dir`: the name its `driver` link
/// points to, else the `DRIVER` its uevent names; empty when none is bound.
fn bound_driver(root: &FsRoot, dir: &str) -> String {
    let linked = std::fs::read_link(root.path(&format!("{dir}/driver"))).ok().and_then(|t| t.file_name().map(|n| n.to_string_lossy().into_owned()));
    linked.or_else(|| uevent(root, dir, "DRIVER")).unwrap_or_default()
}

/// The value of `key` in the device folder `dir`'s uevent.
fn uevent(root: &FsRoot, dir: &str, key: &str) -> Option<String> {
    let text = root.read(&format!("{dir}/uevent"))?;
    text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).map(str::to_string).filter(|v| !v.is_empty())
}

/// A hex ID file ("0x8086") in the form the ID lists use ("8086").
fn hex_id(root: &FsRoot, rel: &str) -> Option<String> {
    root.read(rel).map(|v| v.trim_start_matches("0x").to_ascii_lowercase())
}

/// The device `name` of `bus` (`names` are all of the bus's entries), with
/// the driver bound to it, or None when the entry is no device of its own
/// (a USB interface, folded into its device). A USB device is driven
/// through its interfaces, so their drivers are its drivers; the generic
/// `usb` driver every USB device carries says nothing.
fn bus_device(root: &FsRoot, ids: &IdLists<'_>, bus: &Bus, name: &str, names: &[String]) -> Option<DeviceDriver> {
    let dir = format!("sys/bus/{}/devices/{name}", bus.dir);
    let attribute = |file: &str| root.read(&format!("{dir}/{file}"));
    let (driver, maker, model) = match bus.dir {
        "pci" => {
            let (vendor, device) = (hex_id(root, &format!("{dir}/vendor"))?, hex_id(root, &format!("{dir}/device"))?);
            let (v, d) = ids.pci(&vendor, &device);
            let model = match (d, &v) {
                (Some(d), _) => d,
                (None, Some(v)) => format!("{v} device {device}"),
                (None, None) => format!("PCI device {vendor}:{device}"),
            };
            (bound_driver(root, &dir), v, Some(model))
        }
        "usb" => {
            if name.contains(':') {
                return None;
            }
            // A root hub "usbN" holds the interfaces "N-0:…"; a device "1-2" the interfaces "1-2:…".
            let prefix = name.strip_prefix("usb").map_or_else(|| format!("{name}:"), |n| format!("{n}-0:"));
            let interfaces: Vec<&String> = names.iter().filter(|n| n.starts_with(&prefix)).collect();
            let (vendor, product) = (hex_id(root, &format!("{dir}/idVendor")), hex_id(root, &format!("{dir}/idProduct")));
            let (v, d) = match (&vendor, &product) {
                (Some(v), Some(p)) => ids.usb(v, p),
                _ => (None, None),
            };
            let maker = attribute("manufacturer").or(v);
            let model = attribute("product").or(d).unwrap_or_else(|| format!("USB device {}:{}", vendor.unwrap_or_default(), product.unwrap_or_default()));
            let driver = if interfaces.is_empty() {
                bound_driver(root, &dir)
            } else {
                let mut drivers: Vec<String> = Vec::new();
                for d in interfaces.iter().map(|i| bound_driver(root, &format!("sys/bus/usb/devices/{i}"))).filter(|d| !d.is_empty()) {
                    if !drivers.contains(&d) {
                        drivers.push(d);
                    }
                }
                drivers.join(", ")
            };
            (driver, maker, Some(model))
        }
        _ => (bound_driver(root, &dir), None, uevent(root, &dir, "HID_NAME").or_else(|| attribute("name"))),
    };
    // The module behind the driver: its version, and whether it was built
    // outside the kernel (taint `O`), as the kernel list says.
    let first = driver.split(", ").next().unwrap_or_default();
    let module = std::fs::read_link(root.path(&format!("sys/bus/{}/drivers/{first}/module", bus.dir))).ok().and_then(|t| t.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_else(|| first.replace('-', "_"));
    let module_attribute = |file: &str| (!first.is_empty()).then(|| root.read(&format!("sys/module/{module}/{file}"))).flatten();
    let maker = maker.unwrap_or_default();
    Some(DeviceDriver {
        instance_id: name.to_string(),
        name: model.unwrap_or_else(|| format!("{} device {name}", bus.label)),
        class: bus.label.to_string(),
        manufacturer: maker.clone(),
        provider: maker,
        version: module_attribute("version").unwrap_or_default(),
        hardware_ids: uevent(root, &dir, "MODALIAS").or_else(|| attribute("modalias")).into_iter().collect(),
        present: true,
        started: !driver.is_empty(),
        third_party: module_attribute("taint").is_some_and(|t| t.contains('O')),
        service: driver,
        ..Default::default()
    })
}

impl DriversAdapter for SystemAdapter {
    fn offers(&self) -> Offered {
        Self::OFFERED
    }
    fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
        if !self.root.probe("sys/bus") {
            return Err(DEVICES_UNREAD.to_string());
        }
        let ids = IdLists::new(&self.root);
        let mut devices = Vec::new();
        for bus in BUSES {
            let names = self.root.list_dir(&format!("sys/bus/{}/devices", bus.dir));
            devices.extend(names.iter().filter_map(|name| bus_device(&self.root, &ids, bus, name, &names)));
        }
        Ok(devices)
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        let text = self.root.read("proc/modules").ok_or_else(|| MODULES_UNREAD.to_string())?;
        let mounted = mounted_types(&self.root);
        Ok(text.lines().filter_map(|line| loaded_module(&self.root, &mounted, line)).collect())
    }
    fn security(&self) -> SecurityReading {
        SecurityReading::unreadable(&not_read_on_this_system())
    }
    fn store(&self) -> Result<Vec<StorePackage>, String> {
        Err(not_read_on_this_system())
    }
    fn filters(&self) -> FilterRead {
        FilterRead::Failed(not_read_on_this_system())
    }
    fn signature(&self, path: &str) -> super::signature::Signature {
        super::signature::check(path)
    }
    // The driver updates on Linux are firmware updates from fwupd (#326).
    fn search_updates(&self, halt: &AtomicBool) -> Search {
        let Some(fwupdmgr) = self.fwupdmgr() else {
            return Search::Failed(FWUPD_MISSING.into());
        };
        // The check is made only when the user asks (the Check button, or
        // the check on opening the page they turned on), so it refreshes
        // the daemon's list from the internet first.
        let (ran, said) = run_reading(&self.ctx, &fwupdmgr, &["refresh", "--json"], halt, Locale::Fixed);
        if let Err(why) = fwupd_end(ran, &said) {
            return Search::Failed(format!("Could not refresh the list of firmware updates: {why}"));
        }
        let (ran, said) = run_reading(&self.ctx, &fwupdmgr, &["get-updates", "--json"], halt, Locale::Fixed);
        match fwupd_end(ran, &said) {
            Ok(true) => Search::Found(firmware_updates(&said)),
            Ok(false) => Search::Found(Vec::new()),
            Err(why) => Search::Failed(format!("Could not check for firmware updates: {why}")),
        }
    }
    fn install_updates(&self, ids: &[String], _restore_point: bool) -> Outcome<UpdatesInstalled> {
        // Linux keeps no restore point: `_restore_point` is never offered here.
        let Some(fwupdmgr) = self.fwupdmgr() else {
            return Outcome::Failed(FWUPD_MISSING.into());
        };
        if let Some(bad) = ids.iter().find(|id| !is_device_id(id)) {
            return Outcome::Failed(format!("\"{bad}\" is no firmware device id: nothing was installed."));
        }
        // The offers read again name each device, tell what it needs to
        // finish, whether it can install now, and its update state before.
        let never = AtomicBool::new(false);
        let (ran, said) = run_reading(&self.ctx, &fwupdmgr, &["get-updates", "--json"], &never, Locale::Fixed);
        let offers = match fwupd_end(ran, &said) {
            Ok(true) => firmware_updates(&said),
            Ok(false) => Vec::new(),
            Err(why) => return Outcome::Failed(format!("The firmware updates could not be read again: {why} Nothing was installed.")),
        };
        let states_before = update_states(&said);
        // Ran without error, to confirm; and what kept the others back.
        let mut ran_ok: Vec<&DriverUpdate> = Vec::new();
        let mut problems: Vec<String> = Vec::new();
        for id in ids {
            let Some(offer) = offers.iter().find(|u| &u.id == id) else {
                problems.push(format!("Device {id} was not updated: fwupd no longer offers an update for it."));
                continue;
            };
            let name = &offer.model;
            // `fwupdmgr update` skips a device with a problem and still ends well.
            if let Some(why) = &offer.blocked {
                problems.push(format!("{name} was not updated. {why}"));
                continue;
            }
            // The daemon asks for permission (polkit) itself; `--json`
            // asks nothing in the terminal and leaves the restart to the user.
            let (ran, said) = run_reading(&self.ctx, &fwupdmgr, &["update", id, "--json", "--assume-yes"], &never, Locale::Fixed);
            let failure = match ran {
                RunEnd::Exited(0) => {
                    ran_ok.push(offer);
                    continue;
                }
                RunEnd::Exited(_) if permission_dismissed(&said) => {
                    if ran_ok.is_empty() {
                        return Outcome::Cancelled("The permission prompt was closed: nothing was installed.".into());
                    }
                    format!("The permission prompt was closed for {name}: it was not updated.")
                }
                RunEnd::Exited(code) => format!("{name} was not updated: {}", fwupd_message(&said).unwrap_or_else(|| format!("fwupdmgr exit code {code}."))),
                RunEnd::NotStarted(why) => format!("{name} was not updated: fwupdmgr did not start ({why})."),
                RunEnd::Stopped => format!("{name} was not updated: it was stopped."),
            };
            problems.push(failure);
            break;
        }
        // An install counts only once the device shows it: its new version,
        // or an update state this install set (waiting for the restart).
        let mut confirmed: Vec<&DriverUpdate> = Vec::new();
        if !ran_ok.is_empty() {
            let (ran, said) = run_reading(&self.ctx, &fwupdmgr, &["get-devices", "--json"], &never, Locale::Fixed);
            let now = if matches!(ran, RunEnd::Exited(0)) { fwupd_devices(&said) } else { Vec::new() };
            for offer in ran_ok {
                let Some(device) = now.iter().find(|d| d.get("DeviceId").and_then(|i| i.as_str()) == Some(offer.id.as_str())) else {
                    problems.push(format!("{} may not be updated: fwupd's devices could not be read again.", offer.model));
                    continue;
                };
                let version = device.get("Version").and_then(|v| v.as_str()).unwrap_or_default().trim();
                let state = device.get("UpdateState").and_then(|s| s.as_i64());
                let state_set = state != states_before.get(&offer.id).copied().flatten() && matches!(state, Some(UPDATE_PENDING | UPDATE_SUCCESS | UPDATE_NEEDS_REBOOT));
                if version == offer.version || state_set {
                    confirmed.push(offer);
                } else {
                    problems.push(format!("{} was not updated: fwupd left it at version {version}.", offer.model));
                }
            }
        }
        let mut message = if confirmed.is_empty() { String::new() } else { format!("Installed {}.", crate::addons::plural(confirmed.len(), "firmware update")) };
        for offer in confirmed.iter().filter(|u| u.after == AfterInstall::Shutdown) {
            message = format!("{message} Shut the computer down and start it again to finish {}.", offer.model);
        }
        for problem in &problems {
            message = format!("{message} {problem}");
        }
        let restart = confirmed.iter().any(|u| u.after != AfterInstall::Nothing);
        let installed = confirmed.iter().map(|u| u.id.clone()).collect();
        Outcome::Ran(Ran { restore_note: None, restart, value: UpdatesInstalled { installed, message: message.trim().to_string(), error: !problems.is_empty() } })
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
    fn unload(&self, service: &str) -> Outcome<Told> {
        let not = |why: &str| Outcome::Failed(format!("\"{service}\" was not unloaded{why}"));
        // The rule is checked again on a fresh read: the list may be old.
        let Some(module) = self.kernel().ok().and_then(|list| list.into_iter().find(|m| m.service == service)) else {
            return not(": it is not loaded.");
        };
        if let Some(Err(why)) = module.unload_verdict {
            return not(&format!(". {why}"));
        }
        // Both by their full path in folders only root writes, as Installed
        // Apps finds them: never ones the user's PATH finds first.
        let mut command = match uninstaller::root_command_in(&self.programs, "modprobe", &|_| None) {
            Ok(argv) => argv,
            Err(why) => return not(&format!(": {why}.")),
        };
        // pkexec runs modprobe; each word is one argument (no shell), and
        // "--" ends modprobe's options before the module's name.
        command.extend(["-r", "--", service].map(String::from));
        let args: Vec<&str> = command[1..].iter().map(String::as_str).collect();
        let (ran, said) = run_reading(&self.ctx, &command[0], &args, &AtomicBool::new(false), Locale::Fixed);
        let told = |message: String, error: bool| Outcome::Ran(Ran { restore_note: None, restart: false, value: Told { message, error, output: said.clone() } });
        match ran {
            RunEnd::Exited(0) => told(format!("\"{service}\" was unloaded."), false),
            // pkexec's own codes: the prompt was dismissed; permission was
            // not granted (or no authentication agent could ask).
            RunEnd::Exited(code) if PkexecRefusal::of(code, &said).is_some() => match PkexecRefusal::of(code, &said) {
                Some(PkexecRefusal::PromptClosed) => Outcome::Cancelled("The password prompt was closed: nothing was changed.".into()),
                refusal => not(&format!(": {}.", refusal.map_or("", PkexecRefusal::words))),
            },
            RunEnd::Exited(code) => {
                let last = said.lines().map(str::trim).rev().find(|l| !l.is_empty()).map(|l| l.trim_start_matches("modprobe:").trim().trim_start_matches("FATAL:").trim().trim_end_matches('.').to_string());
                match last {
                    Some(why) => told(format!("\"{service}\" was not unloaded: {why}."), true),
                    None => told(format!("\"{service}\" was not unloaded (modprobe exit code {code})."), true),
                }
            }
            RunEnd::NotStarted(why) => not(&format!(": pkexec did not start ({why}).")),
            RunEnd::Stopped => not(": it was stopped."),
        }
    }
}

// What the add-on says on Linux. The devices and the loaded kernel modules are read, so
// the words name no system's facility and promise no updates; the other
// lists say "not on this system" through the availability wording.

/// What the add-on does.
pub const DESCRIPTION: &str = "Installed drivers and their versions.";

/// Unloading a module asks for administrator rights through pkexec;
/// firmware updates come from fwupd, whose list is refreshed from the
/// internet when the user checks, and its daemon asks for permission to
/// install.
pub fn requirements() -> crate::addons::Requirements {
    crate::addons::Requirements { admin: true, network: true, programs: &["fwupdmgr", "pkexec", "modprobe"], ..crate::addons::Requirements::default() }
}

/// The tab of the drivers that come with the system.
pub const BUILTIN_TAB: &str = "Built into the system";

/// The Drivers page's words on Linux: they name no system's facility. The
/// driver updates here are firmware updates from fwupd, which match no
/// listed driver. Linux has no driver store and no placeholder date: those
/// words are never drawn.
pub const WORDS: super::page::PageWords = super::page::PageWords {
    kernel_drivers_tile: "Kernel modules known to the system",
    kernel_third_party_tile: "Not shipped with the system",
    kernel_reading: "Reading the kernel modules\u{2026}",
    nothing_reported: "The system reported no drivers.",
    store_nothing_reported: "The system reported no driver packages.",
    store_inbox_note: "Package of the system: not offered for removal.",
    store_strip_note: "Read without administrator rights. Packages of the system are never offered for removal.",
    shipped_with_system: None,
    driver_row: "Driver",
    no_driver: Some("None: no driver is bound to it"),
    update_column: "Updates",
    restart_to_finish: "Restart the computer to finish installing firmware updates.",
    admin_prompt: "The system asks for permission",
    unload_asked: "The system will be asked to stop \"{0}\".",
    updates: super::page::UpdateWords {
        check_on_open: "Check for firmware updates when the page opens",
        select_hint: "Select a driver to see its details.",
        all_up_to_date: "All devices have the latest firmware",
        check_explained: "Checking asks fwupd for firmware updates for this PC's devices, after fetching its latest list from the internet. It needs no administrator rights.",
        searches: "Searches for firmware updates",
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
        not_checked: "Firmware has not been checked for updates yet",
        ready_noun: "firmware update",
        update_noun: "firmware update",
        install_title: "Install firmware updates?",
        install_warning: Some("Do not disconnect the device or the power while it installs."),
    },
};

/// The engine's words on Linux: they name no system's facility. Linux
/// offers only Unload and firmware updates here, so most are never shown.
pub const ENGINE: super::engine::EngineWords = super::engine::EngineWords {
    searching: "Checking for firmware updates\u{2026}",
    search_failed: "Could not check for firmware updates",
    confirm_prompt: "confirm the permission prompt",
    started_at_boot: "Not offered: the system loaded it at boot, and the kernel refuses to stop a driver it started itself.",
    unload_asks_rights: "Needs administrator rights (the system will ask).",
    enable_consequence: "The system starts the device again.",
    rollback_consequence: "The system goes back to the previous driver it kept for this device.",
    system_restarts: "the computer restarts",
    ships_with_system: "it ships with the system",
};

/// The Security band: nothing is read yet and there is no settings page to
/// open, so it has no link.
pub const SECURITY: super::engine::SecurityWords = super::engine::SecurityWords {
    first: "Driver signature checks",
    second: "Kernel protection",
    both_unreadable: "These settings are not read on this system, so we do not guess.",
    first_unreadable: "Driver signature checks could not be read, so we do not guess.",
    second_unreadable: "Kernel protection could not be read, so we do not guess.",
    first_off: "Driver signature checks are off: drivers without a valid signature can load.",
    second_off: "Kernel protection is off: the running kernel can be changed.",
    link: None,
    read_only: "Read-only: this page never changes them.",
};

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::engine::KernelKind;

    /// A fixture tree of this module's `fixtures` folder.
    fn fixture(name: &str) -> FsRoot {
        FsRoot::at(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/addons/drivers/fixtures").join(name))
    }

    fn module<'a>(list: &'a [KernelDriver], name: &str) -> &'a KernelDriver {
        list.iter().find(|d| d.service == name).unwrap_or_else(|| panic!("{name} listed"))
    }

    #[test]
    fn each_loaded_module_is_listed_with_size_users_and_version_where_known() {
        let list = SystemAdapter::at(fixture("linux-modules")).kernel().expect("read");
        let names: Vec<&str> = list.iter().map(|d| d.service.as_str()).collect();
        assert_eq!(names, ["nvidia_drm", "nvidia", "vboxdrv", "snd_hda_codec", "ext4"]);
        let nvidia = module(&list, "nvidia");
        assert_eq!(nvidia.display, "nvidia");
        assert_eq!(nvidia.image_size, Some(54_329_344));
        assert_eq!(nvidia.used_by, ["nvidia_drm"]);
        assert_eq!(nvidia.version, "560.35.03");
        assert!(nvidia.running && nvidia.is_loaded());
        assert_eq!(nvidia.kind, KernelKind::Kernel);
        let codec = module(&list, "snd_hda_codec");
        assert_eq!(codec.used_by, ["snd_hda_codec_hdmi", "snd_hda_intel"]);
        assert_eq!(codec.version, "", "an in-tree module has no version of its own");
        assert_eq!(codec.image_size, Some(212_992));
        assert!(module(&list, "ext4").used_by.is_empty(), "\"-\" names no user");
        assert_eq!(module(&list, "vboxdrv").version, "7.0.20_OSE r163906");
    }

    #[test]
    fn out_of_tree_modules_are_marked_and_in_tree_ones_are_not() {
        let list = SystemAdapter::at(fixture("linux-modules")).kernel().expect("read");
        let marked: Vec<&str> = list.iter().filter(|d| d.third_party()).map(|d| d.service.as_str()).collect();
        assert_eq!(marked, ["nvidia_drm", "nvidia", "vboxdrv"]);
    }

    #[test]
    fn without_module_attributes_the_taint_of_the_module_list_marks_out_of_tree_modules() {
        let list = SystemAdapter::at(fixture("linux-modules-bare")).kernel().expect("read");
        assert!(module(&list, "zfs").third_party());
        assert!(!module(&list, "loop").third_party());
        assert_eq!(module(&list, "zfs").version, "");
    }

    #[test]
    fn a_kernel_without_a_module_list_says_it_could_not_be_read() {
        let missing = SystemAdapter::at(fixture("no-such-tree")).kernel().unwrap_err();
        assert_eq!(missing, "The kernel's list of loaded modules could not be read.");
    }

    #[test]
    fn every_list_but_the_devices_and_modules_says_not_available_yet_and_nothing_is_run() {
        let (ctx, runner) = crate::platform::AddonContext::recording();
        let adapter = SystemAdapter::from_context(&ctx);
        let not_yet = not_read_on_this_system();
        assert_eq!(adapter.store().unwrap_err(), not_yet);
        assert!(matches!(adapter.filters(), FilterRead::Failed(e) if e == not_yet));
        let s = adapter.security();
        assert!(matches!(s.kernel_isolation, super::super::engine::Reading::Failed(_)), "never guessed");
        assert!(runner.launches().is_empty());
    }

    #[test]
    fn the_page_words_name_no_windows_facility() {
        assert_eq!((WORDS.kernel_drivers_tile, WORDS.kernel_third_party_tile), ("Kernel modules known to the system", "Not shipped with the system"));
        assert_eq!(WORDS.shipped_with_system, None, "the system's own drivers keep their date");
        let w = WORDS;
        let u = w.updates;
        let update_words = [u.check_on_open, u.select_hint, u.all_up_to_date, u.check_explained, u.searches, u.download_from, u.also_offers, u.older_offer, u.not_compared, u.newer_available, u.older_than_this, u.nothing_newer, u.offered_column, u.maker_first, u.maker_may, u.older_confirm, u.install_confirm, u.details_line];
        let page_words = [w.kernel_drivers_tile, w.kernel_third_party_tile, w.kernel_reading, w.nothing_reported, w.store_nothing_reported, w.store_inbox_note, w.store_strip_note, w.update_column, w.restart_to_finish, w.admin_prompt, w.unload_asked];
        for text in page_words.into_iter().chain(update_words) {
            for windows in ["Windows", "Microsoft", "service control manager"] {
                assert!(!text.contains(windows), "no {windows:?} on Linux: {text}");
            }
        }
    }

    #[test]
    fn the_engine_words_name_no_windows_facility() {
        let e = ENGINE;
        for text in [e.searching, e.search_failed, e.confirm_prompt, e.started_at_boot, e.unload_asks_rights, e.enable_consequence, e.rollback_consequence, e.system_restarts, e.ships_with_system] {
            for windows in ["Windows", "Microsoft", "UAC", "PowerShell"] {
                assert!(!text.contains(windows), "no {windows:?} on Linux: {text}");
            }
        }
    }

    #[test]
    fn every_driver_action_but_unload_and_firmware_updates_is_unsupported_on_linux_and_nothing_is_run() {
        let (ctx, runner) = crate::platform::AddonContext::recording();
        let adapter = SystemAdapter::from_context(&ctx);
        assert_eq!(adapter.offers(), Offered { unload: true, search_updates: true, install_updates: true, ..Offered::NONE }, "only Unload and firmware updates; no store and no filters");
        let names = vec!["x".to_string()];
        assert_eq!(adapter.install_package("x.inf", true), Outcome::Unsupported);
        assert_eq!(adapter.remove_packages(&names, false, true), Outcome::Unsupported);
        assert_eq!(adapter.export_packages(&names, "backup"), Outcome::Unsupported);
        for action in [DeviceAction::Disable, DeviceAction::Enable, DeviceAction::Restart, DeviceAction::Rollback] {
            assert_eq!(adapter.device_action(action, "pci", true), Outcome::Unsupported, "{action:?}");
        }
        assert_eq!(adapter.scan_hardware(), Outcome::Unsupported);
        assert!(runner.launches().is_empty(), "nothing is run for them");
    }

    /// The Linux adapter over the `modules` tree, its programs run as root
    /// found there, and the runner that records what it runs.
    fn unloading(tree: &Tree) -> (SystemAdapter, std::sync::Arc<crate::platform::RecordingRunner>) {
        let (ctx, runner) = crate::platform::AddonContext::recording();
        let ctx = ctx.with_programs(tree.root());
        (SystemAdapter::from_context(&ctx).reading(tree.root()), runner)
    }

    /// The elevated commands the runner was asked for, each as its words.
    fn commands(runner: &crate::platform::RecordingRunner) -> Vec<Vec<String>> {
        use crate::platform::Launch;
        runner
            .launches()
            .into_iter()
            .map(|l| match l {
                Launch::Run { program, args, .. } => std::iter::once(program).chain(args).collect(),
                other => panic!("only runs: {other:?}"),
            })
            .collect()
    }

    #[test]
    fn unloading_a_free_module_runs_modprobe_through_pkexec_and_tells_it_was_unloaded() {
        let tree = modules();
        let (adapter, runner) = unloading(&tree);
        runner.prepare(crate::platform::When::Nth(0), 0, "");
        let outcome = adapter.unload("vboxdrv");
        assert_eq!(commands(&runner), [["/usr/bin/pkexec", "/usr/bin/modprobe", "-r", "--", "vboxdrv"].map(String::from).to_vec()]);
        let Outcome::Ran(ran) = outcome else { panic!("it ran: {outcome:?}") };
        assert_eq!((ran.value.message.as_str(), ran.value.error, ran.restart), ("\"vboxdrv\" was unloaded.", false, false));
    }

    #[test]
    fn after_an_unload_the_page_reads_the_modules_again_and_the_module_has_left_the_list() {
        use super::super::engine::Hub;
        let tree = modules();
        let (ctx, runner) = crate::platform::AddonContext::recording();
        let ctx = ctx.with_programs(tree.root());
        let hub = Hub::new(ctx.clone(), std::sync::Arc::new(SystemAdapter::from_context(&ctx).reading(tree.root())));
        let listed = |name: &str| hub.lock().kernel.iter().any(|m| m.service == name);
        hub.refresh();
        crate::addons::until("the modules are listed", || listed("vboxdrv"));
        runner.prepare(crate::platform::When::Nth(0), 0, "");
        runner.hold();
        hub.unload("vboxdrv".into());
        runner.wait_for(1);
        // The kernel lets go of the module while modprobe runs.
        let rest: String = tree.root().read("proc/modules").unwrap().lines().filter(|l| !l.starts_with("vboxdrv ")).map(|l| format!("{l}\n")).collect();
        tree.file("proc/modules", &rest);
        runner.release();
        crate::addons::until("the module leaves the list", || !listed("vboxdrv") && listed("nvidia"));
        assert_eq!(hub.lock().message, Some(("\"vboxdrv\" was unloaded.".to_string(), false)));
    }

    #[test]
    fn a_dismissed_prompt_says_nothing_was_changed() {
        let tree = modules();
        let (adapter, runner) = unloading(&tree);
        runner.prepare(crate::platform::When::Nth(0), 126, "");
        assert_eq!(adapter.unload("vboxdrv"), Outcome::Cancelled("The password prompt was closed: nothing was changed.".into()));
        runner.prepare(crate::platform::When::Nth(1), 127, "");
        assert_eq!(adapter.unload("vboxdrv"), Outcome::Failed("\"vboxdrv\" was not unloaded: permission was not granted.".into()));
        runner.prepare(crate::platform::When::Nth(2), 127, "Error executing command as another user: No authentication agent found.\n");
        assert_eq!(adapter.unload("vboxdrv"), Outcome::Failed("\"vboxdrv\" was not unloaded: no authentication agent could ask for the password.".into()));
    }

    #[test]
    fn a_module_outside_the_rule_is_not_unloaded_and_says_why() {
        let tree = modules();
        let (adapter, runner) = unloading(&tree);
        assert_eq!(adapter.unload("nvme"), Outcome::Failed("\"nvme\" was not unloaded. Not offered: it drives a storage device.".into()));
        assert_eq!(adapter.unload("absent"), Outcome::Failed("\"absent\" was not unloaded: it is not loaded.".into()));
        assert!(runner.launches().is_empty(), "nothing is run");
    }

    #[test]
    fn a_refusal_of_modprobe_is_told_with_its_words() {
        let tree = modules();
        let (adapter, runner) = unloading(&tree);
        runner.prepare(crate::platform::When::Nth(0), 1, "modprobe: FATAL: Module vboxdrv is in use.\n");
        let Outcome::Ran(ran) = adapter.unload("vboxdrv") else { panic!("it ran") };
        assert_eq!((ran.value.message.as_str(), ran.value.error), ("\"vboxdrv\" was not unloaded: Module vboxdrv is in use.", true));
        assert_eq!(ran.value.output, "modprobe: FATAL: Module vboxdrv is in use.\n");
    }

    #[test]
    fn without_pkexec_nothing_is_run_and_the_message_says_what_to_install() {
        let tree = modules();
        std::fs::remove_file(tree.0.join("usr/bin/pkexec")).expect("remove");
        let (adapter, runner) = unloading(&tree);
        assert_eq!(adapter.unload("vboxdrv"), Outcome::Failed(format!("\"vboxdrv\" was not unloaded: {}.", crate::platform::uninstaller::PKEXEC_MISSING)));
        assert!(runner.launches().is_empty());
    }

    /// A device tree written for one test under the system's temporary
    /// folder (sysfs names hold `:`, which a Windows checkout of a fixture
    /// folder refuses), removed when dropped.
    struct Tree(std::path::PathBuf);

    impl Tree {
        fn new(label: &str) -> Self {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("upm-drivers-{label}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("scratch tree");
            Self(dir)
        }
        fn file(&self, rel: &str, text: &str) -> &Self {
            let path = self.0.join(rel);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
            std::fs::write(path, text).expect("file");
            self
        }
        /// The device's `driver` link, as sysfs makes it, to the bus's driver folder.
        fn bind(&self, bus: &str, device: &str, driver: &str) -> &Self {
            let target = self.0.join(format!("sys/bus/{bus}/drivers/{driver}"));
            std::fs::create_dir_all(&target).expect("driver folder");
            std::os::unix::fs::symlink(&target, self.0.join(format!("sys/bus/{bus}/devices/{device}/driver"))).expect("link");
            self
        }
        fn root(&self) -> FsRoot {
            FsRoot::at(&self.0)
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const PCI_IDS: &str = "# pci.ids\n10de  NVIDIA Corporation\n\t2704  AD103 [GeForce RTX 4080]\n8086  Intel Corporation\n\ta780  Raptor Lake-S GT1 [UHD Graphics 770]\n\t7a70  Alder Lake-S PCH SMBus\n";
    const USB_IDS: &str = "# usb.ids\n046d  Logitech, Inc.\n\tc52b  Unifying Receiver\n1d6b  Linux Foundation\n\t0003  3.0 root hub\n";

    /// A desktop's device tree: two graphics cards (one bound through its
    /// link, one through its uevent), an SMBus and an unknown card with no
    /// driver, USB devices (named by the device, by the ID list, and one
    /// with no driver), a HID device, and a CPU, which is no device of a
    /// hardware bus.
    fn desktop() -> Tree {
        let t = Tree::new("desktop");
        t.file("usr/share/hwdata/pci.ids", PCI_IDS).file("usr/share/hwdata/usb.ids", USB_IDS);
        t.file("sys/bus/pci/devices/0000:00:02.0/vendor", "0x8086\n").file("sys/bus/pci/devices/0000:00:02.0/device", "0xa780\n");
        t.file("sys/bus/pci/devices/0000:00:02.0/uevent", "DRIVER=i915\nPCI_ID=8086:A780\nMODALIAS=pci:v00008086d0000A780sv00001043sd00008882bc03sc00i00\n");
        t.file("sys/bus/pci/devices/0000:01:00.0/vendor", "0x10de\n").file("sys/bus/pci/devices/0000:01:00.0/device", "0x2704\n");
        t.file("sys/bus/pci/devices/0000:01:00.0/uevent", "PCI_ID=10DE:2704\n").bind("pci", "0000:01:00.0", "nvidia");
        t.file("sys/module/nvidia/taint", "OE\n").file("sys/module/nvidia/version", "560.35.03\n").file("sys/module/i915/taint", "\n");
        t.file("sys/bus/pci/devices/0000:00:1f.4/vendor", "0x8086\n").file("sys/bus/pci/devices/0000:00:1f.4/device", "0x7a70\n");
        t.file("sys/bus/pci/devices/0000:00:1f.4/uevent", "PCI_ID=8086:7A70\n");
        t.file("sys/bus/pci/devices/0000:00:1f.5/vendor", "0x1234\n").file("sys/bus/pci/devices/0000:00:1f.5/device", "0x5678\n");
        t.file("sys/bus/usb/devices/usb1/product", "xHCI Host Controller\n").file("sys/bus/usb/devices/usb1/manufacturer", "Linux 6.12.1 xhci-hcd\n");
        t.file("sys/bus/usb/devices/usb1/idVendor", "1d6b\n").file("sys/bus/usb/devices/usb1/idProduct", "0003\n").file("sys/bus/usb/devices/usb1/uevent", "DRIVER=usb\n");
        t.file("sys/bus/usb/devices/1-0:1.0/uevent", "DRIVER=hub\n");
        t.file("sys/bus/usb/devices/1-2/idVendor", "046d\n").file("sys/bus/usb/devices/1-2/idProduct", "c52b\n").file("sys/bus/usb/devices/1-2/uevent", "DRIVER=usb\n");
        t.file("sys/bus/usb/devices/1-2:1.0/uevent", "DRIVER=usbhid\n").file("sys/bus/usb/devices/1-2:1.1/uevent", "DRIVER=usbhid\n").file("sys/bus/usb/devices/1-2:1.2/uevent", "\n");
        t.file("sys/bus/usb/devices/1-3/product", "Fingerprint Sensor\n").file("sys/bus/usb/devices/1-3/manufacturer", "Goodix\n").file("sys/bus/usb/devices/1-3/uevent", "DRIVER=usb\n");
        t.file("sys/bus/usb/devices/1-3:1.0/uevent", "\n");
        t.file("sys/bus/hid/devices/0003:046D:C52B.0001/uevent", "DRIVER=hid-generic\nHID_ID=0003:0000046D:0000C52B\nHID_NAME=Logitech USB Receiver\n");
        t.file("sys/bus/cpu/devices/cpu0/uevent", "DRIVER=processor\n");
        t
    }

    fn device<'a>(list: &'a [DeviceDriver], id: &str) -> &'a DeviceDriver {
        list.iter().find(|d| d.instance_id == id).unwrap_or_else(|| panic!("{id} listed"))
    }

    #[test]
    fn each_device_is_listed_with_its_name_bus_and_bound_driver() {
        let tree = desktop();
        let list = SystemAdapter::at(tree.root()).devices().expect("read");
        let rows: Vec<(&str, &str, &str, &str)> = list.iter().map(|d| (d.instance_id.as_str(), d.name.as_str(), d.class.as_str(), d.service.as_str())).collect();
        assert_eq!(
            rows,
            [
                ("0000:00:02.0", "Raptor Lake-S GT1 [UHD Graphics 770]", "PCI", "i915"),
                ("0000:00:1f.4", "Alder Lake-S PCH SMBus", "PCI", ""),
                ("0000:00:1f.5", "PCI device 1234:5678", "PCI", ""),
                ("0000:01:00.0", "AD103 [GeForce RTX 4080]", "PCI", "nvidia"),
                ("1-2", "Unifying Receiver", "USB", "usbhid"),
                ("1-3", "Fingerprint Sensor", "USB", ""),
                ("usb1", "xHCI Host Controller", "USB", "hub"),
                ("0003:046D:C52B.0001", "Logitech USB Receiver", "HID", "hid-generic"),
            ],
            "the CPU is no device of a hardware bus; USB interfaces fold into their device"
        );
        let gpu = device(&list, "0000:00:02.0");
        assert_eq!((gpu.provider.as_str(), gpu.manufacturer.as_str()), ("Intel Corporation", "Intel Corporation"));
        assert_eq!(gpu.hardware_ids, ["pci:v00008086d0000A780sv00001043sd00008882bc03sc00i00"], "the modalias is the device's hardware ID");
        assert!(gpu.present && gpu.started && gpu.status() == "Working");
        assert_eq!(device(&list, "1-2").provider, "Logitech, Inc.", "the ID list names the maker");
        assert_eq!(device(&list, "1-3").provider, "Goodix", "the device names its maker");
    }

    #[test]
    fn a_device_with_no_bound_driver_is_shown_as_having_none() {
        let tree = desktop();
        let list = SystemAdapter::at(tree.root()).devices().expect("read");
        for id in ["0000:00:1f.4", "1-3"] {
            let d = device(&list, id);
            assert_eq!(d.service, "", "{id}: no driver");
            assert!(d.present && !d.started, "{id}: connected, not driven");
            assert_eq!(d.problem, 0, "{id}: no Windows problem code is made up");
        }
        let none = device(&list, "0000:00:1f.4");
        assert_eq!(super::super::page::driver_row(none, &WORDS), Some(("Driver", "None: no driver is bound to it".to_string())));
        let bound = device(&list, "0000:00:02.0");
        assert_eq!(super::super::page::driver_row(bound, &WORDS), Some(("Driver", "i915".to_string())));
    }

    #[test]
    fn a_device_driven_by_an_out_of_tree_module_is_not_shipped_with_the_system() {
        let tree = desktop();
        let list = SystemAdapter::at(tree.root()).devices().expect("read");
        let nvidia = device(&list, "0000:01:00.0");
        assert!(nvidia.third_party());
        assert_eq!(nvidia.version, "560.35.03");
        let intel = device(&list, "0000:00:02.0");
        assert!(!intel.third_party(), "an in-tree driver ships with the system");
        assert_eq!(intel.version, "");
    }

    #[test]
    fn a_kernel_without_a_device_tree_says_it_could_not_be_read() {
        let missing = SystemAdapter::at(fixture("no-such-tree")).devices().unwrap_err();
        assert_eq!(missing, "The kernel's list of devices could not be read.");
    }

    /// A machine's loaded modules for the unload rule (#326): one free
    /// module, one other modules use, one in use, one the kernel cannot
    /// unload, one on its way out, and modules behind a mounted file system,
    /// a disk, a graphics card, a network connection that is up and a
    /// wireless card that is down. The programs run as root are under the
    /// same tree.
    fn modules() -> Tree {
        let t = Tree::new("modules");
        t.file(
            "proc/modules",
            "vboxdrv 618496 0 - Live 0x0 (OE)\n\
             nvidia 54329344 1 nvidia_drm, Live 0x0 (POE)\n\
             snd_timer 49152 3 - Live 0x0\n\
             permanent 16384 - - Live 0x0\n\
             leaving 16384 0 - Unloading 0x0\n\
             btrfs 2027520 0 - Live 0x0\n\
             nvme 61440 0 - Live 0x0\n\
             amdgpu 14741504 0 - Live 0x0\n\
             e1000e 356352 0 - Live 0x0\n\
             iwlwifi 598016 0 - Live 0x0\n\
             wireguard 118784 0 - Live 0x0\n\
             veth 45056 0 - Live 0x0\n",
        );
        t.file("proc/mounts", "/dev/nvme0n1p2 / btrfs rw,relatime 0 0\nproc /proc proc rw 0 0\n");
        for (module, driver, device, class) in [("nvme", "pci:nvme", "0000:02:00.0", "0x010802"), ("amdgpu", "pci:amdgpu", "0000:03:00.0", "0x030000"), ("e1000e", "pci:e1000e", "0000:00:1f.6", "0x020000"), ("iwlwifi", "pci:iwlwifi", "0000:04:00.0", "0x028000")] {
            t.file(&format!("sys/module/{module}/drivers/{driver}/{device}/uevent"), "");
            t.file(&format!("sys/bus/pci/devices/{device}/class"), class);
        }
        t.file("sys/bus/pci/devices/0000:00:1f.6/net/eno1/operstate", "up\n");
        t.file("sys/bus/pci/devices/0000:04:00.0/net/wlan0/operstate", "down\n");
        // A virtual interface: no device of a bus, its type names the module,
        // and a tunnel reports its state as unknown while it carries traffic.
        t.file("sys/class/net/wg0/uevent", "DEVTYPE=wireguard\nINTERFACE=wg0\nIFINDEX=5\n").file("sys/class/net/wg0/operstate", "unknown\n");
        // The loopback interface (type 772), always there and in state unknown.
        t.file("sys/class/net/lo/uevent", "INTERFACE=lo\nIFINDEX=1\n").file("sys/class/net/lo/operstate", "unknown\n").file("sys/class/net/lo/type", "772\n");
        t.file("usr/bin/pkexec", "").file("usr/bin/modprobe", "");
        t
    }

    /// A virtual interface nothing names the module of (a veth end: no
    /// DEVTYPE, no device), up.
    fn with_veth(t: &Tree) {
        t.file("sys/class/net/veth0/uevent", "INTERFACE=veth0\nIFINDEX=7\n").file("sys/class/net/veth0/operstate", "up\n").file("sys/class/net/veth0/type", "1\n");
    }

    #[test]
    fn a_virtual_link_module_is_not_offered_while_an_interface_nothing_names_is_in_use() {
        let tree = modules();
        let note = |tree: &Tree| module(&SystemAdapter::at(tree.root()).kernel().expect("read"), "veth").unload_note(false);
        assert_eq!(note(&tree), (true, "Needs administrator rights (the system will ask)."), "the loopback and named interfaces do not count");
        with_veth(&tree);
        assert_eq!(note(&tree), (false, "Not offered: it drives a network connection in use."));
        assert!(module(&SystemAdapter::at(tree.root()).kernel().expect("read"), "vboxdrv").unload_note(false).0, "other modules are not held back");
    }

    #[test]
    fn unload_is_offered_only_for_a_free_module_outside_the_critical_classes_and_others_say_why() {
        let tree = modules();
        let list = SystemAdapter::at(tree.root()).kernel().expect("read");
        let notes: Vec<(&str, (bool, &str))> = list.iter().map(|d| (d.service.as_str(), d.unload_note(false))).collect();
        assert_eq!(
            notes,
            [
                ("vboxdrv", (true, "Needs administrator rights (the system will ask).")),
                ("nvidia", (false, "Not offered: other modules use it.")),
                ("snd_timer", (false, "Not offered: it is in use.")),
                ("permanent", (false, "Not offered: the kernel cannot unload it.")),
                ("leaving", (false, "Not offered: it is loading or unloading.")),
                ("btrfs", (false, "Not offered: a mounted file system uses it.")),
                ("nvme", (false, "Not offered: it drives a storage device.")),
                ("amdgpu", (false, "Not offered: it drives a graphics card in use.")),
                ("e1000e", (false, "Not offered: it drives a network connection in use.")),
                ("iwlwifi", (true, "Needs administrator rights (the system will ask).")),
                ("wireguard", (false, "Not offered: it drives a network connection in use.")),
                ("veth", (true, "Needs administrator rights (the system will ask).")),
            ]
        );
        assert_eq!(module(&list, "vboxdrv").unload_note(true), (true, "Offered."), "run as administrator");
    }

    /// The prepared `fwupdmgr get-updates --json` reply: three devices
    /// with an update (one needing a restart, one a shutdown, one without
    /// notes nor vendor of its own) and one without.
    fn fwupd_updates() -> String {
        std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/addons/drivers/fixtures/fwupd-get-updates.json")).expect("fixture")
    }

    /// The Linux adapter with fwupdmgr installed (or not), and its runner.
    fn firmware(installed: bool) -> (Tree, SystemAdapter, std::sync::Arc<crate::platform::RecordingRunner>) {
        let tree = Tree::new("fwupd");
        tree.file("usr/bin/pkexec", "");
        if installed {
            tree.file("usr/bin/fwupdmgr", "");
        }
        let (adapter, runner) = unloading(&tree);
        (tree, adapter, runner)
    }

    fn found(search: Search) -> Vec<super::super::engine::DriverUpdate> {
        match search {
            Search::Found(list) => list,
            other => panic!("found: {other:?}"),
        }
    }

    fn words(command: &[&str]) -> Vec<String> {
        command.iter().map(|w| w.to_string()).collect()
    }

    const REFRESH: [&str; 3] = ["/usr/bin/fwupdmgr", "refresh", "--json"];
    const GET_UPDATES: [&str; 3] = ["/usr/bin/fwupdmgr", "get-updates", "--json"];

    #[test]
    fn checking_refreshes_the_firmware_list_then_lists_each_device_with_an_update() {
        use super::super::engine::AfterInstall;
        let (_tree, adapter, runner) = firmware(true);
        runner.prepare(crate::platform::When::Nth(0), 0, "");
        runner.prepare(crate::platform::When::Nth(1), 0, &fwupd_updates());
        let list = found(adapter.search_updates(&AtomicBool::new(false)));
        assert_eq!(commands(&runner), [words(&REFRESH), words(&GET_UPDATES)]);
        let rows: Vec<(&str, &str, &str, &str, AfterInstall, bool)> = list.iter().map(|u| (u.id.as_str(), u.model.as_str(), u.current_version.as_str(), u.version.as_str(), u.after, u.worth_installing())).collect();
        assert_eq!(
            rows,
            [
                ("04e17fcf7d3de91da49a163ffe4907855c3648be", "SSD 980 PRO 2TB", "5B2QGXA7", "5B2QGXA7.1", AfterInstall::Restart, true),
                ("b11f5b87c4d5e36ea6eb4a30e4fe62bf6ce5aa55", "Bolt Receiver", "MPR05.03_B0020", "MPR05.03_B0021", AfterInstall::Nothing, true),
                ("372d7802dc313600c7112c8db3842d29dd8ef30d", "System Firmware", "12375", "12401", AfterInstall::Shutdown, true),
                ("a1b2c3d4e5f60718293a4b5c6d7e8f9012345678", "Touchpad", "1.2", "1.3", AfterInstall::Nothing, false),
            ],
            "the newest release of each updatable device; a device without one, or not updatable, is left out"
        );
        assert_eq!(list.iter().map(|u| u.blocked.as_deref()).collect::<Vec<_>>(), [None, None, None, Some("Not offered now: connect the computer to AC power.")], "a device with a problem says why it cannot be installed now");
        let ssd = &list[0];
        assert_eq!((ssd.provider.as_str(), ssd.date.as_str(), ssd.size), ("Samsung", "2025-01-01", 2_097_152.0));
        assert_eq!(ssd.notes, "This release fixes a wear-levelling problem.\n\u{2022} Lowers the temperature reported at idle — 5 °C\n\u{2022} Fixes \"read-only\" mode after power loss & resume");
        let bolt = &list[1];
        assert_eq!((bolt.provider.as_str(), bolt.notes.as_str(), bolt.date.as_str(), bolt.size), ("Logitech", "", "", 0.0), "the release's vendor stands in; missing fields stay empty");
    }

    #[test]
    fn a_check_with_no_update_finds_none() {
        let (_tree, adapter, runner) = firmware(true);
        runner.prepare(crate::platform::When::Nth(0), 0, "");
        runner.prepare(crate::platform::When::Nth(1), 0, "{\n  \"Devices\": [\n  ]\n}\n");
        assert!(found(adapter.search_updates(&AtomicBool::new(false))).is_empty());
        // fwupdmgr's "nothing to do", by exit code or by its error.
        runner.prepare(crate::platform::When::Nth(2), 2, "Metadata is up to date; use --force to refresh again.\n");
        runner.prepare(crate::platform::When::Nth(3), 2, "No updatable devices\n");
        assert!(found(adapter.search_updates(&AtomicBool::new(false))).is_empty());
        runner.prepare(crate::platform::When::Nth(4), 0, "");
        runner.prepare(crate::platform::When::Nth(5), 1, "{\n  \"Error\": {\n    \"Domain\": \"FwupdError\",\n    \"Code\": 9,\n    \"Message\": \"No updates available\"\n  }\n}\n");
        assert!(found(adapter.search_updates(&AtomicBool::new(false))).is_empty());
    }

    #[test]
    fn a_failed_check_tells_the_daemons_message() {
        let (_tree, adapter, runner) = firmware(true);
        // Offline: the refresh fails, and nothing else is run.
        runner.prepare(crate::platform::When::Nth(0), 1, "{\n  \"Error\": {\n    \"Domain\": \"FwupdError\",\n    \"Code\": 5,\n    \"Message\": \"Failed to download https://cdn.fwupd.org/downloads/firmware.xml.zst: Could not resolve hostname\"\n  }\n}\n");
        let Search::Failed(why) = adapter.search_updates(&AtomicBool::new(false)) else { panic!("failed") };
        assert_eq!(why, "Could not refresh the list of firmware updates: Failed to download https://cdn.fwupd.org/downloads/firmware.xml.zst: Could not resolve hostname.");
        assert_eq!(runner.launches().len(), 1);
        runner.prepare(crate::platform::When::Nth(1), 0, "");
        runner.prepare(crate::platform::When::Nth(2), 1, "Failed to connect to daemon\n");
        let Search::Failed(why) = adapter.search_updates(&AtomicBool::new(false)) else { panic!("failed") };
        assert_eq!(why, "Could not check for firmware updates: Failed to connect to daemon.");
    }

    #[test]
    fn without_fwupd_the_check_names_what_to_install_and_nothing_is_run() {
        let (_tree, adapter, runner) = firmware(false);
        let Search::Failed(why) = adapter.search_updates(&AtomicBool::new(false)) else { panic!("failed") };
        assert_eq!(why, FWUPD_MISSING);
        assert!(why.contains("\"fwupd\" package"), "{why}");
        assert_eq!(adapter.install_updates(&[SSD.to_string()], false), Outcome::Failed(FWUPD_MISSING.into()));
        assert!(runner.launches().is_empty());
    }

    /// `fwupdmgr update` for the device `id`, non-interactively.
    fn update_command(id: &str) -> Vec<String> {
        words(&["/usr/bin/fwupdmgr", "update", id, "--json", "--assume-yes"])
    }

    const GET_DEVICES: [&str; 3] = ["/usr/bin/fwupdmgr", "get-devices", "--json"];

    /// `fwupdmgr get-devices --json`'s reply after an install: each device
    /// with its version and update state (fwupd's number, None when unset).
    fn devices_now(devices: &[(&str, &str, Option<u8>)]) -> String {
        let list: Vec<String> = devices
            .iter()
            .map(|(id, version, state)| {
                let state = state.map(|s| format!(",\n      \"UpdateState\": {s}")).unwrap_or_default();
                format!("    {{\n      \"DeviceId\": \"{id}\",\n      \"Version\": \"{version}\"{state}\n    }}")
            })
            .collect();
        format!("{{\n  \"Devices\": [\n{}\n  ]\n}}\n", list.join(",\n"))
    }

    const SSD: &str = "04e17fcf7d3de91da49a163ffe4907855c3648be";
    const BOLT: &str = "b11f5b87c4d5e36ea6eb4a30e4fe62bf6ce5aa55";
    const SYSTEM: &str = "372d7802dc313600c7112c8db3842d29dd8ef30d";
    const TOUCHPAD: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";

    #[test]
    fn installing_updates_each_selected_device_confirms_it_changed_and_tells_a_restart_is_needed() {
        let (_tree, adapter, runner) = firmware(true);
        runner.prepare(crate::platform::When::Nth(0), 0, &fwupd_updates());
        runner.prepare(crate::platform::When::Nth(1), 0, "");
        runner.prepare(crate::platform::When::Nth(2), 0, "");
        // The SSD waits for the restart to apply; the receiver has its new version.
        runner.prepare(crate::platform::When::Nth(3), 0, &devices_now(&[(SSD, "5B2QGXA7", Some(4)), (BOLT, "MPR05.03_B0021", Some(2))]));
        let outcome = adapter.install_updates(&[SSD.to_string(), BOLT.to_string()], true);
        assert_eq!(commands(&runner), [words(&GET_UPDATES), update_command(SSD), update_command(BOLT), words(&GET_DEVICES)], "the fwupd daemon asks for permission itself: no pkexec");
        let Outcome::Ran(ran) = outcome else { panic!("ran: {outcome:?}") };
        assert_eq!(ran.value, UpdatesInstalled { installed: vec![SSD.into(), BOLT.into()], message: "Installed 2 firmware updates.".into(), error: false });
        assert!(ran.restart, "the SSD needs a restart");
        assert_eq!(ran.restore_note, None);
    }

    #[test]
    fn a_run_that_ends_well_but_leaves_the_old_version_reports_not_installed_and_asks_no_restart() {
        let (_tree, adapter, runner) = firmware(true);
        runner.prepare(crate::platform::When::Nth(0), 0, &fwupd_updates());
        runner.prepare(crate::platform::When::Nth(1), 0, "");
        // A success left from an earlier update is not this one.
        runner.prepare(crate::platform::When::Nth(2), 0, &devices_now(&[(SYSTEM, "12375", Some(2))]));
        let Outcome::Ran(ran) = adapter.install_updates(&[SYSTEM.to_string()], false) else { panic!("ran") };
        assert_eq!(ran.value, UpdatesInstalled { installed: vec![], message: "System Firmware was not updated: fwupd left it at version 12375.".into(), error: true });
        assert!(!ran.restart, "nothing was installed");
    }

    #[test]
    fn a_firmware_update_that_needs_a_shutdown_says_so() {
        let (_tree, adapter, runner) = firmware(true);
        runner.prepare(crate::platform::When::Nth(0), 0, &fwupd_updates());
        runner.prepare(crate::platform::When::Nth(1), 0, "");
        runner.prepare(crate::platform::When::Nth(2), 0, &devices_now(&[(SYSTEM, "12375", Some(4))]));
        let Outcome::Ran(ran) = adapter.install_updates(&[SYSTEM.to_string()], false) else { panic!("ran") };
        assert_eq!(ran.value.message, "Installed 1 firmware update. Shut the computer down and start it again to finish System Firmware.");
        assert!(ran.restart);
    }

    #[test]
    fn a_device_with_a_problem_is_not_installed_and_says_why() {
        let (_tree, adapter, runner) = firmware(true);
        runner.prepare(crate::platform::When::Nth(0), 0, &fwupd_updates());
        let Outcome::Ran(ran) = adapter.install_updates(&[TOUCHPAD.to_string()], false) else { panic!("ran") };
        assert_eq!(ran.value, UpdatesInstalled { installed: vec![], message: "Touchpad was not updated. Not offered now: connect the computer to AC power.".into(), error: true });
        assert!(!ran.restart);
        assert_eq!(commands(&runner), [words(&GET_UPDATES)], "no update is run for it");
    }

    #[test]
    fn a_dismissed_permission_prompt_says_nothing_was_installed() {
        let (_tree, adapter, runner) = firmware(true);
        runner.prepare(crate::platform::When::Nth(0), 0, &fwupd_updates());
        runner.prepare(crate::platform::When::Nth(1), 1, "{\n  \"Error\": {\n    \"Domain\": \"FwupdError\",\n    \"Code\": 4,\n    \"Message\": \"Failed to obtain auth\"\n  }\n}\n");
        assert_eq!(adapter.install_updates(&[SSD.to_string(), BOLT.to_string()], false), Outcome::Cancelled("The permission prompt was closed: nothing was installed.".into()));
        assert_eq!(runner.launches().len(), 2, "the second device is not tried");
    }

    #[test]
    fn a_failed_install_tells_the_daemons_message_and_what_was_installed_before() {
        let (_tree, adapter, runner) = firmware(true);
        runner.prepare(crate::platform::When::Nth(0), 0, &fwupd_updates());
        runner.prepare(crate::platform::When::Nth(1), 0, "");
        runner.prepare(crate::platform::When::Nth(2), 1, "{\n  \"Error\": {\n    \"Domain\": \"FwupdError\",\n    \"Code\": 12,\n    \"Message\": \"Cannot install update when not on AC power unless forced\"\n  }\n}\n");
        runner.prepare(crate::platform::When::Nth(3), 0, &devices_now(&[(BOLT, "MPR05.03_B0021", None), (SSD, "5B2QGXA7", None)]));
        let Outcome::Ran(ran) = adapter.install_updates(&[BOLT.to_string(), SSD.to_string()], false) else { panic!("ran") };
        assert_eq!(ran.value, UpdatesInstalled { installed: vec![BOLT.into()], message: "Installed 1 firmware update. SSD 980 PRO 2TB was not updated: Cannot install update when not on AC power unless forced.".into(), error: true });
        assert!(!ran.restart, "the Bolt Receiver needs no restart");
    }

    #[test]
    fn firmware_installs_enter_the_install_queue_as_fwupd_items() {
        assert_eq!(super::super::engine::update_queue_items(&[SSD.into(), BOLT.into()]), [("fwupd".to_string(), SSD.to_string()), ("fwupd".to_string(), BOLT.to_string())]);
    }

    #[test]
    fn an_id_that_is_no_device_id_is_never_run() {
        let (_tree, adapter, runner) = firmware(true);
        assert_eq!(adapter.install_updates(&["--force".to_string()], false), Outcome::Failed("\"--force\" is no firmware device id: nothing was installed.".into()));
        assert!(runner.launches().is_empty());
    }

    #[test]
    fn the_windows_only_families_stay_hidden() {
        let offered = SystemAdapter::OFFERED;
        assert!(!offered.reads_store && !offered.reads_filters, "no driver store nor filter drivers");
        assert!(offered.search_updates && offered.install_updates, "firmware updates through fwupd");
        assert!(!offered.install_package && !offered.device_actions, "no INF package nor device actions");
        let adapter = SystemAdapter::at(fixture("no-such-tree"));
        assert_eq!(adapter.store().unwrap_err(), not_read_on_this_system());
        assert!(matches!(adapter.filters(), FilterRead::Failed(_)));
    }
}
