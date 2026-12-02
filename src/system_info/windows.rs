//! Windows adds nothing: the snapshot and the OS name already say it all.

/// System Info's name for the swap space: Windows' page file.
pub const SWAP_LABEL: &str = "Page file";

pub fn fields() -> Vec<(&'static str, String)> {
    Vec::new()
}
