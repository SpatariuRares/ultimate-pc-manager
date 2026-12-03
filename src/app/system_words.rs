//! The headless check that no page or add-on names another system's
//! facilities (ADR-0001, spec #168): the app is drawn on the system the test
//! runs on, every core page and every add-on page is shown, and no text may
//! contain a word of another supported system. Each CI runner proves its own
//! system's wording, and any violation fails it.

use super::tests::page_texts;
use super::{Core, Page, Settings, Snapshot, TaskApp};
use crate::sampler::{DiskRow, NetRow, ProcRow};

/// Words that name a Windows facility.
#[cfg_attr(windows, allow(dead_code))]
const WINDOWS_FACILITIES: &[&str] = &["Windows", "winget", "Microsoft", "DXCore", "Service Control Manager", "PowerShell", "UAC", "Efficiency mode", "Handles:"];

/// Words that name a macOS facility.
#[cfg_attr(target_os = "macos", allow(dead_code))]
const MACOS_FACILITIES: &[&str] = &["macOS", "Homebrew", "launchd", "LaunchAgents", "LaunchDaemons", "Finder", "System Settings", "Notification Center", "powermetrics", "Mach-O"];

/// Words that name a Linux facility.
#[cfg_attr(target_os = "linux", allow(dead_code))]
const LINUX_FACILITIES: &[&str] = &["Linux", "systemd", "systemctl", "apt-get", "dpkg", "Flatpak", "flatpak", "XDG", "gio trash", "/proc/"];

/// The words that must not appear on the running system: the other
/// supported systems' facilities.
fn other_systems_words() -> Vec<&'static str> {
    #[cfg(windows)]
    return [MACOS_FACILITIES, LINUX_FACILITIES].concat();
    #[cfg(target_os = "linux")]
    return [WINDOWS_FACILITIES, MACOS_FACILITIES].concat();
    #[cfg(target_os = "macos")]
    return [WINDOWS_FACILITIES, LINUX_FACILITIES].concat();
}

/// A text a page draws that names another system's facility.
#[derive(Debug, Clone, PartialEq)]
struct Violation {
    /// The page's id, or "settings › add-ons › <id>" for an add-on's
    /// description and requirements.
    page: String,
    /// The other system's word it contains.
    word: &'static str,
    /// The whole text drawn.
    text: String,
}


/// Names a snapshot of this system would hold: its init process, a browser
/// and its child, the browser's program folder and the
/// system disk (name, mount, file system); and the machine's facts
/// System Info shows, so no page draws the facts of the machine the test
/// runs on (a CI runner is a virtual machine of another vendor).
struct Native {
    init: &'static str,
    browser: &'static str,
    browser_child: &'static str,
    program: fn(&str) -> String,
    disk: (&'static str, &'static str, &'static str),
    facts: fn() -> Vec<(&'static str, String)>,
    /// The system's own maker, and where a driver file lives.
    maker: &'static str,
    driver_file: &'static str,
}

/// The facts System Info reads from the machine itself on every system;
/// each system's own facts come after and replace them by name.
fn machine(name: &str, os: &str, version: &str, kernel: &str, arch: &str, processor: &str) -> Vec<(&'static str, String)> {
    let fields = [("Computer name", name), ("Operating system", os), ("Version", version), ("Kernel", kernel), ("Architecture", arch), ("Processor", processor), ("Cores", "8")];
    fields.into_iter().map(|(k, v)| (k, v.to_string())).collect()
}

/// The processor the facts name where the system's own facts do not.
const PROCESSOR: &str = "AMD Ryzen 7 7840U w/ Radeon 780M Graphics";

#[cfg(windows)]
const NATIVE: Native = Native {
    init: "System",
    browser: "firefox.exe",
    browser_child: "firefox.exe",
    program: |name| format!("C:\\Program Files\\Mozilla Firefox\\{name}"),
    disk: ("Local Disk", "C:\\", "NTFS"),
    facts: || machine("DESKTOP-4F2K9QH", "Windows 11 Pro", "24H2", "26100", "x86_64", PROCESSOR),
    maker: "Microsoft",
    driver_file: r"C:\Windows\System32\drivers\acmegfx.sys",
};

#[cfg(target_os = "linux")]
const NATIVE: Native = Native {
    init: "systemd",
    browser: "firefox",
    browser_child: "Isolated Web Co",
    program: |name| format!("/usr/lib/firefox/{name}"),
    disk: ("/dev/nvme0n1p2", "/", "ext4"),
    // The Linux facts as read from a fixture tree (vendor, board, BIOS...).
    facts: || {
        let env = |k: &str| [("XDG_SESSION_TYPE", "wayland"), ("XDG_CURRENT_DESKTOP", "GNOME")].iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        let own = crate::linux_facts::LinuxFacts::read(&crate::fs_root::fixture("desktop"), &env).fields();
        [machine("workstation", "Ubuntu 24.04.1 LTS", "24.04", "6.8.0-45-generic", "x86_64", PROCESSOR), own].concat()
    },
    maker: "The Linux Foundation",
    driver_file: "/lib/modules/6.8.0-45-generic/updates/acmegfx.ko",
};

#[cfg(target_os = "macos")]
const NATIVE: Native = Native {
    init: "launchd",
    browser: "Safari",
    browser_child: "Safari Networking",
    program: |name| format!("/Applications/{name}.app/Contents/MacOS/{name}"),
    disk: ("Macintosh HD", "/", "apfs"),
    // The macOS facts as read from fixture answers (model, memory, security...).
    facts: || {
        use crate::mac_facts::tests::{sysctl, NOW, PROFILE};
        use crate::mac_facts::{disk_line, parse_hardware, MacFacts, Security};
        let disks = vec![disk_line("APPLE SSD AP0512Z", "NVMe", 500_277_790_720)];
        let own = MacFacts::read(&sysctl, NOW, parse_hardware(PROFILE), Security { sip: Some(true), gatekeeper: Some(true) }, disks).fields();
        [machine("studio.local", "macOS Tahoe", "26.6.1", "Darwin 25.6.0", "arm64", PROCESSOR), own].concat()
    },
    maker: "Apple",
    driver_file: "/Library/Extensions/AcmeGraphics.kext",
};

/// A connection inventory of this system: the browser listening on every
/// interface and connected out, so Connections draws its scopes and rows.
fn native_connections() -> crate::addons::connections::inventory::Inventory {
    use crate::addons::connections::inventory::{assemble, Proto, Row, TcpState};
    let listening = Row { proto: Proto::Tcp, local: "0.0.0.0:8080".parse().unwrap(), remote: None, state: Some(TcpState::Listening), pid: 612 };
    let out = Row { proto: Proto::Tcp, local: "192.168.1.5:50123".parse().unwrap(), remote: Some("142.250.180.14:443".parse().unwrap()), state: Some(TcpState::Established), pid: 612 };
    assemble([Ok(vec![listening, out]), Ok(Vec::new()), Ok(Vec::new()), Ok(Vec::new())])
}

/// The Drivers adapter of this system as the page sees it: what this
/// system offers, a maker's graphics driver and the system's own keyboard
/// driver (dated as the system's own drivers are on Windows), and a
/// kernel driver of each.
fn native_drivers() -> crate::addons::drivers::fake::FakeAdapter {
    use crate::addons::drivers::engine::{DeviceDriver, KernelDriver};
    use crate::addons::drivers::SystemAdapter;
    let device = |name: &str, class: &str, provider: &str, date: &str, third_party: bool| DeviceDriver {
        instance_id: name.into(),
        name: name.into(),
        class: class.into(),
        provider: provider.into(),
        version: "31.0.15.5222".into(),
        date: date.into(),
        present: true,
        third_party,
        ..Default::default()
    };
    let kernel = |service: &str, vendor: &str, path: &str, third_party: bool| KernelDriver {
        service: service.into(),
        display: service.into(),
        vendor: vendor.into(),
        running: true,
        path: path.into(),
        image_size: Some(1 << 20),
        third_party,
        ..Default::default()
    };
    let devices = vec![device(DRIVERS_DEVICE, "Display", "Acme", "2024-03-01", true), device(DRIVERS_OWN_DEVICE, "Keyboard", NATIVE.maker, "2006-06-21", false)];
    let kernel = vec![kernel(DRIVERS_KERNEL, "Acme", NATIVE.driver_file, true), kernel(DRIVERS_OWN_KERNEL, NATIVE.maker, "", false)];
    crate::addons::drivers::fake::FakeAdapter::listing(SystemAdapter::OFFERED, devices, kernel)
}

/// The drivers [`native_drivers`] lists.
const DRIVERS_DEVICE: &str = "Acme Graphics";
const DRIVERS_OWN_DEVICE: &str = "Standard keyboard";
const DRIVERS_KERNEL: &str = "acmegfx";
const DRIVERS_OWN_KERNEL: &str = "kbdclass";

/// The app as on this system, over fixed data where a page would read the
/// machine: the hand-built snapshot, System Info's facts, Connections'
/// inventory and the Drivers listing, whose page view `steer` changes. The
/// sensors are this system's own providers: their names and problems are
/// the app's words (see [`texts_once`]). Its pages and add-ons are given
/// this system's availability, so what it lacks is hidden as for its users.
fn native_app(steer: &crate::addons::drivers::Steer) -> TaskApp {
    use crate::addons::{connections, drivers, Entry};
    let entries = crate::addons::registry()
        .into_iter()
        .map(|entry| match entry.id() {
            connections::ID => Entry::Addon(Box::new(connections::Connections::with_reader(native_connections))),
            "drivers" => Entry::Addon(Box::new(drivers::Drivers::steered(std::sync::Arc::new(native_drivers()), steer.clone()))),
            _ => entry,
        })
        .collect();
    let (_, rx) = std::sync::mpsc::channel();
    let here = crate::availability::Availability::this_system();
    let mut app = TaskApp::recording_build(Settings::default(), crate::sampler::Sampler::detached(rx), crate::addons::AddonHost::system_with(entries, here));
    app.availability = here;
    app.snap = native_snapshot();
    app.pages.system_info = crate::page_system::SystemInfoPage::over((NATIVE.facts)());
    app
}

/// The texts of the Drivers page in each view a user reaches: the
/// hardware tab, then with its driver selected, the system's own drivers
/// with one selected, and the kernel drivers with each kind selected.
fn drivers_texts(app: &mut TaskApp, steer: &crate::addons::drivers::Steer) -> Vec<String> {
    use crate::addons::drivers::page::{DriversUi, Scope};
    let views: [(&str, Box<dyn FnOnce(&mut DriversUi) + Send>); 5] = [
        (DRIVERS_DEVICE, Box::new(|_| {})),
        (DRIVERS_DEVICE, Box::new(|ui| ui.selected_device = Some(DRIVERS_DEVICE.into()))),
        (DRIVERS_OWN_DEVICE, Box::new(|ui| (ui.scope, ui.selected_device) = (Scope::Builtin, Some(DRIVERS_OWN_DEVICE.into())))),
        (DRIVERS_KERNEL, Box::new(|ui| (ui.scope, ui.selected_kernel) = (Scope::Kernel, Some(DRIVERS_KERNEL.into())))),
        (DRIVERS_OWN_KERNEL, Box::new(|ui| ui.selected_kernel = Some(DRIVERS_OWN_KERNEL.into()))),
    ];
    let mut all = Vec::new();
    for (listed, change) in views {
        steer.lock().unwrap().push(change);
        all.extend(texts_once(app, listed, |t| t.iter().any(|t| t.contains(listed))));
    }
    all
}

/// The texts of the app's page once `ready` holds for them: a page whose
/// data is read in the background (sensors, connections) is drawn again
/// until that data is there, so the check does not depend on timing. The
/// frames share one context, as in the app: panels sized by their content
/// (Connections' scopes, under its band) show it from the second frame.
fn texts_once(app: &mut TaskApp, what: &str, ready: impl Fn(&[String]) -> bool) -> Vec<String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let mut frame = || crate::test_ui::texts(&crate::test_ui::run(&ctx, (1400.0, 900.0), vec![], |ui| app.draw_page(ui, &mut Vec::new())));
    loop {
        frame();
        let texts = frame();
        if ready(&texts) {
            return texts;
        }
        assert!(std::time::Instant::now() < deadline, "{what} never showed: {texts:?}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// A hand-built snapshot of this system, so each page has rows to draw.
fn native_snapshot() -> Snapshot {
    let proc = |pid: u32, parent: Option<u32>, name: &str, user: &str| ProcRow {
        pid,
        parent,
        name: name.into(),
        status: "Running".into(),
        user: user.into(),
        cpu: 3.5,
        mem: 120 << 20,
        exe: (NATIVE.program)(name),
        cmd: name.into(),
        threads: 12,
        run_time: 3_600,
        ..Default::default()
    };
    let (disk, mount, fs) = NATIVE.disk;
    Snapshot {
        procs: vec![proc(1, None, NATIVE.init, "root"), proc(612, Some(1), NATIVE.browser, "me"), proc(613, Some(612), NATIVE.browser_child, "me")],
        cpu_total: 12.0,
        cpu_per_core: vec![10.0, 20.0, 5.0, 15.0, 2.0, 1.0, 3.0, 4.0, 6.0, 7.0],
        cpu_freq_mhz: 4_400,
        mem_total: 16 << 30,
        mem_used: 9 << 30,
        mem_avail: 7 << 30,
        swap_total: 2 << 30,
        swap_used: 1 << 30,
        net: vec![NetRow { rx_bps: 2e5, tx_bps: 5e4, total_rx: 1 << 30, total_tx: 1 << 28 }],
        disks: vec![DiskRow { name: disk.into(), mount: mount.into(), fs: fs.into(), kind: "SSD".into(), total: 500 << 30, free: 200 << 30, removable: false }],
        uptime: 90_061,
        seq: 3,
        ..Default::default()
    }
}

/// Every text that names another system's facility, on every core page,
/// every add-on page, the Drivers add-on's settings card and CSV export
/// header, the add-on list in Settings › Add-ons (each add-on's
/// description), and its side panel with each add-on selected (what it
/// needs; the list's own texts are counted once, under the list).
fn violations_on_this_system() -> Vec<Violation> {
    let forbidden = other_systems_words();
    let steer = crate::addons::drivers::Steer::default();
    let mut app = native_app(&steer);
    // Every sensor provider of this system answers once before any page is
    // drawn, so each page lists all of them, however fast the machine is.
    let sensors = app.addons.context().sensors().interest();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while sensors.latest().is_none() {
        assert!(std::time::Instant::now() < deadline, "the sensor providers never all answered");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let cores = [Core::Summary, Core::Performance, Core::Processes, Core::Services, Core::Startup, Core::Users, Core::SystemInfo, Core::Settings];
    let ids = app.addons.ids();
    let pages = cores.into_iter().map(Page::Core).chain(ids.iter().copied().map(Page::of).filter(|p| matches!(p, Page::Addon(_))));
    let mut found = Vec::new();
    let mut check = |view: &str, texts: Vec<String>| {
        for text in texts {
            if is_test_only_package_source(view, &text) {
                continue;
            }
            if let Some(word) = forbidden.iter().find(|w| text.contains(**w)) {
                found.push(Violation { page: view.to_string(), word, text });
            }
        }
    };
    for page in pages {
        app.page = page;
        let texts = match page.id() {
            crate::addons::connections::ID => texts_once(&mut app, "the inventory's scopes", |t| t.iter().any(|t| t.contains(crate::addons::connections::scope::LOCAL_IPC))),
            "power-freq" => texts_once(&mut app, "the sensors", |t| !t.iter().any(|t| t == crate::addons::power_freq::WAITING)),
            "drivers" => drivers_texts(&mut app, &steer),
            _ => page_texts(&mut app),
        };
        match page {
            Page::Core(Core::Processes) => {
                assert!([NATIVE.init, NATIVE.browser, NATIVE.browser_child].iter().any(|n| texts.iter().any(|t| t.contains(n))), "the snapshot's processes are drawn: {texts:?}")
            }
            Page::Core(Core::SystemInfo) => {
                assert!(texts.iter().any(|t| t == "2.0 GB"), "the snapshot's swap is drawn: {texts:?}");
                let facts = crate::page_system::merge_fields(Vec::new(), (NATIVE.facts)());
                for name in ["Computer name", "Processor"] {
                    let (_, value) = facts.iter().find(|(k, _)| *k == name).expect("a fixed fact");
                    assert!(texts.contains(value), "the fixed {name} is drawn, not the machine's: {texts:?}");
                }
            }
            _ => {}
        }
        check(page.id(), texts);
    }
    app.page = Page::Core(Core::Settings);
    // The Drivers add-on's own settings card, and the header its CSV export
    // writes on this system.
    app.pages.settings.open_addon_settings("drivers");
    let card = page_texts(&mut app);
    assert!(card.iter().any(|t| t.contains("Suggest checking the maker's site")), "the Drivers settings card is drawn: {card:?}");
    check("settings › drivers", card);
    let offered = crate::addons::drivers::SystemAdapter::OFFERED;
    check("drivers › export", vec![crate::addons::drivers::page::csv_header(offered.search_updates)]);
    app.pages.settings.open_addons(None);
    let list = page_texts(&mut app);
    check("settings › add-ons", list.clone());
    for id in ids {
        app.pages.settings.open_addons(Some(id));
        let panel = page_texts(&mut app).into_iter().filter(|t| !list.contains(t)).collect();
        check(&format!("settings › add-ons › {id}"), panel);
    }
    found
}

/// The Package Manager's tests run on winget whatever the system (see
/// `catalog::home_system`), so on a Mac its page shows winget where users
/// see Homebrew, whose wording its own tests pin. On Linux the page shows
/// only that it is not available, so nothing is skipped there.
fn is_test_only_package_source(page: &str, text: &str) -> bool {
    cfg!(target_os = "macos") && page == "package-manager" && text.contains(crate::addons::package_manager::catalog::SOURCES[0].name())
}

#[test]
fn no_page_or_addon_names_another_systems_facility() {
    let found: Vec<String> = violations_on_this_system().iter().map(|v| format!("{}: {:?} in {:?}", v.page, v.word, v.text)).collect();
    assert!(found.is_empty(), "another system's words on this system:\n{}", found.join("\n"));
}

#[test]
fn the_check_draws_the_pages_and_addons_with_this_systems_availability() {
    let app = native_app(&crate::addons::drivers::Steer::default());
    let here = crate::availability::Availability::this_system();
    assert_eq!(app.availability, here, "the pages are drawn with this system's availability");
    assert_eq!(app.addons.context().availability(), here, "the add-ons are drawn with this system's availability");
}
