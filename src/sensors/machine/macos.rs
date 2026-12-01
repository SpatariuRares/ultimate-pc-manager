//! macOS: the machine's fixed facts. The processor's are read (from
//! `sysctl`); the memory modules and disks are not read yet.

use crate::perfdata::{DiskInfo, StaticInfo};

/// Everything this Mac's fixed facts say.
pub fn static_info() -> StaticInfo {
    StaticInfo { cpu: crate::cpu_topology::cpu_facts(), ..StaticInfo::default() }
}

/// The processor's rated clock in MHz: 0 when the system does not give it
/// (Apple Silicon).
pub fn base_mhz() -> u32 {
    crate::cpu_topology::cpu_facts().base_mhz
}

/// The physical disks: none, not available yet.
pub fn disk_info() -> Vec<DiskInfo> {
    Vec::new()
}

/// The raw SMBIOS table: none, not available yet.
pub fn smbios_table() -> Option<Vec<u8>> {
    None
}
