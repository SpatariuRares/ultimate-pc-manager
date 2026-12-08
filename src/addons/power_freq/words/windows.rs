//! Power & Freq's words on Windows.

use crate::addons::Requirements;

/// Administrator only for some sensors (S.M.A.R.T., AMD's SDK), no
/// internet, the hardware makers' libraries when they are installed.
pub fn requirements() -> Requirements {
    Requirements { admin: true, network: false, programs: &["the hardware makers' libraries (NVML, ADLX, IGCL, AMD's SDK, Intel DTT) if installed"], note: None, ..Requirements::default() }
}

/// The link that opens the power options.
pub const POWER_OPTIONS_LABEL: &str = "Open Windows power options";

/// The warning shown before the user agrees to the Manual SMART Probe.
pub const SMART_PROBE_WARNING: &str = "This manually sends read-only storage queries to physical-drive drivers and firmware. \
Some defective storage stacks have frozen Windows during these queries.";

/// The Manual SMART Probe needs this app elevated: a copy restarts as
/// administrator.
pub const SMART_PROBE_IN_PLACE: bool = false;
