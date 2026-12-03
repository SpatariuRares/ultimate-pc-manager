//! Linux: the power plan is not read yet.

use crate::availability::not_read_on_this_system;
use crate::sensors::power_plan::PlanSample;

/// The provider's name in "Sources on this PC" / "Read from": the power
/// plan is not read yet, so the name stays neutral.
pub const SOURCE: &str = "Power plan";
/// The power plan is not read yet, so its provider is not offered.
pub const READ_HERE: bool = false;
/// What decides the clocks: the kernel's CPU frequency scaling, whose
/// cpufreq files the CPU provider reads.
pub const FREQUENCY_DRIVER: &str = "Linux CPU frequency scaling (cpufreq)";

/// Whether the power plan can be read: not available yet.
pub fn availability() -> Result<(), String> {
    Err(not_read_on_this_system())
}

/// A sample of the processor with no plan.
pub fn sample(cpu: &str) -> PlanSample {
    PlanSample { cpu: cpu.into(), ..Default::default() }
}
