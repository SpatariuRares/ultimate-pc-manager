//! The Linux Drivers adapter and words: not available yet, so every list says so.

use std::sync::atomic::AtomicBool;

use super::action::{Offered, Outcome, PackageRuns, Search, Told, UpdatesInstalled};
use super::engine::{DeviceAction, DeviceDriver, KernelDriver, SecurityReading};
use super::filters::FilterRead;
use super::store::StorePackage;
use super::DriversAdapter;
use crate::availability::{unavailable_error, Feature};

/// The Drivers adapter on Linux: every read answers "not available yet"
/// explicitly, so it runs nothing and needs no program runner.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemAdapter;

impl SystemAdapter {
    /// No driver action, driver store nor filter drivers on Linux yet.
    pub const OFFERED: Offered = Offered::NONE;

    /// The adapter for the add-on context (whose runner it does not need yet).
    pub fn from_context(_ctx: &crate::platform::AddonContext) -> Self {
        SystemAdapter
    }
}

impl DriversAdapter for SystemAdapter {
    fn offers(&self) -> Offered {
        Self::OFFERED
    }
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
    // No driver action exists on Linux yet: each is answered as
    // unsupported, and nothing is run.
    fn search_updates(&self, _halt: &AtomicBool) -> Search {
        Search::Unsupported
    }
    fn install_updates(&self, _ids: &[String], _restore_point: bool) -> Outcome<UpdatesInstalled> {
        Outcome::Unsupported
    }
    fn install_package(&self, _path: &str, _restore_point: bool) -> Outcome<Told> {
        Outcome::Unsupported
    }
    fn remove_packages(&self, _names: &[String], _force: bool, _restore_point: bool) -> Outcome<PackageRuns> {
        Outcome::Unsupported
    }
    fn export_packages(&self, _names: &[String], _folder: &str) -> Outcome<PackageRuns> {
        Outcome::Unsupported
    }
    fn device_action(&self, _action: DeviceAction, _instance_id: &str, _restore_point: bool) -> Outcome<Told> {
        Outcome::Unsupported
    }
    fn scan_hardware(&self) -> Outcome<Told> {
        Outcome::Unsupported
    }
    fn unload(&self, _service: &str) -> Outcome<Told> {
        Outcome::Unsupported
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_list_says_not_available_yet_and_nothing_is_run() {
        let (ctx, runner) = crate::platform::AddonContext::recording();
        let adapter = SystemAdapter::from_context(&ctx);
        let not_yet = unavailable_error(Feature::DeviceSetupApi);
        assert_eq!(adapter.devices().unwrap_err(), not_yet);
        assert_eq!(adapter.kernel().unwrap_err(), not_yet);
        assert_eq!(adapter.store().unwrap_err(), not_yet);
        assert!(matches!(adapter.filters(), FilterRead::Failed(e) if e == not_yet));
        let s = adapter.security();
        assert!(matches!(s.memory_integrity, super::super::engine::Reading::Failed(_)), "never guessed");
        assert!(runner.launches().is_empty());
    }

    #[test]
    fn every_driver_action_is_unsupported_on_linux_and_nothing_is_run() {
        let (ctx, runner) = crate::platform::AddonContext::recording();
        crate::addons::drivers::action::assert_every_action_unsupported(&SystemAdapter::from_context(&ctx));
        assert!(runner.launches().is_empty(), "nothing is run for them");
    }
}
