//! What Power & Freq says that depends on the system: what it needs (shown
//! in Settings › Add-ons) and the label of the link that opens the system's
//! power settings. Each system states its own in `words/{windows,linux,macos}.rs`;
//! the running system's is compiled in (ADR-0001), so a system without its
//! words does not build.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::{requirements, POWER_OPTIONS_LABEL};
#[cfg(target_os = "macos")]
pub use macos::{requirements, POWER_OPTIONS_LABEL};
#[cfg(windows)]
pub use windows::{requirements, POWER_OPTIONS_LABEL};
