//! The Linux Drivers adapter and words: not available yet, so every list says so.

use std::sync::atomic::AtomicBool;

use super::action::{Offered, Outcome, PackageRuns, Search, Told, UpdatesInstalled};
use super::engine::{DeviceAction, DeviceDriver, KernelDriver, SecurityReading};
use super::filters::FilterRead;
use super::store::StorePackage;
use super::DriversAdapter;
use crate::availability::{unavailable_error, SystemFacility};

/// The system facilities the Drivers adapter implements on Linux: none yet
/// (no device setup interface, driver store nor filter drivers).
pub const FACILITIES: &[SystemFacility] = &[];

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
        Err(unavailable_error(SystemFacility::DeviceSetupApi))
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        Err(unavailable_error(SystemFacility::DeviceSetupApi))
    }
    fn security(&self) -> SecurityReading {
        SecurityReading::unreadable(&unavailable_error(SystemFacility::DeviceSetupApi))
    }
    fn store(&self) -> Result<Vec<StorePackage>, String> {
        Err(unavailable_error(SystemFacility::DeviceSetupApi))
    }
    fn filters(&self) -> FilterRead {
        FilterRead::Failed(unavailable_error(SystemFacility::DeviceSetupApi))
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

/// The Drivers page's words on Linux: they name no system's facility.
/// Linux has no driver store, no driver updates and no placeholder date
/// here: those words are never drawn.
pub const WORDS: super::page::PageWords = super::page::PageWords {
    kernel_drivers_tile: "Kernel modules known to the system",
    kernel_third_party_tile: "Not shipped with the system",
    kernel_reading: "Reading the kernel modules\u{2026}",
    nothing_reported: "The system reported no drivers.",
    store_nothing_reported: "The system reported no driver packages.",
    store_inbox_note: "Package of the system: not offered for removal.",
    store_strip_note: "Read without administrator rights. Packages of the system are never offered for removal.",
    shipped_with_system: None,
    update_column: "Updates",
    restart_to_finish: "Restart the computer to finish installing drivers.",
    admin_prompt: "The system asks for administrator permission",
    unload_asked: "The system will be asked to stop \"{0}\".",
    updates: super::page::UpdateWords {
        check_on_open: "Check for driver updates when the page opens",
        select_hint: "Select a driver to see its details and the update offered for it.",
        all_up_to_date: "All drivers are up to date",
        check_explained: "Checking compares every driver with the updates offered. It takes up to a minute and needs no administrator rights.",
        searches: "Searches for driver updates",
        download_from: "From {0}, released {1}. {2} download.",
        also_offers: "Also offered: {0} {1}, {2}",
        older_offer: "An older {0} is offered",
        not_compared: "Not checked for updates yet.",
        newer_available: "A newer driver is offered",
        older_than_this: "The update offered, {0}, is older than this one.",
        nothing_newer: "Nothing newer is offered",
        offered_column: "Offered",
        maker_first: "Graphics drivers usually reach {0}'s site before the system's updates.",
        maker_may: "This driver is from {0}. Nothing newer is offered; the maker's site may.",
        older_confirm: "Offered: {0} ({1}).",
        install_confirm: "{0} will be downloaded and installed.",
        details_line: "Update offered: {0} ({1}, {2})",
    },
};

/// The engine's words on Linux: they name no system's facility. Linux
/// offers no driver action here, so most are never shown.
pub const ENGINE: super::engine::EngineWords = super::engine::EngineWords {
    searching: "Checking for driver updates\u{2026}",
    search_failed: "Could not check for driver updates",
    confirm_prompt: "confirm the administrator prompt",
    started_at_boot: "Not offered: the system loaded it at boot, and the kernel refuses to stop a driver it started itself.",
    unload_asks_rights: "Needs administrator rights (the system will ask); most drivers refuse the request while the system runs.",
    enable_consequence: "The system starts the device again.",
    rollback_consequence: "The system goes back to the previous driver it kept for this device.",
    system_restarts: "the computer restarts",
    ships_with_system: "it ships with the system",
};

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
    fn the_adapter_declares_no_system_facility_yet() {
        assert!(FACILITIES.is_empty());
        for facility in [SystemFacility::DeviceSetupApi, SystemFacility::DriverStore, SystemFacility::FilterDrivers] {
            assert!(!crate::availability::system_has(facility), "{facility:?}");
        }
    }

    #[test]
    fn every_list_says_not_available_yet_and_nothing_is_run() {
        let (ctx, runner) = crate::platform::AddonContext::recording();
        let adapter = SystemAdapter::from_context(&ctx);
        let not_yet = unavailable_error(SystemFacility::DeviceSetupApi);
        assert_eq!(adapter.devices().unwrap_err(), not_yet);
        assert_eq!(adapter.kernel().unwrap_err(), not_yet);
        assert_eq!(adapter.store().unwrap_err(), not_yet);
        assert!(matches!(adapter.filters(), FilterRead::Failed(e) if e == not_yet));
        let s = adapter.security();
        assert!(matches!(s.kernel_isolation, super::super::engine::Reading::Failed(_)), "never guessed");
        assert!(runner.launches().is_empty());
    }

    #[test]
    fn the_page_words_name_no_windows_facility() {
        assert_eq!((WORDS.kernel_drivers_tile, WORDS.kernel_third_party_tile), ("Kernel modules known to the system", "Not shipped with the system"));
        assert_eq!(WORDS.shipped_with_system, None, "the system's own drivers keep their date");
        let w = WORDS;
        let u = w.updates;
        let update_words = [u.check_on_open, u.select_hint, u.all_up_to_date, u.check_explained, u.searches, u.download_from, u.also_offers, u.older_offer, u.not_compared, u.newer_available, u.older_than_this, u.nothing_newer, u.offered_column, u.maker_first, u.maker_may, u.older_confirm, u.install_confirm, u.details_line];
        let page_words = [w.kernel_drivers_tile, w.kernel_third_party_tile, w.kernel_reading, w.nothing_reported, w.store_nothing_reported, w.store_inbox_note, w.store_strip_note, w.update_column, w.restart_to_finish, w.admin_prompt, w.unload_asked];
        for text in page_words.into_iter().chain(update_words) {
            for windows in ["Windows", "Microsoft", "service control manager"] {
                assert!(!text.contains(windows), "no {windows:?} on Linux: {text}");
            }
        }
    }

    #[test]
    fn the_engine_words_name_no_windows_facility() {
        let e = ENGINE;
        for text in [e.searching, e.search_failed, e.confirm_prompt, e.started_at_boot, e.unload_asks_rights, e.enable_consequence, e.rollback_consequence, e.system_restarts, e.ships_with_system] {
            for windows in ["Windows", "Microsoft", "UAC", "PowerShell"] {
                assert!(!text.contains(windows), "no {windows:?} on Linux: {text}");
            }
        }
    }

    #[test]
    fn every_driver_action_is_unsupported_on_linux_and_nothing_is_run() {
        let (ctx, runner) = crate::platform::AddonContext::recording();
        crate::addons::drivers::action::assert_every_action_unsupported(&SystemAdapter::from_context(&ctx));
        assert!(runner.launches().is_empty(), "nothing is run for them");
    }
}
