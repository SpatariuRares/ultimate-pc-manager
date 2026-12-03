//! Windows: the UAC prompt was dismissed.

/// The error an elevated launch returns when the UAC prompt was dismissed
/// (callers compare with it to tell "nothing was changed" from a failure).
pub const ELEVATION_CANCELLED: &str = "Cancelled: Windows did not get administrator permission.";
