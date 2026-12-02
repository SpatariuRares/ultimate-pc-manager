//! macOS adds the facts read from sysctl, the hardware profile and the
//! security status tools (see [`crate::mac_facts`]).

/// System Info's name for the swap space: macOS's swap.
pub const SWAP_LABEL: &str = "Swap";

pub fn fields() -> Vec<(&'static str, String)> {
    crate::mac_facts::system_fields()
}
