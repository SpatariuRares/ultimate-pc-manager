//! The Linux reader and words: not available yet, so every list says so.

use super::engine::{DeviceDriver, KernelDriver, SecurityReading};
use super::filters::FilterRead;
use super::store::StorePackage;
use super::ListingReader;
use crate::availability::{unavailable_error, Feature};

/// The Drivers add-on's reader on a real PC.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemListing;

impl ListingReader for SystemListing {
    fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
        Err(unavailable_error(Feature::DeviceSetupApi))
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        Err(unavailable_error(Feature::DeviceSetupApi))
    }
    fn security(&self) -> SecurityReading {
        SecurityReading::unreadable(&unavailable_error(Feature::DeviceSetupApi))
    }
    fn store(&self) -> Result<Vec<StorePackage>, String> {
        Err(unavailable_error(Feature::DeviceSetupApi))
    }
    fn filters(&self) -> FilterRead {
        FilterRead::Failed(unavailable_error(Feature::DeviceSetupApi))
    }
    fn signature(&self, path: &str) -> super::signature::Signature {
        super::signature::check(path)
    }
}

// What the add-on says on Linux. Nothing is listed or read yet, so the words
// name no system's facility and promise no updates; the page's lists say
// "not on this system" through the availability wording.

/// What the add-on does.
pub const DESCRIPTION: &str = "Installed drivers and their versions.";

/// Nothing is run and nothing needs administrator rights yet.
pub fn requirements() -> crate::addons::Requirements {
    crate::addons::Requirements::default()
}

/// The tab of the drivers that come with the system.
pub const BUILTIN_TAB: &str = "Built into the system";

/// The Security band: nothing is read yet and there is no settings page to
/// open, so it has no link.
pub const SECURITY: super::engine::SecurityWords = super::engine::SecurityWords {
    first: "Driver signature checks",
    second: "Kernel protection",
    both_unreadable: "These settings are not read on this system, so we do not guess.",
    first_unreadable: "Driver signature checks could not be read, so we do not guess.",
    second_unreadable: "Kernel protection could not be read, so we do not guess.",
    first_off: "Driver signature checks are off: drivers without a valid signature can load.",
    second_off: "Kernel protection is off: the running kernel can be changed.",
    link: None,
    read_only: "Read-only: this page never changes them.",
};
