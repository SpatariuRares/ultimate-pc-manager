//! The facts System Info shows beyond what every system reports (the
//! snapshot and the OS name): each system's own, read by its submodule.
//! The page asks [`fields`] and merges the answer into its own fields.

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

/// The running system's own facts as System Info fields, in page order
/// (a fact the system does not expose is left out).
pub fn fields() -> Vec<(&'static str, String)> {
    system::fields()
}

/// System Info's name for the swap space on `system`: Windows' page file,
/// macOS's swap.
pub const fn swap_label(system: crate::system::System) -> &'static str {
    match system {
        crate::system::System::MacOs => "Swap",
        crate::system::System::Windows | crate::system::System::Linux => "Page file",
    }
}

/// [`swap_label`] on the running system.
pub const SWAP_LABEL: &str = swap_label(crate::system::System::current());

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::System;

    #[test]
    fn the_swap_space_is_named_as_each_system_names_it() {
        assert_eq!(swap_label(System::MacOs), "Swap");
        assert_eq!(swap_label(System::Windows), "Page file");
        assert_eq!(swap_label(System::Linux), "Page file", "as it was");
    }
}
