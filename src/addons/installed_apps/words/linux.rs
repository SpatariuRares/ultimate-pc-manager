//! Linux: the software sources the list is read from (pacman and dpkg so far),
//! pkexec for the system-wide changes and checkupdates for newer versions.

use super::Words;
use crate::addons::Requirements;
use crate::system::System;

pub const WORDS: Words = Words {
    description: "Installed packages and apps from the system's sources, their updates and uninstall.",
    requirements: Requirements {
        systems: &System::ALL,
        admin: true,
        network: true,
        programs: &["pacman", "apt (dpkg systems)", "pkexec (polkit)", "checkupdates (pacman-contrib, for updates)"],
        note: Some(
            "The list is read from pacman's local database and dpkg's status file; apt removes and updates the dpkg packages. Uninstalling or updating a package installed for the whole system asks \
for your password through pkexec: do not start this app as root. Newer versions are checked with checkupdates, which needs the internet, and from the package lists apt already downloaded.",
        ),
    },
    nothing_reported: Some("No software source was found on this PC, or its sources list no package."),
    settings_link: None,
};
