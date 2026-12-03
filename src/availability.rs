//! Availability: is a named system facility available here, and if not, why
//! not.
//!
//! One question, one place. Pages ask here instead of deciding for themselves
//! what to do off Windows, and every "not here" text is built in this module,
//! so the wording cannot drift. A [`SystemFacility`] is something the running
//! system can do, which may be missing; it is named by the facility, never by
//! the page or add-on that needs it. A page's features (its columns, actions
//! and panels) are hidden when the system facility behind them is missing,
//! while the page stays. On Windows every current system facility is
//! available. An empty result ("nothing found") is a different thing from an
//! unavailable system facility: callers report the second through this module
//! and never as an empty list.
//!
//! In the app's own tests every system facility is available (the tests give
//! the add-ons their data through seams, as on Windows), whatever system they
//! run on; [`unavailable_in_test`] makes a system facility unavailable, so the
//! unavailable state of a page is exercised on every system. What the running
//! system really has is [`system_has`]: this module holds no per-system list
//! and no per-system reason. It gathers what each facility's owner declares
//! next to its implementation on each system, maps each facility to that
//! owner, defines the facilities that need others, and words the reason the
//! owner names.
//!
//! [`Availability`] is the same answer as a value: built once at start-up for
//! this system, or as "everything" or "everything without these" in tests. The
//! free checks answer from the start-up value until callers take it as a value.

/// The old name of [`SystemFacility`], kept while callers move to the
/// glossary's name (spec #202). Transitional: it is removed once no caller
/// uses it. A re-export rather than a type alias, so callers can still
/// import its variants (`use Feature::*`).
pub use SystemFacility as Feature;

/// Declares [`SystemFacility`] together with [`SystemFacility::ALL`], so the list of every
/// system facility cannot fall out of step with the enum.
macro_rules! system_facilities {
    ($($(#[$doc:meta])* $name:ident,)*) => {
        /// A system facility: something the system the app runs on can do, which
        /// may be missing. Named by the facility, never by the page or add-on
        /// that needs it.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum SystemFacility {
            $($(#[$doc])* $name,)*
        }

        impl SystemFacility {
            /// Every system facility, in declaration order.
            pub const ALL: &'static [SystemFacility] = &[$(SystemFacility::$name,)*];
        }
    };
}

system_facilities! {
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

/// The reason the facility's owner names for it on this system, when it
/// names one.
fn reason(facility: SystemFacility) -> Option<&'static str> {
    reasons(owner(facility)).iter().find(|(f, _)| *f == facility).map(|(_, r)| *r)
}

/// The concern that owns a system facility: the code that implements it on
/// each system and declares, next to that code, whether it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    /// The CPU power reader (the Energy Meter, built only on Windows).
    EnergyMeter,
    /// The disk counters reader.
    DiskCounters,
    /// The graphics adapters' interface (DXCore, built only on Windows).
    GraphicsAdapters,
    /// The hardware makers' libraries (NVML is the one read on every system
    /// that reads any).
    VendorLibraries,
    /// The platform: program launch, elevation, PowerShell and winget.
    Platform,
    /// The notifications (shown by the alerts of Power & Freq).
    Notifications,
    /// Disk Space's trash action (its part of [`SystemFacility::MoveToTrash`]).
    DiskSpaceTrash,
    /// The Drivers adapter.
    Drivers,
    /// The installed programs' list of the Installed Apps add-on.
    InstalledApps,
    /// The Package Manager's package sources.
    PackageManager,
    /// The process actions: signals and priorities, efficiency mode,
    /// affinity, UAC virtualisation and memory dumps.
    ProcessActions,
    /// The wait chain analysis of a process's threads.
    WaitChain,
    /// The tracing of a process's file activity.
    FileActivity,
    /// The GPU counters reader (the graphics usage of each process).
    GpuCounters,
    /// The per-process facts reader (handles, architecture, open resources).
    ProcessFacts,
    /// The files' signature reader.
    Signatures,
    /// The files' version details reader.
    VersionInfo,
    /// The services: their list and their control.
    Services,
    /// The programs that start with the system.
    StartupEntries,
    /// The machine's fixed facts and its firmware details.
    MachineFacts,
    /// The processor reader (its clocks).
    Cpu,
    /// The system counters (the commit charge).
    SystemCounters,
    /// The openers (the power options panel).
    RunOpen,
}

/// The one system-independent table from each system facility to the concern
/// that owns it.
fn owner(facility: SystemFacility) -> Owner {
    match facility {
        SystemFacility::CpuPower => Owner::EnergyMeter,
        SystemFacility::DiskCounters => Owner::DiskCounters,
        SystemFacility::GraphicsAdapters => Owner::GraphicsAdapters,
        SystemFacility::VendorLibraries => Owner::VendorLibraries,
        SystemFacility::ProgramLaunch | SystemFacility::Elevation | SystemFacility::PowerShell | SystemFacility::Winget => Owner::Platform,
        SystemFacility::MoveToTrash => Owner::DiskSpaceTrash,
        SystemFacility::Notifications => Owner::Notifications,
        SystemFacility::DeviceSetupApi | SystemFacility::DriverStore | SystemFacility::FilterDrivers => Owner::Drivers,
        SystemFacility::UninstallRegistry => Owner::InstalledApps,
        SystemFacility::Homebrew => Owner::PackageManager,
        SystemFacility::ProcessControl
        | SystemFacility::ProcessEfficiency
        | SystemFacility::ProcessAffinity
        | SystemFacility::ProcessUacVirtualization
        | SystemFacility::ProcessDump => Owner::ProcessActions,
        SystemFacility::ProcessWaitChain => Owner::WaitChain,
        SystemFacility::ProcessFileActivity => Owner::FileActivity,
        SystemFacility::ProcessGpuUsage => Owner::GpuCounters,
        SystemFacility::ProcessHandleCounts
        | SystemFacility::ProcessArchitecture
        | SystemFacility::OpenHandles
        | SystemFacility::ProcessRegistryKeys => Owner::ProcessFacts,
        SystemFacility::FileSignatures | SystemFacility::MicrosoftSignatures => Owner::Signatures,
        SystemFacility::FileVersionInfo => Owner::VersionInfo,
        SystemFacility::ServiceListing | SystemFacility::ServiceControl => Owner::Services,
        SystemFacility::StartupEntries => Owner::StartupEntries,
        SystemFacility::MachineInformation | SystemFacility::FirmwareDetails => Owner::MachineFacts,
        SystemFacility::CpuClocks => Owner::Cpu,
        SystemFacility::CommitCharge => Owner::SystemCounters,
        SystemFacility::PowerOptionsPanel => Owner::RunOpen,
    }
}

/// The system facilities an owner declares it implements on this system.
/// Every owner declares on every system, so an owner that leaves its
/// declaration out on a system does not compile there (ADR-0001).
fn declared(owner: Owner) -> &'static [SystemFacility] {
    match owner {
        Owner::EnergyMeter => crate::sensors::energy::FACILITIES,
        Owner::DiskCounters => crate::sensors::disk::FACILITIES,
        Owner::GraphicsAdapters => crate::sensors::dxcore::FACILITIES,
        Owner::VendorLibraries => crate::sensors::nvml::FACILITIES,
        Owner::Platform => crate::platform::FACILITIES,
        Owner::Notifications => crate::platform::toast::FACILITIES,
        Owner::DiskSpaceTrash => crate::addons::disk_space::actions::FACILITIES,
        Owner::Drivers => crate::addons::drivers::FACILITIES,
        Owner::InstalledApps => crate::addons::installed_apps::apps::FACILITIES,
        Owner::PackageManager => crate::addons::package_manager::words::FACILITIES,
        Owner::ProcessActions => crate::process_actions::FACILITIES,
        Owner::WaitChain => crate::wait_chain::FACILITIES,
        Owner::FileActivity => crate::file_activity::FACILITIES,
        Owner::GpuCounters => crate::sensors::gpu_counters::FACILITIES,
        Owner::ProcessFacts => crate::proc_info::FACILITIES,
        Owner::Signatures => crate::signature::FACILITIES,
        Owner::VersionInfo => crate::version_info::FACILITIES,
        Owner::Services => crate::services::FACILITIES,
        Owner::StartupEntries => crate::startup_entries::FACILITIES,
        Owner::MachineFacts => crate::sensors::machine::FACILITIES,
        Owner::Cpu => crate::sensors::cpu::FACILITIES,
        Owner::SystemCounters => crate::sensors::system_counters::FACILITIES,
        Owner::RunOpen => crate::run_open::FACILITIES,
    }
}

/// The reasons an owner names for its system facilities on this system.
fn reasons(owner: Owner) -> &'static [(SystemFacility, &'static str)] {
    match owner {
        Owner::Platform => crate::platform::REASONS,
        Owner::DiskSpaceTrash => crate::addons::disk_space::actions::REASONS,
        Owner::Cpu => crate::sensors::cpu::REASONS,
        Owner::RunOpen => crate::run_open::REASONS,
        Owner::PackageManager => crate::addons::package_manager::words::REASONS,
        _ => &[],
    }
}

/// The composite rules: the other system facilities a facility needs besides
/// its owner's own part, defined once here for every system.
fn needs(facility: SystemFacility) -> &'static [SystemFacility] {
    match facility {
        // Disk Space moves to the trash by starting the system's own tool.
        SystemFacility::MoveToTrash => &[SystemFacility::ProgramLaunch],
        _ => &[],
    }
}

/// Whether this system has the facility at all: its owner declares it, and
/// this system has every facility it needs.
pub(crate) fn system_has(facility: SystemFacility) -> bool {
    declared(owner(facility)).contains(&facility) && needs(facility).iter().all(|n| system_has(*n))
}

/// The availability of a system as a value: the system facilities it has.
/// The app builds this system's once at start-up ([`Availability::at_start_up`]);
/// tests build "everything" or "everything without these". It is `Copy` (one
/// word), so it is passed to worker threads and pages by value. The reason a
/// missing facility gives is its owner's declaration on this system, the same
/// for every value, so the wording never depends on how the value was built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Availability {
    /// One bit per system facility, by its place in [`SystemFacility::ALL`].
    present: u64,
}

// One bit per facility: the set must fit in the word.
const _: () = assert!(SystemFacility::ALL.len() <= u64::BITS as usize);

fn bit(facility: SystemFacility) -> u64 {
    1 << facility as u32
}

// The constructors and queries a test or a later caller uses, ahead of the
// tickets that pass the value on (spec #202, step 2).
#[cfg_attr(not(test), allow(dead_code))]
impl Availability {
    /// What this system has: what each facility's owner declares here.
    pub fn this_system() -> Self {
        Self::from_present(SystemFacility::ALL.iter().copied().filter(|f| system_has(*f)))
    }

    /// Every system facility, as on a system that has them all.
    pub fn everything() -> Self {
        Self::everything_without(&[])
    }

    /// Every system facility except the named ones (and, through the
    /// composite rules, the facilities that need them).
    pub fn everything_without(missing: &[SystemFacility]) -> Self {
        Self::from_present(SystemFacility::ALL.iter().copied().filter(|f| !missing.contains(f)))
    }

    /// This system's availability, built the first time it is asked for
    /// (at start-up) and the same value ever after.
    pub fn at_start_up() -> &'static Self {
        static THIS_SYSTEM: std::sync::OnceLock<Availability> = std::sync::OnceLock::new();
        THIS_SYSTEM.get_or_init(Self::this_system)
    }

    fn from_present(present: impl Iterator<Item = SystemFacility>) -> Self {
        Self { present: present.fold(0, |set, f| set | bit(f)) }
    }

    /// Is the facility available: present, with every facility it needs.
    pub fn is_available(&self, facility: SystemFacility) -> bool {
        self.present & bit(facility) != 0 && needs(facility).iter().all(|n| self.is_available(*n))
    }

    /// What a page shows in place of the facility: `None` when it is
    /// available, else the [`unavailable_error`] text.
    pub fn unavailable_text(&self, facility: SystemFacility) -> Option<String> {
        (!self.is_available(facility)).then(|| unavailable_error(facility))
    }

    /// The system facilities this value lacks, in declaration order.
    pub fn unavailable_facilities(&self) -> Vec<SystemFacility> {
        SystemFacility::ALL.iter().copied().filter(|f| !self.is_available(*f)).collect()
    }
}

/// The value the free checks answer from: the start-up value, or in the app's
/// own tests every facility except those this thread hides.
fn current() -> Availability {
    #[cfg(test)]
    return Availability::everything_without(&test_override::hidden());
    #[cfg(not(test))]
    *Availability::at_start_up()
}

/// Is the facility available on this system.
pub fn is_available(facility: SystemFacility) -> bool {
    current().is_available(facility)
}

/// What the user reads when the facility is not here, with the reason the app
/// knows for it. The one wording of "not available on this system"; the text
/// a stub off Windows returns, whatever the system the code runs on.
pub fn unavailable_error(facility: SystemFacility) -> String {
    match reason(facility) {
        Some(reason) => format!("Not available on this system: {reason}."),
        None => not_read_on_this_system(),
    }
}

/// What a reader that is a stand-in on this system says when no system
/// facility names what it lacks: the plain "not available on this system"
/// sentence, worded only here. A reader that works words its own failure.
pub fn not_read_on_this_system() -> String {
    "Not available on this system.".to_string()
}

/// What a page shows in place of the facility: `None` when it is available,
/// else the [`unavailable_error`] text.
pub fn unavailable_text(facility: SystemFacility) -> Option<String> {
    (!is_available(facility)).then(|| unavailable_error(facility))
}

/// The system facilities this system lacks (none on Windows).
// The list of what a supported system lacks is part of the spec (story 10);
// no page shows it yet.
#[cfg_attr(not(test), allow(dead_code))]
pub fn unavailable_facilities() -> Vec<SystemFacility> {
    current().unavailable_facilities()
}

#[cfg(test)]
mod test_override {
    use super::SystemFacility;
    use std::cell::RefCell;

    thread_local! {
        static HIDDEN: RefCell<Vec<SystemFacility>> = const { RefCell::new(Vec::new()) };
    }

    pub fn hidden() -> Vec<SystemFacility> {
        HIDDEN.with(|h| h.borrow().clone())
    }

    /// Keeps the facilities unavailable on this thread until it is dropped.
    pub struct Guard(Vec<SystemFacility>);

    impl Drop for Guard {
        fn drop(&mut self) {
            HIDDEN.with(|h| h.borrow_mut().retain(|f| !self.0.contains(f)));
        }
    }

    pub fn hide(facilities: &[SystemFacility]) -> Guard {
        HIDDEN.with(|h| h.borrow_mut().extend_from_slice(facilities));
        Guard(facilities.to_vec())
    }
}

/// Make the facilities unavailable on the current thread, as on a system
/// without them, until the guard is dropped.
#[cfg(test)]
pub fn unavailable_in_test(facilities: &[SystemFacility]) -> impl Drop {
    test_override::hide(facilities)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every owner of a system facility, gathered from the facilities.
    fn owners() -> Vec<Owner> {
        let mut all: Vec<Owner> = Vec::new();
        for &facility in SystemFacility::ALL {
            if !all.contains(&owner(facility)) {
                all.push(owner(facility));
            }
        }
        all
    }

    #[test]
    fn an_owner_declares_and_words_only_the_system_facilities_it_owns() {
        for by in owners() {
            for facility in declared(by) {
                assert_eq!(owner(*facility), by, "{by:?} declares {facility:?}, which it does not own");
            }
            for (facility, _) in reasons(by) {
                assert_eq!(owner(*facility), by, "{by:?} words {facility:?}, which it does not own");
            }
        }
    }

    #[test]
    fn moving_to_the_trash_needs_program_launch_on_every_system() {
        assert_eq!(needs(SystemFacility::MoveToTrash), &[SystemFacility::ProgramLaunch]);
        if !system_has(SystemFacility::ProgramLaunch) {
            assert!(!system_has(SystemFacility::MoveToTrash), "never offered without program launch");
        }
    }

    #[test]
    fn the_package_manager_words_why_homebrew_is_missing_on_every_system() {
        assert_eq!(owner(SystemFacility::Homebrew), Owner::PackageManager);
        assert!(reasons(Owner::PackageManager).contains(&(SystemFacility::Homebrew, "needs Homebrew")));
    }

    #[test]
    fn in_a_test_every_system_facility_is_available_whatever_the_system() {
        for &facility in SystemFacility::ALL {
            assert!(is_available(facility), "{facility:?}");
            assert_eq!(unavailable_text(facility), None);
        }
        assert_eq!(unavailable_facilities(), Vec::<SystemFacility>::new());
    }

    #[test]
    fn the_old_feature_name_is_the_same_system_facility() {
        let facility: SystemFacility = Feature::Winget;
        assert_eq!(facility, SystemFacility::Winget);
        assert_eq!(Feature::ALL, SystemFacility::ALL);
    }

    #[test]
    fn the_wording_is_one_sentence_with_or_without_a_reason() {
        assert_eq!(unavailable_error(SystemFacility::Notifications), "Not available on this system.");
        assert_eq!(not_read_on_this_system(), "Not available on this system.");
        assert_eq!(unavailable_error(SystemFacility::Homebrew), "Not available on this system: needs Homebrew.");
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_the_reasons_name_only_windows_facilities() {
        assert_eq!(unavailable_error(SystemFacility::Winget), "Not available on this system: needs winget.");
        assert_eq!(unavailable_error(SystemFacility::PowerOptionsPanel), "Not available on this system: a Windows panel.");
        assert_eq!(unavailable_error(SystemFacility::MoveToTrash), "Not available on this system.", "no gio on Windows");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_the_reasons_name_only_linux_facilities() {
        assert_eq!(unavailable_error(SystemFacility::Winget), "Not available on this system.", "no package source on Linux yet");
        assert_eq!(unavailable_error(SystemFacility::PowerOptionsPanel), "Not available on this system.");
        assert_eq!(unavailable_error(SystemFacility::MoveToTrash), "Not available on this system: needs gio.");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_finder_moves_to_the_trash_without_gio() {
        assert_eq!(unavailable_error(SystemFacility::Winget), "Not available on this system.", "winget is a Windows facility");
        assert_eq!(unavailable_error(SystemFacility::MoveToTrash), "Not available on this system.", "the Finder moves to the Trash");
        assert_eq!(unavailable_error(SystemFacility::CpuClocks), "Not available on this system: needs root.", "powermetrics needs root");
    }

    #[test]
    fn everything_has_every_system_facility_and_no_not_available_text() {
        let everything = Availability::everything();
        for &facility in SystemFacility::ALL {
            assert!(everything.is_available(facility), "{facility:?}");
            assert_eq!(everything.unavailable_text(facility), None);
        }
        assert_eq!(everything.unavailable_facilities(), Vec::<SystemFacility>::new());
    }

    #[test]
    fn everything_without_these_lacks_only_the_named_ones_with_todays_wording() {
        let value = Availability::everything_without(&[SystemFacility::DeviceSetupApi, SystemFacility::Homebrew]);
        assert!(!value.is_available(SystemFacility::DeviceSetupApi));
        assert!(!value.is_available(SystemFacility::Homebrew));
        assert_eq!(value.unavailable_text(SystemFacility::DeviceSetupApi).as_deref(), Some("Not available on this system."));
        assert_eq!(value.unavailable_text(SystemFacility::Homebrew).as_deref(), Some("Not available on this system: needs Homebrew."));
        assert!(value.is_available(SystemFacility::Winget), "the others stay available");
        assert_eq!(value.unavailable_facilities(), vec![SystemFacility::Homebrew, SystemFacility::DeviceSetupApi]);
    }

    #[test]
    fn without_program_launch_moving_to_the_trash_is_not_available() {
        let value = Availability::everything_without(&[SystemFacility::ProgramLaunch]);
        assert!(!value.is_available(SystemFacility::MoveToTrash), "Move to trash needs program launch");
        assert!(value.unavailable_text(SystemFacility::MoveToTrash).is_some());
        assert!(Availability::everything_without(&[SystemFacility::MoveToTrash]).is_available(SystemFacility::ProgramLaunch));
    }

    #[test]
    fn this_system_has_what_its_owners_declare() {
        let here = Availability::this_system();
        for &facility in SystemFacility::ALL {
            assert_eq!(here.is_available(facility), system_has(facility), "{facility:?}");
        }
        assert!(here.is_available(SystemFacility::ProcessControl), "every supported system controls processes");
        #[cfg(windows)]
        assert!(!here.is_available(SystemFacility::Homebrew));
        #[cfg(not(windows))]
        assert!(!here.is_available(SystemFacility::Winget));
    }

    #[test]
    fn the_value_is_cheap_to_share_across_worker_threads() {
        fn shareable<T: Copy + Send + Sync + 'static>(_: T) {}
        let value = Availability::everything_without(&[SystemFacility::CpuPower]);
        shareable(value);
        let on_worker = std::thread::spawn(move || value.is_available(SystemFacility::CpuPower)).join().unwrap();
        assert!(!on_worker);
    }

    #[test]
    fn the_start_up_value_is_built_once_for_this_system() {
        let first = Availability::at_start_up();
        assert_eq!(*first, Availability::this_system());
        assert!(std::ptr::eq(first, Availability::at_start_up()), "built once");
    }

    #[test]
    fn a_test_answer_makes_only_the_named_system_facilities_unavailable_until_dropped() {
        {
            let _guard = unavailable_in_test(&[SystemFacility::DeviceSetupApi]);
            assert!(!is_available(SystemFacility::DeviceSetupApi));
            assert_eq!(unavailable_text(SystemFacility::DeviceSetupApi).as_deref(), Some("Not available on this system."));
            assert!(is_available(SystemFacility::Winget), "the others stay available");
        }
        assert!(is_available(SystemFacility::DeviceSetupApi));
    }

    #[test]
    fn the_system_facilities_a_system_lacks_are_listed() {
        let lacking_here = unavailable_facilities();
        let _guard = unavailable_in_test(&[SystemFacility::Winget, SystemFacility::Elevation]);
        let lacking = unavailable_facilities();
        assert!(lacking.contains(&SystemFacility::Winget) && lacking.contains(&SystemFacility::Elevation), "{lacking:?}");
        assert_eq!(lacking.len() - lacking_here.len(), 2, "only the named ones are added");
        assert!(lacking.iter().all(|f| SystemFacility::ALL.contains(f)));
    }
}
