//! Linux adds the facts read from `/proc`, `/sys` and `/etc`.

/// System Info's name for the swap space, as it was.
pub const SWAP_LABEL: &str = "Page file";

pub fn fields() -> Vec<(&'static str, String)> {
    crate::linux_facts::system_fields()
}
