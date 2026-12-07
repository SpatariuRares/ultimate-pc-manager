//! The Linux Drivers adapter and words: the loaded kernel modules are read; every other list says it is not available yet.

use std::sync::atomic::AtomicBool;

use super::action::{Offered, Outcome, PackageRuns, Search, Told, UpdatesInstalled};
use super::engine::{DeviceAction, DeviceDriver, KernelDriver, SecurityReading};
use super::filters::FilterRead;
use super::store::StorePackage;
use super::DriversAdapter;
use crate::availability::{declares, not_read_on_this_system, SystemFacility};
use crate::fs_root::FsRoot;

/// The system facilities the Drivers adapter implements on Linux: none yet
/// (no driver store nor filter drivers).
pub const FACILITIES: &[SystemFacility] = &[];

/// The reasons the adapter names for a missing system facility here: none.
pub const REASONS: &[(SystemFacility, &str)] = &[];

/// The Drivers adapter on Linux: it reads the kernel's loaded modules from
/// `/proc` and `/sys` under its filesystem root and runs nothing; every
/// other read answers "not available yet" explicitly.
#[derive(Clone, Debug)]
pub struct SystemAdapter {
    root: FsRoot,
}

impl SystemAdapter {
    /// No driver action on Linux yet; the driver store and the filter
    /// drivers are read only where [`FACILITIES`] declares them.
    pub const OFFERED: Offered = Offered {
        reads_store: declares(FACILITIES, SystemFacility::DriverStore),
        reads_filters: declares(FACILITIES, SystemFacility::FilterDrivers),
        ..Offered::NONE
    };

    /// The adapter for the add-on context (whose runner it does not need yet).
    pub fn from_context(_ctx: &crate::platform::AddonContext) -> Self {
        Self::at(FsRoot::system())
    }

    /// The adapter reading the system under `root` (a fixture tree in tests).
    pub fn at(root: FsRoot) -> Self {
        Self { root }
    }
}

/// What the kernel list says when `/proc/modules` cannot be read.
const MODULES_UNREAD: &str = "The kernel's list of loaded modules could not be read.";

/// One line of `/proc/modules` (`name size refcount users state address
/// [taint]`, the users comma-ended or `-`), with the module's version and
/// taint from `/sys/module/<name>` when it has them. A module whose taint
/// says "out of tree" (`O`: built outside the kernel, as DKMS and vendor
/// modules are) is not shipped with the system.
fn loaded_module(root: &FsRoot, line: &str) -> Option<KernelDriver> {
    let mut words = line.split_whitespace();
    let name = words.next()?.to_string();
    let size = words.next()?.parse::<u64>().ok();
    let _refcount = words.next()?;
    let used_by = words.next()?.split(',').filter(|u| !u.is_empty() && *u != "-").map(str::to_string).collect();
    let _state = words.next()?;
    let _address = words.next();
    let listed_taint = words.next().and_then(|t| t.strip_prefix('(')?.strip_suffix(')')).unwrap_or_default().to_string();
    let attribute = |file: &str| root.read(&format!("sys/module/{name}/{file}"));
    let taint = attribute("taint").unwrap_or(listed_taint);
    Some(KernelDriver {
        display: name.clone(),
        running: true,
        start_type: "Loaded",
        version: attribute("version").unwrap_or_default(),
        image_size: size.filter(|s| *s > 0),
        used_by,
        third_party: taint.contains('O'),
        service: name,
        ..Default::default()
    })
}

impl DriversAdapter for SystemAdapter {
    fn offers(&self) -> Offered {
        Self::OFFERED
    }
    fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
        Err(not_read_on_this_system())
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        let text = self.root.read("proc/modules").ok_or_else(|| MODULES_UNREAD.to_string())?;
        Ok(text.lines().filter_map(|line| loaded_module(&self.root, line)).collect())
    }
    fn security(&self) -> SecurityReading {
        SecurityReading::unreadable(&not_read_on_this_system())
    }
    fn store(&self) -> Result<Vec<StorePackage>, String> {
        Err(not_read_on_this_system())
    }
    fn filters(&self) -> FilterRead {
        FilterRead::Failed(not_read_on_this_system())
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

// What the add-on says on Linux. Only the loaded kernel modules are read, so
// the words name no system's facility and promise no updates; the other
// lists say "not on this system" through the availability wording.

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
    use super::super::engine::KernelKind;

    /// A fixture tree of this module's `fixtures` folder.
    fn fixture(name: &str) -> FsRoot {
        FsRoot::at(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/addons/drivers/fixtures").join(name))
    }

    fn module<'a>(list: &'a [KernelDriver], name: &str) -> &'a KernelDriver {
        list.iter().find(|d| d.service == name).unwrap_or_else(|| panic!("{name} listed"))
    }

    #[test]
    fn each_loaded_module_is_listed_with_size_users_and_version_where_known() {
        let list = SystemAdapter::at(fixture("linux-modules")).kernel().expect("read");
        let names: Vec<&str> = list.iter().map(|d| d.service.as_str()).collect();
        assert_eq!(names, ["nvidia_drm", "nvidia", "vboxdrv", "snd_hda_codec", "ext4"]);
        let nvidia = module(&list, "nvidia");
        assert_eq!(nvidia.display, "nvidia");
        assert_eq!(nvidia.image_size, Some(54_329_344));
        assert_eq!(nvidia.used_by, ["nvidia_drm"]);
        assert_eq!(nvidia.version, "560.35.03");
        assert!(nvidia.running && nvidia.is_loaded());
        assert_eq!(nvidia.kind, KernelKind::Kernel);
        let codec = module(&list, "snd_hda_codec");
        assert_eq!(codec.used_by, ["snd_hda_codec_hdmi", "snd_hda_intel"]);
        assert_eq!(codec.version, "", "an in-tree module has no version of its own");
        assert_eq!(codec.image_size, Some(212_992));
        assert!(module(&list, "ext4").used_by.is_empty(), "\"-\" names no user");
        assert_eq!(module(&list, "vboxdrv").version, "7.0.20_OSE r163906");
    }

    #[test]
    fn out_of_tree_modules_are_marked_and_in_tree_ones_are_not() {
        let list = SystemAdapter::at(fixture("linux-modules")).kernel().expect("read");
        let marked: Vec<&str> = list.iter().filter(|d| d.third_party()).map(|d| d.service.as_str()).collect();
        assert_eq!(marked, ["nvidia_drm", "nvidia", "vboxdrv"]);
    }

    #[test]
    fn without_module_attributes_the_taint_of_the_module_list_marks_out_of_tree_modules() {
        let list = SystemAdapter::at(fixture("linux-modules-bare")).kernel().expect("read");
        assert!(module(&list, "zfs").third_party());
        assert!(!module(&list, "loop").third_party());
        assert_eq!(module(&list, "zfs").version, "");
    }

    #[test]
    fn a_kernel_without_a_module_list_says_it_could_not_be_read() {
        let missing = SystemAdapter::at(fixture("no-such-tree")).kernel().unwrap_err();
        assert_eq!(missing, "The kernel's list of loaded modules could not be read.");
    }

    #[test]
    fn every_other_list_says_not_available_yet_and_nothing_is_run() {
        let (ctx, runner) = crate::platform::AddonContext::recording();
        let adapter = SystemAdapter::from_context(&ctx);
        let not_yet = not_read_on_this_system();
        assert_eq!(adapter.devices().unwrap_err(), not_yet);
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
