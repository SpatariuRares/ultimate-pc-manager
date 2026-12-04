//! macOS: the machine's fixed facts. The processor's are read (from
//! `sysctl`), the disks' (I/O Kit, see `system_counters::macos::disk`) and the memory type
//! (the hardware profile, see `system_info::macos`). A Mac has no SMBIOS, so the
//! memory modules' speed, slots and form factor are not known.

/// The system facilities the machine's facts implement on macOS: the fixed
/// facts. A Mac has no SMBIOS memory details and no Fast Startup.
pub const FACILITIES: &[crate::availability::SystemFacility] = &[crate::availability::SystemFacility::MachineInformation];

use crate::system_info::macos::Hardware;
use crate::perfdata::{DiskInfo, MemInfo, StaticInfo};

/// Everything this Mac's fixed facts say.
pub fn static_info() -> StaticInfo {
    StaticInfo { cpu: crate::cpu_topology::cpu_facts(), mem: memory_of(&crate::system_info::macos::hardware()), disks: disk_info(), ..StaticInfo::default() }
}

/// The memory facts the hardware profile gives: the type only.
fn memory_of(hardware: &Hardware) -> MemInfo {
    MemInfo { kind: hardware.memory_kind, ..MemInfo::default() }
}

/// The processor's rated clock in MHz: 0 when the system does not give it
/// (Apple Silicon).
pub fn base_mhz() -> u32 {
    crate::cpu_topology::cpu_facts().base_mhz
}

/// The physical disks, with their model, type (NVMe, SSD, HDD or External) and size.
pub fn disk_info() -> Vec<DiskInfo> {
    crate::sensors::system_counters::macos::disk::physical_disks().into_iter().map(|d| DiskInfo { number: d.number, model: d.model, bus: d.kind, capacity: d.capacity, ..DiskInfo::default() }).collect()
}

/// The raw SMBIOS table: none, not available yet.
pub fn smbios_table() -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
mod tests {
    use crate::system_info::macos::{parse_hardware, tests::PROFILE};

    #[test]
    fn the_memory_facts_are_the_type_the_hardware_profile_names() {
        let m = super::memory_of(&parse_hardware(PROFILE));
        assert_eq!(m, crate::perfdata::MemInfo { kind: Some("LPDDR5"), ..Default::default() }, "no slots, speed or form: a Mac has no SMBIOS");
    }

    #[test]
    fn real_mac_the_facts_name_the_memory_type() {
        // The type `system_profiler` itself reports; a virtual machine reports none.
        let out = std::process::Command::new("system_profiler").args(["-json", "SPMemoryDataType"]).output().expect("system_profiler is part of macOS");
        let reported = parse_hardware(&String::from_utf8_lossy(&out.stdout)).memory_kind;
        assert_eq!(super::static_info().mem.kind, reported);
    }

    #[test]
    fn real_mac_the_facts_list_the_startup_disk_with_its_type_and_size() {
        let disks = super::static_info().disks;
        assert!(disks.iter().any(|d| d.capacity > 0 && !d.bus.is_empty()), "{disks:?}");
    }
}
