//! Linux notifications: not available yet.

use crate::availability::{unavailable_error, SystemFacility};

/// The system facilities the notifications implement on Linux: none yet.
pub const FACILITIES: &[SystemFacility] = &[];

pub fn show(_: &str, _: &str) -> Result<(), String> {
    Err(unavailable_error(SystemFacility::Notifications))
}

pub fn shutdown() {}
