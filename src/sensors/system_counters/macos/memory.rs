//! macOS memory counters, from the Mach VM statistics (`host_statistics64`).

/// The page counts of one `host_statistics64(HOST_VM_INFO64)` read, with the page size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VmPages {
    pub page_size: u64,
    pub free: u64,
    pub inactive: u64,
    pub speculative: u64,
    pub purgeable: u64,
    pub wired: u64,
    /// File-backed pages (`external_page_count`).
    pub file_backed: u64,
    /// The pages the compressor occupies (`compressor_page_count`).
    pub compressor: u64,
}

/// The memory figures the pages give, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Memory {
    pub available: u64,
    pub cached: u64,
    pub compressed: u64,
    pub wired: u64,
}

/// The memory figures of `vm`. Available memory is what the system can
/// hand out without swapping: the free, inactive, speculative (read ahead,
/// not used yet; not part of `free_count`) and purgeable pages. Subtracting
/// the compressor's pages, as sysinfo does, gives 0 B on a Mac that
/// compresses much.
pub fn memory_of(vm: &VmPages) -> Memory {
    let bytes = |pages: u64| pages.saturating_mul(vm.page_size);
    Memory {
        available: bytes(vm.free + vm.inactive + vm.speculative + vm.purgeable),
        cached: bytes(vm.file_backed),
        compressed: bytes(vm.compressor),
        wired: bytes(vm.wired),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A read of a 16 GB Apple Silicon Mac under memory pressure (`vm_stat`).
    fn captured() -> VmPages {
        VmPages { page_size: 16_384, free: 3_551, inactive: 175_229, speculative: 15_386, purgeable: 4, wired: 195_641, file_backed: 138_393, compressor: 427_249 }
    }

    #[test]
    fn available_memory_is_the_free_inactive_speculative_and_purgeable_pages() {
        // The compressor holds more pages than are free or inactive: the
        // figure a subtraction of them would give is 0 B.
        assert_eq!(memory_of(&captured()).available, 3_181_281_280);
    }

    #[test]
    fn cached_compressed_and_wired_memory_come_from_their_pages() {
        let m = memory_of(&captured());
        assert_eq!((m.cached, m.compressed, m.wired), (2_267_430_912, 7_000_047_616, 3_205_382_144));
    }
}
