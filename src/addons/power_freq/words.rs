//! What Power & Freq says and does that depends on the system: what it needs (shown
//! in Settings › Add-ons) and the label of the link that opens the system's
//! power settings, and the Manual SMART Probe's warning and whether it
//! runs in place. Each system states its own in `words/{windows,linux,macos}.rs`;
//! the running system's is compiled in (ADR-0001), so a system without its
//! words does not build.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::{requirements, POWER_OPTIONS_LABEL, SMART_PROBE_IN_PLACE, SMART_PROBE_WARNING};
#[cfg(target_os = "macos")]
pub use macos::{requirements, POWER_OPTIONS_LABEL, SMART_PROBE_IN_PLACE, SMART_PROBE_WARNING};
#[cfg(windows)]
pub use windows::{requirements, POWER_OPTIONS_LABEL, SMART_PROBE_IN_PLACE, SMART_PROBE_WARNING};
