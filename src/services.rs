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
