//! Linux: the graphics adapters' interface is not read yet, so there are no
//! cards or NPUs to list, and the words stay neutral.

use std::time::Instant;

use crate::availability::{unavailable_error, Feature};
use crate::sensors::gpu::Adapter;
use crate::sensors::model::Reading;
use crate::sensors::npu;

/// The provider's name in "Sources on this PC" / "Read from".
pub const SOURCE: &str = "Graphics adapters";
/// What the provider does not report about an NPU (power, hence interval
/// energy).
pub const NOT_REPORTED: &str = "not reported";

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
    Err(unavailable_error(Feature::GraphicsAdapters))
}
