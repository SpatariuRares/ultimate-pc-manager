//! macOS: the application folders' bundles, Homebrew's casks, Spotlight
//! for the last use and the Finder for the Trash. The Finder's
//! Applications folder is the system's own list, so no link.

use super::Words;
use crate::addons::Requirements;
use crate::system::System;

pub const WORDS: Words = Words {
    description: "Installed apps, Mac App Store apps and Homebrew casks, and their uninstall.",
    requirements: Requirements {
        systems: &System::ALL,
        admin: false,
        network: false,
        programs: &["Homebrew (for casks)", "Spotlight (mdls)", "Finder"],
        note: Some(
            "The apps are read from /Applications and ~/Applications, the casks from Homebrew's Caskroom, and when each \
was last opened from Spotlight. Uninstalling moves an app to the Trash through the Finder, which asks for your password when the app \
is not yours; a cask is uninstalled with Homebrew.",
        ),
    },
    nothing_reported: Some("No app bundle or Homebrew cask was found in the application folders."),
    no_source: None,
    essential_package: None,
    held_package: None,
    settings_link: None,
};
