//! Windows: the page's texts name the system and DXCore, which reports the NPUs.

use super::SystemWords;

/// The page's texts on Windows (catalog keys).
pub const WORDS: SystemWords = SystemWords {
    explanation: "flightRecorder.system.explanation.windows",
    npu_note: "flightRecorder.system.npuNote.windows",
    no_npu_note: "flightRecorder.system.noNpuNote.windows",
    save_hint: "flightRecorder.system.saveHint.windows",
    gpu_engines_by: "flightRecorder.system.gpuEnginesBy.windows",
};
