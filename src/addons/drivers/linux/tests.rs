//! The Linux adapter's tests: modules, unloading and devices.

use super::*;
use super::super::engine::KernelKind;

mod firmware;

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
    assert_eq!((tr(WORDS.kernel_drivers_tile), tr(WORDS.kernel_third_party_tile)), ("Kernel modules known to the system", "Not shipped with the system"));
    assert_eq!(WORDS.shipped_with_system, None, "the system's own drivers keep their date");
    let w = WORDS;
    let u = w.updates;
    let update_words = [u.check_on_open, u.select_hint, u.all_up_to_date, u.check_explained, u.searches, u.download_from, u.also_offers, u.older_offer, u.not_compared, u.newer_available, u.older_than_this, u.nothing_newer, u.offered_column, u.maker_first, u.maker_may, u.older_confirm, u.details_line].map(tr);
    let page_words = [w.kernel_drivers_tile, w.kernel_third_party_tile, w.kernel_reading, w.nothing_reported, w.store_nothing_reported, w.store_inbox_note, w.store_strip_note, w.update_column, w.restart_to_finish, w.admin_prompt, w.unload_asked].map(tr);
    let counted = [w.ready_headline, w.install_confirm, w.installing].map(|key| crate::i18n::tn(key, 2, &[]));
    for text in page_words.into_iter().chain(update_words).chain(counted.iter().map(String::as_str)) {
        for windows in ["Windows", "Microsoft", "service control manager"] {
            assert!(!text.contains(windows), "no {windows:?} on Linux: {text}");
        }
    }
}

#[test]
fn the_engine_words_name_no_windows_facility() {
    let e = ENGINE;
    for text in [e.searching, e.search_failed, e.confirm_prompt, e.started_at_boot, e.unload_asks_rights, e.enable_consequence, e.rollback_consequence, e.system_restarts, e.ships_with_system].map(tr) {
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
fn the_windows_only_families_stay_hidden() {
    let offered = SystemAdapter::OFFERED;
    assert!(!offered.reads_store && !offered.reads_filters, "no driver store nor filter drivers");
    assert!(offered.search_updates && offered.install_updates, "firmware updates through fwupd");
    assert!(!offered.install_package && !offered.device_actions, "no INF package nor device actions");
    let adapter = SystemAdapter::at(fixture("no-such-tree"));
    assert_eq!(adapter.store().unwrap_err(), not_read_on_this_system());
    assert!(matches!(adapter.filters(), FilterRead::Failed(_)));
}
