//! macOS: NVML is not read yet.

use crate::availability::SystemFacility;
use crate::sensors::model::Reading;
use std::time::Instant;

/// The system facilities this reader implements on macOS: none, NVML is not
/// read yet and no other maker's library is.
pub const FACILITIES: &[SystemFacility] = &[];

/// The provider's NVML session: none, not available yet.
pub struct Reader;

impl Reader {
    pub fn open() -> Self {
        Reader
    }

    pub fn availability(&self) -> Result<(), String> {
        Err("no NVIDIA GPU".into())
    }

    pub fn read(&self, _at: Instant) -> Vec<Reading> {
        Vec::new()
    }
}
