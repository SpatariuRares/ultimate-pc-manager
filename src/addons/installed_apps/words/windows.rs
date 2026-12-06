//! Windows: winget for the updates, PowerShell for the Store apps, the
//! uninstall registry for the list.

use super::Words;
use crate::addons::Requirements;
use crate::system::System;

pub const WORDS: Words = Words {
    description: "Installed programs, their updates and uninstall, via winget.",
    requirements: Requirements {
        systems: &System::ALL,
        admin: true,
        network: true,
        programs: &["winget (App Installer)", "PowerShell"],
        note: Some(
            "Updates need the internet and winget (App Installer); the Store apps are read with PowerShell. \
Administrator rights are asked through UAC only when an installer or uninstaller needs them: do not start this app as administrator.",
        ),
    },
    nothing_reported: Some("Windows did not publish any visible uninstall entries."),
    no_source: None,
    essential_package: None,
    held_package: None,
    settings_link: Some(("Open Windows Settings \u{203a} Installed apps", "ms-settings:appsfeatures")),
};
