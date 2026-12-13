//! The Linux Drivers adapter and words: the devices with their bound driver and the loaded kernel modules are read, a module the owner's rule deems safe can be unloaded through pkexec, and the driver-update search and install are firmware updates through fwupd; every other list says it is not available yet.

use std::sync::atomic::AtomicBool;

use crate::i18n::{t as tr, tf, tn};

use super::action::{Offered, Outcome, PackageRuns, Ran, Search, Told, UpdatesInstalled};
use crate::action_elevation::PkexecRefusal;
use crate::addons::package_manager::readiness::{run_reading, Locale};
use crate::platform::uninstaller;
use crate::platform::Ran as RunEnd;
use super::engine::{AfterInstall, DeviceAction, DeviceDriver, DriverUpdate, KernelDriver, SecurityReading};
use super::filters::FilterRead;
use super::store::StorePackage;
use super::DriversAdapter;
use crate::availability::{declares, not_read_on_this_system, SystemFacility};
use crate::fs_root::FsRoot;
use crate::system_info::linux::{hex_id, uevent, IdLists, PciDevice};

mod modules;
use modules::*;
mod firmware;
use firmware::*;
mod devices;
use devices::*;

/// The system facilities the Drivers adapter implements on Linux: none yet
/// (no driver store nor filter drivers).
pub const FACILITIES: &[SystemFacility] = &[];

/// The reasons the adapter names for a missing system facility here: none.
pub const REASONS: &[(SystemFacility, &str)] = &[];

/// The Drivers adapter on Linux: it reads the kernel's device model and
/// loaded modules from `/sys` and `/proc` under its filesystem root, runs
/// `modprobe -r` through pkexec to unload a module, and checks for and
/// installs firmware updates through fwupd's `fwupdmgr`; every other read
/// answers "not available yet" explicitly.
#[derive(Clone)]
pub struct SystemAdapter {
    root: FsRoot,
    /// Where the programs run as root (pkexec, modprobe) and fwupdmgr are
    /// looked for.
    programs: FsRoot,
    ctx: crate::platform::AddonContext,
}

impl SystemAdapter {
    /// Unloading a module and firmware updates through fwupd are the
    /// driver actions on Linux; the driver store and the filter drivers are
    /// read only where [`FACILITIES`] declares them.
    pub const OFFERED: Offered = Offered {
        unload: true,
        search_updates: true,
        install_updates: true,
        reads_store: declares(FACILITIES, SystemFacility::DriverStore),
        reads_filters: declares(FACILITIES, SystemFacility::FilterDrivers),
        ..Offered::NONE
    };

    /// The adapter for the add-on context: it reads the running system and
    /// runs `modprobe` through the context's runner.
    pub fn from_context(ctx: &crate::platform::AddonContext) -> Self {
        Self { root: FsRoot::system(), programs: crate::platform::uninstaller::programs_root(ctx), ctx: ctx.clone() }
    }

    /// The adapter reading the system under `root` (a fixture tree), running
    /// nothing real.
    #[cfg(test)]
    pub fn at(root: FsRoot) -> Self {
        Self::from_context(&crate::platform::AddonContext::recording().0).reading(root)
    }

    /// The same adapter reading the system under `root` (a fixture tree).
    #[cfg(test)]
    fn reading(self, root: FsRoot) -> Self {
        Self { root, ..self }
    }
}

/// A hardware bus of the kernel's device model whose devices are listed:
/// its folder under `/sys/bus` and the name the page shows.
struct Bus {
    dir: &'static str,
    label: &'static str,
}

impl DriversAdapter for SystemAdapter {
    fn offers(&self) -> Offered {
        Self::OFFERED
    }
    fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
        if !self.root.probe("sys/bus") {
            return Err(tr(DEVICES_UNREAD).to_string());
        }
        let ids = IdLists::new(&self.root);
        let mut devices = Vec::new();
        for bus in BUSES {
            let names = self.root.list_dir(&format!("sys/bus/{}/devices", bus.dir));
            devices.extend(names.iter().filter_map(|name| bus_device(&self.root, &ids, bus, name, &names)));
        }
        Ok(devices)
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        let text = self.root.read("proc/modules").ok_or_else(|| tr(MODULES_UNREAD).to_string())?;
        let mounted = mounted_types(&self.root);
        Ok(text.lines().filter_map(|line| loaded_module(&self.root, &mounted, line)).collect())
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
    // The driver updates on Linux are firmware updates from fwupd (#326).
    fn search_updates(&self, halt: &AtomicBool) -> Search {
        let Some(fwupdmgr) = self.fwupdmgr() else {
            return Search::Failed(tr(FWUPD_MISSING).into());
        };
        // The check is made only when the user asks (the Check button, or
        // the check on opening the page they turned on), so it refreshes
        // the daemon's list from the internet first.
        let (ran, said) = run_reading(&self.ctx, &fwupdmgr, &["refresh", "--json"], halt, Locale::Fixed);
        if let Err(why) = fwupd_end(ran, &said) {
            return Search::Failed(tf("drivers.linux.refreshFailed", &[("why", &why)]));
        }
        let (ran, said) = run_reading(&self.ctx, &fwupdmgr, &["get-updates", "--json"], halt, Locale::Fixed);
        match fwupd_end(ran, &said) {
            Ok(true) => Search::Found(firmware_updates(&said)),
            Ok(false) => Search::Found(Vec::new()),
            Err(why) => Search::Failed(tf("drivers.linux.checkFailed", &[("why", &why)])),
        }
    }
    fn install_updates(&self, ids: &[String], _restore_point: bool) -> Outcome<UpdatesInstalled> {
        // Linux keeps no restore point: `_restore_point` is never offered here.
        let Some(fwupdmgr) = self.fwupdmgr() else {
            return Outcome::Failed(tr(FWUPD_MISSING).into());
        };
        if let Some(bad) = ids.iter().find(|id| !is_device_id(id)) {
            return Outcome::Failed(tf("drivers.linux.badId", &[("id", &bad)]));
        }
        // The offers read again name each device, tell what it needs to
        // finish, whether it can install now, and its update state before.
        let never = AtomicBool::new(false);
        let (ran, said) = run_reading(&self.ctx, &fwupdmgr, &["get-updates", "--json"], &never, Locale::Fixed);
        let offers = match fwupd_end(ran, &said) {
            Ok(true) => firmware_updates(&said),
            Ok(false) => Vec::new(),
            Err(why) => return Outcome::Failed(tf("drivers.linux.rereadFailed", &[("why", &why)])),
        };
        let states_before = update_states(&said);
        // Ran without error, to confirm; and what kept the others back.
        let mut ran_ok: Vec<&DriverUpdate> = Vec::new();
        let mut problems: Vec<String> = Vec::new();
        for id in ids {
            let Some(offer) = offers.iter().find(|u| &u.id == id) else {
                problems.push(tf("drivers.linux.noLongerOffered", &[("id", &id)]));
                continue;
            };
            let name = &offer.model;
            // `fwupdmgr update` skips a device with a problem and still ends well.
            if let Some(why) = &offer.blocked {
                problems.push(tf("drivers.linux.notUpdatedWhy", &[("name", &name), ("why", &why)]));
                continue;
            }
            // The daemon asks for permission (polkit) itself; `--json`
            // asks nothing in the terminal and leaves the restart to the user.
            let (ran, said) = run_reading(&self.ctx, &fwupdmgr, &["update", id, "--json", "--assume-yes"], &never, Locale::Fixed);
            let failure = match ran {
                RunEnd::Exited(0) => {
                    ran_ok.push(offer);
                    continue;
                }
                RunEnd::Exited(_) if permission_dismissed(&said) => {
                    if ran_ok.is_empty() {
                        return Outcome::Cancelled(tr("drivers.linux.promptClosedNothing").into());
                    }
                    tf("drivers.linux.promptClosedFor", &[("name", &name)])
                }
                RunEnd::Exited(code) => {
                    let why = fwupd_message(&said).unwrap_or_else(|| tf("drivers.linux.exitCode", &[("code", &code)]));
                    tf("drivers.linux.notUpdated", &[("name", &name), ("why", &why)])
                }
                RunEnd::NotStarted(why) => tf("drivers.linux.notUpdated", &[("name", &name), ("why", &tf("drivers.linux.didNotStart", &[("why", &why)]))]),
                RunEnd::Stopped => tf("drivers.linux.notUpdated", &[("name", &name), ("why", &tr("drivers.linux.stopped"))]),
            };
            problems.push(failure);
            break;
        }
        // An install counts only once the device shows it: its new version,
        // or an update state this install set (waiting for the restart).
        let mut confirmed: Vec<&DriverUpdate> = Vec::new();
        if !ran_ok.is_empty() {
            let (ran, said) = run_reading(&self.ctx, &fwupdmgr, &["get-devices", "--json"], &never, Locale::Fixed);
            let now = if matches!(ran, RunEnd::Exited(0)) { fwupd_devices(&said) } else { Vec::new() };
            for offer in ran_ok {
                let Some(device) = now.iter().find(|d| d.get("DeviceId").and_then(|i| i.as_str()) == Some(offer.id.as_str())) else {
                    problems.push(tf("drivers.linux.mayNotBeUpdated", &[("name", &offer.model)]));
                    continue;
                };
                let version = device.get("Version").and_then(|v| v.as_str()).unwrap_or_default().trim();
                let state = device.get("UpdateState").and_then(|s| s.as_i64());
                let state_set = state != states_before.get(&offer.id).copied().flatten() && matches!(state, Some(UPDATE_PENDING | UPDATE_SUCCESS | UPDATE_NEEDS_REBOOT));
                if version == offer.version || state_set {
                    confirmed.push(offer);
                } else {
                    problems.push(tf("drivers.linux.leftAt", &[("name", &offer.model), ("version", &version)]));
                }
            }
        }
        let mut message = if confirmed.is_empty() { String::new() } else { tn("drivers.linux.installed", confirmed.len() as u64, &[]) };
        for offer in confirmed.iter().filter(|u| u.after == AfterInstall::Shutdown) {
            message = format!("{message} {}", tf("drivers.linux.shutDown", &[("name", &offer.model)]));
        }
        for problem in &problems {
            message = format!("{message} {problem}");
        }
        let restart = confirmed.iter().any(|u| u.after != AfterInstall::Nothing);
        let installed = confirmed.iter().map(|u| u.id.clone()).collect();
        Outcome::Ran(Ran { restore_note: None, restart, value: UpdatesInstalled { installed, message: message.trim().to_string(), error: !problems.is_empty() } })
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
    fn unload(&self, service: &str) -> Outcome<Told> {
        let not = |why: &str| Outcome::Failed(tf("drivers.linux.notUnloaded", &[("service", &service), ("why", &why)]));
        // The rule is checked again on a fresh read: the list may be old.
        let Some(module) = self.kernel().ok().and_then(|list| list.into_iter().find(|m| m.service == service)) else {
            return not(tr("drivers.linux.notLoaded"));
        };
        if let Some(Err(why)) = module.unload_verdict {
            return Outcome::Failed(tf("drivers.linux.notUnloadedBecause", &[("service", &service), ("why", &tr(why))]));
        }
        // Both by their full path in folders only root writes, as Installed
        // Apps finds them: never ones the user's PATH finds first.
        let mut command = match uninstaller::root_command_in(&self.programs, "modprobe", &|_| None) {
            Ok(argv) => argv,
            Err(why) => return not(&format!("{why}.")),
        };
        // pkexec runs modprobe; each word is one argument (no shell), and
        // "--" ends modprobe's options before the module's name.
        command.extend(["-r", "--", service].map(String::from));
        let args: Vec<&str> = command[1..].iter().map(String::as_str).collect();
        let (ran, said) = run_reading(&self.ctx, &command[0], &args, &AtomicBool::new(false), Locale::Fixed);
        let told = |message: String, error: bool| Outcome::Ran(Ran { restore_note: None, restart: false, value: Told { message, error, output: said.clone() } });
        match ran {
            RunEnd::Exited(0) => told(tf("drivers.linux.unloaded", &[("service", &service)]), false),
            // pkexec's own codes: the prompt was dismissed; permission was
            // not granted (or no authentication agent could ask).
            RunEnd::Exited(code) if PkexecRefusal::of(code, &said).is_some() => match PkexecRefusal::of(code, &said) {
                Some(PkexecRefusal::PromptClosed) => Outcome::Cancelled(tr("drivers.linux.passwordClosed").into()),
                refusal => not(&format!("{}.", refusal.map_or("", PkexecRefusal::words))),
            },
            RunEnd::Exited(code) => {
                let last = said.lines().map(str::trim).rev().find(|l| !l.is_empty()).map(|l| l.trim_start_matches("modprobe:").trim().trim_start_matches("FATAL:").trim().trim_end_matches('.').to_string());
                match last {
                    Some(why) => told(tf("drivers.linux.notUnloaded", &[("service", &service), ("why", &format!("{why}."))]), true),
                    None => told(tf("drivers.linux.notUnloadedCode", &[("service", &service), ("code", &code)]), true),
                }
            }
            RunEnd::NotStarted(why) => not(&tf("drivers.linux.pkexecDidNotStart", &[("why", &why)])),
            RunEnd::Stopped => not(tr("drivers.linux.stopped")),
        }
    }
}

// What the add-on says on Linux. The devices and the loaded kernel modules are read, so
// the words name no system's facility and promise no updates; the other
// lists say "not on this system" through the availability wording.

/// What the add-on does, in English (the catalog's text of [`DESCRIPTION_KEY`]).
#[cfg(test)]
pub const DESCRIPTION: &str = "Installed drivers and their versions.";
/// What the add-on does: its catalog key.
pub const DESCRIPTION_KEY: &str = "drivers.description.linux";

/// Unloading a module asks for administrator rights through pkexec;
/// firmware updates come from fwupd, whose list is refreshed from the
/// internet when the user checks, and its daemon asks for permission to
/// install.
pub fn requirements() -> crate::addons::Requirements {
    crate::addons::Requirements { admin: true, network: true, programs: &["fwupdmgr", "pkexec", "modprobe"], ..crate::addons::Requirements::default() }
}

/// The Drivers page's words on Linux: they name no system's facility. The
/// driver updates here are firmware updates from fwupd, which match no
/// listed driver. Linux has no driver store and no placeholder date: those
/// words are never drawn.
pub const WORDS: super::page::PageWords = super::page::PageWords {
    builtin_tab: "drivers.sys.builtinTab.linux",
    ready_headline: "drivers.sys.readyHeadline.linux",
    install_confirm: "drivers.sys.installConfirm.linux",
    installing: "drivers.sys.installing.linux",
    kernel_drivers_tile: "drivers.sys.kernelDriversTile.linux",
    kernel_third_party_tile: "drivers.sys.kernelThirdPartyTile.linux",
    kernel_reading: "drivers.sys.kernelReading.linux",
    nothing_reported: "drivers.sys.nothingReported.linux",
    store_nothing_reported: "drivers.sys.storeNothingReported.linux",
    store_inbox_note: "drivers.sys.storeInboxNote.linux",
    store_strip_note: "drivers.sys.storeStripNote.linux",
    shipped_with_system: None,
    driver_row: "drivers.sys.driverRow.linux",
    no_driver: Some("drivers.sys.noDriver.linux"),
    update_column: "drivers.sys.updateColumn.linux",
    restart_to_finish: "drivers.sys.restartToFinish.linux",
    admin_prompt: "drivers.sys.adminPrompt.linux",
    unload_asked: "drivers.sys.unloadAsked.linux",
    updates: super::page::UpdateWords {
        check_on_open: "drivers.sys.checkOnOpen.linux",
        select_hint: "drivers.sys.selectHint.linux",
        all_up_to_date: "drivers.sys.allUpToDate.linux",
        check_explained: "drivers.sys.checkExplained.linux",
        searches: "drivers.sys.searches.linux",
        download_from: "drivers.sys.downloadFrom.linux",
        also_offers: "drivers.sys.alsoOffers.linux",
        older_offer: "drivers.sys.olderOffer.linux",
        not_compared: "drivers.sys.notCompared.linux",
        newer_available: "drivers.sys.newerAvailable.linux",
        older_than_this: "drivers.sys.olderThanThis.linux",
        nothing_newer: "drivers.sys.nothingNewer.linux",
        offered_column: "drivers.sys.offeredColumn.linux",
        maker_first: "drivers.sys.makerFirst.linux",
        maker_may: "drivers.sys.makerMay.linux",
        older_confirm: "drivers.sys.olderConfirm.linux",
        details_line: "drivers.sys.detailsLine.linux",
        not_checked: "drivers.sys.notChecked.linux",
        install_title: "drivers.sys.installTitle.linux",
        install_warning: Some("drivers.sys.installWarning.linux"),
    },
};

/// The engine's words on Linux: they name no system's facility. Linux
/// offers only Unload and firmware updates here, so most are never shown.
pub const ENGINE: super::engine::EngineWords = super::engine::EngineWords {
    searching: "drivers.sys.searching.linux",
    search_failed: "drivers.sys.searchFailed.linux",
    confirm_prompt: "drivers.sys.confirmPrompt.linux",
    started_at_boot: "drivers.sys.startedAtBoot.linux",
    unload_asks_rights: "drivers.sys.unloadAsksRights.linux",
    enable_consequence: "drivers.sys.enableConsequence.linux",
    rollback_consequence: "drivers.sys.rollbackConsequence.linux",
    system_restarts: "drivers.sys.systemRestarts.linux",
    ships_with_system: "drivers.sys.shipsWithSystem.linux",
};

/// The Security band: nothing is read yet and there is no settings page to
/// open, so it has no link.
pub const SECURITY: super::engine::SecurityWords = super::engine::SecurityWords {
    first: "drivers.sys.first.linux",
    second: "drivers.sys.second.linux",
    both_unreadable: "drivers.sys.bothUnreadable.linux",
    first_unreadable: "drivers.sys.firstUnreadable.linux",
    second_unreadable: "drivers.sys.secondUnreadable.linux",
    first_off: "drivers.sys.firstOff.linux",
    second_off: "drivers.sys.secondOff.linux",
    link: None,
    read_only: "drivers.sys.readOnly.linux",
};

#[cfg(test)]
mod tests;
