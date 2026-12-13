//! Linux: the software sources the list is read from (pacman, dpkg,
//! Flatpak, snap, rpm and hand-installed desktop entries so far), pkexec for
//! the system-wide changes and the sources' checks for newer versions.

use super::Words;
use crate::addons::Requirements;
use crate::system::System;

pub const WORDS: Words = Words {
    description: "installedApps.words.description.linux",
    requirements: Requirements {
        systems: &System::ALL,
        admin: true,
        network: true,
        programs: &[
            "pacman",
            "installedApps.words.programs.apt.linux",
            "flatpak",
            "snap",
            "installedApps.words.programs.rpm.linux",
            "pkexec (polkit)",
            "installedApps.words.programs.checkupdates.linux",
            "installedApps.words.programs.gio.linux",
        ],
        note: Some("installedApps.words.note.linux"),
    },
    nothing_reported: Some("installedApps.words.nothingReported.linux"),
    no_source: Some("installedApps.words.noSource.linux"),
    // Only dpkg marks a package essential.
    essential_package: Some("installedApps.words.essentialPackage.linux"),
    // Only dpkg holds a package (apt-mark hold).
    held_package: Some("installedApps.words.heldPackage.linux"),
    settings_link: None,
};
