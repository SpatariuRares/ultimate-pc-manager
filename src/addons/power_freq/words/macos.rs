//! Power & Freq's words on macOS.

use crate::addons::Requirements;

/// No administrator, no internet, `pmset` for Low Power Mode; the figures
/// that need root stay hidden.
pub fn requirements() -> Requirements {
    Requirements {
        admin: false,
        network: false,
        programs: &["pmset"],
        note: Some("Clocks, temperatures, fans and CPU and GPU power need root on macOS: they are not shown."),
        ..Requirements::default()
    }
}

/// The link that opens the power settings.
pub const POWER_OPTIONS_LABEL: &str = "Open power settings";

/// The warning shown before the user agrees to the Manual SMART Probe.
pub const SMART_PROBE_WARNING: &str = "This manually sends read-only storage queries to the disks' drivers and firmware. \
Some defective storage stacks have frozen the Mac during these queries.";

/// The Manual SMART Probe needs this app elevated: a copy restarts as
/// administrator.
pub const SMART_PROBE_IN_PLACE: bool = false;
