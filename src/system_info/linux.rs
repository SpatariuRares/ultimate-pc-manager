//! Linux adds the facts read from `/proc`, `/sys` and `/etc`, through an
//! [`FsRoot`] and an injected environment lookup, so tests run on any host
//! against fixture trees.
//!
//! A fact the system does not expose is `None` and its field is left out of
//! the page: nothing is shown empty. Only files readable without root are
//! used (no serial numbers, no `product_uuid`).

use crate::fs_root::FsRoot;
use crate::sensors::gpu::{AMD, INTEL, NVIDIA};

/// System Info's name for the swap space, as Linux names it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub const SWAP_LABEL: &str = "Swap";

/// Everything System Info learns from a Linux system.
#[derive(Debug, Default, PartialEq)]
pub struct LinuxFacts {
    /// `PRETTY_NAME` of `/etc/os-release` (else `NAME`).
    pub distribution: Option<String>,
    /// `VERSION_ID` of `/etc/os-release`.
    pub version: Option<String>,
    /// `/proc/sys/kernel/osrelease`.
    pub kernel: Option<String>,
    /// "Wayland" or "X11".
    pub session: Option<String>,
    /// `XDG_CURRENT_DESKTOP`.
    pub desktop: Option<String>,
    pub host_name: Option<String>,
    /// Seconds, from `/proc/uptime`.
    pub uptime: Option<u64>,
    /// The machine's maker: DMI `sys_vendor`.
    pub vendor: Option<String>,
    /// The board: DMI vendor and name, else the device-tree model.
    pub board: Option<String>,
    /// The firmware's maker: DMI `bios_vendor`.
    pub bios_maker: Option<String>,
    /// The firmware: DMI BIOS version and its date ("3057 · 2024-10-29").
    pub bios: Option<String>,
    /// The graphics cards, one line each ([`graphics`]).
    pub graphics: Option<String>,
}

impl LinuxFacts {
    /// Reads the facts under `root`; `env` looks up an environment variable.
    pub fn read(root: &FsRoot, env: &dyn Fn(&str) -> Option<String>) -> Self {
        let os = root.read_first(&["etc/os-release", "usr/lib/os-release"]).unwrap_or_default();
        let os_value = |key: &str| {
            os.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).map(|v| v.trim().trim_matches('"').to_string()).filter(|v| !v.is_empty())
        };
        let non_empty = |v: Option<String>| v.filter(|v| !v.is_empty());
        let session = match non_empty(env("XDG_SESSION_TYPE")).map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("wayland") => Some("Wayland".to_string()),
            Some("x11") => Some("X11".to_string()),
            Some(_) => None,
            None => non_empty(env("WAYLAND_DISPLAY")).map(|_| "Wayland".to_string()),
        };
        // The DMI tables are an x86/UEFI interface: a probe, not an
        // architecture check, decides whether to read them; boards that
        // describe themselves by a device tree answer there instead.
        let dmi = root.probe("sys/class/dmi/id");
        let dmi_value = |name: &str| if dmi { root.read(&format!("sys/class/dmi/id/{name}")) } else { None };
        let join = |a: Option<String>, b: Option<String>| match (a, b) {
            (Some(a), Some(b)) => Some(format!("{a} {b}")),
            (a, b) => a.or(b),
        };
        let board = join(dmi_value("board_vendor"), dmi_value("board_name")).or_else(|| root.read("sys/firmware/devicetree/base/model"));
        Self {
            distribution: os_value("PRETTY_NAME").or_else(|| os_value("NAME")),
            version: os_value("VERSION_ID"),
            kernel: root.read("proc/sys/kernel/osrelease"),
            session,
            desktop: non_empty(env("XDG_CURRENT_DESKTOP")),
            host_name: root.read_first(&["proc/sys/kernel/hostname", "etc/hostname"]),
            uptime: root.read("proc/uptime").and_then(|t| t.split_whitespace().next()?.parse::<f64>().ok()).map(|s| s as u64),
            vendor: dmi_value("sys_vendor"),
            board,
            bios_maker: dmi_value("bios_vendor"),
            bios: match (dmi_value("bios_version"), dmi_value("bios_date").map(|d| iso_date(&d))) {
                (Some(v), Some(d)) => Some(format!("{v} \u{b7} {d}")),
                (v, d) => v.or(d),
            },
            graphics: graphics(root),
        }
    }

    /// The facts as System Info fields (named like the page's own), in page order.
    pub fn fields(&self) -> Vec<(&'static str, String)> {
        let items: [(&'static str, Option<String>); 12] = [
            ("Computer name", self.host_name.clone()),
            ("Operating system", self.distribution.clone()),
            ("Version", self.version.clone()),
            ("Kernel", self.kernel.clone()),
            ("Up time", self.uptime.map(crate::widgets::fmt_uptime)),
            ("Session", self.session.clone()),
            ("Desktop", self.desktop.clone()),
            ("Vendor", self.vendor.clone()),
            ("Board", self.board.clone()),
            ("BIOS maker", self.bios_maker.clone()),
            ("BIOS", self.bios.clone()),
            ("Graphics", self.graphics.clone()),
        ];
        items.into_iter().filter_map(|(k, v)| Some((k, v?))).collect()
    }
}

/// "2024-10-29" for the firmware's "10/29/2024"; any other date as it is.
fn iso_date(dmi: &str) -> String {
    match dmi.split('/').collect::<Vec<_>>()[..] {
        [m, d, y] if y.len() == 4 && m.len() == 2 && d.len() == 2 => format!("{y}-{m}-{d}"),
        _ => dmi.to_string(),
    }
}

/// The graphics cards of `sys/class/drm`, one line each in System Info's
/// form, "NVIDIA GeForce RTX 4080 · driver 620.85.02"; None when there are
/// none.
///
/// A card is named by the NVIDIA driver when it drives it, else by the PCI
/// ID list (`hwdata`'s `pci.ids`), else by its maker ("AMD graphics"). Its
/// memory is the VRAM the driver reports (`mem_info_vram_total`), its
/// driver the kernel's (with the NVIDIA module's version). A separate card
/// (NVIDIA, or one with 2 GB of its own or more) comes before the
/// processor's.
pub fn graphics(root: &FsRoot) -> Option<String> {
    let mut names: Vec<String> = root.list_dir("sys/class/drm").into_iter().filter(|n| n.strip_prefix("card").is_some_and(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit()))).collect();
    names.sort_by_key(|n| n[4..].parse::<u32>().unwrap_or(u32::MAX));
    let ids = IdLists::new(root);
    let mut cards: Vec<(bool, String)> = Vec::new();
    for card in names {
        let dir = format!("sys/class/drm/{card}/device");
        let device = |file: &str| root.read(&format!("{dir}/{file}"));
        let Some(pci) = PciDevice::read(root, &dir) else { continue };
        let driver = uevent(root, &dir, "DRIVER").unwrap_or_default();
        let maker = maker(pci.vendor);
        let by_driver = uevent(root, &dir, "PCI_SLOT_NAME").and_then(|slot| root.read(&format!("proc/driver/nvidia/gpus/{slot}/information"))).and_then(|info| info.lines().find_map(|l| l.strip_prefix("Model:")).map(|m| m.trim().to_string()));
        let name = by_driver.or_else(|| card_name(&ids, &pci)).unwrap_or_else(|| if maker.is_empty() { crate::i18n::t("systemInfo.values.graphics").to_string() } else { crate::i18n::tf("systemInfo.values.makerGraphics", &[("maker", &maker)]) });
        let vram: u64 = device("mem_info_vram_total").and_then(|v| v.parse().ok()).unwrap_or(0);
        let version = if driver == "nvidia" { root.read("sys/module/nvidia/version") } else { None };
        let driver = match (version, driver.is_empty()) {
            (Some(v), _) => crate::i18n::tf("systemInfo.values.driver", &[("version", &v)]),
            (None, false) => crate::i18n::tf("systemInfo.values.driver", &[("version", &driver)]),
            (None, true) => String::new(),
        };
        let size = if vram > 0 { crate::widgets::fmt_bytes(vram) } else { String::new() };
        let line = [name, size, driver].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" \u{b7} ");
        cards.push((pci.vendor == NVIDIA || vram >= 2 << 30, line));
    }
    // Separate cards first, each group in card order.
    cards.sort_by_key(|(separate, _)| !separate);
    (!cards.is_empty()).then(|| cards.into_iter().map(|(_, l)| l).collect::<Vec<_>>().join("\n"))
}

/// The value of `key` in the device folder `dir`'s uevent ("DRIVER=i915");
/// None when it is missing or empty.
pub(crate) fn uevent(root: &FsRoot, dir: &str, key: &str) -> Option<String> {
    let text = root.read(&format!("{dir}/uevent"))?;
    text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).map(str::to_string).filter(|v| !v.is_empty())
}

/// A hex ID file ("0x8086", "046d") as its number.
pub(crate) fn hex_id(root: &FsRoot, rel: &str) -> Option<u32> {
    u32::from_str_radix(root.read(rel)?.trim().trim_start_matches("0x"), 16).ok()
}

/// A PCI device's vendor and device IDs, from its sysfs folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PciDevice {
    pub vendor: u32,
    /// None when the folder has no readable `device` file.
    pub device: Option<u32>,
}

impl PciDevice {
    /// The IDs in the device folder `dir`; None without a vendor ID.
    pub(crate) fn read(root: &FsRoot, dir: &str) -> Option<Self> {
        Some(PciDevice { vendor: hex_id(root, &format!("{dir}/vendor"))?, device: hex_id(root, &format!("{dir}/device")) })
    }
}

/// The maker a card's vendor ID names ("" for one this app does not name).
fn maker(vendor: u32) -> &'static str {
    match vendor {
        NVIDIA => "NVIDIA",
        AMD => "AMD",
        INTEL => "Intel",
        _ => "",
    }
}

/// A graphics card's name in the PCI ID list, as it is sold ("AMD Radeon
/// 610M"); None when the list does not name the model.
pub(crate) fn card_name(ids: &IdLists<'_>, pci: &PciDevice) -> Option<String> {
    let (Some(vendor_name), Some(model)) = ids.pci(pci.vendor, pci.device?) else { return None };
    // "Raphael [Radeon 610M]": the bracket holds the name it is sold by.
    let sold = model.rsplit_once('[').and_then(|(_, b)| b.strip_suffix(']')).unwrap_or(&model).to_string();
    let maker = Some(maker(pci.vendor)).filter(|m| !m.is_empty()).map_or(vendor_name, str::to_string);
    Some(if sold.starts_with(&maker) { sold } else { format!("{maker} {sold}") })
}

/// The PCI and USB ID lists (`hwdata`'s `pci.ids` and `usb.ids`) under a
/// root, each read once and only when asked for. System Info names graphics
/// cards with the PCI list; the Drivers add-on names devices with both.
pub(crate) struct IdLists<'a> {
    root: &'a FsRoot,
    pci: std::cell::OnceCell<String>,
    usb: std::cell::OnceCell<String>,
}

impl<'a> IdLists<'a> {
    pub(crate) fn new(root: &'a FsRoot) -> Self {
        Self { root, pci: std::cell::OnceCell::new(), usb: std::cell::OnceCell::new() }
    }

    /// The vendor's and the device's names in the PCI ID list.
    pub(crate) fn pci(&self, vendor: u32, device: u32) -> (Option<String>, Option<String>) {
        id_names(self.list(&self.pci, "pci.ids"), &format!("{vendor:04x}"), &format!("{device:04x}"))
    }

    /// The vendor's and the device's names in the USB ID list.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))] // the Drivers add-on's, Linux only
    pub(crate) fn usb(&self, vendor: u32, product: u32) -> (Option<String>, Option<String>) {
        id_names(self.list(&self.usb, "usb.ids"), &format!("{vendor:04x}"), &format!("{product:04x}"))
    }

    fn list<'c>(&self, cell: &'c std::cell::OnceCell<String>, file: &str) -> &'c str {
        cell.get_or_init(|| self.root.read_first(&[&format!("usr/share/hwdata/{file}"), &format!("usr/share/misc/{file}")]).unwrap_or_default())
    }
}

/// The vendor's and the device's names in an ID list: a vendor line
/// ("1002  Advanced Micro Devices…") holds its devices on the lines under
/// it, one tab in ("\t164e  Raphael [Radeon 610M]"). The vendor's name
/// alone when the device is not listed; neither when the vendor is not.
fn id_names(list: &str, vendor: &str, device: &str) -> (Option<String>, Option<String>) {
    let mut lines = list.lines().skip_while(|l| !l.starts_with(&format!("{vendor}  ")));
    let Some(vendor_line) = lines.next() else { return (None, None) };
    let model = lines.take_while(|l| l.starts_with('\t') || l.starts_with('#') || l.is_empty()).find_map(|l| l.strip_prefix('\t')?.strip_prefix(&format!("{device}  ")));
    (Some(vendor_line[vendor.len()..].trim().to_string()), model.map(|m| m.trim().to_string()))
}

/// The running system's facts (production: root `/`, the process environment).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn fields() -> Vec<(&'static str, String)> {
    LinuxFacts::read(&FsRoot::system(), &|k| std::env::var(k).ok()).fields()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_root::fixture;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
    }

    #[test]
    fn a_desktop_tree_gives_every_field() {
        let f = LinuxFacts::read(&fixture("desktop"), &env(&[("XDG_SESSION_TYPE", "wayland"), ("XDG_CURRENT_DESKTOP", "GNOME")]));
        assert_eq!(f.distribution.as_deref(), Some("Ubuntu 24.04.1 LTS"));
        assert_eq!(f.version.as_deref(), Some("24.04"));
        assert_eq!(f.kernel.as_deref(), Some("6.8.0-45-generic"));
        assert_eq!((f.session.as_deref(), f.desktop.as_deref()), (Some("Wayland"), Some("GNOME")));
        assert_eq!(f.host_name.as_deref(), Some("workstation"));
        assert_eq!(f.uptime, Some(90_061));
        assert_eq!(f.vendor.as_deref(), Some("ASUS"));
        assert_eq!(f.board.as_deref(), Some("ASUSTeK COMPUTER INC. PRIME B450M-A"));
        assert_eq!(f.bios_maker.as_deref(), Some("American Megatrends Inc."));
        assert_eq!(f.bios.as_deref(), Some("3801 \u{b7} 2024-03-15"), "the version and its date, the date as year-month-day");
    }

    #[test]
    fn the_fields_carry_the_page_names_and_the_formatted_uptime() {
        let fields = LinuxFacts::read(&fixture("desktop"), &env(&[("XDG_SESSION_TYPE", "x11")])).fields();
        let get = |k: &str| fields.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("Up time"), Some("1:01:01:01"));
        assert_eq!(get("Session"), Some("X11"));
        assert_eq!(get("Desktop"), None, "no desktop variable: the field is hidden");
    }

    #[test]
    fn a_wayland_display_alone_names_a_wayland_session() {
        let f = LinuxFacts::read(&fixture("desktop"), &env(&[("WAYLAND_DISPLAY", "wayland-0")]));
        assert_eq!(f.session.as_deref(), Some("Wayland"));
    }

    #[test]
    fn without_the_dmi_interface_the_board_falls_back_to_the_device_tree() {
        let root = fixture("arm-board");
        assert!(!root.probe("sys/class/dmi/id"));
        let f = LinuxFacts::read(&root, &env(&[]));
        assert_eq!(f.board.as_deref(), Some("Raspberry Pi 4 Model B Rev 1.4"));
        assert_eq!((f.vendor, f.bios_maker, f.bios), (None, None, None));
        assert_eq!(f.host_name.as_deref(), Some("pi"), "etc/hostname when the proc file is missing");
        assert_eq!(f.distribution.as_deref(), Some("Debian GNU/Linux 12 (bookworm)"));
        assert_eq!((f.session, f.desktop), (None, None));
    }

    #[test]
    fn fields_the_system_does_not_expose_are_not_listed() {
        let names: Vec<_> = LinuxFacts::read(&fixture("arm-board"), &env(&[])).fields().into_iter().map(|(k, _)| k).collect();
        assert_eq!(names, ["Computer name", "Operating system", "Version", "Kernel", "Up time", "Board"]);
    }

    /// The `gpu-names` tree with the NVIDIA driver's file of the card at
    /// PCI slot 0000:01:00.0, in a scratch copy removed when dropped. The
    /// slot's folder name holds colons, which a Windows checkout cannot
    /// create, so it is not kept in git.
    struct NvidiaTree(std::path::PathBuf);

    impl NvidiaTree {
        fn new() -> Self {
            fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
                std::fs::create_dir_all(to).unwrap();
                for e in std::fs::read_dir(from).unwrap().flatten() {
                    let target = to.join(e.file_name());
                    if e.path().is_dir() {
                        copy_tree(&e.path(), &target);
                    } else {
                        std::fs::copy(e.path(), target).unwrap();
                    }
                }
            }
            let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/linux");
            let at = std::env::temp_dir().join(format!("upcm-gpu-names-{}-{:?}", std::process::id(), std::thread::current().id()));
            let _ = std::fs::remove_dir_all(&at);
            copy_tree(&fixtures.join("gpu-names"), &at);
            let slot = at.join("proc/driver/nvidia/gpus/0000:01:00.0");
            std::fs::create_dir_all(&slot).unwrap();
            std::fs::copy(fixtures.join("gpu-names-nvidia-information"), slot.join("information")).unwrap();
            NvidiaTree(at)
        }
    }

    impl Drop for NvidiaTree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    #[cfg_attr(windows, ignore = "the PCI slot's folder holds colons, which Windows cannot create")]
    fn each_graphics_card_is_named_with_its_memory_and_driver_the_separate_card_first() {
        let tree = NvidiaTree::new();
        assert_eq!(
            graphics(&FsRoot::at(&tree.0)).as_deref(),
            Some("NVIDIA GeForce RTX 4080 \u{b7} driver 620.85.02\nAMD Radeon 610M \u{b7} 512.0 MB \u{b7} driver amdgpu"),
            "the NVIDIA driver names the card and its version; the PCI list names the others; connectors and render nodes are not cards"
        );
    }

    #[test]
    fn a_card_the_pci_list_does_not_name_is_called_by_its_maker() {
        let root = fixture("gpu-amd-intel");
        let lines = graphics(&root).expect("two cards");
        assert!(lines.lines().all(|l| l.contains("graphics")), "{lines}");
        assert!(graphics(&fixture("desktop")).is_none(), "no cards, no field");
    }

    #[test]
    fn an_empty_tree_gives_no_fields() {
        assert!(LinuxFacts::read(&fixture("does-not-exist"), &env(&[])).fields().is_empty());
    }
}
