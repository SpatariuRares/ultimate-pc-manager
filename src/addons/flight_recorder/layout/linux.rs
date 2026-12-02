//! Linux: the app reads no GPU engines or NPUs and opens no Save dialog
//! here yet (the platform's file dialog is a stand-in that always
//! cancels), so the page's texts stay system-neutral and say what happens.

use super::SystemWords;

/// The page's texts on Linux.
pub const WORDS: SystemWords = SystemWords {
    explanation: "Record captures every series on this page while you work elsewhere in the app. CPU cores are shown individually; GPU, Neural Engine, and Media Engine grids show the hardware engines the system reports.",
    npu_note: "One cell per NPU the system reports. Dashed: engine clock. Dotted: NPU temperature, where reported.",
    no_npu_note: "No NPU reported by the system: the panel stays empty, not at 0%.",
    save_hint: "Stop keeps the trace here as unsaved: no Save dialog opens on this system yet.",
    gpu_engines_by: "the system",
};
