//! The Windows services: which run, with their host process, their
//! description, and Start, Stop and Restart.
//!
//! The module holds the shared row types; the `windows`, `linux` and `macos`
//! submodules read and control the services (Linux and macOS through their
//! service managers, see [`sources`]).

// The service managers a Linux or macOS system can run (tested on every system).
#[cfg(any(target_os = "linux", target_os = "macos", test))]
pub(crate) mod sources;
#[cfg(any(target_os = "macos", test))]
pub(crate) mod launchd;
#[cfg(any(target_os = "linux", test))]
pub(crate) mod systemd;
#[cfg(any(target_os = "linux", test))]
mod openrc;
#[cfg(any(target_os = "linux", test))]
mod runit;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as system;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as system;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as system;

/// The system facilities the services implement, declared by each system's code.
pub use system::FACILITIES;
/// The reasons it names for a missing system facility: none, on any system.
pub const REASONS: &[(crate::availability::SystemFacility, &str)] = &[];

/// The Services page's row (the page owns it; this adapter fills it).
pub use crate::system_lists::ServiceRow;

/// A row's status, start type or scope (the readers fill them in English,
/// the words the page and tests reason about) in the active language. A
/// word no key knows (a service manager's own state) is shown as it is.
pub fn shown_value(value: &str) -> &str {
    use crate::i18n::t as tr;
    match value {
        "Running" => tr("services.value.running"),
        "Stopped" => tr("services.value.stopped"),
        "Failed" => tr("services.value.failed"),
        "Starting" => tr("services.value.starting"),
        "Stopping" => tr("services.value.stopping"),
        "Paused" => tr("services.value.paused"),
        "Pausing" => tr("services.value.pausing"),
        "Resuming" => tr("services.value.resuming"),
        "Activating" => tr("services.value.activating"),
        "Deactivating" => tr("services.value.deactivating"),
        "Reloading" => tr("services.value.reloading"),
        "Exited" => tr("services.value.exited"),
        "Unknown" => tr("services.value.unknown"),
        "Automatic" => tr("services.value.automatic"),
        "Manual" => tr("services.value.manual"),
        "Enabled" => tr("services.value.enabled"),
        "Disabled" => tr("services.value.disabled"),
        "Static" => tr("services.value.static"),
        "Masked" => tr("services.value.masked"),
        "Generated" => tr("services.value.generated"),
        "Indirect" => tr("services.value.indirect"),
        "Boot" => tr("services.value.boot"),
        "System" => tr("services.value.system"),
        "User" => tr("services.value.user"),
        "At boot" => tr("services.value.atBoot"),
        "At login" => tr("services.value.atLogin"),
        "Disabled at boot" => tr("services.value.disabledAtBoot"),
        "Disabled at login" => tr("services.value.disabledAtLogin"),
        "On demand" => tr("services.value.onDemand"),
        other => other,
    }
}

pub use system::{control_service, running_services, service_description, SOURCE_NOTE};
#[cfg(windows)]
pub use system::list_services;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use system::list_services_noticed;

/// The services, with a notice for each source that could not be read (only
/// the system's service managers have several sources).
#[cfg(windows)]
pub fn list_services_noticed() -> Result<(Vec<ServiceRow>, Vec<String>), String> {
    list_services().map(|rows| (rows, Vec::new()))
}
/// Read by Windows-only code (the sensors and the connections add-on).
#[cfg(windows)]
pub use system::{running_service_pids, service_running};

/// A running Win32 service and the process that hosts it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunningService {
    pub pid: u32,
    pub name: String,
    pub display: String,
    /// It shares its process with other services (else it has its own).
    pub shared: bool,
}
