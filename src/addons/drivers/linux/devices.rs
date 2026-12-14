//! The devices on each bus and the driver bound to them.

use super::*;

/// What the device list says when the kernel's device model (`/sys/bus`)
/// cannot be read.
pub(super) const DEVICES_UNREAD: &str = "drivers.linux.devicesUnread";

/// The buses whose devices are hardware a person plugs in or the machine is
/// built from; the kernel's own buses (cpu, memory, workqueue…) are left out.
pub(super) const BUSES: &[Bus] = &[
    Bus { dir: "pci", label: "PCI" },
    Bus { dir: "usb", label: "USB" },
    Bus { dir: "hid", label: "HID" },
    Bus { dir: "virtio", label: "Virtio" },
];

/// The driver bound to the device folder `dir`: the name its `driver` link
/// points to, else the `DRIVER` its uevent names; empty when none is bound.
pub(super) fn bound_driver(root: &FsRoot, dir: &str) -> String {
    let linked = std::fs::read_link(root.path(&format!("{dir}/driver"))).ok().and_then(|t| t.file_name().map(|n| n.to_string_lossy().into_owned()));
    linked.or_else(|| uevent(root, dir, "DRIVER")).unwrap_or_default()
}


/// The device `name` of `bus` (`names` are all of the bus's entries), with
/// the driver bound to it, or None when the entry is no device of its own
/// (a USB interface, folded into its device). A USB device is driven
/// through its interfaces, so their drivers are its drivers; the generic
/// `usb` driver every USB device carries says nothing.
pub(super) fn bus_device(root: &FsRoot, ids: &IdLists<'_>, bus: &Bus, name: &str, names: &[String]) -> Option<DeviceDriver> {
    let dir = format!("sys/bus/{}/devices/{name}", bus.dir);
    let attribute = |file: &str| root.read(&format!("{dir}/{file}"));
    let (driver, maker, model) = match bus.dir {
        "pci" => {
            let PciDevice { vendor, device: Some(device) } = PciDevice::read(root, &dir)? else { return None };
            let (v, d) = ids.pci(vendor, device);
            let model = match (d, &v) {
                (Some(d), _) => d,
                (None, Some(v)) => format!("{v} device {device:04x}"),
                (None, None) => format!("PCI device {vendor:04x}:{device:04x}"),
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
            let (v, d) = match (vendor, product) {
                (Some(v), Some(p)) => ids.usb(v, p),
                _ => (None, None),
            };
            let hex = |id: Option<u32>| id.map(|i| format!("{i:04x}")).unwrap_or_default();
            let maker = attribute("manufacturer").or(v);
            let model = attribute("product").or(d).unwrap_or_else(|| format!("USB device {}:{}", hex(vendor), hex(product)));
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
