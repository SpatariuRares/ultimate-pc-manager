//! The facts System Info shows beyond what every system reports (the
//! snapshot and the OS name): each system's own, read by its submodule.
//! The page asks [`fields`] and merges the answer into its own fields.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as system;

#[cfg(any(target_os = "macos", test))]
pub(crate) mod macos;
#[cfg(target_os = "macos")]
use macos as system;

// Compiled on every system: its facts parsers' tests run everywhere, and the
// PCI device reader serves the graphics sensors, which build on every system.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) mod linux;
#[cfg(target_os = "linux")]
use linux as system;

/// The running system's own facts as System Info fields, in page order
/// (a fact the system does not expose is left out).
pub fn fields() -> Vec<(&'static str, String)> {
    system::fields()
}

/// System Info's name for the swap space, as the running system names it.
pub use system::SWAP_LABEL;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_swap_space_is_named_as_the_running_system_names_it() {
        #[cfg(target_os = "macos")]
        assert_eq!(SWAP_LABEL, "Swap");
        #[cfg(windows)]
        assert_eq!(SWAP_LABEL, "Page file");
        #[cfg(target_os = "linux")]
        assert_eq!(SWAP_LABEL, "Swap");
    }
}
