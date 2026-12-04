//! Linux: the polkit authentication prompt was dismissed.

/// The error an elevated launch returns when the authentication prompt was
/// dismissed (callers compare with it to tell "nothing was changed" from a failure).
pub const ELEVATION_CANCELLED: &str = "Cancelled: Linux did not get administrator permission.";
