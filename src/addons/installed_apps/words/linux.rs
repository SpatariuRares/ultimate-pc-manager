//! Linux: the software sources the list is read from (pacman so far),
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
        programs: &["pacman", "pkexec (polkit)", "checkupdates (pacman-contrib, for updates)", "gio (to move hand-installed desktop entries to the trash)"],
        note: Some(
            "The list is read from pacman's local database. Uninstalling or updating a package installed for the whole system asks \
for your password through pkexec: do not start this app as root. Newer versions are checked with checkupdates, which needs the internet. \
Desktop entries no package owns (AppImages and other hand-installed apps) are listed too; uninstalling one moves it, and its AppImage, to the trash.",
        ),
    },
    nothing_reported: Some("No software source was found on this PC, or its sources list no package."),
    settings_link: None,
};
