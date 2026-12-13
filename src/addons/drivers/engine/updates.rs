//! Matching updates to devices, comparing versions and queueing installs.

use super::*;

/// Where this system's driver updates come from, as the install queue's
/// items name it: fwupd on Linux, Windows Update elsewhere (a Mac offers
/// none).
#[cfg(target_os = "linux")]
pub(super) const UPDATE_SOURCE: &str = "fwupd";
#[cfg(not(target_os = "linux"))]
pub(super) const UPDATE_SOURCE: &str = "windows-update";

/// This add-on's install request for the app's install queue.
pub(super) fn queue_request(items: Vec<(String, String)>) -> Request {
    Request { addon: super::super::ID, name: crate::addons::shown_name(super::super::ID), work: Work::Install, items }
}

/// Said when this system's adapter has no such action.
pub(super) const UNSUPPORTED_TEXT: &str = "drivers.engine.unsupported";

pub(super) fn match_updates(devices: &[DeviceDriver], updates: &mut [DriverUpdate]) {
    for u in updates {
        let dev = devices
            .iter()
            .filter(|d| d.matches(&u.hardware_id))
            // Prefer a device that is plugged in.
            .max_by_key(|d| d.present);
        u.device = dev.map(|d| d.instance_id.clone());
        u.newer = dev.and_then(|d| compare_driver(&u.version, &u.date, &d.version, &d.date));
    }
}

/// Is the offered driver newer than the installed one? Versions first
/// (missing parts count as 0); dates when a version is missing.
pub fn compare_driver(new_ver: &str, new_date: &str, old_ver: &str, old_date: &str) -> Option<bool> {
    if let (Some(mut a), Some(mut b)) = (parse_version(new_ver), parse_version(old_ver)) {
        let n = a.len().max(b.len());
        a.resize(n, 0);
        b.resize(n, 0);
        return Some(a > b);
    }
    if !new_date.is_empty() && !old_date.is_empty() {
        return Some(new_date > old_date);
    }
    None
}

/// Driver packages in the open dialog.
pub const INF_FILE: crate::platform::FileType = crate::platform::FileType { name: "Driver package", extension: "inf" };
