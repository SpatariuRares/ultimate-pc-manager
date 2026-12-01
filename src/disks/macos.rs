//! macOS: the drives are the startup volume ("/") and the volumes mounted
//! under `/Volumes`. The APFS helper volumes (Preboot, Recovery, VM, Update,
//! xarts, iSCPreboot, Hardware) and the Data half of the startup volume
//! (`/System/Volumes/Data`, the same space as "/") are not drives.

use crate::fs_root::FsRoot;

/// The APFS helper volumes' names: never drives, even mounted under `/Volumes`.
const HELPERS: &[&str] = &["Preboot", "Recovery", "VM", "Update", "xarts", "iSCPreboot", "Hardware"];

/// Which of the disks mounted at `mounts` are drives (the mount table is not read).
pub fn keep(_root: &FsRoot, mounts: &[String]) -> Vec<bool> {
    mounts.iter().map(|m| is_drive(m)).collect()
}

fn is_drive(mount: &str) -> bool {
    let path = mount.trim_end_matches('/');
    if path.is_empty() {
        return true;
    }
    match path.strip_prefix("/Volumes/") {
        Some(name) => !name.is_empty() && !name.contains('/') && !HELPERS.contains(&name),
        None => false,
    }
}
