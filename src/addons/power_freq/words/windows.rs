//! Power & Freq's words on Windows (catalog keys, translated where drawn).

use crate::addons::Requirements;

/// Administrator only for some sensors (S.M.A.R.T., AMD's SDK), no
/// internet, the hardware makers' libraries when they are installed.
pub fn requirements() -> Requirements {
    Requirements { admin: true, network: false, programs: &["powerFreq.words.programs.makers.windows"], note: None, ..Requirements::default() }
}

/// The link that opens the power options.
pub const POWER_OPTIONS_LABEL: &str = "powerFreq.words.powerOptions.windows";

/// The warning shown before the user agrees to the Manual SMART Probe.
pub const SMART_PROBE_WARNING: &str = "powerFreq.words.smartProbeWarning.windows";

/// The Manual SMART Probe needs this app elevated: a copy restarts as
/// administrator.
pub const SMART_PROBE_IN_PLACE: bool = false;
