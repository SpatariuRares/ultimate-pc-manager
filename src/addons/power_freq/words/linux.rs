//! Power & Freq's words on Linux.

use crate::addons::Requirements;

/// No administrator rights (the app asks for none on Linux), no internet,
/// and the only maker's library Linux loads: NVIDIA's (`libnvidia-ml.so.1`),
/// when the driver installed it, and `gdbus` for the power profile
/// service (read and switched through the process runner). AMD's Ryzen SDK, ADLX, IGCL and Intel DTT
/// have providers only on Windows (`sensors::provider::standard`). The
/// disks' health is read with smartctl, run through pkexec when the user
/// asks (Manual SMART Probe).
pub fn requirements() -> Requirements {
    Requirements {
        admin: false,
        network: false,
        programs: &["NVIDIA's management library (NVML) if installed", "gdbus, to read and switch the power profile", "smartctl (smartmontools) for the disks' health, if installed"],
        note: None,
        ..Requirements::default()
    }
}

/// The link that opens the power settings.
pub const POWER_OPTIONS_LABEL: &str = "Open power settings";

/// The warning shown before the user agrees to the Manual SMART Probe.
pub const SMART_PROBE_WARNING: &str = "This reads each disk's health once with smartctl (from smartmontools), run as administrator: \
the system asks for your password for each disk. It sends read-only queries to the disks' firmware.";

/// The Manual SMART Probe runs in place: the disk reader asks for the
/// password through pkexec, so this app is not restarted elevated.
pub const SMART_PROBE_IN_PLACE: bool = true;
