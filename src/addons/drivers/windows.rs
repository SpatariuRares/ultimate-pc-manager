//! The Windows Drivers adapter: today's SetupDi, service-manager and file-version
//! code, moved unchanged, and the driver actions (in `windows_actions`).

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use super::action::{Offered, Outcome, PackageRuns, Search, Told, UpdatesInstalled};
use super::engine::{DeviceAction, DeviceDriver, KernelDriver, SecurityReading};
use super::store::StorePackage;
use super::filters::FilterRead;
use super::DriversAdapter;
use super::windows_actions as actions;
use crate::availability::{declares, SystemFacility};
use crate::platform::ProcessRunner;

/// The system facilities the Drivers adapter implements on Windows: the
/// driver store and the filter drivers (their tabs are shown from this).
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::DriverStore, SystemFacility::FilterDrivers];

/// The reasons the adapter names for a missing system facility here: none.
pub const REASONS: &[(SystemFacility, &str)] = &[];

/// The Drivers adapter on Windows: it reads through the system's own
/// interfaces (SetupDi, the service manager, the filter manager) and
/// `pnputil`, and runs its actions' PowerShell jobs through the program
/// runner of the add-on context.
pub struct SystemAdapter {
    runner: Arc<dyn ProcessRunner>,
}

impl SystemAdapter {
    /// Windows offers every driver action family, and reads the driver
    /// store and the filter drivers where [`FACILITIES`] declares them.
    pub const OFFERED: Offered = Offered {
        reads_store: declares(FACILITIES, SystemFacility::DriverStore),
        reads_filters: declares(FACILITIES, SystemFacility::FilterDrivers),
        ..Offered::ALL
    };

    /// The adapter over the add-on context's program runner.
    pub fn from_context(ctx: &crate::platform::AddonContext) -> Self {
        SystemAdapter { runner: ctx.runner() }
    }
}

impl DriversAdapter for SystemAdapter {
    fn offers(&self) -> Offered {
        Self::OFFERED
    }
    fn search_updates(&self, halt: &AtomicBool) -> Search {
        actions::search_updates(self.runner.as_ref(), halt)
    }
    fn install_updates(&self, ids: &[String], restore_point: bool) -> Outcome<UpdatesInstalled> {
        actions::install_updates(self.runner.as_ref(), ids, restore_point)
    }
    fn install_package(&self, path: &str, restore_point: bool) -> Outcome<Told> {
        actions::install_package(self.runner.as_ref(), path, restore_point)
    }
    fn remove_packages(&self, names: &[String], force: bool, restore_point: bool) -> Outcome<PackageRuns> {
        actions::remove_packages(self.runner.as_ref(), names, force, restore_point)
    }
    fn export_packages(&self, names: &[String], folder: &str) -> Outcome<PackageRuns> {
        actions::export_packages(self.runner.as_ref(), names, folder)
    }
    fn device_action(&self, action: DeviceAction, instance_id: &str, restore_point: bool) -> Outcome<Told> {
        actions::device_action(self.runner.as_ref(), action, instance_id, restore_point)
    }
    fn scan_hardware(&self) -> Outcome<Told> {
        actions::scan_hardware(self.runner.as_ref())
    }
    fn unload(&self, service: &str) -> Outcome<Told> {
        actions::unload(self.runner.as_ref(), service)
    }

    fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
        imp::list_devices()
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        imp::list_kernel()
    }
    fn security(&self) -> SecurityReading {
        imp::read_security()
    }
    fn store(&self) -> Result<Vec<StorePackage>, String> {
        imp::read_store()
    }
    fn filters(&self) -> FilterRead {
        imp::list_filters()
    }
    fn signature(&self, path: &str) -> super::signature::Signature {
        super::signature::check(path)
    }
}

#[cfg(test)]
mod adapter_tests {
    use super::*;
    use crate::platform::{AddonContext, Launch};

    #[test]
    fn the_adapter_runs_its_actions_through_the_add_on_contexts_runner() {
        let (ctx, runner) = AddonContext::recording();
        let adapter = SystemAdapter::from_context(&ctx);
        runner.answer(crate::platform::elevation_cancelled());
        assert_eq!(adapter.unload("acme"), Outcome::Cancelled(crate::i18n::t(actions::CANCELLED_TEXT).into()));
        assert!(matches!(&runner.launches()[..], [Launch::RunElevated { program, .. }] if program == "powershell.exe"));
    }

    #[test]
    fn windows_offers_every_action_family_the_driver_store_and_the_filter_drivers() {
        let (ctx, _) = AddonContext::recording();
        assert_eq!(SystemAdapter::from_context(&ctx).offers(), Offered::ALL);
    }
}

// What the add-on says on Windows.

/// What the add-on does, in English (the catalog's text of [`DESCRIPTION_KEY`]).
#[cfg(test)]
pub const DESCRIPTION: &str = "Installed drivers, their versions and available updates.";
/// What the add-on does: its catalog key.
pub const DESCRIPTION_KEY: &str = "drivers.description.windows";

/// The note under its requirements in Settings › Add-ons: its catalog key.
pub const NEEDS: &str = "drivers.needs.windows";

/// The internet and Windows Update for the search, administrator rights
/// only to install, scan and unload.
pub fn requirements() -> crate::addons::Requirements {
    crate::addons::Requirements { admin: true, network: true, programs: &["PowerShell", "pnputil", "sc"], note: Some(crate::i18n::t(NEEDS)), ..crate::addons::Requirements::default() }
}

/// The Drivers page's words on Windows.
pub const WORDS: super::page::PageWords = super::page::PageWords {
    builtin_tab: "drivers.sys.builtinTab.windows",
    ready_headline: "drivers.sys.readyHeadline.windows",
    install_confirm: "drivers.sys.installConfirm.windows",
    installing: "drivers.sys.installing.windows",
    kernel_drivers_tile: "drivers.sys.kernelDriversTile.windows",
    kernel_third_party_tile: "drivers.sys.kernelThirdPartyTile.windows",
    kernel_reading: "drivers.sys.kernelReading.windows",
    nothing_reported: "drivers.sys.nothingReported.windows",
    store_nothing_reported: "drivers.sys.storeNothingReported.windows",
    store_inbox_note: "drivers.sys.storeInboxNote.windows",
    store_strip_note: "drivers.sys.storeStripNote.windows",
    shipped_with_system: Some("drivers.sys.shippedWithSystem.windows"),
    driver_row: "drivers.sys.driverRow.windows",
    no_driver: None,
    update_column: "drivers.sys.updateColumn.windows",
    restart_to_finish: "drivers.sys.restartToFinish.windows",
    admin_prompt: "drivers.sys.adminPrompt.windows",
    unload_asked: "drivers.sys.unloadAsked.windows",
    updates: super::page::UpdateWords {
        check_on_open: "drivers.sys.checkOnOpen.windows",
        select_hint: "drivers.sys.selectHint.windows",
        all_up_to_date: "drivers.sys.allUpToDate.windows",
        check_explained: "drivers.sys.checkExplained.windows",
        searches: "drivers.sys.searches.windows",
        download_from: "drivers.sys.downloadFrom.windows",
        also_offers: "drivers.sys.alsoOffers.windows",
        older_offer: "drivers.sys.olderOffer.windows",
        not_compared: "drivers.sys.notCompared.windows",
        newer_available: "drivers.sys.newerAvailable.windows",
        older_than_this: "drivers.sys.olderThanThis.windows",
        nothing_newer: "drivers.sys.nothingNewer.windows",
        offered_column: "drivers.sys.offeredColumn.windows",
        maker_first: "drivers.sys.makerFirst.windows",
        maker_may: "drivers.sys.makerMay.windows",
        older_confirm: "drivers.sys.olderConfirm.windows",
        details_line: "drivers.sys.detailsLine.windows",
        not_checked: "drivers.sys.notChecked.windows",
        install_title: "drivers.sys.installTitle.windows",
        install_warning: None,
    },
};

/// The engine's words on Windows.
pub const ENGINE: super::engine::EngineWords = super::engine::EngineWords {
    searching: "drivers.sys.searching.windows",
    search_failed: "drivers.sys.searchFailed.windows",
    confirm_prompt: "drivers.sys.confirmPrompt.windows",
    started_at_boot: "drivers.sys.startedAtBoot.windows",
    unload_asks_rights: "drivers.sys.unloadAsksRights.windows",
    enable_consequence: "drivers.sys.enableConsequence.windows",
    rollback_consequence: "drivers.sys.rollbackConsequence.windows",
    system_restarts: "drivers.sys.systemRestarts.windows",
    ships_with_system: "drivers.sys.shipsWithSystem.windows",
};

/// The name of the first setting.
pub const MEMORY_INTEGRITY: &str = "drivers.sys.first.windows";
/// The name of the second setting.
pub const BLOCKLIST: &str = "drivers.sys.second.windows";
/// The link the band opens: Windows Security's core isolation page.
pub const CORE_ISOLATION_LINK: &str = "windowsdefender://coreisolation";

/// The Security band: Memory integrity and the vulnerable driver blocklist.
pub const SECURITY: super::engine::SecurityWords = super::engine::SecurityWords {
    first: MEMORY_INTEGRITY,
    second: BLOCKLIST,
    both_unreadable: "drivers.sys.bothUnreadable.windows",
    first_unreadable: "drivers.sys.firstUnreadable.windows",
    second_unreadable: "drivers.sys.secondUnreadable.windows",
    first_off: "drivers.sys.firstOff.windows",
    second_off: "drivers.sys.secondOff.windows",
    link: Some(("drivers.sys.link.windows", CORE_ISOLATION_LINK)),
    read_only: "drivers.sys.readOnly.windows",
};

mod imp;

#[cfg(test)]
mod pc_tests {
    use super::*;

    /// Reads this PC's kernel drivers: states, kinds and dependencies are plausible.
    #[test]
    #[ignore = "reads this PC's service control manager"]
    fn this_pc_reports_states_kinds_groups_and_dependencies() {
        let list = SystemAdapter::from_context(&crate::platform::AddonContext::system(crate::availability::Availability::this_system())).kernel().expect("kernel drivers");
        assert!(list.iter().all(|d| d.state_code.is_some()), "every state was read");
        assert!(list.iter().any(|d| crate::i18n::t(d.state_label()) == "Running"));
        assert!(list.iter().any(|d| d.kind.label() == "File system"));
        assert!(list.iter().any(|d| !d.group.is_empty()), "some service has a load order group");
        let with_deps: Vec<_> = list.iter().filter(|d| !d.depends_on_text().is_empty()).collect();
        assert!(!with_deps.is_empty(), "some driver depends on a service or group");
        println!("{} drivers, {} with dependencies", list.len(), with_deps.len());
    }
}

/// The Windows words, as they read on Windows.
#[cfg(test)]
mod words_tests {
    use super::super::engine::{security_view, Reading, SecurityReading, Setting};
    use super::*;
    use crate::i18n::t as tr;

    #[test]
    fn its_requirements_name_windows_update_powershell_pnputil_sc_and_admin_only_through_uac() {
        let r = requirements();
        assert_eq!((r.admin, r.network, r.programs), (true, true, &["PowerShell", "pnputil", "sc"][..]));
        let note = r.note.expect("a note under the requirements");
        for words in ["Windows Update service", "UAC", "install", "scan", "unload", "not start this app as administrator"] {
            assert!(note.contains(words), "the note says {words:?}: {note}");
        }
        assert_eq!(DESCRIPTION, "Installed drivers, their versions and available updates.", "as it was");
        assert_eq!(tr(DESCRIPTION_KEY), DESCRIPTION, "the catalog says it");
        assert_eq!(tr(WORDS.builtin_tab), "Windows built-in");
    }

    #[test]
    fn the_page_reads_as_it_did_on_windows() {
        let w = WORDS;
        assert_eq!((tr(w.kernel_drivers_tile), tr(w.kernel_third_party_tile)), ("Registered with Windows", "Not shipped by Microsoft"));
        assert_eq!(tr(w.kernel_reading), "Asking the service control manager for every driver registered on this machine.");
        assert_eq!(tr(w.nothing_reported), "Windows published no driver registrations.");
        assert_eq!(tr(w.store_nothing_reported), "Windows reported no third-party driver packages.");
        assert_eq!(tr(w.store_inbox_note), "Inbox (Microsoft) package: not offered for removal.");
        assert_eq!(tr(w.store_strip_note), "Read without administrator rights. Microsoft inbox packages are never offered for removal.");
        assert_eq!(w.shipped_with_system.map(tr), Some("With Windows"));
        assert_eq!(tr(w.update_column), "Windows Update");
        assert_eq!(tr(w.restart_to_finish), "Restart Windows to finish installing drivers.");
        assert_eq!(tr(w.admin_prompt), "Windows asks for administrator permission");
        assert_eq!(tr(w.unload_asked), "Windows will be asked to stop \"{service}\".");
    }

    #[test]
    fn the_update_search_reads_as_it_did_on_windows() {
        use crate::i18n::tf;
        let u = WORDS.updates;
        assert_eq!(tr(u.check_on_open), "Check Windows Update when the page opens");
        assert_eq!(tr(u.select_hint), "Select a driver to see its details and what Windows Update offers for it.");
        assert_eq!(tr(u.all_up_to_date), "All drivers are up to date on Windows Update");
        assert_eq!(tr(u.check_explained), "Checking compares every driver with Windows Update. It takes up to a minute and needs no administrator rights.");
        assert_eq!(tr(u.searches), "Searches Windows Update");
        assert_eq!(tf(u.download_from, &[("provider", &"Acme"), ("date", &"12 March 2026"), ("size", &"3.1 MB")]), "From Acme, released 12 March 2026. 3.1 MB download from Windows Update.");
        assert_eq!(tf(u.also_offers, &[("name", &"Alpha NIC"), ("version", &"1.0"), ("comparison", &"which is older")]), "Windows Update also offers Alpha NIC 1.0, which is older");
        assert_eq!(tf(u.older_offer, &[("version", &"1.0")]), "Windows Update offers the older 1.0");
        assert_eq!(tr(u.not_compared), "Not compared with Windows Update yet.");
        assert_eq!(tr(u.newer_available), "A newer driver is on Windows Update");
        assert_eq!(tf(u.older_than_this, &[("version", &"1.0")]), "Windows Update offers 1.0, which is older than this one.");
        assert_eq!(tr(u.nothing_newer), "Nothing newer on Windows Update");
        assert_eq!(tr(u.offered_column), "On Windows Update");
        assert_eq!(tf(u.maker_first, &[("maker", &"NVIDIA")]), "Graphics drivers usually reach NVIDIA's site before Windows Update.");
        assert_eq!(tf(u.maker_may, &[("date", &"12 March 2020")]), "This driver is from 12 March 2020. Windows Update has nothing newer; the maker's site may.");
        assert_eq!(tf(u.older_confirm, &[("model", &"Alpha"), ("version", &"1.0")]), "Windows Update offers Alpha (1.0).");
        assert_eq!(crate::i18n::tn(WORDS.install_confirm, 2, &[]), "Windows Update will download and install 2 driver updates.");
        assert_eq!(tf(u.details_line, &[("title", &"Alpha 1.0"), ("version", &"1.0"), ("comparison", &"newer")]), "Windows Update offers: Alpha 1.0 (1.0, newer)");
        assert_eq!(tf(WORDS.unload_asked, &[("service", &"acme")]), "Windows will be asked to stop \"acme\".");
    }

    #[test]
    fn the_engine_reads_as_it_did_on_windows() {
        let e = ENGINE;
        assert_eq!(tr(e.searching), "Checking Windows Update for driver updates\u{2026}");
        assert_eq!(tr(e.search_failed), "Could not check Windows Update");
        assert_eq!(tr(e.confirm_prompt), "confirm the Windows prompt");
        assert_eq!(tr(e.started_at_boot), "Not offered: Windows loaded it at boot, and the kernel refuses to stop a driver it started itself.");
        assert_eq!(tr(e.unload_asks_rights), "Needs administrator rights (Windows will ask); most drivers refuse the request while the system runs.");
        assert_eq!(tr(e.enable_consequence), "Windows starts the device again.");
        assert_eq!(tr(e.rollback_consequence), "Windows goes back to the previous driver it kept for this device.");
        assert_eq!(tr(e.system_restarts), "Windows restarts");
        assert_eq!(tr(e.ships_with_system), "it ships with Windows");
    }

    #[test]
    fn the_requirements_list_the_new_needs_administrator_for_changes_and_the_network_for_virustotal() {
        let note = requirements().note.expect("a note");
        let (rights, internet) = note.split_once('\n').expect("the internet use of VirusTotal is on its own line");
        for words in ["remove driver packages", "back up drivers", "disable, enable, restart or roll back a device", "restore point"] {
            assert!(rights.contains(words), "administrator rights are asked to {words:?}: {rights}");
        }
        for words in ["lists", "problems", "signatures", "driver store", "security settings", "filter drivers", "normal rights only"] {
            assert!(rights.contains(words), "reads need normal rights, {words:?}: {rights}");
        }
        for words in ["VirusTotal", "off by default", "only a file's SHA-256"] {
            assert!(internet.contains(words), "the network line says {words:?}: {internet}");
        }
    }

    fn view(memory: Reading, blocklist: Reading) -> super::super::engine::SecurityView {
        security_view(Some(&SecurityReading { kernel_isolation: memory, signing_policy: blocklist }))
    }

    #[test]
    fn the_band_names_memory_integrity_and_the_blocklist_and_says_what_off_and_unreadable_mean() {
        let denied = || Reading::Failed("access is denied".into());
        assert_eq!(view(Reading::Value(1), Reading::Value(1)).items, [(tr(MEMORY_INTEGRITY), Some(Setting::On)), (tr(BLOCKLIST), Some(Setting::On))]);
        assert_eq!(view(Reading::Value(1), Reading::Value(0)).note, "The blocklist is off: Windows does not block known vulnerable drivers.");
        assert_eq!(view(super::super::windows_listing::memory_integrity_reading(None), Reading::Value(1)).note, "Memory integrity is off: Windows does not isolate the kernel from unsafe code.");
        assert_eq!(view(denied(), denied()).note, "Windows did not let us read these settings, so we do not guess.");
        assert_eq!(view(Reading::Value(1), denied()).note, "Windows did not let us read the vulnerable driver blocklist, so we do not guess.");
        assert_eq!(view(denied(), Reading::Value(0)).note, "Windows did not let us read Memory integrity, so we do not guess. The blocklist is off: Windows does not block known vulnerable drivers.");
        assert_eq!(SECURITY.link.map(|(text, link)| (tr(text), link)), Some(("Open Windows Security", "windowsdefender://coreisolation")));
        assert_eq!(tr(SECURITY.read_only), "Read-only: change them in Windows Security.");
    }
}
