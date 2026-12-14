//! Tests of removing and backing up driver store packages through the adapter.

use super::*;

#[test]
fn removing_asks_the_adapter_without_force_and_reads_the_store_again() {
    let (hub, runner, adapter) = store_hub();
    let before = reads(&adapter);
    adapter.actions.answer_remove_packages(package_runs(&[("oem1.inf", None)], false, None));
    hub.remove_packages(vec!["oem1.inf".into()], false);
    wait_until_idle(&hub);
    assert_eq!(adapter.actions.asked(), [asked_remove(&["oem1.inf"], false, false)]);
    assert!(runner.launches().is_empty(), "the engine runs no script of its own");
    assert_eq!(hub.lock().message, Some(("Removed 1 package, freed 1.0 MB.".to_string(), false)));
    assert!(!hub.lock().reboot_required);
    crate::addons::until("the store is read again", || reads(&adapter) == before + 1);
}

#[test]
fn removing_with_a_restore_point_hands_the_choice_over_and_tells_the_note_and_a_restart() {
    let (hub, _, adapter) = store_hub();
    adapter.actions.answer_remove_packages(package_runs(&[("oem1.inf", None)], true, Some("Restore point created.")));
    hub.remove_packages(vec!["oem1.inf".into()], true);
    wait_until_idle(&hub);
    assert_eq!(adapter.actions.asked(), [asked_remove(&["oem1.inf"], false, true)]);
    assert_eq!(hub.lock().message, Some(("Restore point created. Removed 1 package, freed 1.0 MB.".to_string(), false)));
    assert!(hub.lock().reboot_required, "the restart the adapter asked for is shown");
}

#[test]
fn a_package_in_use_a_system_one_and_an_unknown_one_are_refused_without_asking_the_adapter() {
    let (hub, _, adapter) = store_hub();
    let before = reads(&adapter);
    hub.remove_packages(vec!["oem3.inf".into(), "oem4.inf".into(), "oem9.inf".into()], true);
    wait_until_idle(&hub);
    assert!(adapter.actions.asked().is_empty(), "nothing to remove, so nothing is asked");
    let (text, error) = hub.lock().message.clone().unwrap();
    assert!(error);
    let system = crate::i18n::t(words().ships_with_system);
    assert_eq!(text, format!("Not removed: oem3.inf (a device uses it)\nNot removed: oem4.inf ({system})\nNot removed: oem9.inf (it is not in the driver store)"));
    assert_eq!(reads(&adapter), before);
}

#[test]
fn what_is_in_use_or_ships_with_the_system_is_left_out_and_named_in_the_outcome() {
    let (hub, _, adapter) = store_hub();
    adapter.actions.answer_remove_packages(package_runs(&[("oem1.inf", None)], false, None));
    hub.remove_packages(vec!["oem1.inf".into(), "oem3.inf".into(), "oem4.inf".into()], false);
    wait_until_idle(&hub);
    assert_eq!(adapter.actions.asked(), [asked_remove(&["oem1.inf"], false, false)]);
    let system = crate::i18n::t(words().ships_with_system);
    assert_eq!(hub.lock().message, Some((format!("Removed 1 package, freed 1.0 MB.\nNot removed: oem3.inf (a device uses it)\nNot removed: oem4.inf ({system})"), false)));
}

#[test]
fn only_the_explicit_single_package_option_uses_force() {
    let (hub, _, adapter) = store_hub();
    adapter.actions.answer_remove_packages(package_runs(&[("oem3.inf", None)], false, None));
    hub.remove_forced("oem3.inf".into(), false);
    wait_until_idle(&hub);
    assert_eq!(adapter.actions.asked(), [asked_remove(&["oem3.inf"], true, false)]);

    let (hub, _, adapter) = store_hub();
    hub.remove_packages(vec!["oem3.inf".into()], false);
    wait_until_idle(&hub);
    assert!(adapter.actions.asked().is_empty(), "a plain removal of a package in use never reaches the adapter");

    let (hub, _, adapter) = store_hub();
    hub.remove_forced("oem4.inf".into(), false);
    wait_until_idle(&hub);
    assert!(adapter.actions.asked().is_empty(), "not even forced is a system package handed over");
}

#[test]
fn remove_old_asks_only_for_the_old_packages_no_device_uses() {
    let (hub, _, adapter) = store_hub();
    adapter.actions.answer_remove_packages(package_runs(&[("oem1.inf", None)], false, None));
    hub.remove_old(false);
    wait_until_idle(&hub);
    assert_eq!(adapter.actions.asked(), [asked_remove(&["oem1.inf"], false, false)]);

    let (hub, _, adapter) = store_hub();
    hub.lock().store = vec![store_pkg("oem2.inf", "a.inf", "2.0", 0)].into();
    hub.remove_old(false);
    wait_until_idle(&hub);
    assert!(adapter.actions.asked().is_empty(), "nothing is old");
}

#[test]
fn a_failed_package_is_named_with_the_systems_reason_and_nothing_is_read_again() {
    let (hub, _, adapter) = store_hub();
    let before = reads(&adapter);
    adapter.actions.answer_remove_packages(package_runs(&[("oem1.inf", Some("Access is denied"))], false, None));
    hub.remove_packages(vec!["oem1.inf".into()], false);
    wait_until_idle(&hub);
    assert_eq!(hub.lock().message, Some(("Not removed: oem1.inf (Access is denied)".to_string(), true)));
    assert_eq!(reads(&adapter), before, "nothing was removed, so no re-read");
}

#[test]
fn a_removal_whose_result_is_unreadable_a_cancelled_one_a_failed_one_and_an_unsupported_one_change_nothing() {
    let cases = [
        (Outcome::Ran(Ran { restore_note: None, restart: false, value: Err("Unknown mode".into()) }), ("Removal failed: Unknown mode", true)),
        (Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()), (crate::i18n::t(CANCELLED_TEXT), false)),
        (Outcome::Failed("Could not start PowerShell.".into()), ("Could not start PowerShell.", true)),
        (Outcome::Unsupported, (crate::i18n::t(UNSUPPORTED_TEXT), true)),
    ];
    for (outcome, (text, error)) in cases {
        let (hub, _, adapter) = store_hub();
        let before = reads(&adapter);
        adapter.actions.answer_remove_packages(outcome.clone());
        hub.remove_packages(vec!["oem1.inf".into()], true);
        wait_until_idle(&hub);
        assert_eq!(hub.lock().message, Some((text.to_string(), error)), "{outcome:?}");
        assert!(hub.lock().restore_prompt.is_none());
        assert_eq!(reads(&adapter), before, "{outcome:?}: nothing is read again");
    }
}

#[test]
fn a_refused_restore_point_stops_the_removal_and_continuing_asks_again_without_one() {
    let (hub, _, adapter) = store_hub();
    adapter.actions.answer_remove_packages(Outcome::RestoreRefused("Windows already created a restore point in the last 24 hours.".into()));
    hub.remove_forced("oem3.inf".into(), true);
    wait_until_idle(&hub);
    assert_eq!(hub.lock().restore_prompt.as_ref().map(|p| p.reason.as_str()), Some("Windows already created a restore point in the last 24 hours."));
    assert_eq!(hub.lock().restore_prompt.as_ref().map(|p| p.redo.clone()), Some(Redo::Remove { names: vec!["oem3.inf".into()], force: true }));
    adapter.actions.answer_remove_packages(package_runs(&[("oem3.inf", None)], false, None));
    hub.continue_without_restore();
    wait_until_idle(&hub);
    assert_eq!(adapter.actions.asked(), [asked_remove(&["oem3.inf"], true, true), asked_remove(&["oem3.inf"], true, false)]);
    assert_eq!(hub.lock().message, Some(("Removed 1 package, freed 1.0 MB.".to_string(), false)));
}

#[test]
fn a_stopped_hub_asks_for_no_removal_and_no_backup() {
    let (hub, _, adapter) = store_hub();
    hub.stop();
    hub.remove_packages(vec!["oem1.inf".into()], false);
    hub.back_up(None, r"D:\B\Drivers 2026-11-23".into());
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(adapter.actions.asked().is_empty());
}

#[test]
fn backing_up_everything_exports_every_third_party_package_into_the_folder() {
    let (hub, runner, adapter) = store_hub();
    let before = reads(&adapter);
    let folder = r"D:\B\Drivers 2026-11-23";
    adapter.actions.answer_export_packages(package_runs(&[("oem1.inf", None), ("oem2.inf", None), ("oem3.inf", None)], false, None));
    hub.back_up(None, folder.into());
    wait_until_idle(&hub);
    assert_eq!(adapter.actions.asked(), [asked_export(&["oem1.inf", "oem2.inf", "oem3.inf"], folder)], "the system package is not exported");
    assert!(runner.launches().is_empty());
    assert_eq!(hub.lock().message, Some((format!("Backed up 3 driver packages to {folder}."), false)));
    assert_eq!(reads(&adapter), before, "a backup changes nothing, so no re-read");
}

#[test]
fn backing_up_the_selected_exports_only_those_and_lists_failures() {
    let (hub, _, adapter) = store_hub();
    let folder = r"D:\B\Drivers 2026-11-23";
    adapter.actions.answer_export_packages(package_runs(&[("oem2.inf", None), ("oem3.inf", Some("Not found"))], false, None));
    hub.back_up(Some(vec!["oem3.inf".into(), "oem2.inf".into(), "oem4.inf".into()]), folder.into());
    wait_until_idle(&hub);
    assert_eq!(adapter.actions.asked(), [asked_export(&["oem2.inf", "oem3.inf"], folder)], "the system package is dropped");
    assert_eq!(hub.lock().message, Some((format!("Backed up 1 driver package to {folder}.\nNot backed up: oem3.inf (Not found)"), false)));
}

#[test]
fn a_backup_with_nothing_third_party_asks_nothing_and_says_so() {
    let (hub, _, adapter) = store_hub();
    hub.back_up(Some(vec!["oem4.inf".into()]), r"D:\B".into());
    wait_until_idle(&hub);
    assert!(adapter.actions.asked().is_empty());
    assert_eq!(hub.lock().message, Some(("There is no third-party driver package to back up.".to_string(), true)));
}

#[test]
fn a_backup_that_could_not_run_says_why_and_a_dismissed_prompt_is_a_cancel() {
    let cases = [
        (Outcome::Ran(Ran { restore_note: None, restart: false, value: Err("Access to the path is denied.".into()) }), ("Backup failed: Access to the path is denied.", true)),
        (Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()), (crate::i18n::t(CANCELLED_TEXT), false)),
        (Outcome::Failed("Could not start PowerShell.".into()), ("Could not start PowerShell.", true)),
        (Outcome::Unsupported, (crate::i18n::t(UNSUPPORTED_TEXT), true)),
    ];
    for (outcome, (text, error)) in cases {
        let (hub, _, adapter) = store_hub();
        adapter.actions.answer_export_packages(outcome.clone());
        hub.back_up(None, r"D:\B".into());
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [asked_export(&["oem1.inf", "oem2.inf", "oem3.inf"], r"D:\B")], "a backup makes no restore point");
        assert_eq!(hub.lock().message, Some((text.to_string(), error)), "{outcome:?}");
    }
}
