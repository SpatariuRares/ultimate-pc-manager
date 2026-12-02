//! Power & Freq's words on Linux.

use crate::addons::Requirements;

/// No administrator rights (the app asks for none on Linux), no internet,
/// and the only maker's library Linux loads: NVIDIA's (`libnvidia-ml.so.1`),
/// when the driver installed it. The other vendor providers are registered
/// on Linux too (`Feature::VendorLibraries`, `sensors::provider::standard`)
/// but load nothing there: AMD's Ryzen SDK, ADLX and IGCL are Windows
/// libraries (`sensors/{ryzen,adlx,igcl}/linux.rs`) and Intel DTT is not read
/// yet (`sensors/intel_dtt/linux.rs`), so none of them is a requirement.
pub fn requirements() -> Requirements {
    Requirements { admin: false, network: false, programs: &["NVIDIA's management library (NVML) if installed"], note: None, ..Requirements::default() }
}

/// The link that opens the power settings.
pub const POWER_OPTIONS_LABEL: &str = "Open power settings";
