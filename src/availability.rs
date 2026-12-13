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
//! A test builds the value it needs ([`Availability::everything`] or
//! [`Availability::everything_without`]), so the unavailable state of a page
//! is exercised on every system. What the running system really has is
//! [`system_has`]: this module holds no per-system list and no per-system
//! reason. It gathers what each facility's owner declares
//! next to its implementation on each system, maps each facility to that
//! owner, defines the facilities that need others, and words the reason the
//! owner names.
//!
//! [`Availability`] is the same answer as a value: built once at start-up for
//! this system ([`Availability::this_system`], in `main`) and passed to the
//! app and the add-on context, or as "everything" or "everything without
//! these" in tests. Every caller asks through a value it is given.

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
    /// The winget package source: what the Package Manager's winget source
    /// and Installed Apps' updates need (on Windows only).
    Winget,
    /// The Homebrew package manager.
    Homebrew,
    /// The Flatpak command: the Package Manager's Flatpak source (Linux).
    Flatpak,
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
    /// The use and memory of each graphics card as a whole.
    GpuUsage,
    /// The network use of each process (read on no system yet).
    ProcessNetworkUsage,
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
    /// The tasks the system runs on a schedule (Startup apps' Scheduled tab).
    ScheduledTasks,
    /// The system's power options panel.
    PowerOptionsPanel,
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
    /// The CPU power reader: the Energy Meter on Windows, the powercap
    /// energy counters on Linux.
    CpuPower,
    /// The disk counters reader.
    DiskCounters,
    /// The graphics adapters' interface (DXCore, built only on Windows).
    GraphicsAdapters,
    /// The hardware makers' libraries (NVML is the one read on every system
    /// that reads any).
    VendorLibraries,
    /// The platform: program launch and elevation.
    Platform,
    /// The notifications (shown by the alerts of Power & Freq).
    Notifications,
    /// Disk Space's trash action (its part of [`SystemFacility::MoveToTrash`]).
    DiskSpaceTrash,
    /// The Drivers adapter.
    Drivers,
    /// The installed programs' list of the Installed Apps add-on.
    InstalledApps,
    /// The Package Manager's package sources (winget, Homebrew, Flatpak).
    PackageManager,
    /// The process actions: signals and priorities, efficiency mode,
    /// affinity, UAC virtualisation and memory dumps.
    ProcessActions,
    /// The wait chain analysis of a process's threads.
    WaitChain,
    /// The tracing of a process's file activity.
    FileActivity,
    /// The GPU counters reader (the graphics cards' use, as a whole and by
    /// each process).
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
    /// The tasks the system runs on a schedule.
    ScheduledTasks,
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
        SystemFacility::CpuPower => Owner::CpuPower,
        SystemFacility::DiskCounters => Owner::DiskCounters,
        SystemFacility::GraphicsAdapters => Owner::GraphicsAdapters,
        SystemFacility::VendorLibraries => Owner::VendorLibraries,
        SystemFacility::ProgramLaunch | SystemFacility::Elevation => Owner::Platform,
        SystemFacility::MoveToTrash => Owner::DiskSpaceTrash,
        SystemFacility::Notifications => Owner::Notifications,
        SystemFacility::DriverStore | SystemFacility::FilterDrivers => Owner::Drivers,
        SystemFacility::UninstallRegistry => Owner::InstalledApps,
        SystemFacility::Winget | SystemFacility::Homebrew | SystemFacility::Flatpak => Owner::PackageManager,
        SystemFacility::ProcessControl
        | SystemFacility::ProcessEfficiency
        | SystemFacility::ProcessAffinity
        | SystemFacility::ProcessUacVirtualization
        | SystemFacility::ProcessDump => Owner::ProcessActions,
        SystemFacility::ProcessWaitChain => Owner::WaitChain,
        SystemFacility::ProcessFileActivity => Owner::FileActivity,
        SystemFacility::ProcessGpuUsage | SystemFacility::GpuUsage => Owner::GpuCounters,
        SystemFacility::ProcessHandleCounts
        | SystemFacility::ProcessArchitecture
        | SystemFacility::OpenHandles
        | SystemFacility::ProcessRegistryKeys
        | SystemFacility::ProcessNetworkUsage => Owner::ProcessFacts,
        SystemFacility::FileSignatures | SystemFacility::MicrosoftSignatures => Owner::Signatures,
        SystemFacility::FileVersionInfo => Owner::VersionInfo,
        SystemFacility::ServiceListing | SystemFacility::ServiceControl => Owner::Services,
        SystemFacility::StartupEntries => Owner::StartupEntries,
        SystemFacility::ScheduledTasks => Owner::ScheduledTasks,
        SystemFacility::MachineInformation | SystemFacility::FirmwareDetails => Owner::MachineFacts,
        SystemFacility::CpuClocks => Owner::Cpu,
        SystemFacility::CommitCharge => Owner::SystemCounters,
        SystemFacility::PowerOptionsPanel => Owner::RunOpen,
    }
}

/// What an owner declares on this system, next to its implementation: the
/// system facilities it implements and the reasons it names for those it
/// lacks. Every owner exports both (empty when it has none) on every system,
/// and every owner is listed here, so an owner that leaves either out, or
/// one forgotten here, does not compile (ADR-0001).
fn declaration(owner: Owner) -> (&'static [SystemFacility], &'static [(SystemFacility, &'static str)]) {
    macro_rules! of {
        ($($path:ident)::+) => {
            ($($path)::+::FACILITIES, $($path)::+::REASONS)
        };
    }
    match owner {
        #[cfg(windows)]
        Owner::CpuPower => of!(crate::sensors::energy),
        #[cfg(not(windows))]
        Owner::CpuPower => of!(crate::sensors::rapl),
        Owner::DiskCounters => of!(crate::sensors::disk),
        Owner::GraphicsAdapters => of!(crate::sensors::dxcore),
        Owner::VendorLibraries => of!(crate::sensors::nvml),
        Owner::Platform => of!(crate::platform),
        Owner::Notifications => of!(crate::platform::toast),
        Owner::DiskSpaceTrash => of!(crate::addons::disk_space::actions),
        Owner::Drivers => of!(crate::addons::drivers),
        Owner::InstalledApps => of!(crate::addons::installed_apps::apps),
        Owner::PackageManager => of!(crate::addons::package_manager::words),
        Owner::ProcessActions => of!(crate::process_actions),
        Owner::WaitChain => of!(crate::wait_chain),
        Owner::FileActivity => of!(crate::file_activity),
        Owner::GpuCounters => of!(crate::sensors::gpu_counters),
        Owner::ProcessFacts => of!(crate::proc_info),
        Owner::Signatures => of!(crate::signature),
        Owner::VersionInfo => of!(crate::version_info),
        Owner::Services => of!(crate::services),
        Owner::StartupEntries => of!(crate::startup_entries),
        Owner::ScheduledTasks => of!(crate::scheduled_tasks),
        Owner::MachineFacts => of!(crate::sensors::machine),
        Owner::Cpu => of!(crate::sensors::cpu),
        Owner::SystemCounters => of!(crate::sensors::system_counters),
        Owner::RunOpen => of!(crate::run_open),
    }
}

/// The system facilities an owner declares it implements on this system.
fn declared(owner: Owner) -> &'static [SystemFacility] {
    declaration(owner).0
}

/// The reasons an owner names for its system facilities on this system.
fn reasons(owner: Owner) -> &'static [(SystemFacility, &'static str)] {
    declaration(owner).1
}

/// The composite rules: the other system facilities a facility needs besides
/// its owner's own part, defined once here for every system.
fn needs(facility: SystemFacility) -> &'static [SystemFacility] {
    match facility {
        // Disk Space moves to the trash by starting the system's own tool.
        SystemFacility::MoveToTrash => &[SystemFacility::ProgramLaunch],
        // A service is started or stopped from the list the system gives.
        SystemFacility::ServiceControl => &[SystemFacility::ServiceListing],
        _ => &[],
    }
}

/// Whether a declaration lists the facility, usable in a `const`: an owner
/// derives what it offers from what it declares, so the two cannot differ.
pub const fn declares(declaration: &[SystemFacility], facility: SystemFacility) -> bool {
    let mut i = 0;
    while i < declaration.len() {
        if declaration[i] as u32 == facility as u32 {
            return true;
        }
        i += 1;
    }
    false
}

/// Whether this system has the facility at all: its owner declares it, and
/// this system has every facility it needs.
fn system_has(facility: SystemFacility) -> bool {
    declared(owner(facility)).contains(&facility) && needs(facility).iter().all(|n| system_has(*n))
}

/// The availability of a system as a value: the system facilities it has.
/// The app builds this system's once at start-up and passes it on;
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

impl Availability {
    /// What this system has: what each facility's owner declares here.
    pub fn this_system() -> Self {
        Self::from_present(SystemFacility::ALL.iter().copied().filter(|f| system_has(*f)))
    }

    /// Every system facility, as on a system that has them all.
    #[cfg_attr(not(test), allow(dead_code))] // only tests build it
    pub fn everything() -> Self {
        Self::everything_without(&[])
    }

    /// Not one system facility: what an add-on that was never started may
    /// offer, so it fails closed.
    pub fn nothing() -> Self {
        Self::from_present(std::iter::empty())
    }

    /// Every system facility except the named ones (and, through the
    /// composite rules, the facilities that need them).
    #[cfg_attr(not(test), allow(dead_code))] // only tests build it
    pub fn everything_without(missing: &[SystemFacility]) -> Self {
        Self::from_present(SystemFacility::ALL.iter().copied().filter(|f| !missing.contains(f)))
    }

    fn from_present(present: impl Iterator<Item = SystemFacility>) -> Self {
        Self { present: present.fold(0, |set, f| set | bit(f)) }
    }

    /// Is the facility available: present, with every facility it needs.
    pub fn is_available(&self, facility: SystemFacility) -> bool {
        self.present & bit(facility) != 0 && needs(facility).iter().all(|n| self.is_available(*n))
    }

    /// What a page shows in place of the facility: `None` when it is
    /// available, else the [`unavailable_error`] text, worded for what is
    /// missing: a facility it needs that this value lacks, else its own.
    pub fn unavailable_text(&self, facility: SystemFacility) -> Option<String> {
        if self.is_available(facility) {
            return None;
        }
        Some(match needs(facility).iter().find(|n| !self.is_available(**n)) {
            Some(missing) => self.unavailable_text(*missing).unwrap_or_else(|| wording(*missing)),
            None => wording(facility),
        })
    }

    /// The system facilities this value lacks, in declaration order (part
    /// of the spec, story 10, though no page shows it yet).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn unavailable_facilities(&self) -> Vec<SystemFacility> {
        SystemFacility::ALL.iter().copied().filter(|f| !self.is_available(*f)).collect()
    }
}

/// What the user reads when the facility is not here, with the reason the app
/// knows for it. The one wording of "not available on this system"; the text
/// a stub off Windows returns, whatever the system the code runs on. A
/// facility that this system has but whose needs it lacks is worded for the
/// one missing (Move to trash without program launch never blames gio).
pub fn unavailable_error(facility: SystemFacility) -> String {
    match needs(facility).iter().find(|n| !system_has(**n)) {
        Some(missing) => unavailable_error(*missing),
        None => wording(facility),
    }
}

/// The facility's own "not available" sentence, with its owner's reason.
fn wording(facility: SystemFacility) -> String {
    match reason(facility) {
        Some(reason) => crate::i18n::tf("availability.unavailable", &[("reason", &crate::i18n::t(reason))]),
        None => not_read_on_this_system(),
    }
}

/// What a reader that is a stand-in on this system says when no system
/// facility names what it lacks: the plain "not available on this system"
/// sentence, worded only here. A reader that works words its own failure.
pub fn not_read_on_this_system() -> String {
    crate::i18n::t("availability.notRead").to_string()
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
    fn the_not_available_sentence_and_its_reason_follow_the_language() {
        crate::i18n::apply_choice("it");
        assert_eq!(unavailable_error(SystemFacility::Homebrew), "Non disponibile su questo sistema: richiede Homebrew.");
        crate::i18n::apply_choice("en");
    }

    #[test]
    fn the_package_manager_words_why_homebrew_is_missing_on_every_system() {
        assert_eq!(owner(SystemFacility::Homebrew), Owner::PackageManager);
        assert!(reasons(Owner::PackageManager).iter().any(|(f, r)| *f == SystemFacility::Homebrew && crate::i18n::t(r) == "needs Homebrew"));
    }

    #[test]
    fn only_a_passed_value_answers_and_no_test_branch_or_old_name_remains() {
        // A Windows checkout has CRLF line ends: read the source with LF ones.
        let src = include_str!("availability.rs").replace("\r\n", "\n");
        let shipped = &src[..src.find(concat!("#[cfg(test)]\n", "mod tests")).expect("the tests module")];
        for word in [
            concat!("pub fn ", "is_available(facility"),
            concat!("pub fn ", "unavailable_text(facility"),
            concat!("pub fn ", "unavailable_facilities()"),
            concat!("fn ", "current()"),
            concat!("thread", "_local!"),
            concat!("unavailable_", "in_test"),
            concat!("cfg(", "test)"),
            concat!("as ", "Feature;"),
        ] {
            assert!(!shipped.contains(word), "the availability module still has {word:?}");
        }
    }

    #[test]
    fn winget_is_a_package_source_need_and_no_facility_names_powershell() {
        assert_eq!(owner(SystemFacility::Winget), Owner::PackageManager, "winget is what the package source needs");
        assert!(!declared(Owner::Platform).contains(&SystemFacility::Winget), "the platform declares no tool");
        assert!(!reasons(Owner::Platform).iter().any(|(f, _)| *f == SystemFacility::Winget));
        for facility in SystemFacility::ALL {
            assert!(!format!("{facility:?}").contains("PowerShell"), "{facility:?} names a tool");
        }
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
        assert_eq!(unavailable_error(SystemFacility::MoveToTrash), "Not available on this system: needs gio.", "program launch is there: gio is what can be missing");
        assert!(system_has(SystemFacility::ProgramLaunch) && system_has(SystemFacility::MoveToTrash), "programs run, so the trash is offered");
        assert!(system_has(SystemFacility::Notifications), "posted to the desktop's notification service");
        assert!(!system_has(SystemFacility::Elevation), "elevation still answers not available");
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
        let value = Availability::everything_without(&[SystemFacility::DriverStore, SystemFacility::Homebrew]);
        assert!(!value.is_available(SystemFacility::DriverStore));
        assert!(!value.is_available(SystemFacility::Homebrew));
        assert_eq!(value.unavailable_text(SystemFacility::DriverStore).as_deref(), Some("Not available on this system."));
        assert_eq!(value.unavailable_text(SystemFacility::Homebrew).as_deref(), Some("Not available on this system: needs Homebrew."));
        assert!(value.is_available(SystemFacility::Winget), "the others stay available");
        assert_eq!(value.unavailable_facilities(), vec![SystemFacility::Homebrew, SystemFacility::DriverStore]);
    }

    #[test]
    fn a_facility_missing_what_it_needs_gives_the_reason_of_what_is_missing() {
        let value = Availability::everything_without(&[SystemFacility::ProgramLaunch]);
        assert_eq!(value.unavailable_text(SystemFacility::MoveToTrash), value.unavailable_text(SystemFacility::ProgramLaunch));
        if !system_has(SystemFacility::ProgramLaunch) {
            assert_eq!(unavailable_error(SystemFacility::MoveToTrash), unavailable_error(SystemFacility::ProgramLaunch), "never blames what is there");
        }
    }

    #[test]
    fn nothing_has_no_system_facility() {
        assert_eq!(Availability::nothing().unavailable_facilities(), SystemFacility::ALL.to_vec());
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
}
