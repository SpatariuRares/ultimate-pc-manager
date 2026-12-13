//! Windows: winget for the updates, PowerShell for the Store apps, the
//! uninstall registry for the list.

use super::Words;
use crate::addons::Requirements;
use crate::system::System;

pub const WORDS: Words = Words {
    description: "installedApps.words.description.windows",
    requirements: Requirements {
        systems: &System::ALL,
        admin: true,
        network: true,
        programs: &["winget (App Installer)", "PowerShell"],
        note: Some("installedApps.words.note.windows"),
    },
    nothing_reported: Some("installedApps.words.nothingReported.windows"),
    no_source: None,
    essential_package: None,
    held_package: None,
    settings_link: Some(("installedApps.words.settingsLink.windows", "ms-settings:appsfeatures")),
};
