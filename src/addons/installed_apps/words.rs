//! Installed Apps' words on the running system (spec #168): its description
//! and requirements in Settings › Add-ons, why the list is empty when the
//! system reported no app, and the link to the system's own list of apps.
//! Each supported system states them in its own submodule, selected at
//! compile time; a system without them does not compile.
//!
//! Every text is a catalog key (`installedApps.words.<name>.<system>`),
//! translated where it is shown; a program name that is not a key (pacman,
//! PowerShell) is shown as written.

use crate::addons::Requirements;

/// What Installed Apps says on one system.
pub struct Words {
    /// What the add-on does, in the add-on list.
    pub description: &'static str,
    /// The programs and rights it needs, beside the add-on list.
    pub requirements: Requirements,
    /// Why the system reported no app, under "No installed applications
    /// were reported"; none when the system's own availability wording
    /// already says why.
    pub nothing_reported: Option<&'static str>,
    /// Why the list is empty when no source of software was found on the
    /// PC at all; none where the system always has its list.
    pub no_source: Option<&'static str>,
    /// Why a package its own source will not remove (one the system needs
    /// to run) is not uninstalled, `{name}` standing for its name; none where
    /// no source marks a package so.
    pub essential_package: Option<&'static str>,
    /// What the side panel says of a package its source holds at its
    /// version ([`super::apps::App::held`]); none where no source holds
    /// packages.
    pub held_package: Option<&'static str>,
    /// The system's own list of installed apps, under More actions: its
    /// label and link.
    pub settings_link: Option<(&'static str, &'static str)>,
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::WORDS;
#[cfg(target_os = "macos")]
pub use macos::WORDS;
#[cfg(windows)]
pub use windows::WORDS;
