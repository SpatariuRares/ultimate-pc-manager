//! The physical disks of a Linux system and their I/O tallies, read through
//! an [`FsRoot`]. Compiled on Linux, and in tests on every system, so its
//! tests run on any host against fixture trees.
//!
//! A physical disk is a whole block device of `/sys/block` that has a
//! `device` entry (hardware or a virtual disk of a hypervisor). Partitions
//! (they are folders inside their disk's, and rows of `/proc/diskstats`),
//! loop, RAM, compressed-RAM and device-mapper devices, and optical or
//! floppy drives are not disks here.
//!
//! The disks are numbered in the order of their names, which gives the
//! number the pages and the counters share (a disk that is unplugged
//! renumbers the ones after it, as the kernel's names do not say better).

use crate::fs_root::FsRoot;
use crate::sensors::disk_tally::Tally;

/// What a disk's kernel counters count: the bytes of a sector in `/proc/diskstats`.
const SECTOR_BYTES: u64 = 512;

/// What kind of disk it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskKind {
    Nvme,
    Ssd,
    Hdd,
}

impl DiskKind {
    /// The word the pages show: "NVMe", "SSD" or "HDD".
    pub fn label(self) -> &'static str {
        match self {
            DiskKind::Nvme => "NVMe",
            DiskKind::Ssd => "SSD",
            DiskKind::Hdd => "HDD",
        }
    }
}

/// One physical disk.
#[derive(Clone, Debug, PartialEq)]
pub struct PhysicalDisk {
    pub number: u32,
    /// The kernel's name ("sda", "nvme0n1").
    pub name: String,
    /// The model the device reports; empty when it does not.
    pub model: String,
    pub kind: DiskKind,
    pub capacity: u64,
}

/// Block devices that are never disks, by their name's start.
const NOT_DISKS: &[&str] = &["loop", "ram", "zram", "dm-", "md", "sr", "fd", "nbd"];

/// The physical disks, in number order.
pub fn physical_disks(root: &FsRoot) -> Vec<PhysicalDisk> {
    let mut disks = Vec::new();
    for name in root.list_dir("sys/block") {
        let base = format!("sys/block/{name}");
        let is_disk = !NOT_DISKS.iter().any(|p| name.starts_with(p)) && root.probe(&format!("{base}/device")) && !root.probe(&format!("{base}/partition"));
        if !is_disk {
            continue;
        }
        let rotational = root.read(&format!("{base}/queue/rotational")).is_some_and(|t| t == "1");
        let kind = if name.starts_with("nvme") {
            DiskKind::Nvme
        } else if rotational {
            DiskKind::Hdd
        } else {
            DiskKind::Ssd
        };
        let sectors: u64 = root.read(&format!("{base}/size")).and_then(|t| t.parse().ok()).unwrap_or(0);
        disks.push(PhysicalDisk {
            number: disks.len() as u32,
            model: root.read(&format!("{base}/device/model")).unwrap_or_default(),
            name,
            kind,
            capacity: sectors * SECTOR_BYTES,
        });
    }
    disks
}

/// The tallies of `/proc/diskstats`, by device name; `None` when it cannot be read.
pub fn read_tallies(root: &FsRoot) -> Option<Vec<(String, Tally)>> {
    Some(parse_diskstats(&root.read("proc/diskstats")?))
}

pub(crate) fn parse_diskstats(text: &str) -> Vec<(String, Tally)> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let name = words.nth(2)?.to_string();
            let f: Vec<u64> = words.map_while(|w| w.parse().ok()).collect();
            // reads, merged, sectors, ms, writes, merged, sectors, ms, in flight, ms busy.
            (f.len() >= 10).then(|| {
                let tally = Tally { reads: f[0], bytes_read: f[2] * SECTOR_BYTES, ms_reading: f[3], writes: f[4], bytes_written: f[6] * SECTOR_BYTES, ms_writing: f[7], ms_busy: f[9] };
                (name, tally)
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_root::fixture;

    #[test]
    fn a_disk_kind_is_shown_by_its_label() {
        assert_eq!([DiskKind::Nvme, DiskKind::Ssd, DiskKind::Hdd].map(DiskKind::label), ["NVMe", "SSD", "HDD"]);
        let kinds: Vec<DiskKind> = physical_disks(&fixture("disks")).iter().map(|d| d.kind).collect();
        assert_eq!(kinds, [DiskKind::Nvme, DiskKind::Ssd, DiskKind::Hdd]);
    }

    #[test]
    fn only_whole_physical_disks_are_listed_with_their_type_model_and_size() {
        let disks = physical_disks(&fixture("disks"));
        let shown: Vec<(u32, &str, &str, &str, u64)> = disks.iter().map(|d| (d.number, d.name.as_str(), d.kind.label(), d.model.as_str(), d.capacity)).collect();
        assert_eq!(
            shown,
            [
                (0, "nvme0n1", "NVMe", "Samsung SSD 990 PRO 1TB", 1_000_215_216 * 512),
                (1, "sda", "SSD", "Samsung SSD 870 EVO 1TB", 1_953_525_168 * 512),
                (2, "sdb", "HDD", "WDC WD40EFRX-68N32N0", 7_814_037_168 * 512),
            ],
            "no partitions, loop, ram, zram, dm or optical devices"
        );
    }

    #[test]
    fn a_pc_without_block_devices_has_no_disks() {
        assert!(physical_disks(&fixture("desktop")).is_empty());
        assert!(read_tallies(&fixture("desktop")).is_none());
    }

    #[test]
    fn the_tallies_are_read_in_bytes() {
        let tallies = read_tallies(&fixture("disks")).unwrap();
        let sda = tallies.iter().find(|t| t.0 == "sda").unwrap().1;
        assert_eq!((sda.bytes_read, sda.bytes_written, sda.ms_busy, sda.reads, sda.writes), (20_000 * 512, 40_000 * 512, 1000, 1000, 2000));
    }
}
