//! macOS: the page's texts name the system and its Save panel.

use super::SystemWords;

/// The page's texts on macOS.
pub const WORDS: SystemWords = SystemWords {
    explanation: "Record captures every series on this page while you work elsewhere in the app. CPU cores are shown individually; GPU, Neural Engine, and Media Engine grids show the hardware engines macOS reports.",
    npu_note: "One cell per NPU the system reports. Dashed: engine clock. Dotted: NPU temperature, where reported.",
    no_npu_note: "macOS reports no Neural Engine load without root: the panel stays empty, not at 0%.",
    save_hint: "Stop opens the Save panel on a dated name. Cancel it and the trace waits here as unsaved.",
    gpu_engines_by: "macOS",
};
