//! Tests of the tool script (#212) of `crate::addons::drivers::windows_actions`.

use super::*;
use crate::addons::drivers::{DriversAdapter, SystemAdapter};
use super::tests::{answering, job, with_job};
use crate::platform::AddonContext;

/// What the tool script's run in `mode` with this exit `code` is told as.
fn told_for(mode: &str, code: i64, output: &str) -> Outcome<Told> {
    let runner = answering(serde_json::json!({ "ok": true, "error": "", "code": code, "output": output }));
    match mode {
        "inf" => install_package(runner.as_ref(), "x.inf", false),
        "scan" => scan_hardware(runner.as_ref()),
        "stop" => unload(runner.as_ref(), "acme"),
        "disable-device" => device_action(runner.as_ref(), DeviceAction::Disable, "X", false),
        "enable-device" => device_action(runner.as_ref(), DeviceAction::Enable, "X", false),
        "restart-device" => device_action(runner.as_ref(), DeviceAction::Restart, "X", false),
        "rollback-device" => device_action(runner.as_ref(), DeviceAction::Rollback, "X", false),
        other => panic!("no mode {other}"),
    }
}

fn message(outcome: Outcome<Told>) -> (String, bool) {
    match outcome {
        Outcome::Ran(ran) => (ran.value.message, ran.value.error),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_tool_script_calls_system_tools_by_their_system32_path() {
    for line in TOOL_SCRIPT.lines() {
        assert!(!line.contains("& pnputil") && !line.contains("& sc.exe"), "found a PATH lookup: {line}");
    }
    assert!(TOOL_SCRIPT.contains("[Environment]::SystemDirectory"));
}

#[test]
fn the_tool_script_runs_each_device_action_through_pnputil_by_its_system_path() {
    for (mode, switch) in [("disable-device", "/disable-device"), ("enable-device", "/enable-device"), ("restart-device", "/restart-device")] {
        let line = TOOL_SCRIPT.lines().find(|l| l.contains(&format!("'{mode}'"))).unwrap_or_else(|| panic!("no {mode} arm"));
        assert!(line.contains(&format!("& $pnputil {switch} $Arg")), "{line}");
    }
}

#[test]
fn the_rollback_arm_calls_device_managers_api_from_memory_by_system_paths() {
    let arm = TOOL_SCRIPT.split("'rollback-device' {").nth(1).and_then(|r| r.split("'stop' {").next()).expect("a rollback arm");
    for needed in ["DiRollbackDriver", "newdev.dll", "setupapi.dll", "SetupDiOpenDeviceInfoW", "SetupDiDestroyDeviceInfoList", "AssemblyBuilderAccess]::Run", "[Environment]::SystemDirectory"] {
        assert!(arm.contains(needed), "missing {needed}");
    }
    // ROLLBACK_FLAG_NO_UI (0x1 in newdev.h) is the flags argument.
    assert!(arm.contains("[IntPtr]::Zero, 1, [ref]$reboot"), "{arm}");
    // Nothing is compiled to disk, nothing is written, no other tool runs.
    for forbidden in ["Add-Type", "csc", "Out-File", "Set-Content", "& $pnputil", "RunAndSave", "AssemblyBuilderAccess]::Save"] {
        assert!(!arm.contains(forbidden), "{forbidden} must not be in the rollback arm");
    }
}

#[test]
fn a_device_action_with_a_restore_point_names_its_mode_after_the_restore_point_step() {
    for (action, mode) in [(DeviceAction::Disable, "disable-device"), (DeviceAction::Enable, "enable-device"), (DeviceAction::Restart, "restart-device"), (DeviceAction::Rollback, "rollback-device")] {
        let runner = answering(serde_json::json!({ "ok": true, "code": 0, "output": "", "steps": { "restore-point": { "state": "created" } } }));
        let (_, ran_job) = with_job(runner, move |ps| device_action(ps, action, "X", true));
        let steps = format!("restore-point,{mode}");
        assert_eq!(ran_job, job(&with_restore_point(TOOL_SCRIPT), &[("Mode", mode), ("Arg", "X"), ("Steps", steps.as_str())], true), "{action:?}");
    }
}

#[test]
fn pnputil_codes_for_a_driver_package() {
    assert_eq!(message(told_for("inf", 0, "")), ("Driver package installed.".to_string(), false));
    assert_eq!(message(told_for("inf", 2, "")), ("Finished with code 2. See the output below.".to_string(), true));
}

#[test]
fn pnputil_codes_for_a_hardware_scan() {
    assert!(matches!(told_for("scan", 3010, ""), Outcome::Ran(Ran { restart: true, .. })));
    assert_eq!(message(told_for("scan", 5, "")), ("Finished with code 5. See the output below.".to_string(), true));
}

#[test]
fn every_device_action_reads_its_codes_alike_and_only_a_rollback_reads_259_as_no_previous_driver() {
    for mode in ["disable-device", "enable-device", "restart-device", "rollback-device"] {
        assert_eq!(message(told_for(mode, 0, "ok")), ("Done.".to_string(), false), "{mode}");
        assert_eq!(message(told_for(mode, 3010, "ok")), ("Restart Windows to finish.".to_string(), false), "{mode}");
        assert_eq!(message(told_for(mode, 1, "Failed.\nThe device is in use.")), ("Windows refused: The device is in use.".to_string(), true), "{mode}");
    }
    assert_eq!(message(told_for("rollback-device", 259, "No more data is available.")), ("No previous driver is kept for this device.".to_string(), true));
    assert_eq!(message(told_for("disable-device", 259, "No.")), ("Windows refused: No.".to_string(), true));
}

/// Reads this PC's drivers: `cargo test -- --ignored --nocapture`.
/// Runs the rollback arm in real Windows PowerShell, without elevation and
/// without ever calling `DiRollbackDriver`: it builds the dynamic assembly
/// and opens a present device through SetupAPI. Catches the arm's own bugs
/// (argument types, struct size) that the launch tests cannot.
#[test]
#[ignore]
fn the_rollback_arm_builds_its_assembly_and_opens_a_present_device_on_this_pc() {
    let device = SystemAdapter::from_context(&AddonContext::system(crate::availability::Availability::this_system())).devices().expect("devices listed").into_iter().find(|d| d.present && !d.instance_id.is_empty()).expect("a present device");
    let arm = TOOL_SCRIPT.split("'rollback-device' {").nth(1).and_then(|r| r.split("'stop' {").next()).expect("a rollback arm");
    let call = "elseif (-not $n::DiRollbackDriver($set, $data, [IntPtr]::Zero, 1, [ref]$reboot))";
    assert!(arm.contains(call), "the rollback call changed: update this test");
    // The very same arm, with the rollback call itself taken out.
    let arm = arm.replace(call, "elseif ($false)");
    let script = format!(
        "$ErrorActionPreference='Stop'\n$Arg={}\nswitch ('rollback-device') {{\n'rollback-device' {{{arm}}}\nWrite-Output \"rc=$rc\"\nWrite-Output \"out=$o\"\n",
        format!("'{}'", device.instance_id.replace('\'', "''"))
    );
    let file = std::env::temp_dir().join(format!("upcm-rollback-arm-{}.ps1", std::process::id()));
    std::fs::write(&file, format!("\u{feff}{script}")).expect("script written");
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let out = std::process::Command::new(format!(r"{system}\System32\WindowsPowerShell\v1.0\powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&file)
        .output()
        .expect("powershell ran");
    let _ = std::fs::remove_file(&file);
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    println!("{text}");
    assert!(text.lines().any(|l| l.trim() == "rc=0"), "the arm did not open {}: {text}", device.instance_id);
}
