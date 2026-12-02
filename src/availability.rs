//! Availability: is a named system facility available here, and if not, why
//! not.
//!
//! One question, one place. Pages ask here instead of deciding for themselves
//! what to do off Windows, and every "not here" text is built in this module,
//! so the wording cannot drift. A [`Feature`] is named by the facility of the
//! system that may be missing, never by the page or add-on that needs it. On
//! Windows every current feature is available. An empty result ("nothing
//! found") is a different thing from an unavailable feature: callers report
//! the second through this module and never as an empty list, and hide an
//! unavailable feature while its page stays.
//!
//! In the app's own tests every feature is available (the tests give the add-ons
//! their data through seams, as on Windows), whatever system they run on;
//! [`unavailable_in_test`] makes a feature unavailable, so the unavailable
//! state of a page is exercised on every system. What the running system
//! really has is [`system_has`], tested on its own.

/// Declares [`Feature`] together with [`Feature::ALL`], so the list of every
/// feature cannot fall out of step with the enum.
macro_rules! features {
    ($($(#[$doc:meta])* $name:ident,)*) => {
        /// A facility of the system the app runs on, which may be missing.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Feature {
            $($(#[$doc])* $name,)*
        }

        impl Feature {
            /// Every feature, in declaration order.
            pub const ALL: &'static [Feature] = &[$(Feature::$name,)*];
        }
    };
}

features! {
    /// Running PowerShell scripts.
    PowerShell,
    /// The winget package manager.
    Winget,
    /// The Homebrew package manager.
    Homebrew,
    /// Starting programs and following their output.
    ProgramLaunch,
    /// Restarting the app with elevated rights.
    Elevation,
    /// Desktop notifications.
    Notifications,
    /// Listing the services the system runs.
    ServiceListing,
    /// Starting, stopping and restarting services, and turning them on or off at boot.
    ServiceControl,
    /// Priority, affinity, suspend and efficiency of processes.
    ProcessControl,
    /// Efficiency mode: lowering a process's priority and power use.
    ProcessEfficiency,
    /// Choosing the processors a process may run on.
    ProcessAffinity,
    /// Tracing the files a process reads and writes.
    ProcessFileActivity,
    /// Analysing the wait chain of a process's threads.
    ProcessWaitChain,
    /// Turning file and registry virtualisation of a process on or off.
    ProcessUacVirtualization,
    /// Writing a process's memory to a dump file.
    ProcessDump,
    /// The graphics usage of each process.
    ProcessGpuUsage,
    /// The count of handles each process holds.
    ProcessHandleCounts,
    /// The architecture a process was built for, as the system tells it.
    ProcessArchitecture,
    /// The verified signer of a program file.
    FileSignatures,
    /// The Microsoft Windows signature that marks the system's own programs
    /// (what "Hide Microsoft Services and Processes" hides).
    MicrosoftSignatures,
    /// The description in a program file's version details.
    FileVersionInfo,
    /// The entries that start with the system.
    StartupEntries,
    /// The system's power options panel.
    PowerOptionsPanel,
    /// The counters and drivers the sensor providers read.
    HardwareSensors,
    /// The device setup API the driver listing is read from (on macOS the
    /// hardware profile and the extension tools).
    DeviceSetupApi,
    /// The driver store: the driver packages Windows keeps.
    DriverStore,
    /// The loaded file-system minifilters (Filter Manager).
    FilterDrivers,
    /// The registry of installed programs, and their uninstallers.
    UninstallRegistry,
    /// The handles open files and resources are listed from.
    OpenHandles,
    /// The registry keys a process holds open.
    ProcessRegistryKeys,
    /// The machine's fixed facts: processor, memory, disks, graphics.
    MachineInformation,
    /// Moving a file or folder to the desktop's trash (the `gio` tool on
    /// Linux, the Finder on macOS).
    MoveToTrash,
    /// The processor's clocks (speed, base clock), performance limits and
    /// idle states.
    CpuClocks,
    /// The memory commit charge and its limit (macOS has none).
    CommitCharge,
    /// The processor package's power draw (macOS gives it only to root,
    /// through `powermetrics`).
    CpuPower,
    /// The details the firmware tables and boot settings give: the memory
    /// modules' speed, slots and form factor, and Fast Startup.
    FirmwareDetails,
    /// The hardware makers' monitoring libraries (AMD, NVIDIA, Intel), which
    /// do not exist on macOS.
    VendorLibraries,
    /// Each physical disk's activity counters and health (macOS gives them
    /// only to root).
    DiskCounters,
    /// The graphics and NPU adapters' interface (DXCore), a Windows one.
    GraphicsAdapters,
}

/// The reason the app knows for a feature on this system, when it has a
/// specific one: a package source's own, or one the system states.
fn reason(feature: Feature) -> Option<&'static str> {
    match feature {
        Feature::Homebrew => Some("needs Homebrew"),
        Feature::CpuClocks => Some("needs root"),
        _ => system::reason(feature),
    }
}

// Each system states the reasons that name its own facilities; a system
// without them does not compile.
#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;

/// Windows: winget and its power options panel. It has no trash for Disk
/// Space, and no other reason to name.
#[cfg(windows)]
mod windows {
    use super::Feature;

    pub fn reason(feature: Feature) -> Option<&'static str> {
        match feature {
            Feature::Winget => Some("needs winget"),
            Feature::PowerOptionsPanel => Some("a Windows panel"),
            _ => None,
        }
    }
}

/// Linux: no package source is implemented yet, so its users read the plain
/// wording; the trash is moved to with `gio`.
#[cfg(target_os = "linux")]
mod linux {
    use super::Feature;

    pub fn reason(feature: Feature) -> Option<&'static str> {
        match feature {
            Feature::MoveToTrash => Some("needs gio"),
            _ => None,
        }
    }
}

/// macOS: the Finder moves items to the Trash, so that needs nothing named;
/// its package source is Homebrew (a shared reason), and winget is a Windows
/// one, so nothing else is named either.
#[cfg(target_os = "macos")]
mod macos {
    use super::Feature;

    pub fn reason(_feature: Feature) -> Option<&'static str> {
        None
    }
}

/// Whether this system has the feature at all.
pub(crate) fn system_has(feature: Feature) -> bool {
    // Windows has the trash too, but through its own file manager: Disk Space does not offer it there.
    // Homebrew is the package manager of macOS.
    #[cfg(windows)]
    return !matches!(feature, Feature::MoveToTrash | Feature::Homebrew);
    // Linux: signals, nice values and affinity work through kill, renice and taskset;
    // the startup entries are read from the XDG autostart folders and the user's
    // systemd units; the service list and its control come from its sources (they
    // say when no service manager is there); the open-file count and the
    // architecture are read from /proc (the program's ELF header); the owning
    // package (in place of a signer) comes from the package database, so no program
    // carries the Microsoft Windows signature (nothing for its switch to hide), and the
    // description from the program's desktop entry; the open files and sockets are
    // read from /proc/<pid>/fd (there are no registry keys); the machine's fixed
    // facts come from /proc, /sys and the firmware tables, the graphics usage
    // of each process from the DRM interface, and the trash is moved to with `gio trash`.
    #[cfg(target_os = "linux")]
    return matches!(
        feature,
        Feature::ProcessControl
            | Feature::StartupEntries
            | Feature::ServiceListing
            | Feature::ServiceControl
            | Feature::ProcessHandleCounts
            | Feature::ProcessArchitecture
            | Feature::FileSignatures
            | Feature::FileVersionInfo
            | Feature::OpenHandles
            | Feature::MachineInformation
            | Feature::ProcessGpuUsage
            | Feature::MoveToTrash
            | Feature::CpuClocks
            | Feature::ProcessAffinity
            | Feature::ProcessFileActivity
            | Feature::CommitCharge
            | Feature::FirmwareDetails
            | Feature::CpuPower
            // NVML's provider; the other makers' libraries are Windows-only.
            | Feature::VendorLibraries
            | Feature::DiskCounters
            | Feature::GraphicsAdapters
    );
    // macOS: processes are signalled and reniced (through the authorisation
    // prompt for another user's process or a raised priority), programs are
    // started directly, the app restarts as administrator
    // through the authorisation prompt, notifications go to Notification
    // Center, the trash is the Finder's, and the power settings open in
    // System Settings. The processor's facts come from sysctl; its clocks
    // need root (`powermetrics`), so they stay hidden. The architecture is
    // read from the program's Mach-O header and the open files and sockets
    // from libproc's file descriptors. The publisher comes from the Security
    // framework's static-code check and the description from the bundle's
    // display name. Affinity, file activity, efficiency
    // mode, UAC virtualisation, wait chains, dumps, the graphics usage of each
    // process and handle counts are Windows facilities. There is no commit
    // charge. The services are launchd's jobs; the startup entries are the
    // LaunchAgents and LaunchDaemons that run at load or are kept alive.
    // Packages come from Homebrew (the Package Manager says when it is not
    // installed). A Mac has no SMBIOS memory details and no Fast Startup.
    // The installed programs are the application folders' bundles and
    // Homebrew's casks.
    // The Drivers add-on lists the devices, kernel and system extensions; it
    // has no driver store nor minifilters. No program carries the Microsoft
    // Windows signature. The CPU's power needs root (`powermetrics`).
    #[cfg(target_os = "macos")]
    return matches!(
        feature,
        Feature::ProcessControl
            | Feature::ProgramLaunch
            | Feature::Elevation
            | Feature::Notifications
            | Feature::MoveToTrash
            | Feature::PowerOptionsPanel
            | Feature::MachineInformation
            | Feature::ProcessArchitecture
            | Feature::OpenHandles
            | Feature::FileSignatures
            | Feature::FileVersionInfo
            | Feature::ServiceListing
            | Feature::ServiceControl
            | Feature::StartupEntries
            | Feature::Homebrew
            | Feature::UninstallRegistry
            | Feature::DeviceSetupApi
    );
}

/// Is the feature available on this system.
pub fn is_available(feature: Feature) -> bool {
    #[cfg(test)]
    return !test_override::hides(feature);
    #[cfg(not(test))]
    system_has(feature)
}

/// What the user reads when the feature is not here, with the reason the app
/// knows for it. The one wording of "not available on this system"; the text
/// a stub off Windows returns, whatever the system the code runs on.
pub fn unavailable_error(feature: Feature) -> String {
    match reason(feature) {
        Some(reason) => format!("Not available on this system: {reason}."),
        None => "Not available on this system.".to_string(),
    }
}

/// What a page shows in place of the feature: `None` when it is available,
/// else the [`unavailable_error`] text.
pub fn unavailable_text(feature: Feature) -> Option<String> {
    (!is_available(feature)).then(|| unavailable_error(feature))
}

/// The features this system lacks (none on Windows).
// The list of what a supported system lacks is part of the spec (story 10);
// no page shows it yet.
#[cfg_attr(not(test), allow(dead_code))]
pub fn unavailable_features() -> Vec<Feature> {
    Feature::ALL.iter().copied().filter(|f| !is_available(*f)).collect()
}

#[cfg(test)]
mod test_override {
    use super::Feature;
    use std::cell::RefCell;

    thread_local! {
        static HIDDEN: RefCell<Vec<Feature>> = const { RefCell::new(Vec::new()) };
    }

    pub fn hides(feature: Feature) -> bool {
        HIDDEN.with(|h| h.borrow().contains(&feature))
    }

    /// Keeps the features unavailable on this thread until it is dropped.
    pub struct Guard(Vec<Feature>);

    impl Drop for Guard {
        fn drop(&mut self) {
            HIDDEN.with(|h| h.borrow_mut().retain(|f| !self.0.contains(f)));
        }
    }

    pub fn hide(features: &[Feature]) -> Guard {
        HIDDEN.with(|h| h.borrow_mut().extend_from_slice(features));
        Guard(features.to_vec())
    }
}

/// Make the features unavailable on the current thread, as on a system
/// without them, until the guard is dropped.
#[cfg(test)]
pub fn unavailable_in_test(features: &[Feature]) -> impl Drop {
    test_override::hide(features)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn every_current_feature_is_available_on_windows_but_the_trash_of_disk_space_and_homebrew() {
        for &feature in Feature::ALL {
            assert_eq!(system_has(feature), !matches!(feature, Feature::MoveToTrash | Feature::Homebrew), "{feature:?}");
            assert!(is_available(feature), "{feature:?}");
            assert_eq!(unavailable_text(feature), None);
        }
        assert_eq!(unavailable_features(), Vec::<Feature>::new());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_every_feature_with_a_macos_implementation_is_in_the_system_so_far() {
        let here = [
            Feature::ProcessControl,
            Feature::ProgramLaunch,
            Feature::Elevation,
            Feature::Notifications,
            Feature::MoveToTrash,
            Feature::PowerOptionsPanel,
            Feature::MachineInformation,
            Feature::ProcessArchitecture,
            Feature::OpenHandles,
            Feature::FileSignatures,
            Feature::FileVersionInfo,
            Feature::ServiceListing,
            Feature::ServiceControl,
            Feature::StartupEntries,
            Feature::Homebrew,
            Feature::UninstallRegistry,
            Feature::DeviceSetupApi,
        ];
        for &feature in Feature::ALL {
            assert_eq!(system_has(feature), here.contains(&feature), "{feature:?}");
        }
        assert!(!system_has(Feature::DriverStore) && !system_has(Feature::FilterDrivers), "Windows facilities");
        assert_eq!(unavailable_error(Feature::CpuClocks), "Not available on this system: needs root.");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_every_feature_with_a_linux_reader_is_in_the_system_so_far() {
        let here = [
            Feature::ProcessControl,
            Feature::StartupEntries,
            Feature::ServiceListing,
            Feature::ServiceControl,
            Feature::ProcessHandleCounts,
            Feature::ProcessArchitecture,
            Feature::FileSignatures,
            Feature::FileVersionInfo,
            Feature::OpenHandles,
            Feature::MachineInformation,
            Feature::ProcessGpuUsage,
            Feature::MoveToTrash,
            Feature::CpuClocks,
            Feature::ProcessAffinity,
            Feature::ProcessFileActivity,
            Feature::CommitCharge,
            Feature::FirmwareDetails,
            Feature::CpuPower,
            Feature::VendorLibraries,
            Feature::DiskCounters,
            Feature::GraphicsAdapters,
        ];
        for &feature in Feature::ALL {
            assert_eq!(system_has(feature), here.contains(&feature), "{feature:?}");
        }
    }

    #[test]
    fn in_a_test_every_feature_is_available_whatever_the_system() {
        for &feature in Feature::ALL {
            assert!(is_available(feature), "{feature:?}");
            assert_eq!(unavailable_text(feature), None);
        }
        assert_eq!(unavailable_features(), Vec::<Feature>::new());
    }

    #[test]
    fn the_wording_is_one_sentence_with_or_without_a_reason() {
        assert_eq!(unavailable_error(Feature::Notifications), "Not available on this system.");
        assert_eq!(unavailable_error(Feature::HardwareSensors), "Not available on this system.");
        assert_eq!(unavailable_error(Feature::Homebrew), "Not available on this system: needs Homebrew.");
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_the_reasons_name_only_windows_facilities() {
        assert_eq!(unavailable_error(Feature::Winget), "Not available on this system: needs winget.");
        assert_eq!(unavailable_error(Feature::PowerOptionsPanel), "Not available on this system: a Windows panel.");
        assert_eq!(unavailable_error(Feature::MoveToTrash), "Not available on this system.", "no gio on Windows");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_the_reasons_name_only_linux_facilities() {
        assert_eq!(unavailable_error(Feature::Winget), "Not available on this system.", "no package source on Linux yet");
        assert_eq!(unavailable_error(Feature::PowerOptionsPanel), "Not available on this system.");
        assert_eq!(unavailable_error(Feature::MoveToTrash), "Not available on this system: needs gio.");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_finder_moves_to_the_trash_without_gio() {
        assert_eq!(unavailable_error(Feature::Winget), "Not available on this system.", "winget is a Windows facility");
        assert_eq!(unavailable_error(Feature::MoveToTrash), "Not available on this system.", "the Finder moves to the Trash");
    }

    #[test]
    fn a_test_answer_makes_only_the_named_features_unavailable_until_dropped() {
        {
            let _guard = unavailable_in_test(&[Feature::DeviceSetupApi]);
            assert!(!is_available(Feature::DeviceSetupApi));
            assert_eq!(unavailable_text(Feature::DeviceSetupApi).as_deref(), Some("Not available on this system."));
            assert!(is_available(Feature::Winget), "the others stay available");
        }
        assert!(is_available(Feature::DeviceSetupApi));
    }

    #[test]
    fn the_features_a_system_lacks_are_listed() {
        let lacking_here = unavailable_features();
        let _guard = unavailable_in_test(&[Feature::Winget, Feature::Elevation]);
        let lacking = unavailable_features();
        assert!(lacking.contains(&Feature::Winget) && lacking.contains(&Feature::Elevation), "{lacking:?}");
        assert_eq!(lacking.len() - lacking_here.len(), 2, "only the named ones are added");
        assert!(lacking.iter().all(|f| Feature::ALL.contains(f)));
    }
}
