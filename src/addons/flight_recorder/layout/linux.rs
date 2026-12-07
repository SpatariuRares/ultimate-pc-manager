//! Linux: the page's texts name no system component (GPU engines and NPUs
//! are the ones the system reports) and the desktop's Save dialog.

use super::SystemWords;

/// The page's texts on Linux.
pub const WORDS: SystemWords = SystemWords {
    explanation: "Record captures every series on this page while you work elsewhere in the app. CPU cores are shown individually; GPU, Neural Engine, and Media Engine grids show the hardware engines the system reports.",
    npu_note: "One cell per NPU the system reports. Dashed: engine clock. Dotted: NPU temperature, where reported.",
    no_npu_note: "No NPU reported by the system: the panel stays empty, not at 0%.",
    save_hint: "Stop opens the Save dialog on a dated name. Cancel it and the trace waits here as unsaved.",
    gpu_engines_by: "the system",
};
