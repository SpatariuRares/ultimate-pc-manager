//! Linux: the list of installed programs is not read yet (a stand-in), so
//! the words name no system's facility; the page's "Not available on this
//! system" message says why the list is empty.

use super::Words;
use crate::addons::Requirements;
use crate::system::System;

pub const WORDS: Words = Words {
    description: "Installed programs and their uninstall.",
    requirements: Requirements { systems: &System::ALL, admin: false, network: false, programs: &[], note: None },
    nothing_reported: None,
    settings_link: None,
};
