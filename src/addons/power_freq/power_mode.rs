//! Switching the power profile from Power & Freq's page and from its
//! Summary tile. Each system declares its own: Linux switches the power
//! profile service's profile (`power_mode/linux.rs`); the other systems
//! have no switch, so nothing is drawn there (ADR 0001: hidden, never
//! greyed).

#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(target_os = "linux"))]
mod none;

#[cfg(target_os = "linux")]
pub use linux::{control, Switcher, PROFILE};
#[cfg(not(target_os = "linux"))]
pub use none::{control, Switcher, PROFILE};
