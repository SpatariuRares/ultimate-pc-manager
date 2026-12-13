//! Loaded kernel modules: reading the list and the rule that decides whether
//! a module may be unloaded.

use super::*;

/// What the kernel list says when `/proc/modules` cannot be read.
pub(super) const MODULES_UNREAD: &str = "drivers.linux.modulesUnread";

/// One line of `/proc/modules` (`name size refcount users state address
/// [taint]`, the users comma-ended or `-`), with the module's version and
/// taint from `/sys/module/<name>` when it has them. A module whose taint
/// says "out of tree" (`O`: built outside the kernel, as DKMS and vendor
/// modules are) is not shipped with the system. `mounted` are the file
/// system types mounted now.
pub(super) fn loaded_module(root: &FsRoot, mounted: &[String], line: &str) -> Option<KernelDriver> {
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
        start_type: "drivers.startType.loaded",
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
pub(super) const OTHER_MODULES_USE_IT: &str = "drivers.linux.otherModulesUseIt";
pub(super) const IN_USE: &str = "drivers.linux.inUse";
pub(super) const CANNOT_UNLOAD: &str = "drivers.linux.cannotUnload";
pub(super) const NOT_SETTLED: &str = "drivers.linux.notSettled";
pub(super) const MOUNTED: &str = "drivers.linux.mounted";
pub(super) const STORAGE: &str = "drivers.linux.storage";
pub(super) const GRAPHICS: &str = "drivers.linux.graphics";
pub(super) const NETWORK: &str = "drivers.linux.network";

/// The owner's rule for unloading a module (#326): offered only when no
/// one uses it (use count 0, no dependent module), it is settled (`Live`)
/// and it is in no critical class (a mounted file system, a storage device,
/// a graphics card in use, a network connection that is up). A module of
/// `/proc/modules` is never built into the kernel: built-in ones are not
/// listed there. A use count of `-` means the kernel cannot unload it.
pub(super) fn unload_verdict(root: &FsRoot, mounted: &[String], name: &str, refcount: &str, used_by: &[String], state: &str) -> Result<(), &'static str> {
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
pub(super) fn active(root: &FsRoot, dir: &str) -> bool {
    matches!(root.read(&format!("{dir}/operstate")).as_deref(), Some("up" | "unknown" | "dormant"))
}

/// Whether the module `name` owns a network interface that may carry
/// traffic, virtual ones included (WireGuard, bridges, bonds, VLANs, TUN),
/// which no device of a bus links to: `modprobe -r` would delete them. An
/// interface is the module's when its type (`DEVTYPE` in its uevent) or its
/// device's driver names the module. The loopback interface names none.
/// Where nothing names an interface's module (a veth end, a macvlan…),
/// every virtual-link module counts as owning it.
pub(super) fn owns_active_interface(root: &FsRoot, name: &str) -> bool {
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
pub(super) const VIRTUAL_LINK_MODULES: &[&str] = &["veth", "macvlan", "macvtap", "ipvlan", "vxlan", "geneve", "dummy", "ifb", "nlmon", "vcan", "vrf"];

/// The file system types mounted now (the third word of each `/proc/mounts` line).
pub(super) fn mounted_types(root: &FsRoot) -> Vec<String> {
    root.read("proc/mounts").unwrap_or_default().lines().filter_map(|l| l.split_whitespace().nth(2).map(str::to_string)).collect()
}

/// The module behind a mounted file system type: FUSE's types ("fuseblk",
/// "fuse.sshfs") are the `fuse` module's, the others their own.
pub(super) fn filesystem_module(fstype: &str) -> &str {
    if fstype == "fuseblk" || fstype.starts_with("fuse.") {
        "fuse"
    } else {
        fstype
    }
}

/// The devices the module `name` drives, each with its bus and its folder:
/// its drivers are listed in `/sys/module/<name>/drivers` as `bus:driver`,
/// each folder holding the devices bound to it.
pub(super) fn driven_devices(root: &FsRoot, name: &str) -> Vec<(String, String)> {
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
pub(super) fn pci_class(root: &FsRoot, dir: &str) -> Option<String> {
    root.read(&format!("{dir}/class")).and_then(|c| c.trim_start_matches("0x").get(..2).map(str::to_string))
}

/// A storage device: a PCI mass storage controller, a USB mass storage
/// interface, a SCSI or MMC device, or a device holding block devices.
pub(super) fn is_storage(root: &FsRoot, bus: &str, dir: &str) -> bool {
    let by_class = match bus {
        "pci" => pci_class(root, dir).as_deref() == Some("01"),
        "usb" => root.read(&format!("{dir}/bInterfaceClass")).as_deref() == Some("08"),
        "scsi" | "mmc" => true,
        _ => false,
    };
    by_class || root.probe(&format!("{dir}/block"))
}
