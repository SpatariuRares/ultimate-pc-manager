//! Power & Freq's words on Windows.

use crate::addons::Requirements;

/// Administrator only for some sensors (S.M.A.R.T., AMD's SDK), no
/// internet, the hardware makers' libraries when they are installed.
pub fn requirements() -> Requirements {
    Requirements { admin: true, network: false, programs: &["the hardware makers' libraries (NVML, ADLX, IGCL, AMD's SDK, Intel DTT) if installed"], note: None, ..Requirements::default() }
}

/// The link that opens the power options.
pub const POWER_OPTIONS_LABEL: &str = "Open Windows power options";
