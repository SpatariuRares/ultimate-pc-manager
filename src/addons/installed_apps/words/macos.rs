//! macOS: the application folders' bundles, Homebrew's casks, Spotlight
//! for the last use and the Finder for the Trash. The Finder's
//! Applications folder is the system's own list, so no link.

use super::Words;
use crate::addons::Requirements;
use crate::system::System;

pub const WORDS: Words = Words {
    description: "installedApps.words.description.macos",
    requirements: Requirements {
        systems: &System::ALL,
        admin: false,
        network: false,
        programs: &["installedApps.words.programs.homebrew.macos", "Spotlight (mdls)", "Finder"],
        note: Some("installedApps.words.note.macos"),
    },
    nothing_reported: Some("installedApps.words.nothingReported.macos"),
    no_source: None,
    essential_package: None,
    held_package: None,
    settings_link: None,
};
