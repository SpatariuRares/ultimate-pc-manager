//! Linux: the software sources the list is read from (pacman, dpkg,
//! Flatpak, snap, rpm and hand-installed desktop entries so far), pkexec for
//! the system-wide changes and the sources' checks for newer versions.

use super::Words;
use crate::addons::Requirements;
use crate::system::System;

pub const WORDS: Words = Words {
    description: "Installed packages and apps from the system's sources, their updates and uninstall.",
    requirements: Requirements {
        systems: &System::ALL,
        admin: true,
        network: true,
        programs: &[
            "pacman",
            "apt (dpkg systems)",
            "flatpak",
            "snap",
            "rpm, dnf, yum or zypper",
            "pkexec (polkit)",
            "checkupdates (pacman-contrib, for updates)",
            "gio (to move hand-installed desktop entries to the trash)",
        ],
        note: Some(
            "The list is read from pacman's local database, dpkg's status file (apt removes and updates its packages), the Flatpak \
installations, snap and rpm's database (dnf, yum or zypper removes and updates its packages). Uninstalling or updating a package installed for the whole system asks for your password through \
pkexec: do not start this app as root; your own Flatpaks ask nothing. Newer versions are checked with checkupdates, which needs \
the internet, with snap, in the package lists apt already downloaded, in the metadata dnf, yum or zypper already downloaded, and for Flatpaks in the metadata Flatpak already \
fetched. Desktop entries no package owns (AppImages and other hand-installed apps) are listed too; uninstalling one moves it, \
and its AppImage, to your trash (with gio, else directly), or to root's trash with gio for one installed for everyone. On \
image-based systems (rpm-ostree, or a read-only /usr) the image's packages are listed without Uninstall or Update.",
        ),
    },
    nothing_reported: Some("The package sources on this PC list no package."),
    no_source: Some("No package source was found on this PC: no pacman, dpkg or rpm database, no Flatpak installation and no snapd."),
    // Only dpkg marks a package essential.
    essential_package: Some("%1 is essential to the system: apt does not remove it."),
    // Only dpkg holds a package (apt-mark hold).
    held_package: Some("apt keeps it at this version: updates leave it as it is (apt-mark hold)."),
    settings_link: None,
};
