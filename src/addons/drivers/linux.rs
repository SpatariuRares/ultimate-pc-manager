//! The Linux Drivers adapter and words: the devices with their bound driver and the loaded kernel modules are read; every other list says it is not available yet.

use std::sync::atomic::AtomicBool;

use super::action::{Offered, Outcome, PackageRuns, Search, Told, UpdatesInstalled};
use super::engine::{DeviceAction, DeviceDriver, KernelDriver, SecurityReading};
use super::filters::FilterRead;
use super::store::StorePackage;
use super::DriversAdapter;
use crate::availability::{declares, not_read_on_this_system, SystemFacility};
use crate::fs_root::FsRoot;

/// The system facilities the Drivers adapter implements on Linux: none yet
/// (no driver store nor filter drivers).
pub const FACILITIES: &[SystemFacility] = &[];

/// The reasons the adapter names for a missing system facility here: none.
pub const REASONS: &[(SystemFacility, &str)] = &[];

/// The Drivers adapter on Linux: it reads the kernel's device model and
/// loaded modules from `/sys` and `/proc` under its filesystem root and runs
/// nothing; every
/// other read answers "not available yet" explicitly.
#[derive(Clone, Debug)]
pub struct SystemAdapter {
    root: FsRoot,
}

impl SystemAdapter {
    /// No driver action on Linux yet; the driver store and the filter
    /// drivers are read only where [`FACILITIES`] declares them.
    pub const OFFERED: Offered = Offered {
        reads_store: declares(FACILITIES, SystemFacility::DriverStore),
        reads_filters: declares(FACILITIES, SystemFacility::FilterDrivers),
        ..Offered::NONE
    };

    /// The adapter for the add-on context (whose runner it does not need yet).
    pub fn from_context(_ctx: &crate::platform::AddonContext) -> Self {
        Self::at(FsRoot::system())
    }

    /// The adapter reading the system under `root` (a fixture tree in tests).
    pub fn at(root: FsRoot) -> Self {
        Self { root }
    }
}

/// What the kernel list says when `/proc/modules` cannot be read.
const MODULES_UNREAD: &str = "The kernel's list of loaded modules could not be read.";

/// One line of `/proc/modules` (`name size refcount users state address
/// [taint]`, the users comma-ended or `-`), with the module's version and
/// taint from `/sys/module/<name>` when it has them. A module whose taint
/// says "out of tree" (`O`: built outside the kernel, as DKMS and vendor
/// modules are) is not shipped with the system.
fn loaded_module(root: &FsRoot, line: &str) -> Option<KernelDriver> {
    let mut words = line.split_whitespace();
    let name = words.next()?.to_string();
    let size = words.next()?.parse::<u64>().ok();
    let _refcount = words.next()?;
    let used_by = words.next()?.split(',').filter(|u| !u.is_empty() && *u != "-").map(str::to_string).collect();
    let _state = words.next()?;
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
        ..Default::default()
    })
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

/// The PCI and USB ID lists (`hwdata`'s `pci.ids` and `usb.ids`), read
/// once per listing and only when a device needs them.
#[derive(Default)]
struct IdLists {
    pci: std::cell::OnceCell<String>,
    usb: std::cell::OnceCell<String>,
}

impl IdLists {
    fn list<'a>(cell: &'a std::cell::OnceCell<String>, root: &FsRoot, file: &str) -> &'a str {
        cell.get_or_init(|| root.read_first(&[&format!("usr/share/hwdata/{file}"), &format!("usr/share/misc/{file}")]).unwrap_or_default())
    }
}

/// The vendor's and the device's names in an ID list: a vendor line
/// ("8086  Intel Corporation") holds its devices on the lines under it, one
/// tab in ("\ta780  Raptor Lake-S GT1 [UHD Graphics 770]").
fn id_names(list: &str, vendor: &str, device: &str) -> (Option<String>, Option<String>) {
    let mut lines = list.lines().skip_while(|l| !l.starts_with(&format!("{vendor}  ")));
    let Some(vendor_line) = lines.next() else { return (None, None) };
    let model = lines.take_while(|l| l.starts_with('\t') || l.starts_with('#') || l.is_empty()).find_map(|l| l.strip_prefix('\t')?.strip_prefix(&format!("{device}  ")));
    (Some(vendor_line[vendor.len()..].trim().to_string()), model.map(|m| m.trim().to_string()))
}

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
fn bus_device(root: &FsRoot, ids: &IdLists, bus: &Bus, name: &str, names: &[String]) -> Option<DeviceDriver> {
    let dir = format!("sys/bus/{}/devices/{name}", bus.dir);
    let attribute = |file: &str| root.read(&format!("{dir}/{file}"));
    let (driver, maker, model) = match bus.dir {
        "pci" => {
            let (vendor, device) = (hex_id(root, &format!("{dir}/vendor"))?, hex_id(root, &format!("{dir}/device"))?);
            let (v, d) = id_names(IdLists::list(&ids.pci, root, "pci.ids"), &vendor, &device);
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
                (Some(v), Some(p)) => id_names(IdLists::list(&ids.usb, root, "usb.ids"), v, p),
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
        let ids = IdLists::default();
        let mut devices = Vec::new();
        for bus in BUSES {
            let names = self.root.list_dir(&format!("sys/bus/{}/devices", bus.dir));
            devices.extend(names.iter().filter_map(|name| bus_device(&self.root, &ids, bus, name, &names)));
        }
        Ok(devices)
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        let text = self.root.read("proc/modules").ok_or_else(|| MODULES_UNREAD.to_string())?;
        Ok(text.lines().filter_map(|line| loaded_module(&self.root, line)).collect())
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
    // No driver action exists on Linux yet: each is answered as
    // unsupported, and nothing is run.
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

// What the add-on says on Linux. The devices and the loaded kernel modules are read, so
// the words name no system's facility and promise no updates; the other
// lists say "not on this system" through the availability wording.

/// What the add-on does.
pub const DESCRIPTION: &str = "Installed drivers and their versions.";

/// Nothing is run and nothing needs administrator rights yet.
pub fn requirements() -> crate::addons::Requirements {
    crate::addons::Requirements::default()
}

/// The tab of the drivers that come with the system.
pub const BUILTIN_TAB: &str = "Built into the system";

/// The Drivers page's words on Linux: they name no system's facility.
/// Linux has no driver store, no driver updates and no placeholder date
/// here: those words are never drawn.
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
    restart_to_finish: "Restart the computer to finish installing drivers.",
    admin_prompt: "The system asks for administrator permission",
    unload_asked: "The system will be asked to stop \"{0}\".",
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
    },
};

/// The engine's words on Linux: they name no system's facility. Linux
/// offers no driver action here, so most are never shown.
pub const ENGINE: super::engine::EngineWords = super::engine::EngineWords {
    searching: "Checking for driver updates\u{2026}",
    search_failed: "Could not check for driver updates",
    confirm_prompt: "confirm the administrator prompt",
    started_at_boot: "Not offered: the system loaded it at boot, and the kernel refuses to stop a driver it started itself.",
    unload_asks_rights: "Needs administrator rights (the system will ask); most drivers refuse the request while the system runs.",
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
    fn every_driver_action_is_unsupported_on_linux_and_nothing_is_run() {
        let (ctx, runner) = crate::platform::AddonContext::recording();
        crate::addons::drivers::action::assert_every_action_unsupported(&SystemAdapter::from_context(&ctx));
        assert!(runner.launches().is_empty(), "nothing is run for them");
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

    #[test]
    fn the_windows_only_families_stay_hidden() {
        let offered = SystemAdapter::OFFERED;
        assert!(!offered.reads_store && !offered.reads_filters, "no driver store nor filter drivers");
        assert!(!offered.search_updates && !offered.install_package && !offered.device_actions, "no Windows Update nor INF package");
        let adapter = SystemAdapter::at(fixture("no-such-tree"));
        assert_eq!(adapter.store().unwrap_err(), not_read_on_this_system());
        assert!(matches!(adapter.filters(), FilterRead::Failed(_)));
    }
}
