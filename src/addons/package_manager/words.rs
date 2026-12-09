//! The Package Manager's words on the running system (ADR-0001, spec #168):
//! its description and requirements in Settings › Add-ons, and the facility
//! its page needs. Each supported system states its own in its submodule; a
//! system that has not written them does not compile.

use crate::addons::Requirements;
use crate::availability::SystemFacility;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;

/// What it is for, in the words of the running system's package source.
pub const DESCRIPTION: &str = system::DESCRIPTION;

/// The facility its page needs: without it the page shows the app's "not
/// available on this system" wording in place of the source's.
pub const SOURCE: SystemFacility = system::SOURCE;

/// The system facilities the Package Manager implements on the running
/// system: its package source's tool (winget on Windows, Homebrew on macOS,
/// Flatpak on Linux). Installed Apps' updates need winget too.
pub const FACILITIES: &[SystemFacility] = system::FACILITIES;

/// Why Homebrew is missing, as "Not available on this system" names it.
pub const HOMEBREW_MISSING: &str = "needs Homebrew";

/// Why Flatpak is missing, as "Not available on this system" names it.
pub const FLATPAK_MISSING: &str = "needs Flatpak";

/// The reasons the Package Manager names for its system facilities: why
/// Homebrew and Flatpak are missing on every system, and why winget is on
/// Windows.
pub const REASONS: &[(SystemFacility, &str)] = system::REASONS;

/// What it needs on the running system: the tools of its package source.
pub fn requirements() -> Requirements {
    system::requirements()
}

#[cfg(windows)]
mod windows {
    use super::{SystemFacility, Requirements, FLATPAK_MISSING, HOMEBREW_MISSING};

    pub const DESCRIPTION: &str = "Install, update and remove programs from the winget catalogs.";

    pub const SOURCE: SystemFacility = SystemFacility::Winget;

    /// winget: the source's tool, which Installed Apps' updates use too.
    pub const FACILITIES: &[SystemFacility] = &[SystemFacility::Winget];

    /// Why winget is missing, as "Not available on this system" names it.
    const WINGET_MISSING: &str = "needs winget";

    pub const REASONS: &[(SystemFacility, &str)] =
        &[(SystemFacility::Winget, WINGET_MISSING), (SystemFacility::Homebrew, HOMEBREW_MISSING), (SystemFacility::Flatpak, FLATPAK_MISSING)];

    /// The note under its requirements.
    const NEEDS: &str = "Installing needs the internet and winget (App Installer). Some installers ask for administrator \
rights through their own UAC prompt; this app does not start as administrator.";

    pub fn requirements() -> Requirements {
        Requirements { admin: true, network: true, programs: &["winget (App Installer)", "PowerShell"], note: Some(NEEDS), ..Requirements::default() }
    }
}

/// Flatpak, PackageKit, Snap and the AUR are the sources on Linux (PRD
/// #181, #324, #336): the page needs the `flatpak` command, and changes to
/// the system's installations ask for permission through pkexec;
/// PackageKit, when installed, asks polkit itself; the AUR needs paru or
/// yay.
#[cfg(target_os = "linux")]
mod linux {
    use super::{SystemFacility, Requirements, FLATPAK_MISSING, HOMEBREW_MISSING};

    pub const DESCRIPTION: &str = "Install, update and remove Flatpak apps, Snap apps, your distribution's packages and AUR packages.";

    pub const SOURCE: SystemFacility = SystemFacility::Flatpak;

    /// Flatpak: the source's command.
    pub const FACILITIES: &[SystemFacility] = &[SystemFacility::Flatpak];

    pub const REASONS: &[(SystemFacility, &str)] = &[(SystemFacility::Homebrew, HOMEBREW_MISSING), (SystemFacility::Flatpak, FLATPAK_MISSING)];

    /// The note under its requirements.
    const NEEDS: &str = "Searching and installing needs the internet and Flatpak. Apps of your own Flatpak installation \
install without a prompt; changes to the system's installation ask for permission through pkexec. Your distribution's \
packages come through PackageKit, when it is installed: for their changes the system asks for permission itself. \
Snap apps come through snapd, when it is installed. AUR packages are offered when paru or yay is installed: each is \
built as you only after you confirm you have read its PKGBUILD, and installed through pkexec.";

    pub fn requirements() -> Requirements {
        Requirements { admin: true, network: true, programs: &["Flatpak", "PackageKit", "Snap", "paru or yay (AUR)", "pkexec"], note: Some(NEEDS), ..Requirements::default() }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{SystemFacility, Requirements, FLATPAK_MISSING, HOMEBREW_MISSING};

    pub const DESCRIPTION: &str = "Install, update and remove Homebrew formulae and casks.";

    pub const SOURCE: SystemFacility = SystemFacility::Homebrew;

    pub const FACILITIES: &[SystemFacility] = &[SystemFacility::Homebrew];

    pub const REASONS: &[(SystemFacility, &str)] = &[(SystemFacility::Homebrew, HOMEBREW_MISSING), (SystemFacility::Flatpak, FLATPAK_MISSING)];

    /// The note under its requirements.
    const NEEDS: &str = "Searching and installing needs the internet and Homebrew (brew.sh). Homebrew runs \
with your own rights; an app's installer may ask for your password itself.";

    pub fn requirements() -> Requirements {
        Requirements { admin: false, network: true, programs: &["Homebrew"], note: Some(NEEDS), ..Requirements::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::availability::{unavailable_error, SystemFacility};

    #[test]
    fn without_homebrew_the_reason_reads_as_before() {
        assert_eq!(HOMEBREW_MISSING, "needs Homebrew");
        assert_eq!(unavailable_error(SystemFacility::Homebrew), "Not available on this system: needs Homebrew.");
    }

    #[test]
    fn the_source_declares_winget_only_on_windows_with_the_same_reason() {
        assert_eq!(FACILITIES.contains(&SystemFacility::Winget), cfg!(windows));
        let expected = if cfg!(windows) { "Not available on this system: needs winget." } else { "Not available on this system." };
        assert_eq!(unavailable_error(SystemFacility::Winget), expected);
    }
}
