//! macOS: wgpu runs on Metal.

/// The backend the GPU test uses.
pub const BACKENDS: wgpu::Backends = wgpu::Backends::METAL;

/// The GPU test's error when no card can be tested (a catalog key).
pub const NO_GPU: &str = "benchmarks.errors.gpu.noGpu.macos";

/// The GPU view's hardware line when no card is listed (a catalog key).
pub const NO_CARD: &str = "benchmarks.errors.gpu.noCard.macos";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_missing_gpu_messages_name_this_systems_graphics_api() {
        assert!(crate::i18n::t(NO_GPU).contains("Metal") && crate::i18n::t(NO_CARD).contains("Metal"));
    }
}
