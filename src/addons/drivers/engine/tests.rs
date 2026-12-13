//! The engine's tests: tool actions, jobs, installs and store packages.

use super::*;
use crate::addons::drivers::action::{Outcome, PackageRuns, Ran, UpdatesInstalled};
use crate::addons::drivers::store::PackageRun;
use crate::addons::drivers::fake::Asked;
use crate::addons::drivers::SystemAdapter;

mod installs;
mod packages;

/// What an adapter says for a prompt the user dismissed.
const CANCELLED_TEXT: &str = "Cancelled at the prompt: nothing was changed.";

#[test]
fn hardware_id_match_ignores_case() {
    let d = DeviceDriver { hardware_ids: vec![r"USB\VID_0B95&PID_1790&REV_0200".into()], ..Default::default() };
    assert!(d.matches(r"usb\vid_0b95&pid_1790&rev_0200"));
    assert!(!d.matches(""));
}

#[test]
fn compares_versions_then_dates() {
    assert_eq!(compare_driver("4.20.2.0", "", "4.22.1.0", ""), Some(false));
    assert_eq!(compare_driver("1.0.4.55794", "", "1.0.4.7057", ""), Some(true));
    assert_eq!(compare_driver("10.1", "", "10.1.0.0", ""), Some(false));
    assert_eq!(compare_driver("", "2026-10-12", "", "2025-01-01"), Some(true));
    assert_eq!(compare_driver("", "", "1.0", ""), None);
}

fn wait_until_idle(hub: &Hub) {
    for _ in 0..1000 {
        let st = hub.lock();
        if st.busy.is_none() && !st.listing {
            return;
        }
        drop(st);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the job did not finish");
}

// ------------------------------------------- tool actions (#212)

const ID: &str = r"PCI\VEN_10DE&DEV_2504\4&1A2B3C&0&0008";

/// What the adapter answers for a tool action that ran.
fn told(message: &str, error: bool, output: &str, restart: bool, restore_note: Option<&str>) -> Outcome<Told> {
    let value = Told { message: message.into(), error, output: output.into() };
    Outcome::Ran(Ran { restore_note: restore_note.map(str::to_string), restart, value })
}

fn asked_device(action: DeviceAction, restore_point: bool) -> Asked {
    Asked::DeviceAction { action, instance_id: ID.into(), restore_point }
}

/// Sets what every tool action answers.
fn answer_every_tool(adapter: &Counting, outcome: Outcome<Told>) {
    adapter.actions.answer_install_package(outcome.clone());
    adapter.actions.answer_device_action(outcome.clone());
    adapter.actions.answer_scan_hardware(outcome.clone());
    adapter.actions.answer_unload(outcome);
}

/// Every tool action, each by its own entry point, and what it asks.
fn every_tool_action() -> Vec<(&'static str, fn(&Hub), Asked)> {
    vec![
        ("package install", |h| h.install_inf_with(r"C:\pkg\a.inf".into(), true), Asked::InstallPackage { path: r"C:\pkg\a.inf".into(), restore_point: true }),
        ("disable", |h| h.device_action_with(DeviceAction::Disable, ID.into(), false), asked_device(DeviceAction::Disable, false)),
        ("enable", |h| h.device_action_with(DeviceAction::Enable, ID.into(), true), asked_device(DeviceAction::Enable, true)),
        ("restart", |h| h.device_action_with(DeviceAction::Restart, ID.into(), true), asked_device(DeviceAction::Restart, true)),
        ("rollback", |h| h.device_action_with(DeviceAction::Rollback, ID.into(), true), asked_device(DeviceAction::Rollback, true)),
        ("scan", |h| h.scan(), Asked::ScanHardware),
        ("unload", |h| h.unload("beep".into()), Asked::Unload { service: "beep".into() }),
    ]
}

#[test]
fn each_tool_action_asks_the_adapter_for_its_family_and_target_and_shows_what_it_told() {
    for (name, start, asked) in every_tool_action() {
        let (hub, runner, adapter) = install_hub();
        let before = reads(&adapter);
        answer_every_tool(&adapter, told("Done.", false, "pnputil said ok", false, None));
        start(&hub);
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [asked], "{name}");
        assert!(runner.launches().is_empty(), "{name}: the engine runs no script of its own");
        let st = hub.lock();
        assert_eq!(st.message, Some(("Done.".to_string(), false)), "{name}");
        assert_eq!(st.output, "pnputil said ok", "{name}: the tool's text is shown");
        assert!(!st.reboot_required, "{name}");
        drop(st);
        crate::addons::until("the list is read again", || reads(&adapter) == before + 1);
    }
}

#[test]
fn a_tool_action_that_ran_shows_its_restore_note_and_a_needed_restart() {
    let (hub, _, adapter) = install_hub();
    adapter.actions.answer_device_action(told("Restart Windows to finish.", false, "", true, Some("Restore point created.")));
    hub.device_action_with(DeviceAction::Restart, ID.into(), true);
    wait_until_idle(&hub);
    let st = hub.lock();
    assert_eq!(st.message, Some(("Restore point created. Restart Windows to finish.".to_string(), false)));
    assert!(st.reboot_required, "the restart the adapter asked for is shown");
    assert!(st.restore_prompt.is_none());
}

#[test]
fn a_refused_device_action_says_why_and_still_reads_the_list_again() {
    let (hub, _, adapter) = install_hub();
    let before = reads(&adapter);
    adapter.actions.answer_device_action(told("Windows refused: Access is denied.", true, "Access is denied.", false, None));
    hub.device_action_with(DeviceAction::Disable, ID.into(), false);
    wait_until_idle(&hub);
    assert_eq!(hub.lock().message, Some(("Windows refused: Access is denied.".to_string(), true)));
    assert_eq!(hub.lock().output, "Access is denied.");
    crate::addons::until("the list is read again", || reads(&adapter) == before + 1);
}

#[test]
fn a_rollback_without_a_previous_driver_says_so_and_reads_the_list_again() {
    let (hub, _, adapter) = install_hub();
    let before = reads(&adapter);
    adapter.actions.answer_device_action(told("No previous driver is kept for this device.", true, "No more data is available.", false, None));
    hub.device_action_with(DeviceAction::Rollback, ID.into(), false);
    wait_until_idle(&hub);
    assert_eq!(adapter.actions.asked(), [asked_device(DeviceAction::Rollback, false)]);
    assert_eq!(hub.lock().message, Some(("No previous driver is kept for this device.".to_string(), true)));
    crate::addons::until("the list is read again", || reads(&adapter) == before + 1);
}

#[test]
fn a_tool_action_that_could_not_start_a_dismissed_prompt_or_no_such_action_changes_nothing() {
    for (outcome, message) in [
        (Outcome::Failed("PowerShell finished without a result.".into()), ("PowerShell finished without a result.", true)),
        (Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()), (crate::i18n::t(CANCELLED_TEXT), false)),
        (Outcome::Unsupported, (crate::i18n::t(UNSUPPORTED_TEXT), true)),
    ] {
        for (name, start, _) in every_tool_action() {
            let (hub, _, adapter) = install_hub();
            hub.lock().output = "the last tool text".into();
            let before = reads(&adapter);
            answer_every_tool(&adapter, outcome.clone());
            start(&hub);
            wait_until_idle(&hub);
            let st = hub.lock();
            assert_eq!(st.message, Some((message.0.to_string(), message.1)), "{name}: {outcome:?}");
            assert_eq!(st.output, "the last tool text", "{name}: {outcome:?}: the last output stays");
            assert!(!st.reboot_required && st.restore_prompt.is_none(), "{name}: {outcome:?}");
            drop(st);
            std::thread::sleep(std::time::Duration::from_millis(30));
            assert_eq!(reads(&adapter), before, "{name}: {outcome:?}: nothing changed, so no re-read");
        }
    }
}

#[test]
fn a_refused_restore_point_stops_a_package_install_or_device_action_and_continuing_asks_again_without_one() {
    type Start = fn(&Hub);
    let jobs: Vec<(&str, Start, Redo, Asked, Asked)> = vec![
        (
            "package install",
            |h| h.install_inf_with(r"C:\pkg\a.inf".into(), true),
            Redo::Inf(r"C:\pkg\a.inf".into()),
            Asked::InstallPackage { path: r"C:\pkg\a.inf".into(), restore_point: true },
            Asked::InstallPackage { path: r"C:\pkg\a.inf".into(), restore_point: false },
        ),
        ("restart", |h| h.device_action_with(DeviceAction::Restart, ID.into(), true), Redo::Device(DeviceAction::Restart, ID.into()), asked_device(DeviceAction::Restart, true), asked_device(DeviceAction::Restart, false)),
        ("rollback", |h| h.device_action_with(DeviceAction::Rollback, ID.into(), true), Redo::Device(DeviceAction::Rollback, ID.into()), asked_device(DeviceAction::Rollback, true), asked_device(DeviceAction::Rollback, false)),
    ];
    for (name, start, redo, first, again) in jobs {
        let (hub, _, adapter) = install_hub();
        let before = reads(&adapter);
        answer_every_tool(&adapter, Outcome::RestoreRefused("Windows already created a restore point in the last 24 hours.".into()));
        start(&hub);
        wait_until_idle(&hub);
        {
            let st = hub.lock();
            assert_eq!(st.restore_prompt, Some(RestorePrompt { reason: "Windows already created a restore point in the last 24 hours.".into(), redo }), "{name}");
            assert_eq!(st.message, None, "{name}: the change did not run, so no outcome");
        }
        assert_eq!(reads(&adapter), before, "{name}: nothing changed, so no re-read");

        answer_every_tool(&adapter, told("Done.", false, "", false, None));
        hub.continue_without_restore();
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [first, again], "{name}");
        assert!(hub.lock().restore_prompt.is_none(), "{name}");
        assert_eq!(hub.lock().message, Some(("Done.".to_string(), false)), "{name}");
    }
}

#[test]
fn cancelling_after_a_refused_restore_point_for_a_package_install_asks_nothing_more() {
    let (hub, _, adapter) = install_hub();
    adapter.actions.answer_install_package(Outcome::RestoreRefused("System Restore is off on drive C:.".into()));
    hub.install_inf_with(r"C:\pkg\a.inf".into(), true);
    wait_until_idle(&hub);
    assert!(hub.lock().restore_prompt.is_some());
    hub.cancel_restore();
    wait_until_idle(&hub);
    assert_eq!(adapter.actions.asked().len(), 1, "no second ask");
    let st = hub.lock();
    assert!(st.restore_prompt.is_none());
    assert_eq!(st.message, Some(("Cancelled: nothing was changed.".to_string(), false)));
}

/// Every job a user can start, each by its own entry point; the flag
/// tells whether it launches the elevated runner.
fn every_job() -> Vec<(&'static str, fn(&Hub), bool)> {
    vec![
        ("install", |h| h.install(vec!["id-1".into()]), true),
        ("install from an INF file", |h| h.install_inf(r"C:\d\a.inf".into()), true),
        ("scan", |h| h.scan(), true),
        ("unload", |h| h.unload("beep".into()), true),
        ("remove", |h| h.remove_packages(vec!["oem1.inf".into()], false), true),
        ("remove old", |h| h.remove_old(false), true),
        ("remove forced", |h| h.remove_forced("oem3.inf".into(), false), true),
        ("backup", |h| h.back_up(None, r"D:\B\Drivers".into()), true),
        ("device action", |h| h.device_action_with(DeviceAction::Disable, ID.into(), false), true),
        ("rollback", |h| h.device_action_with(DeviceAction::Rollback, ID.into(), false), true),
        ("hash", |h| h.hash_file(r"C:\no\such\file.sys".into(), HashFor::VirusTotal), false),
    ]
}

#[test]
fn a_rollback_gets_the_same_stronger_warning_as_a_disable_on_protected_classes() {
    for class in ["DiskDrive", "Display", "System"] {
        assert_eq!(strong_warning(DeviceAction::Rollback, class), strong_warning(DeviceAction::Disable, class), "{class}");
        assert!(strong_warning(DeviceAction::Rollback, class).is_some());
    }
    assert_eq!(strong_warning(DeviceAction::Rollback, "Net"), None);
}


#[test]
fn a_dismissed_prompt_reads_the_list_again_for_no_elevated_job() {
    for (name, start, elevated) in every_job().into_iter().filter(|j| j.2) {
        let (hub, runner, adapter) = store_hub();
        let before = reads(&adapter);
        runner.answer(crate::platform::elevation_cancelled());
        adapter.actions.answer_install_updates(Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()));
        adapter.actions.answer_remove_packages(Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()));
        adapter.actions.answer_export_packages(Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()));
        answer_every_tool(&adapter, Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()));
        start(&hub);
        wait_until_idle(&hub);
        assert!(elevated && started(&runner, &adapter), "{name}: it asked for the prompt");
        assert_eq!(reads(&adapter), before, "{name}: the list is not read again");
        assert_eq!(hub.lock().message, Some((crate::i18n::t(CANCELLED_TEXT).to_string(), false)), "{name}: told as cancelled, not as a failure");
    }
}

#[test]
fn a_pending_service_state_is_not_told_as_not_loaded() {
    for code in 2..=7u32 {
        let d = KernelDriver { running: false, state_code: Some(code), start_code: Some(3), ..Default::default() };
        assert_ne!(d.unload_note(true).1, "Not loaded.", "state {code}");
    }
    let stopped = KernelDriver { running: false, state_code: Some(1), start_code: Some(3), ..Default::default() };
    assert_eq!(stopped.unload_note(true), (false, "Not loaded."));
    let unread = KernelDriver { running: false, state_code: None, ..Default::default() };
    assert_eq!(unread.unload_note(true), (false, "Not loaded."), "no state read: only a running service is loaded");
}

#[test]
fn a_second_job_while_one_runs_starts_nothing_and_says_so() {
    for (name, start, _) in every_job().into_iter().filter(|j| j.2) {
        let (hub, runner, adapter) = store_hub();
        hub.lock().busy = Some("Installing\u{2026}".into());
        start(&hub);
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!(!started(&runner, &adapter), "{name}: nothing starts while another job holds the page");
        let st = hub.lock();
        assert!(st.busy_refused, "{name}: the user is told");
        assert_eq!(st.message, None, "{name}: the last outcome is kept");
        assert_eq!(st.busy.as_deref(), Some("Installing\u{2026}"), "{name}: the running job is not affected");
    }
    assert_eq!(crate::i18n::t(BUSY_TEXT), "Another driver job is running. Wait for it to finish.");
}

/// A file of `size` zero bytes in the temp folder, and its SHA-256.
fn zero_file(name: &str, size: usize) -> String {
    let path = std::env::temp_dir().join(format!("upcm-tfix-{}-{name}", std::process::id()));
    std::fs::write(&path, vec![0u8; size]).unwrap();
    path.to_string_lossy().to_string()
}

fn hashed_within_a_few_seconds(hub: &Hub) -> Option<Hashed> {
    for _ in 0..200 {
        if let Some(h) = hub.take_hashed() {
            return Some(h);
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    None
}

#[test]
fn hashing_a_file_is_not_a_job_it_neither_waits_for_one_nor_blocks_one() {
    // Not blocked by a running job, and it does not say another job runs.
    let (hub, runner, _) = install_hub();
    hub.lock().busy = Some("Installing\u{2026}".into());
    hub.hash_file(zero_file("while-busy", 10), HashFor::Copy);
    let hashed = hashed_within_a_few_seconds(&hub).expect("hashed while a job runs");
    assert!(hashed.result.is_ok(), "{hashed:?}");
    assert_eq!(hub.lock().busy.as_deref(), Some("Installing\u{2026}"), "the running job is not affected");
    assert_eq!(hub.lock().message, None, "no refusal is told");
    assert!(runner.launches().is_empty());

    // Not blocking: a job asked for while a big file is hashed starts.
    let (hub, _, adapter) = install_hub();
    hub.hash_file(zero_file("big", 16 * 1024 * 1024), HashFor::VirusTotal);
    assert_eq!(hub.lock().busy, None, "hashing does not hold the page");
    hub.scan();
    wait_until_idle(&hub);
    assert_eq!(adapter.actions.asked(), [Asked::ScanHardware], "the scan started");
    assert!(!hub.lock().busy_refused, "and was not refused");
    assert!(hashed_within_a_few_seconds(&hub).is_some());
}

#[test]
fn a_streamed_hash_is_the_hash_of_the_whole_file() {
    let (hub, _, _) = install_hub();
    let path = zero_file("abc", 0);
    std::fs::write(&path, b"abc").unwrap();
    hub.hash_file(path, HashFor::Copy);
    let hashed = hashed_within_a_few_seconds(&hub).unwrap();
    assert_eq!(hashed.result, Ok("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".to_string()));
    // More than one 64 KiB piece, and a size that is no multiple of a block.
    let path = zero_file("long", 200_000);
    hub.hash_file(path, HashFor::Copy);
    let streamed = hashed_within_a_few_seconds(&hub).unwrap().result.unwrap();
    assert_eq!(streamed, crate::platform::sha256_hex(&vec![0u8; 200_000]));
    hub.hash_file(r"C:\no\such\file.sys".into(), HashFor::Copy);
    let missing = hashed_within_a_few_seconds(&hub).unwrap().result.unwrap_err();
    assert!(missing.starts_with(r"Could not read C:\no\such\file.sys: "), "{missing}");
}

#[test]
fn continuing_without_a_restore_point_is_a_job_too() {
    let (hub, runner, adapter) = install_hub();
    hub.lock().restore_prompt = Some(RestorePrompt { reason: "x".into(), redo: Redo::Updates(vec!["id-1".into()]) });
    hub.lock().busy = Some("Installing\u{2026}".into());
    hub.continue_without_restore();
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert!(!started(&runner, &adapter));
    assert!(hub.lock().busy_refused);
}

#[test]
fn every_job_still_starts_when_nothing_runs_and_the_busy_notice_goes() {
    for (name, start, launches) in every_job() {
        let (hub, runner, adapter) = store_hub();
        hub.lock().busy_refused = true;
        start(&hub);
        wait_until_idle(&hub);
        // Hashing is not a job: it leaves the refusal alone.
        assert_eq!(hub.lock().busy_refused, !launches, "{name}: an old refusal is not shown for a job that runs");
        assert_eq!(started(&runner, &adapter), launches, "{name}");
    }
}

#[test]
fn protected_classes_are_disk_storage_display_and_system() {
    for class in ["DiskDrive", "SCSIAdapter", "hdc", "Volume", "Display", "System", "Processor"] {
        assert!(protected_kind(class).is_some(), "{class}");
    }
    for class in ["Net", "Mouse", "USB", "Media", "Bluetooth", ""] {
        assert!(protected_kind(class).is_none(), "{class}");
    }
}

#[test]
fn the_stronger_warning_covers_disable_and_restart_but_not_enable() {
    assert_eq!(
        strong_warning(DeviceAction::Disable, "Display").as_deref(),
        Some(format!("This is a display adapter: you may lose your screen or your boot disk until {}.", crate::i18n::t(words().system_restarts))).as_deref()
    );
    assert!(strong_warning(DeviceAction::Restart, "DiskDrive").unwrap().contains("storage device"));
    assert!(strong_warning(DeviceAction::Restart, "System").unwrap().contains("system device"));
    assert_eq!(strong_warning(DeviceAction::Enable, "Display"), None);
    assert_eq!(strong_warning(DeviceAction::Disable, "Net"), None);
}

#[test]
fn a_disabled_device_is_offered_enable_and_the_others_disable() {
    let off = DeviceDriver { problem: 22, ..Default::default() };
    assert_eq!(DeviceAction::toggle_for(&off), DeviceAction::Enable);
    assert_eq!(DeviceAction::toggle_for(&DeviceDriver::default()), DeviceAction::Disable);
}

/// An adapter that only counts its reads, and records the actions asked
/// of it (answering the outcomes a test sets).
#[derive(Default)]
struct Counting {
    reads: std::sync::atomic::AtomicUsize,
    actions: crate::addons::drivers::fake::FakeActions,
}

impl crate::addons::drivers::DriversAdapter for Counting {
    fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Vec::new())
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        Ok(Vec::new())
    }
    fn security(&self) -> crate::addons::drivers::engine::SecurityReading {
        crate::addons::drivers::engine::SecurityReading::unreadable("this adapter does not read the security settings")
    }
    fn store(&self) -> Result<Vec<crate::addons::drivers::store::StorePackage>, String> {
        Err("this adapter does not read the driver store".into())
    }
    fn filters(&self) -> crate::addons::drivers::filters::FilterRead {
        crate::addons::drivers::filters::FilterRead::Failed("this adapter does not list filters".into())
    }
    fn signature(&self, _path: &str) -> crate::addons::drivers::signature::Signature {
        crate::addons::drivers::signature::Signature::CouldNotCheck("this adapter does not check signatures".into())
    }
    crate::addons::drivers::fake::fake_actions!(actions);
}

fn install_hub() -> (Hub, Arc<crate::platform::RecordingRunner>, Arc<Counting>) {
    let (ctx, runner) = AddonContext::recording();
    let adapter = Arc::new(Counting::default());
    let hub = Hub::new(ctx, adapter.clone());
    wait_until_idle(&hub);
    (hub, runner, adapter)
}

/// A job started: it launched a script or asked the adapter for an action.
fn started(runner: &crate::platform::RecordingRunner, adapter: &Counting) -> bool {
    !runner.launches().is_empty() || !adapter.actions.asked().is_empty()
}

fn reads(adapter: &Counting) -> usize {
    adapter.reads.load(std::sync::atomic::Ordering::SeqCst)
}

fn offers(ids: &[&str]) -> Option<Arc<[DriverUpdate]>> {
    Some(ids.iter().map(|id| DriverUpdate { id: id.to_string(), ..Default::default() }).collect())
}

fn offer_ids(hub: &Hub) -> Vec<String> {
    hub.lock().updates.as_ref().map(|u| u.iter().map(|x| x.id.clone()).collect()).unwrap_or_default()
}

/// What the adapter answers for an install that ran.
fn installed(ids: &[&str], message: &str, error: bool, restart: bool, restore_note: Option<&str>) -> Outcome<UpdatesInstalled> {
    let value = UpdatesInstalled { installed: ids.iter().map(|id| id.to_string()).collect(), message: message.into(), error };
    Outcome::Ran(Ran { restore_note: restore_note.map(str::to_string), restart, value })
}

fn asked_install(ids: &[&str], restore_point: bool) -> Asked {
    Asked::InstallUpdates { ids: ids.iter().map(|id| id.to_string()).collect(), restore_point }
}

fn store_pkg(published: &str, original: &str, version: &str, devices: usize) -> StorePackage {
    StorePackage {
        published: published.into(),
        original: original.into(),
        provider: "Acme".into(),
        third_party: true,
        version: version.into(),
        devices: (0..devices).map(|i| super::store::StoreDevice { instance_id: format!("D{i}"), name: format!("Device {i}") }).collect(),
        size: Some(1_048_576),
        ..Default::default()
    }
}

/// oem1 old, oem2 its newer one, oem3 in use, oem4 a package the
/// adapter says ships with the system.
fn store_hub() -> (Hub, Arc<crate::platform::RecordingRunner>, Arc<Counting>) {
    let (hub, runner, adapter) = install_hub();
    let mut ms = store_pkg("oem4.inf", "m.inf", "1.0", 0);
    ms.provider = "Microsoft".into();
    ms.third_party = false;
    hub.lock().store = vec![store_pkg("oem1.inf", "a.inf", "1.0", 0), store_pkg("oem2.inf", "a.inf", "2.0", 0), store_pkg("oem3.inf", "b.inf", "1.0", 1), ms].into();
    (hub, runner, adapter)
}

fn asked_remove(names: &[&str], force: bool, restore_point: bool) -> Asked {
    Asked::RemovePackages { names: names.iter().map(|n| n.to_string()).collect(), force, restore_point }
}

fn asked_export(names: &[&str], folder: &str) -> Asked {
    Asked::ExportPackages { names: names.iter().map(|n| n.to_string()).collect(), folder: folder.into() }
}

/// What the adapter answers for a store job that ran: each package done
/// (`None`) or not, with the system's reason.
fn package_runs(runs: &[(&str, Option<&str>)], restart: bool, restore_note: Option<&str>) -> Outcome<PackageRuns> {
    let value = runs.iter().map(|(name, why)| PackageRun { name: name.to_string(), result: why.map_or(Ok(()), |w| Err(w.to_string())) }).collect();
    Outcome::Ran(Ran { restore_note: restore_note.map(str::to_string), restart, value: Ok(value) })
}

#[test]
#[ignore]
fn lists_this_pc() {
    let devices = SystemAdapter::from_context(&AddonContext::system(crate::availability::Availability::this_system())).devices().expect("devices listed");
    let kernel = SystemAdapter::from_context(&AddonContext::system(crate::availability::Availability::this_system())).kernel().expect("driver services listed");
    let present = devices.iter().filter(|d| d.present).count();
    println!("devices with a driver: {} ({} present)", devices.len(), present);
    for d in devices.iter().filter(|d| d.present && d.third_party()).take(12) {
        println!("  {:<45} {:<12} {:<22} {} {}", d.name, d.class, d.provider, d.version, d.date);
    }
    let loaded = kernel.iter().filter(|k| k.running).count();
    let sized = kernel.iter().filter(|k| k.image_size.is_some()).count();
    let mem: u64 = kernel.iter().filter_map(|k| k.image_size).sum();
    println!("kernel drivers: {} ({} loaded, {} with size, {} MB)", kernel.len(), loaded, sized, mem / 1_048_576);
    for k in kernel.iter().filter(|k| k.running).take(5) {
        println!("  {:<40} {:<10} {:<8} {:<14} {:<22} idx={:?} size={:?}", k.display, k.service, k.start_type, k.version, k.vendor, k.load_index, k.image_size);
    }
    assert!(present > 10);
    assert!(loaded > 10);
}

/// Asks this system's adapter for updates (Windows Update: 10–60 s):
/// `cargo test -- --ignored --nocapture`.
#[test]
#[ignore]
fn checks_windows_update() {
    let devices = SystemAdapter::from_context(&AddonContext::system(crate::availability::Availability::this_system())).devices().expect("devices listed");
    let adapter = SystemAdapter::from_context(&AddonContext::system(crate::availability::Availability::this_system()));
    let crate::addons::drivers::action::Search::Found(mut list) = adapter.search_updates(&AtomicBool::new(false)) else { panic!("search ok") };
    match_updates(&devices, &mut list);
    println!("updates: {}", list.len());
    for u in &list {
        let dev = u.device.as_ref().and_then(|id| devices.iter().find(|d| &d.instance_id == id));
        println!("  {} | offered {} | device {:?} installed {:?} | newer {:?}", u.title, u.version, dev.map(|d| &d.name), dev.map(|d| &d.version), u.newer);
    }
}
