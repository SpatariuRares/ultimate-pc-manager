//! macOS: DXCore is a Windows interface, so there are no cards or NPUs to list.

use std::time::Instant;

use crate::sensors::gpu::Adapter;
use crate::sensors::model::Reading;
use crate::sensors::npu;

/// The provider's name in "Sources on this PC" / "Read from".
pub const SOURCE: &str = "DXCore";
/// What DXCore does not report about an NPU (power, hence interval energy).
pub const NOT_REPORTED: &str = "DXCore does not report it";

/// The NPUs: none, not available yet.
pub struct Npus;

impl Npus {
    pub fn open() -> Self {
        Npus
    }

    pub fn read(&mut self, at: Instant) -> Vec<Reading> {
        npu::readings(&[], SOURCE, NOT_REPORTED, at)
    }
}

/// The video cards of this PC: not available on this system.
pub fn adapters() -> Result<Vec<Adapter>, String> {
    Err("DXCore is a Windows interface".into())
}
