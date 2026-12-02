//! Windows: the page's texts name the system and DXCore, which reports the NPUs.

use super::SystemWords;

/// The page's texts on Windows.
pub const WORDS: SystemWords = SystemWords {
    explanation: "Record captures every series on this page while you work elsewhere in the app. CPU cores are shown individually; GPU, Neural Engine, and Media Engine grids show the hardware engines Windows reports.",
    npu_note: "One cell per NPU DXCore reports. Dashed: engine clock. Dotted: NPU temperature, where reported.",
    no_npu_note: "No NPU adapter reported by DXCore: the panel stays empty, not at 0%.",
    save_hint: "Stop opens Windows' Save dialog on a dated name. Cancel it and the trace waits here as unsaved.",
    gpu_engines_by: "Windows",
};
