//! Tests for `crate::addons::drivers::windows_actions`.

use super::*;
use crate::addons::drivers::store::PackageRun;
use crate::platform::{AddonContext, Launch, RecordingRunner, When};
use std::sync::Arc;

fn runner() -> Arc<RecordingRunner> {
    AddonContext::recording().1
}

/// The runner answers the first launch with this JSON result, written
/// to the file PowerShell is given after `-Out`.
pub(super) fn answering(result: serde_json::Value) -> Arc<RecordingRunner> {
    let runner = runner();
    runner.prepare_file(When::Nth(0), "-Out", 0, &result.to_string());
    runner
}

/// One PowerShell job as the runner was asked to run it: with
/// administrator rights or not, its script and its named arguments.
#[derive(Debug, PartialEq)]
pub(super) struct Job {
    elevated: bool,
    script: String,
    args: Vec<(String, String)>,
}

pub(super) fn job(script: &str, args: &[(&str, &str)], elevated: bool) -> Job {
    Job { elevated, script: script.into(), args: args.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() }
}

/// Runs `action` with `runner` and returns its outcome and the one job
/// it ran, read from the run (or elevated run) of the PowerShell
/// program the runner recorded; the script is read while PowerShell
/// "runs", since it is deleted afterwards.
pub(super) fn with_job<T: Send + 'static>(runner: Arc<RecordingRunner>, action: impl FnOnce(&dyn ProcessRunner) -> T + Send + 'static) -> (T, Job) {
    runner.hold();
    let worker = {
        let runner = runner.clone();
        std::thread::spawn(move || action(runner.as_ref()))
    };
    runner.wait_for(1);
    let launches = runner.launches();
    let (elevated, program, args) = match &launches[..] {
        [Launch::Run { program, args, .. }] => (false, program.clone(), args.clone()),
        [Launch::RunElevated { program, args }] => (true, program.clone(), args.clone()),
        other => panic!("one PowerShell run expected, got {other:?}"),
    };
    let script = std::fs::read_to_string(&args[7]);
    runner.release();
    let outcome = worker.join().unwrap();
    assert_eq!(program, "powershell.exe");
    assert_eq!(args[..7], ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"]);
    assert_eq!(args[8], "-Out");
    let script = script.expect("the script is written while PowerShell runs");
    let named = args[10..].chunks(2).map(|kv| (kv[0].trim_start_matches('-').to_string(), kv[1].clone())).collect();
    (outcome, Job { elevated, script: script.trim_start_matches('\u{feff}').into(), args: named })
}

fn ran<T>(value: T, restart: bool) -> Outcome<T> {
    Outcome::Ran(Ran { restore_note: None, restart, value })
}

fn told(message: &str, error: bool, output: &str) -> Told {
    Told { message: message.into(), error, output: output.into() }
}

fn tool_done(code: i64, output: &str) -> serde_json::Value {
    serde_json::json!({ "ok": true, "error": "", "code": code, "output": output })
}

// ------------------------------------------------------------ search

#[test]
fn a_search_runs_the_search_script_with_normal_rights_and_reads_each_update_with_its_version() {
    let runner = answering(serde_json::json!({ "ok": true, "error": "", "updates": [
        { "Id": "u1", "Title": "ASIX Net Driver Update (4.20.2.0)", "HardwareId": "USB\\VID_0B95", "Provider": "ASIX", "BrowseOnly": true }
    ] }));
    let (search, ran) = with_job(runner, |ps| search_updates(ps, &AtomicBool::new(false)));
    let Search::Found(found) = search else { panic!("found") };
    assert_eq!(ran, job(SEARCH_SCRIPT, &[], false));
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].id.as_str(), found[0].version.as_str(), found[0].hardware_id.as_str()), ("u1", "4.20.2.0", "USB\\VID_0B95"));
    assert!(found[0].browse_only);
}

#[test]
fn version_in_title() {
    assert_eq!(version_from_title("ASIX Net Driver Update (4.20.2.0)"), "4.20.2.0");
    assert_eq!(version_from_title("Intel - System - 10.1.1.42"), "10.1.1.42");
    assert_eq!(version_from_title("Realtek Semiconductor Corp. - Extension"), "");
}

#[test]
fn a_search_with_no_updates_finds_an_empty_list() {
    let runner = answering(serde_json::json!({ "ok": true, "error": "", "updates": [] }));
    assert!(matches!(search_updates(runner.as_ref(), &AtomicBool::new(false)), Search::Found(found) if found.is_empty()));
}

#[test]
fn the_search_script_asks_windows_update_for_driver_updates_not_installed() {
    assert!(SEARCH_SCRIPT.starts_with("param([string]$Out)"));
    assert!(SEARCH_SCRIPT.contains("CreateUpdateSearcher().Search(\"IsInstalled=0 and Type='Driver'\")"));
}

#[test]
fn a_search_windows_update_refuses_or_that_cannot_start_is_a_failure() {
    let runner = answering(serde_json::json!({ "ok": false, "error": "0x8024402c", "updates": [] }));
    assert!(matches!(search_updates(runner.as_ref(), &AtomicBool::new(false)), Search::Failed(e) if e == "0x8024402c"));
    let runner = super::tests::runner();
    runner.answer("PowerShell is missing");
    assert!(matches!(search_updates(runner.as_ref(), &AtomicBool::new(false)), Search::Failed(e) if e == "PowerShell is missing"));
}

#[test]
fn a_running_search_ends_when_the_add_on_halts() {
    let runner = runner();
    runner.hold();
    let halt = Arc::new(AtomicBool::new(false));
    let search = {
        let (runner, halt) = (runner.clone(), halt.clone());
        std::thread::spawn(move || search_updates(runner.as_ref(), &halt))
    };
    runner.wait_for(1);
    halt.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(matches!(search.join().unwrap(), Search::Failed(e) if e == crate::platform::STOPPED));
    assert_eq!(runner.stopped(), 1, "the search's PowerShell was ended");
    assert!(matches!(&runner.launches()[..], [Launch::Run { program, .. }] if program == "powershell.exe"));
}

// -------------------------------------------- the elevated skeleton

#[test]
fn a_dismissed_administrator_prompt_is_cancelled_and_a_launch_failure_is_a_failure() {
    let runner = runner();
    runner.answer(crate::platform::elevation_cancelled());
    assert_eq!(scan_hardware(runner.as_ref()), Outcome::Cancelled("Cancelled at the Windows prompt: nothing was changed.".into()));
    assert_eq!(install_updates(runner.as_ref(), &["u1".into()], true), Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()));
    let runner = super::tests::runner();
    runner.answer("The system cannot find the file specified.");
    assert_eq!(unload(runner.as_ref(), "acme"), Outcome::Failed("The system cannot find the file specified.".into()));
}

#[test]
fn a_restore_point_runs_in_front_of_the_change_in_the_same_elevated_job() {
    let runner = answering(serde_json::json!({ "ok": true, "ran": true, "code": 0, "output": "Added.", "steps": { "restore-point": { "state": "created", "drive": "C:" } } }));
    let (outcome, ran_job) = with_job(runner, |ps| install_package(ps, r"C:\drv\x.inf", true));
    assert_eq!(ran_job, job(&with_restore_point(TOOL_SCRIPT), &[("Mode", "inf"), ("Arg", r"C:\drv\x.inf"), ("Steps", "restore-point,inf")], true));
    assert_eq!(outcome, Outcome::Ran(Ran { restore_note: Some("Restore point created.".into()), restart: false, value: told("Driver package installed.", false, "Added.") }));
}

#[test]
fn a_restore_point_that_could_not_be_made_refuses_the_change_and_says_why() {
    for (step, why) in [
        (serde_json::json!({ "state": "off", "drive": "D:" }), "System Restore is off on drive D:."),
        (serde_json::json!({ "state": "recent" }), "Windows already created a restore point in the last 24 hours."),
        (serde_json::json!({ "state": "failed", "error": "Access denied" }), "The restore point could not be created: Access denied"),
        (serde_json::json!({ "state": "failed" }), "The restore point could not be created."),
    ] {
        let runner = answering(serde_json::json!({ "ok": true, "ran": false, "steps": { "restore-point": step } }));
        let outcome = device_action(runner.as_ref(), DeviceAction::Disable, "PCI\\X", true);
        assert_eq!(outcome, Outcome::RestoreRefused(why.into()));
    }
}

#[test]
fn the_restore_point_step_is_spliced_after_the_param_line_and_its_result_is_kept() {
    let script = with_restore_point(TOOL_SCRIPT);
    let mut lines = script.lines();
    assert_eq!(lines.next(), Some("param([string]$Out, [string]$Steps, [string]$Mode, [string]$Arg)"));
    assert_eq!(lines.next(), Some("$stepResults = [ordered]@{}"));
    assert!(script.contains("Checkpoint-Computer") && script.contains("-RestorePointType DEVICE_DRIVER_INSTALL"));
    assert!(script.contains("$res['steps'] = $stepResults; ConvertTo-Json -InputObject $res"));
    assert!(script.find("Checkpoint-Computer") < script.find("$pnputil /add-driver"), "the restore point comes first");
}

// --------------------------------------------------- install updates

#[test]
fn installing_updates_runs_the_install_script_elevated_with_the_ids_and_reads_each_result() {
    let runner = answering(serde_json::json!({ "ok": true, "error": "", "reboot": true, "items": [
        { "Id": "a", "Title": "A", "Code": 2, "HResult": 0 },
        { "Id": "b", "Title": "B", "Code": 4, "HResult": -2145124318 },
        { "Id": "c", "Title": "C", "Code": 5, "HResult": 0 }
    ] }));
    let (outcome, ran_job) = with_job(runner, |ps| install_updates(ps, &["a".into(), "b".into(), "c".into()], false));
    assert_eq!(ran_job, job(INSTALL_SCRIPT, &[("Ids", "a,b,c")], true));
    let value = UpdatesInstalled { installed: vec!["a".into()], message: "Installed 1; failed: B (0x80240022), C (aborted)".into(), error: true };
    assert_eq!(outcome, ran(value, true));
}

#[test]
fn installed_updates_say_how_many_and_how_many_had_errors() {
    let runner = answering(serde_json::json!({ "ok": true, "reboot": false, "items": [{ "Id": "a", "Code": 2 }, { "Id": "b", "Code": 3 }] }));
    let value = UpdatesInstalled { installed: vec!["a".into(), "b".into()], message: "Installed 2 driver updates (1 with errors).".into(), error: false };
    assert_eq!(install_updates(runner.as_ref(), &["a".into(), "b".into()], false), ran(value, false));
    let runner = answering(serde_json::json!({ "ok": false, "error": "Windows Update no longer offers the selected updates." }));
    let value = UpdatesInstalled { installed: Vec::new(), message: "Install failed: Windows Update no longer offers the selected updates.".into(), error: true };
    assert_eq!(install_updates(runner.as_ref(), &["a".into()], false), ran(value, false));
}

#[test]
fn one_installed_update_is_singular_and_an_install_that_could_not_start_is_a_failure() {
    let runner = answering(serde_json::json!({ "ok": true, "items": [{ "Id": "a", "Title": "A", "Code": 2, "HResult": 0 }] }));
    let value = UpdatesInstalled { installed: vec!["a".into()], message: "Installed 1 driver update.".into(), error: false };
    assert_eq!(install_updates(runner.as_ref(), &["a".into()], false), ran(value, false));
    let runner = super::tests::runner();
    runner.answer("PowerShell finished without a result.");
    assert_eq!(install_updates(runner.as_ref(), &["a".into()], false), Outcome::Failed("PowerShell finished without a result.".into()));
}

#[test]
fn the_install_script_looks_the_identity_up_and_searches_all_again_only_for_one_no_longer_valid() {
    let direct = INSTALL_SCRIPT.find("UpdateID='$id'").expect("a lookup by identity");
    let all = INSTALL_SCRIPT.find("Type='Driver'").expect("the full search");
    assert!(direct < all, "the identity comes first");
    assert!(INSTALL_SCRIPT.contains("if ($missing.Count -gt 0)"), "the full search only runs for what was not found");
    assert!(INSTALL_SCRIPT.contains("Windows Update no longer offers the selected updates."), "the failure message is unchanged");
}

#[test]
fn installing_updates_with_a_restore_point_names_both_steps() {
    let runner = answering(serde_json::json!({ "ok": true, "ran": true, "reboot": false, "items": [], "steps": { "restore-point": { "state": "created" } } }));
    let (_, ran_job) = with_job(runner, |ps| install_updates(ps, &["a".into()], true));
    assert_eq!(ran_job, job(&with_restore_point(INSTALL_SCRIPT), &[("Ids", "a"), ("Steps", "restore-point,install-updates")], true));
}

// ------------------------------------------------- tool script jobs

#[test]
fn a_driver_package_is_added_with_the_tool_script_and_its_codes_are_told() {
    let runner = answering(tool_done(259, "No newer"));
    let (outcome, ran_job) = with_job(runner, |ps| install_package(ps, r"C:\drv", false));
    assert_eq!(ran_job, job(TOOL_SCRIPT, &[("Mode", "inf"), ("Arg", r"C:\drv")], true));
    assert_eq!(outcome, ran(told("The package was added, but no device needed it (its driver is not newer or does not match).", false, "No newer"), false));
    let runner = answering(tool_done(3010, ""));
    assert_eq!(install_package(runner.as_ref(), "x.inf", false), ran(told("Done. Restart Windows to finish.", false, ""), true));
    let runner = answering(serde_json::json!({ "ok": false, "error": "Unknown mode inf" }));
    assert_eq!(install_package(runner.as_ref(), "x.inf", false), ran(told("Unknown mode inf", true, ""), false));
}

#[test]
fn each_device_action_runs_its_pnputil_mode_on_the_device() {
    for (action, mode) in [(DeviceAction::Disable, "disable-device"), (DeviceAction::Enable, "enable-device"), (DeviceAction::Restart, "restart-device"), (DeviceAction::Rollback, "rollback-device")] {
        let runner = answering(tool_done(0, "ok"));
        let (outcome, ran_job) = with_job(runner, move |ps| device_action(ps, action, r"PCI\VEN_10DE", false));
        assert_eq!(ran_job, job(TOOL_SCRIPT, &[("Mode", mode), ("Arg", r"PCI\VEN_10DE")], true));
        assert_eq!(outcome, ran(told("Done.", false, "ok"), false), "{action:?}");
    }
}

#[test]
fn a_device_action_tells_a_restart_a_refusal_and_a_rollback_without_a_previous_driver() {
    let runner = answering(tool_done(3010, ""));
    assert_eq!(device_action(runner.as_ref(), DeviceAction::Restart, "X", false), ran(told("Restart Windows to finish.", false, ""), true));
    let runner = answering(tool_done(5, "Disabling device failed.\nAccess is denied.\n"));
    assert_eq!(device_action(runner.as_ref(), DeviceAction::Disable, "X", false), ran(told("Windows refused: Access is denied.", true, "Disabling device failed.\nAccess is denied.\n"), false));
    let runner = answering(tool_done(5, ""));
    assert_eq!(device_action(runner.as_ref(), DeviceAction::Enable, "X", false), ran(told("Windows refused: pnputil exited with code 5.", true, ""), false));
    let runner = answering(tool_done(259, ""));
    assert_eq!(device_action(runner.as_ref(), DeviceAction::Rollback, "X", false), ran(told(crate::i18n::t(NO_PREVIOUS_DRIVER), true, ""), false));
}

#[test]
fn a_scan_asks_pnputil_elevated_and_never_makes_a_restore_point() {
    let runner = answering(tool_done(0, "Scanning"));
    let (outcome, ran_job) = with_job(runner, |ps| scan_hardware(ps));
    assert_eq!(outcome, ran(told("Hardware scan finished.", false, "Scanning"), false));
    assert_eq!(ran_job, job(TOOL_SCRIPT, &[("Mode", "scan"), ("Arg", "")], true));
}

/// `text` decoded from base64 as UTF-16LE (PowerShell's `-EncodedCommand`).
#[cfg(windows)]
fn decoded(text: &str) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bits = Vec::new();
    for c in text.bytes().filter(|&c| c != b'=') {
        let v = ALPHABET.iter().position(|&a| a == c).expect("base64") as u32;
        bits.extend((0..6).rev().map(|i| (v >> i) & 1));
    }
    let bytes: Vec<u8> = bits.chunks_exact(8).map(|b| b.iter().fold(0u8, |acc, &bit| acc << 1 | bit as u8)).collect();
    let units: Vec<u16> = bytes.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
    String::from_utf16_lossy(&units)
}

// Windows only: the production elevated helper (see `test_powershell`).
#[cfg(windows)]
#[test]
fn on_windows_a_scan_runs_the_system_powershell_elevated_with_the_encoded_bootstrap() {
    let runner = runner();
    runner.answer(crate::platform::elevation_cancelled());
    let outcome = super::test_powershell::production(|| scan_hardware(runner.as_ref()));
    assert_eq!(outcome, Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()), "a dismissed prompt cancels it");
    let launches = runner.launches();
    let [Launch::RunElevated { program, args }] = &launches[..] else { panic!("one elevated run expected, got {launches:?}") };
    assert!(program.to_lowercase().ends_with(r"\system32\windowspowershell\v1.0\powershell.exe") && program.contains(":\\"), "the system folder's PowerShell by its full path: {program}");
    assert_eq!(args[..7], ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-EncodedCommand"]);
    assert_eq!(args.len(), 8, "the script travels only inside the encoded bootstrap");
    let bootstrap = decoded(&args[7]);
    assert!(bootstrap.contains(";Mode='scan';Arg=''"), "the job's named arguments are in the bootstrap: {bootstrap}");
}

#[test]
fn an_unload_stops_the_service_and_tells_each_sc_answer() {
    let runner = answering(tool_done(0, ""));
    let (outcome, ran_job) = with_job(runner, |ps| unload(ps, "acme"));
    assert_eq!(outcome, ran(told("The driver was asked to unload.", false, ""), false));
    assert_eq!(ran_job, job(TOOL_SCRIPT, &[("Mode", "stop"), ("Arg", "acme")], true));
    for (code, message, error) in [
        (1062, "The driver is not loaded.", false),
        (1052, "The driver refused to unload; it stays loaded until Windows restarts.", true),
        (1051, "Not unloaded: other drivers depend on it.", true),
        (87, "Finished with code 87. See the output below.", true),
    ] {
        let runner = answering(tool_done(code, ""));
        assert_eq!(unload(runner.as_ref(), "acme"), ran(told(message, error, ""), false), "{code}");
    }
}

// ------------------------------------------------- driver store jobs

#[test]
fn removing_packages_runs_the_store_script_elevated_and_reads_one_run_per_package() {
    let runner = answering(serde_json::json!({ "ok": true, "error": "", "items": [
        { "name": "oem1.inf", "code": 0, "output": "Deleted." },
        { "name": "oem2.inf", "code": 3010, "output": "Restart." }
    ] }));
    let (outcome, ran_job) = with_job(runner, |ps| remove_packages(ps, &["oem1.inf".into(), "oem2.inf".into()], false, false));
    assert_eq!(ran_job, job(STORE_SCRIPT, &[("Mode", "delete"), ("Names", "oem1.inf,oem2.inf"), ("Folder", ""), ("Force", "0")], true));
    let runs = vec![
        PackageRun { name: "oem1.inf".into(), result: Ok(()) },
        PackageRun { name: "oem2.inf".into(), result: Ok(()) },
    ];
    assert_eq!(outcome, ran(Ok(runs), true));
}

#[test]
fn a_forced_removal_with_a_restore_point_and_an_unreadable_result() {
    let runner = answering(serde_json::json!({ "ok": false, "error": "Unknown mode", "ran": true, "steps": { "restore-point": { "state": "created" } } }));
    let (outcome, ran_job) = with_job(runner, |ps| remove_packages(ps, &["oem1.inf".into()], true, true));
    assert_eq!(ran_job, job(&with_restore_point(STORE_SCRIPT), &[("Mode", "delete"), ("Names", "oem1.inf"), ("Folder", ""), ("Force", "1"), ("Steps", "restore-point,delete")], true));
    assert_eq!(outcome, Outcome::Ran(Ran { restore_note: Some("Restore point created.".into()), restart: false, value: Err("Unknown mode".into()) }));
}

#[test]
fn exporting_packages_copies_them_into_the_folder_elevated_without_a_restore_point() {
    let runner = answering(serde_json::json!({ "ok": true, "items": [{ "name": "oem1.inf", "code": 0, "output": "Exported." }] }));
    let (outcome, ran_job) = with_job(runner, |ps| export_packages(ps, &["oem1.inf".into()], r"D:\backup"));
    assert_eq!(ran_job, job(STORE_SCRIPT, &[("Mode", "export"), ("Names", "oem1.inf"), ("Folder", r"D:\backup"), ("Force", "0")], true));
    assert_eq!(outcome, ran(Ok(vec![PackageRun { name: "oem1.inf".into(), result: Ok(()) }]), false));
}

// ================================================= driver store (#213)

fn store_item(name: &str, code: i64, output: &str) -> serde_json::Value {
    serde_json::json!({ "name": name, "code": code, "output": output })
}

#[test]
fn the_store_script_forces_only_when_asked_and_calls_pnputil_by_its_system_path() {
    let plain = STORE_SCRIPT.find("/delete-driver $name 2>&1").expect("the plain removal");
    let forced = STORE_SCRIPT.find("/delete-driver $name /uninstall /force").expect("the forced removal");
    assert!(STORE_SCRIPT.find("$Force -eq '1'").unwrap() < forced && forced < plain, "force sits behind its own condition");
    assert_eq!(STORE_SCRIPT.matches("/force").count(), 1);
    assert!(STORE_SCRIPT.contains("[Environment]::SystemDirectory") && STORE_SCRIPT.contains("pnputil.exe"));
    assert!(STORE_SCRIPT.contains("/export-driver $name $Folder"));
    assert!(STORE_SCRIPT.contains("New-Item -ItemType Directory -Path $Folder -Force"), "the backup folder is created first");
}

#[test]
fn a_failed_package_tells_pnputils_failed_line_else_its_last_line_else_its_code() {
    let runner = answering(serde_json::json!({ "ok": true, "items": [
        store_item("oem1.inf", 1, "Microsoft PnP Utility\n\nDeleting driver package: oem1.inf\nFailed to delete driver package: The package is in use.\n"),
        store_item("oem2.inf", 2, "Something went wrong.\nAccess is denied."),
        store_item("oem3.inf", 5, ""),
        store_item("oem4.inf", 0, "Driver package deleted successfully."),
    ] }));
    let outcome = remove_packages(runner.as_ref(), &["oem1.inf".into(), "oem2.inf".into(), "oem3.inf".into(), "oem4.inf".into()], false, false);
    let runs = vec![
        PackageRun { name: "oem1.inf".into(), result: Err("The package is in use".into()) },
        PackageRun { name: "oem2.inf".into(), result: Err("Access is denied".into()) },
        PackageRun { name: "oem3.inf".into(), result: Err("pnputil returned code 5".into()) },
        PackageRun { name: "oem4.inf".into(), result: Ok(()) },
    ];
    assert_eq!(outcome, ran(Ok(runs), false), "no package asked for a restart");
}

#[test]
fn a_store_job_that_could_not_run_says_why() {
    let runner = answering(serde_json::json!({ "ok": false, "error": "Access to the path is denied." }));
    assert_eq!(export_packages(runner.as_ref(), &["oem1.inf".into()], r"D:\B"), ran(Err("Access to the path is denied.".into()), false));
    let runner = answering(serde_json::json!({ "ok": false, "error": "" }));
    assert_eq!(export_packages(runner.as_ref(), &["oem1.inf".into()], r"D:\B"), ran(Err("unknown error".into()), false));
}

#[test]
fn a_dismissed_prompt_cancels_a_removal_and_a_backup() {
    for job in [0, 1] {
        let runner = runner();
        runner.answer(crate::platform::elevation_cancelled());
        let outcome = if job == 0 { remove_packages(runner.as_ref(), &["oem1.inf".into()], false, true) } else { export_packages(runner.as_ref(), &["oem1.inf".into()], r"D:\B") };
        assert_eq!(outcome, Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()), "job {job}");
    }
}
