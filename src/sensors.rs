//! The shared sensor service (platform): sensor providers, the telemetry
//! frame they fill, and Min/Max statistics. Not tied to a page: Power & Freq
//! and, later, Flight Recorder (Thermals) read it through
//! [`crate::platform::AddonContext::sensors`].

/// The telemetry frame (pure): devices, groups, readings and their merge.
pub mod model;
/// Min/Max and the last minute of every metric.
pub mod stats;
/// The provider trait and the list of the real app's providers.
pub mod provider;
/// The sensor service: one worker thread per provider while someone looks.
pub mod service;
/// The CPU provider (Windows counters).
pub mod cpu;
/// Package, core and system power (Windows Energy Meter).
#[cfg(windows)]
pub mod energy;
/// Off Windows no Energy Meter is built, so nothing reads CPU power through it.
#[cfg(not(windows))]
pub mod energy {
    /// The system facilities the Energy Meter implements here: none.
    pub const FACILITIES: &[crate::availability::SystemFacility] = &[];
    /// The reasons it names for a missing system facility: none.
    pub const REASONS: &[(crate::availability::SystemFacility, &str)] = &[];
    /// The provider list does not build it here.
    pub fn factory() -> Option<super::provider::Factory> {
        None
    }
}
/// AMD's add-on as the app names it: source, link and reasons (every system).
pub mod amd_addon;
/// AMD Ryzen Master Monitoring SDK: Ryzen power, temperature, voltages, FCLK.
#[cfg(windows)]
pub mod ryzen;
/// The power plan provider (Windows power plan).
pub mod power_plan;
/// The disk provider (physical disk counters).
pub mod disk;
/// The GPU engine and adapter memory counters (the per-adapter figures of the core pages).
pub mod gpu_counters;
/// Kernel time, pages read, compression, page file and the performance info.
pub mod system_counters;
/// Linux and macOS: the kernel's per-processor time tallies (`/proc/stat`
/// on Linux; the Mach tick counts on macOS are converted into the same shape).
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub mod proc_stat;
/// Linux and macOS: a disk's I/O tally and the rates between two tallies
/// (compiled and tested on every system).
#[cfg_attr(windows, allow(dead_code))]
pub mod disk_tally;
/// Power source, battery, thermal state and ACPI thermal zones.
pub mod power;
/// The kernel's hardware-monitoring chips (temperatures, fans, voltages;
/// read on Linux, compiled and tested everywhere).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod hwmon;
/// AMD and Intel cards' clocks, power and temperature from their kernel
/// drivers (read on Linux, compiled and tested everywhere).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod drm_gpu;
/// The CPU package power from the kernel's powercap energy counters (RAPL;
/// read on Linux, compiled and tested everywhere).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod rapl;
/// Video cards (pure): readings, heading line, card matching.
pub mod gpu;
/// NVIDIA cards (NVML, `nvml.dll` loaded only while the service runs).
pub mod nvml;
/// The list of video cards (DXCore).
#[cfg(windows)]
pub mod dxcore;
/// Off Windows DXCore is not built, so no graphics adapters' interface is read.
#[cfg(not(windows))]
pub mod dxcore {
    /// The system facilities DXCore implements here: none.
    pub const FACILITIES: &[crate::availability::SystemFacility] = &[];
    /// The reasons it names for a missing system facility: none.
    pub const REASONS: &[(crate::availability::SystemFacility, &str)] = &[];
    /// The provider list does not build it here.
    pub fn factory() -> Option<super::provider::Factory> {
        None
    }
}
/// A video-card provider over a vendor library (ADLX, IGCL).
#[cfg(windows)]
pub mod vendor_gpu;
/// AMD cards (ADLX, `amdadlx64.dll` loaded only while the service runs).
#[cfg(windows)]
pub mod adlx;
/// Intel cards (IGCL, `ControlLib.dll` loaded only while the service runs).
#[cfg(windows)]
pub mod igcl;
/// NPUs (pure): readings, "No NPU in this PC".
pub mod npu;
#[cfg(windows)]
/// A PDH counter query (Windows performance counters).
mod pdh;
#[cfg(test)]
/// A fake provider whose figures a test sets.
pub mod fake;
/// Firmware tables (SMBIOS): bus clock, motherboard, memory (#60).
pub mod smbios;
/// The firmware provider: Bus Clock, Motherboard and Memory (#60).
pub mod board;
/// The machine's fixed facts (processor, memory, disks, video cards).
pub mod machine;
/// Intel Dynamic Tuning: its row, grey until reading DTT is supported.
#[cfg(windows)]
pub mod intel_dtt;

pub use model::Frame;
pub use service::{Interest, SensorService};
pub use stats::Stats;
