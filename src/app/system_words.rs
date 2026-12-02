//! The headless check that no page or add-on names another system's
//! facilities (ADR-0001, spec #168): the app is drawn on the system the test
//! runs on, every core page and every add-on page is shown, and no text may
//! contain a word of another supported system. Each CI runner proves its own
//! system's wording.
//!
//! Text that is wrong today is named in [`known`], one list per concern and
//! per system. The check fails when a violation is not on the list, and when a
//! listed one no longer occurs, so the list can only shrink.

use super::tests::page_texts;
use super::{Core, Page, Settings, Snapshot, TaskApp};
use crate::sampler::{DiskRow, NetRow, ProcRow};

mod known;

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

/// A violation known today, to be removed by its concern's ticket. It
/// matches one exact text on one page, so it can hide nothing else.
#[derive(Debug, Clone, Copy)]
pub(super) struct Known {
    pub page: &'static str,
    pub word: &'static str,
    pub text: &'static str,
}

impl Known {
    fn matches(&self, v: &Violation) -> bool {
        self.page == v.page && self.word == v.word && self.text == v.text
    }
}

/// What is wrong with the violations `found` against the `known` list, one
/// line each: an unlisted violation, or a listed one that no longer occurs.
fn reconcile(found: &[Violation], known: &[(&str, &[Known])]) -> Vec<String> {
    let mut problems = Vec::new();
    for v in found {
        if !known.iter().any(|(_, list)| list.iter().any(|k| k.matches(v))) {
            problems.push(format!("new violation, fix the wording: {}: {:?} in {:?}", v.page, v.word, v.text));
        }
    }
    for (concern, list) in known {
        for k in list.iter().filter(|k| !found.iter().any(|v| k.matches(v))) {
            problems.push(format!("{concern}: listed violation no longer occurs, remove it from the known list: {}: {:?} in {:?}", k.page, k.word, k.text));
        }
    }
    problems
}

/// The features this system lacks, unavailable as for its users (the tests
/// make every feature available whatever the system).
fn as_on_this_system() -> impl Drop {
    let lacking: Vec<_> = crate::availability::Feature::ALL.iter().copied().filter(|f| !crate::availability::system_has(*f)).collect();
    crate::availability::unavailable_in_test(&lacking)
}

/// Names a snapshot of this system would hold: its init process, a browser
/// and its child, the browser's program folder, the network interface and
/// the system disk (name, mount, file system); and the machine's facts
/// System Info shows, so no page draws the facts of the machine the test
/// runs on (a CI runner is a virtual machine of another vendor).
struct Native {
    init: &'static str,
    browser: &'static str,
    browser_child: &'static str,
    program: fn(&str) -> String,
    interface: &'static str,
    disk: (&'static str, &'static str, &'static str),
    facts: fn() -> Vec<(&'static str, String)>,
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
    interface: "Ethernet",
    disk: ("Local Disk", "C:\\", "NTFS"),
    facts: || machine("DESKTOP-4F2K9QH", "Windows 11 Pro", "24H2", "26100", "x86_64", PROCESSOR),
};

#[cfg(target_os = "linux")]
const NATIVE: Native = Native {
    init: "systemd",
    browser: "firefox",
    browser_child: "Isolated Web Co",
    program: |name| format!("/usr/lib/firefox/{name}"),
    interface: "eth0",
    disk: ("/dev/nvme0n1p2", "/", "ext4"),
    // The Linux facts as read from a fixture tree (vendor, board, BIOS...).
    facts: || {
        let env = |k: &str| [("XDG_SESSION_TYPE", "wayland"), ("XDG_CURRENT_DESKTOP", "GNOME")].iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        let own = crate::linux_facts::LinuxFacts::read(&crate::fs_root::fixture("desktop"), &env).fields();
        [machine("workstation", "Ubuntu 24.04.1 LTS", "24.04", "6.8.0-45-generic", "x86_64", PROCESSOR), own].concat()
    },
};

#[cfg(target_os = "macos")]
const NATIVE: Native = Native {
    init: "launchd",
    browser: "Safari",
    browser_child: "Safari Networking",
    program: |name| format!("/Applications/{name}.app/Contents/MacOS/{name}"),
    interface: "en0",
    disk: ("Macintosh HD", "/", "apfs"),
    // The macOS facts as read from fixture answers (model, memory, security...).
    facts: || {
        use crate::mac_facts::tests::{sysctl, NOW, PROFILE};
        use crate::mac_facts::{disk_line, parse_hardware, MacFacts, Security};
        let disks = vec![disk_line("APPLE SSD AP0512Z", "NVMe", 500_277_790_720)];
        let own = MacFacts::read(&sysctl, NOW, parse_hardware(PROFILE), Security { sip: Some(true), gatekeeper: Some(true) }, disks).fields();
        [machine("studio.local", "macOS Tahoe", "26.6.1", "Darwin 25.6.0", "arm64", PROCESSOR), own].concat()
    },
};

/// A connection inventory of this system: the browser listening on every
/// interface and connected out, so Connections draws its scopes and rows.
fn native_connections() -> crate::addons::connections::inventory::Inventory {
    use crate::addons::connections::inventory::{assemble, Proto, Row, TcpState};
    let listening = Row { proto: Proto::Tcp, local: "0.0.0.0:8080".parse().unwrap(), remote: None, state: Some(TcpState::Listening), pid: 612 };
    let out = Row { proto: Proto::Tcp, local: "192.168.1.5:50123".parse().unwrap(), remote: Some("142.250.180.14:443".parse().unwrap()), state: Some(TcpState::Established), pid: 612 };
    assemble([Ok(vec![listening, out]), Ok(Vec::new()), Ok(Vec::new()), Ok(Vec::new())])
}

/// The app as on this system, over fixed data where a page would read the
/// machine: the hand-built snapshot, System Info's facts and Connections'
/// inventory. The sensors are this system's own providers: their names
/// and problems are the app's words (see [`texts_once`]).
fn native_app() -> TaskApp {
    use crate::addons::{connections, Entry};
    let entries = crate::addons::registry()
        .into_iter()
        .map(|entry| if entry.id() == connections::ID { Entry::Addon(Box::new(connections::Connections::with_reader(native_connections))) } else { entry })
        .collect();
    let (_, rx) = std::sync::mpsc::channel();
    let mut app = TaskApp::recording_build(Settings::default(), crate::sampler::Sampler::detached(rx), crate::addons::AddonHost::system_with(entries));
    app.snap = native_snapshot();
    app.pages.system_info = crate::page_system::SystemInfoPage::over((NATIVE.facts)());
    app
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
        net: vec![NetRow { name: NATIVE.interface.into(), rx_bps: 2e5, tx_bps: 5e4, total_rx: 1 << 30, total_tx: 1 << 28 }],
        disks: vec![DiskRow { name: disk.into(), mount: mount.into(), fs: fs.into(), kind: "SSD".into(), total: 500 << 30, free: 200 << 30, removable: false }],
        uptime: 90_061,
        seq: 3,
        ..Default::default()
    }
}

/// Every text that names another system's facility, on every core page,
/// every add-on page, the add-on list in Settings › Add-ons (each add-on's
/// description), and its side panel with each add-on selected (what it
/// needs; the list's own texts are counted once, under the list).
fn violations_on_this_system() -> Vec<Violation> {
    let _system = as_on_this_system();
    let forbidden = other_systems_words();
    let mut app = native_app();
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
/// see Homebrew, whose wording its own tests pin. On Linux the app uses
/// winget too, so nothing is skipped there.
fn is_test_only_package_source(page: &str, text: &str) -> bool {
    cfg!(target_os = "macos") && page == "package-manager" && text.contains(crate::addons::package_manager::catalog::SOURCES[0].name())
}

#[test]
fn no_page_or_addon_names_another_systems_facility_beyond_the_known_list() {
    let problems = reconcile(&violations_on_this_system(), known::CONCERNS);
    assert!(problems.is_empty(), "another system's words on this system:\n{}", problems.join("\n"));
}

#[test]
fn a_violation_off_the_known_list_is_reported() {
    let found = [Violation { page: "drivers".into(), word: "Windows", text: "Windows built-in".into() }];
    let problems = reconcile(&found, &[("Drivers", &[])]);
    assert_eq!(problems, ["new violation, fix the wording: drivers: \"Windows\" in \"Windows built-in\""]);
}

#[test]
fn a_listed_violation_that_no_longer_occurs_is_reported_for_removal() {
    let listed = [Known { page: "drivers", word: "Windows", text: "Windows built-in" }];
    let problems = reconcile(&[], &[("Drivers", &listed)]);
    assert_eq!(problems, ["Drivers: listed violation no longer occurs, remove it from the known list: drivers: \"Windows\" in \"Windows built-in\""]);
}

#[test]
fn a_listed_violation_covers_only_its_exact_text_on_its_page() {
    let listed = [Known { page: "drivers", word: "Windows", text: "Windows built-in" }];
    let found = [
        Violation { page: "drivers".into(), word: "Windows", text: "Windows built-in".into() },
        Violation { page: "drivers".into(), word: "Windows", text: "Windows built-in drivers".into() },
        Violation { page: "services".into(), word: "Windows", text: "Windows built-in".into() },
    ];
    let problems = reconcile(&found, &[("Drivers", &listed)]);
    assert_eq!(problems.len(), 2, "{problems:?}");
}
