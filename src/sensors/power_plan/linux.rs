//! Linux: the power plan is not read yet.

use crate::availability::{unavailable_error, Feature};
use crate::sensors::power_plan::PlanSample;

/// The provider's name in "Sources on this PC" / "Read from": the power
/// plan is not read yet, so the name stays neutral.
pub const SOURCE: &str = "Power plan";
/// What decides the clocks: the kernel's CPU frequency scaling, whose
/// cpufreq files the CPU provider reads.
pub const FREQUENCY_DRIVER: &str = "Linux CPU frequency scaling (cpufreq)";

/// Whether the power plan can be read: not available yet.
pub fn availability() -> Result<(), String> {
    Err(unavailable_error(Feature::HardwareSensors))
}

/// A sample of the processor with no plan.
pub fn sample(cpu: &str) -> PlanSample {
    PlanSample { cpu: cpu.into(), ..Default::default() }
}

/// The active plan's name: none.
pub fn plan_name() -> Option<String> {
    None
}

/// The Windows power mode's overlay scheme: none.
pub fn overlay() -> Option<u128> {
    None
}
