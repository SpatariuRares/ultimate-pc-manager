//! Windows: the UAC prompt was dismissed.

/// The catalog key of the error an elevated launch returns when the UAC
/// prompt was dismissed.
pub const ELEVATION_CANCELLED_KEY: &str = "elevation.cancelled.windows";
