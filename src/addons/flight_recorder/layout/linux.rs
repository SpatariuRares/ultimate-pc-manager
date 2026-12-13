//! Linux: the page's texts name no system component (GPU engines and NPUs
//! are the ones the system reports) and the desktop's Save dialog.

use super::SystemWords;

/// The page's texts on Linux (catalog keys).
pub const WORDS: SystemWords = SystemWords {
    explanation: "flightRecorder.system.explanation.linux",
    npu_note: "flightRecorder.system.npuNote.linux",
    no_npu_note: "flightRecorder.system.noNpuNote.linux",
    save_hint: "flightRecorder.system.saveHint.linux",
    gpu_engines_by: "flightRecorder.system.gpuEnginesBy.linux",
};
