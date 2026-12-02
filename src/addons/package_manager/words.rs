//! The Package Manager's words on the running system (ADR-0001, spec #168):
//! its description and requirements in Settings › Add-ons, and the facility
//! its page needs. Each supported system states its own in its submodule; a
//! system that has not written them does not compile.

use crate::addons::Requirements;
use crate::availability::Feature;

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
pub const SOURCE: Feature = system::SOURCE;

/// What it needs on the running system: the tools of its package source.
pub fn requirements() -> Requirements {
    system::requirements()
}

#[cfg(windows)]
mod windows {
    use super::{Feature, Requirements};

    pub const DESCRIPTION: &str = "Install, update and remove programs from the winget catalogs.";

    pub const SOURCE: Feature = Feature::Winget;

    /// The note under its requirements.
    const NEEDS: &str = "Installing needs the internet and winget (App Installer). Some installers ask for administrator \
rights through their own UAC prompt; this app does not start as administrator.";

    pub fn requirements() -> Requirements {
        Requirements { admin: true, network: true, programs: &["winget (App Installer)", "PowerShell"], note: Some(NEEDS), ..Requirements::default() }
    }
}

/// No package source is implemented on Linux yet: the words name none (no
/// program, and no internet, which only a source would use), and the page
/// shows the availability wording.
#[cfg(target_os = "linux")]
mod linux {
    use super::{Feature, Requirements};

    pub const DESCRIPTION: &str = "Install, update and remove programs from a package catalog.";

    /// The source the app would use; Linux does not have it, so the page
    /// says the feature is not available on this system.
    pub const SOURCE: Feature = Feature::Winget;

    pub fn requirements() -> Requirements {
        Requirements { admin: false, network: false, programs: &[], note: None, ..Requirements::default() }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{Feature, Requirements};

    pub const DESCRIPTION: &str = "Install, update and remove Homebrew formulae and casks.";

    pub const SOURCE: Feature = Feature::Homebrew;

    /// The note under its requirements.
    const NEEDS: &str = "Searching and installing needs the internet and Homebrew (brew.sh). Homebrew runs \
with your own rights; an app's installer may ask for your password itself.";

    pub fn requirements() -> Requirements {
        Requirements { admin: false, network: true, programs: &["Homebrew"], note: Some(NEEDS), ..Requirements::default() }
    }
}
