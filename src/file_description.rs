//! The description a program file carries (the name its publisher gives it).
//!
//! The `windows`, `linux` and `macos` submodules read it (Linux has no
//! version resource: no description; macOS names the program's bundle).

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as system;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as system;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as system;

pub use system::file_description;
