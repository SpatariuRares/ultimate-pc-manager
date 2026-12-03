//! macOS: the administrator authorisation prompt was dismissed.

/// The error an elevated launch returns when the administrator prompt was
/// dismissed (callers compare with it to tell "nothing was changed" from a failure).
pub const ELEVATION_CANCELLED: &str = "Cancelled: macOS did not get administrator permission.";
