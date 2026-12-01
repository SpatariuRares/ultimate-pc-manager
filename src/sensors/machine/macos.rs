//! macOS: the machine's fixed facts. The disks' are read (I/O Kit, see
//! `mac_disks`); the rest is not read yet and gives none.

use crate::perfdata::{DiskInfo, StaticInfo};

/// Everything this PC's fixed facts say: the disks so far.
pub fn static_info() -> StaticInfo {
    StaticInfo { disks: disk_info(), ..StaticInfo::default() }
}

/// The processor's rated clock in MHz: 0, not available yet.
pub fn base_mhz() -> u32 {
    0
}

/// The physical disks, with their model, type (NVMe, SSD, HDD or External) and size.
pub fn disk_info() -> Vec<DiskInfo> {
    crate::mac_disks::physical_disks().into_iter().map(|d| DiskInfo { number: d.number, model: d.model, bus: d.kind, capacity: d.capacity, ..DiskInfo::default() }).collect()
}

/// The raw SMBIOS table: none, not available yet.
pub fn smbios_table() -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn real_mac_the_facts_list_the_startup_disk_with_its_type_and_size() {
        let disks = super::static_info().disks;
        assert!(disks.iter().any(|d| d.capacity > 0 && !d.bus.is_empty()), "{disks:?}");
    }
}
