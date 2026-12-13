//! Linux: wgpu runs on Vulkan, with hardware cards only.

/// The backend the GPU test uses.
pub const BACKENDS: wgpu::Backends = wgpu::Backends::VULKAN;

/// The GPU test's error when no card can be tested (a catalog key).
pub const NO_GPU: &str = "benchmarks.errors.gpu.noGpu.linux";

/// The GPU view's hardware line when no card is listed (a catalog key).
pub const NO_CARD: &str = "benchmarks.errors.gpu.noCard.linux";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_missing_gpu_messages_name_this_systems_graphics_api() {
        assert!(crate::i18n::t(NO_GPU).contains("Vulkan driver") && crate::i18n::t(NO_CARD).contains("Vulkan driver"));
    }
}
