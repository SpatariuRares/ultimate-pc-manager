//! The violations known today, one list per concern and per system (spec
//! #168). An entry matches one exact text on one view, so it hides nothing
//! else; a listed violation that no longer occurs fails the check, so the
//! lists can only shrink.
//!
//! Each concern's ticket empties its own lists (`= &[];`) on every system
//! once its wording lives in its per-system submodule. Leave the empty list
//! and its line in `CONCERNS` in place, so tickets done in parallel do not
//! touch the same lines; the contract ticket removes this file.
//!
//! A view is a page's id, "settings › add-ons" for the add-on list (each
//! add-on's description) or "settings › add-ons › <id>" for the side panel of
//! a selected add-on (what it needs).

use super::Known;

#[cfg(windows)]
pub use windows::CONCERNS;

#[cfg(target_os = "linux")]
pub use linux::CONCERNS;

#[cfg(target_os = "macos")]
pub use macos::CONCERNS;

/// Windows draws no other system's words, as read from the code: every
/// macOS and Linux text sits behind its own system's `cfg` or `match` arm.
/// Not observed locally: the Windows CI runner is the proof, and any
/// violation it finds fails the check, since nothing here can absorb it.
#[cfg(windows)]
mod windows {
    use super::Known;

    pub const CONCERNS: &[(&str, &[Known])] = &[
        ("Installed Apps", INSTALLED_APPS),
        ("Drivers", DRIVERS),
        ("Flight Recorder", FLIGHT_RECORDER),
        ("Package Manager", PACKAGE_MANAGER),
        ("Power & Freq", POWER_AND_FREQ),
        ("Services", SERVICES),
        ("Disk Space", DISK_SPACE),
        ("Sensor sources", SENSOR_SOURCES),
        ("Performance", PERFORMANCE),
        ("Microsoft signatures", MICROSOFT_SIGNATURES),
        ("Connections", CONNECTIONS),
    ];

    // Connections
    const CONNECTIONS: &[Known] = &[];

    // Installed Apps
    const INSTALLED_APPS: &[Known] = &[];

    // Drivers
    const DRIVERS: &[Known] = &[];

    // Flight Recorder
    const FLIGHT_RECORDER: &[Known] = &[];

    // Package Manager
    const PACKAGE_MANAGER: &[Known] = &[];

    // Power & Freq
    const POWER_AND_FREQ: &[Known] = &[];

    // Services
    const SERVICES: &[Known] = &[];

    // Disk Space
    const DISK_SPACE: &[Known] = &[];

    // Sensor sources
    const SENSOR_SOURCES: &[Known] = &[];

    // Performance
    const PERFORMANCE: &[Known] = &[];

    // Microsoft signatures
    const MICROSOFT_SIGNATURES: &[Known] = &[];
}

/// Observed in the Linux container (Debian 12, aarch64).
#[cfg(target_os = "linux")]
mod linux {
    use super::Known;

    pub const CONCERNS: &[(&str, &[Known])] = &[
        ("Installed Apps", INSTALLED_APPS),
        ("Drivers", DRIVERS),
        ("Flight Recorder", FLIGHT_RECORDER),
        ("Package Manager", PACKAGE_MANAGER),
        ("Power & Freq", POWER_AND_FREQ),
        ("Services", SERVICES),
        ("Disk Space", DISK_SPACE),
        ("Sensor sources", SENSOR_SOURCES),
        ("Performance", PERFORMANCE),
        ("Microsoft signatures", MICROSOFT_SIGNATURES),
        ("Connections", CONNECTIONS),
    ];

    // Connections: Linux words its Local IPC note itself.
    const CONNECTIONS: &[Known] = &[];

    // Installed Apps
    const INSTALLED_APPS: &[Known] = &[
        Known { page: "installed-apps", word: "Windows", text: "Windows did not publish any visible uninstall entries." },
        Known { page: "settings › add-ons", word: "winget", text: "Installed programs, their updates and uninstall, via winget." },
        Known {
            page: "settings › add-ons › installed-apps",
            word: "winget",
            text: "Updates need the internet and winget (App Installer); the Store apps are read with PowerShell. Administrator rights are asked through UAC only when an installer or uninstaller needs them: do not start this app as administrator.",
        },
        Known { page: "settings › add-ons › installed-apps", word: "winget", text: "Runs winget (App Installer)" },
        Known { page: "settings › add-ons › installed-apps", word: "PowerShell", text: "Runs PowerShell" },
    ];

    // Drivers
    const DRIVERS: &[Known] = &[
        Known { page: "drivers", word: "Windows", text: "Open Windows Security" },
        Known { page: "drivers", word: "Windows", text: "Read-only: change them in Windows Security." },
        Known { page: "drivers", word: "Windows", text: "Windows built-in  0" },
        Known {
            page: "settings › add-ons › drivers",
            word: "Windows",
            text: "Searching for driver updates needs the internet and the Windows Update service. Administrator rights are asked through UAC only to install, scan for hardware changes, unload drivers, remove driver packages, back up drivers, disable, enable, restart or roll back a device, and create a restore point (with PowerShell, pnputil and sc): do not start this app as administrator. Reading the lists, problems, signatures, driver store, security settings and filter drivers needs normal rights only. \nThe internet is also used by \"Look up on VirusTotal\", which is off by default and sends only a file's SHA-256.",
        },
        Known { page: "settings › add-ons › drivers", word: "PowerShell", text: "Runs PowerShell" },
    ];

    // Flight Recorder
    const FLIGHT_RECORDER: &[Known] = &[
        Known {
            page: "flight-recorder",
            word: "Windows",
            text: "Record captures every series on this page while you work elsewhere in the app. CPU cores are shown individually; GPU, Neural Engine, and Media Engine grids show the hardware engines Windows reports.",
        },
        Known { page: "flight-recorder", word: "Windows", text: "Stop opens Windows' Save dialog on a dated name. Cancel it and the trace waits here as unsaved." },
    ];

    // Package Manager
    const PACKAGE_MANAGER: &[Known] = &[
        Known { page: "package-manager", word: "winget", text: "Checking winget…" },
        Known { page: "package-manager", word: "winget", text: "Search, bundles and the installed list appear when winget is ready." },
        Known { page: "settings › add-ons", word: "winget", text: "Install, update and remove programs from the winget catalogs." },
        Known {
            page: "settings › add-ons › package-manager",
            word: "winget",
            text: "Installing needs the internet and winget (App Installer). Some installers ask for administrator rights through their own UAC prompt; this app does not start as administrator.",
        },
        Known { page: "settings › add-ons › package-manager", word: "winget", text: "Runs winget (App Installer)" },
        Known { page: "settings › add-ons › package-manager", word: "PowerShell", text: "Runs PowerShell" },
    ];

    // Power & Freq (its requirements and settings link name no facility in
    // the word lists; its provider names are under Sensor sources)
    const POWER_AND_FREQ: &[Known] = &[];

    // Services
    const SERVICES: &[Known] =
        &[Known { page: "services", word: "Service Control Manager", text: "From the Service Control Manager, read when the page opens, on Refresh and after each start, stop or restart." }];

    // Disk Space (its trash label is already the system's own)
    const DISK_SPACE: &[Known] = &[];

    // Sensor sources: the providers' names in Power & Freq's "Sources on
    // this PC" (sensors::cpu, power_plan, power, npu, vendor_gpu). No ticket
    // of spec #168 owns them yet.
    const SENSOR_SOURCES: &[Known] = &[
        Known { page: "power-freq", word: "Windows", text: "Windows counters" },
        Known { page: "power-freq", word: "Windows", text: "CPU limits (Windows counters)" },
        Known { page: "power-freq", word: "Windows", text: "Idle states (Windows counters)" },
        Known { page: "power-freq", word: "Windows", text: "Windows power plan" },
        Known { page: "power-freq", word: "Windows", text: "Windows power status" },
        Known { page: "power-freq", word: "DXCore", text: "DXCore" },
        Known { page: "power-freq", word: "Windows", text: "DXCore is a Windows interface" },
    ];

    // Performance: the CPU panel's frequency driver and the process
    // handle count (page_perf). No ticket of spec #168 owns them yet.
    const PERFORMANCE: &[Known] = &[Known { page: "performance", word: "Windows", text: "Windows processor power management" }, Known { page: "performance", word: "Handles:", text: "Handles:" }];

    // Microsoft signatures: the Settings switch that hides Microsoft's
    // services and processes. No ticket of spec #168 owns it yet.
    const MICROSOFT_SIGNATURES: &[Known] = &[
        Known { page: "settings", word: "Microsoft", text: "Hide Microsoft Services and Processes" },
        Known { page: "settings", word: "Windows", text: "Hides services and processes whose program file carries a verified Microsoft Windows signature." },
    ];
}

/// Observed on macOS. Users never see these: in the app's tests the
/// Installed Apps and Package Manager add-ons word themselves through
/// `catalog::home_system`, which is Windows there. They go once the
/// add-ons read their words from their per-system submodules.
#[cfg(target_os = "macos")]
mod macos {
    use super::Known;

    pub const CONCERNS: &[(&str, &[Known])] = &[
        ("Installed Apps", INSTALLED_APPS),
        ("Drivers", DRIVERS),
        ("Flight Recorder", FLIGHT_RECORDER),
        ("Package Manager", PACKAGE_MANAGER),
        ("Power & Freq", POWER_AND_FREQ),
        ("Services", SERVICES),
        ("Disk Space", DISK_SPACE),
        ("Sensor sources", SENSOR_SOURCES),
        ("Performance", PERFORMANCE),
        ("Microsoft signatures", MICROSOFT_SIGNATURES),
        ("Connections", CONNECTIONS),
    ];

    // Connections: the Local IPC note keeps its Windows words on macOS (spec
    // #168 leaves macOS wording unchanged); no ticket owns it yet.
    const CONNECTIONS: &[Known] = &[Known { page: "connections", word: "Windows", text: "Local IPCunavailable on Windows" }];

    // Installed Apps
    const INSTALLED_APPS: &[Known] = &[
        Known { page: "settings › add-ons", word: "winget", text: "Installed programs, their updates and uninstall, via winget." },
        Known {
            page: "settings › add-ons › installed-apps",
            word: "winget",
            text: "Updates need the internet and winget (App Installer); the Store apps are read with PowerShell. Administrator rights are asked through UAC only when an installer or uninstaller needs them: do not start this app as administrator.",
        },
        Known { page: "settings › add-ons › installed-apps", word: "winget", text: "Runs winget (App Installer)" },
        Known { page: "settings › add-ons › installed-apps", word: "PowerShell", text: "Runs PowerShell" },
    ];

    // Drivers
    const DRIVERS: &[Known] = &[];

    // Flight Recorder
    const FLIGHT_RECORDER: &[Known] = &[];

    // Package Manager
    const PACKAGE_MANAGER: &[Known] = &[
        Known { page: "settings › add-ons", word: "winget", text: "Install, update and remove programs from the winget catalogs." },
        Known {
            page: "settings › add-ons › package-manager",
            word: "winget",
            text: "Installing needs the internet and winget (App Installer). Some installers ask for administrator rights through their own UAC prompt; this app does not start as administrator.",
        },
        Known { page: "settings › add-ons › package-manager", word: "winget", text: "Runs winget (App Installer)" },
        Known { page: "settings › add-ons › package-manager", word: "PowerShell", text: "Runs PowerShell" },
    ];

    // Power & Freq
    const POWER_AND_FREQ: &[Known] = &[];

    // Services
    const SERVICES: &[Known] = &[];

    // Disk Space
    const DISK_SPACE: &[Known] = &[];

    // Sensor sources
    const SENSOR_SOURCES: &[Known] = &[];

    // Performance
    const PERFORMANCE: &[Known] = &[];

    // Microsoft signatures
    const MICROSOFT_SIGNATURES: &[Known] = &[];
}
