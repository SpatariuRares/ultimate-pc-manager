//! Tests of the firmware updates through fwupd.

use super::*;

#[test]
fn checking_refreshes_the_firmware_list_then_lists_each_device_with_an_update() {
    use crate::addons::drivers::engine::AfterInstall;
    let (_tree, adapter, runner) = firmware(true);
    runner.prepare(crate::platform::When::Nth(0), 0, "");
    runner.prepare(crate::platform::When::Nth(1), 0, &fwupd_updates());
    let list = found(adapter.search_updates(&AtomicBool::new(false)));
    assert_eq!(commands(&runner), [words(&REFRESH), words(&GET_UPDATES)]);
    let rows: Vec<(&str, &str, &str, &str, AfterInstall, bool)> = list.iter().map(|u| (u.id.as_str(), u.model.as_str(), u.current_version.as_str(), u.version.as_str(), u.after, u.worth_installing())).collect();
    assert_eq!(
        rows,
        [
            ("04e17fcf7d3de91da49a163ffe4907855c3648be", "SSD 980 PRO 2TB", "5B2QGXA7", "5B2QGXA7.1", AfterInstall::Restart, true),
            ("b11f5b87c4d5e36ea6eb4a30e4fe62bf6ce5aa55", "Bolt Receiver", "MPR05.03_B0020", "MPR05.03_B0021", AfterInstall::Nothing, true),
            ("372d7802dc313600c7112c8db3842d29dd8ef30d", "System Firmware", "12375", "12401", AfterInstall::Shutdown, true),
            ("a1b2c3d4e5f60718293a4b5c6d7e8f9012345678", "Touchpad", "1.2", "1.3", AfterInstall::Nothing, false),
        ],
        "the newest release of each updatable device; a device without one, or not updatable, is left out"
    );
    assert_eq!(list.iter().map(|u| u.blocked.as_deref()).collect::<Vec<_>>(), [None, None, None, Some("Not offered now: connect the computer to AC power.")], "a device with a problem says why it cannot be installed now");
    let ssd = &list[0];
    assert_eq!((ssd.provider.as_str(), ssd.date.as_str(), ssd.size), ("Samsung", "2025-01-01", 2_097_152.0));
    assert_eq!(ssd.notes, "This release fixes a wear-levelling problem.\n\u{2022} Lowers the temperature reported at idle — 5 °C\n\u{2022} Fixes \"read-only\" mode after power loss & resume");
    let bolt = &list[1];
    assert_eq!((bolt.provider.as_str(), bolt.notes.as_str(), bolt.date.as_str(), bolt.size), ("Logitech", "", "", 0.0), "the release's vendor stands in; missing fields stay empty");
}

#[test]
fn a_check_with_no_update_finds_none() {
    let (_tree, adapter, runner) = firmware(true);
    runner.prepare(crate::platform::When::Nth(0), 0, "");
    runner.prepare(crate::platform::When::Nth(1), 0, "{\n  \"Devices\": [\n  ]\n}\n");
    assert!(found(adapter.search_updates(&AtomicBool::new(false))).is_empty());
    // fwupdmgr's "nothing to do", by exit code or by its error.
    runner.prepare(crate::platform::When::Nth(2), 2, "Metadata is up to date; use --force to refresh again.\n");
    runner.prepare(crate::platform::When::Nth(3), 2, "No updatable devices\n");
    assert!(found(adapter.search_updates(&AtomicBool::new(false))).is_empty());
    runner.prepare(crate::platform::When::Nth(4), 0, "");
    runner.prepare(crate::platform::When::Nth(5), 1, "{\n  \"Error\": {\n    \"Domain\": \"FwupdError\",\n    \"Code\": 9,\n    \"Message\": \"No updates available\"\n  }\n}\n");
    assert!(found(adapter.search_updates(&AtomicBool::new(false))).is_empty());
}

#[test]
fn a_failed_check_tells_the_daemons_message() {
    let (_tree, adapter, runner) = firmware(true);
    // Offline: the refresh fails, and nothing else is run.
    runner.prepare(crate::platform::When::Nth(0), 1, "{\n  \"Error\": {\n    \"Domain\": \"FwupdError\",\n    \"Code\": 5,\n    \"Message\": \"Failed to download https://cdn.fwupd.org/downloads/firmware.xml.zst: Could not resolve hostname\"\n  }\n}\n");
    let Search::Failed(why) = adapter.search_updates(&AtomicBool::new(false)) else { panic!("failed") };
    assert_eq!(why, "Could not refresh the list of firmware updates: Failed to download https://cdn.fwupd.org/downloads/firmware.xml.zst: Could not resolve hostname.");
    assert_eq!(runner.launches().len(), 1);
    runner.prepare(crate::platform::When::Nth(1), 0, "");
    runner.prepare(crate::platform::When::Nth(2), 1, "Failed to connect to daemon\n");
    let Search::Failed(why) = adapter.search_updates(&AtomicBool::new(false)) else { panic!("failed") };
    assert_eq!(why, "Could not check for firmware updates: Failed to connect to daemon.");
}

#[test]
fn without_fwupd_the_check_names_what_to_install_and_nothing_is_run() {
    let (_tree, adapter, runner) = firmware(false);
    let Search::Failed(why) = adapter.search_updates(&AtomicBool::new(false)) else { panic!("failed") };
    assert_eq!(why, tr(FWUPD_MISSING));
    assert!(why.contains("\"fwupd\" package"), "{why}");
    assert_eq!(adapter.install_updates(&[SSD.to_string()], false), Outcome::Failed(tr(FWUPD_MISSING).into()));
    assert!(runner.launches().is_empty());
}

#[test]
fn installing_updates_each_selected_device_confirms_it_changed_and_tells_a_restart_is_needed() {
    let (_tree, adapter, runner) = firmware(true);
    runner.prepare(crate::platform::When::Nth(0), 0, &fwupd_updates());
    runner.prepare(crate::platform::When::Nth(1), 0, "");
    runner.prepare(crate::platform::When::Nth(2), 0, "");
    // The SSD waits for the restart to apply; the receiver has its new version.
    runner.prepare(crate::platform::When::Nth(3), 0, &devices_now(&[(SSD, "5B2QGXA7", Some(4)), (BOLT, "MPR05.03_B0021", Some(2))]));
    let outcome = adapter.install_updates(&[SSD.to_string(), BOLT.to_string()], true);
    assert_eq!(commands(&runner), [words(&GET_UPDATES), update_command(SSD), update_command(BOLT), words(&GET_DEVICES)], "the fwupd daemon asks for permission itself: no pkexec");
    let Outcome::Ran(ran) = outcome else { panic!("ran: {outcome:?}") };
    assert_eq!(ran.value, UpdatesInstalled { installed: vec![SSD.into(), BOLT.into()], message: "Installed 2 firmware updates.".into(), error: false });
    assert!(ran.restart, "the SSD needs a restart");
    assert_eq!(ran.restore_note, None);
}

#[test]
fn a_run_that_ends_well_but_leaves_the_old_version_reports_not_installed_and_asks_no_restart() {
    let (_tree, adapter, runner) = firmware(true);
    runner.prepare(crate::platform::When::Nth(0), 0, &fwupd_updates());
    runner.prepare(crate::platform::When::Nth(1), 0, "");
    // A success left from an earlier update is not this one.
    runner.prepare(crate::platform::When::Nth(2), 0, &devices_now(&[(SYSTEM, "12375", Some(2))]));
    let Outcome::Ran(ran) = adapter.install_updates(&[SYSTEM.to_string()], false) else { panic!("ran") };
    assert_eq!(ran.value, UpdatesInstalled { installed: vec![], message: "System Firmware was not updated: fwupd left it at version 12375.".into(), error: true });
    assert!(!ran.restart, "nothing was installed");
}

#[test]
fn a_firmware_update_that_needs_a_shutdown_says_so() {
    let (_tree, adapter, runner) = firmware(true);
    runner.prepare(crate::platform::When::Nth(0), 0, &fwupd_updates());
    runner.prepare(crate::platform::When::Nth(1), 0, "");
    runner.prepare(crate::platform::When::Nth(2), 0, &devices_now(&[(SYSTEM, "12375", Some(4))]));
    let Outcome::Ran(ran) = adapter.install_updates(&[SYSTEM.to_string()], false) else { panic!("ran") };
    assert_eq!(ran.value.message, "Installed 1 firmware update. Shut the computer down and start it again to finish System Firmware.");
    assert!(ran.restart);
}

#[test]
fn a_device_with_a_problem_is_not_installed_and_says_why() {
    let (_tree, adapter, runner) = firmware(true);
    runner.prepare(crate::platform::When::Nth(0), 0, &fwupd_updates());
    let Outcome::Ran(ran) = adapter.install_updates(&[TOUCHPAD.to_string()], false) else { panic!("ran") };
    assert_eq!(ran.value, UpdatesInstalled { installed: vec![], message: "Touchpad was not updated. Not offered now: connect the computer to AC power.".into(), error: true });
    assert!(!ran.restart);
    assert_eq!(commands(&runner), [words(&GET_UPDATES)], "no update is run for it");
}

#[test]
fn a_dismissed_permission_prompt_says_nothing_was_installed() {
    let (_tree, adapter, runner) = firmware(true);
    runner.prepare(crate::platform::When::Nth(0), 0, &fwupd_updates());
    runner.prepare(crate::platform::When::Nth(1), 1, "{\n  \"Error\": {\n    \"Domain\": \"FwupdError\",\n    \"Code\": 4,\n    \"Message\": \"Failed to obtain auth\"\n  }\n}\n");
    assert_eq!(adapter.install_updates(&[SSD.to_string(), BOLT.to_string()], false), Outcome::Cancelled("The permission prompt was closed: nothing was installed.".into()));
    assert_eq!(runner.launches().len(), 2, "the second device is not tried");
}

#[test]
fn a_failed_install_tells_the_daemons_message_and_what_was_installed_before() {
    let (_tree, adapter, runner) = firmware(true);
    runner.prepare(crate::platform::When::Nth(0), 0, &fwupd_updates());
    runner.prepare(crate::platform::When::Nth(1), 0, "");
    runner.prepare(crate::platform::When::Nth(2), 1, "{\n  \"Error\": {\n    \"Domain\": \"FwupdError\",\n    \"Code\": 12,\n    \"Message\": \"Cannot install update when not on AC power unless forced\"\n  }\n}\n");
    runner.prepare(crate::platform::When::Nth(3), 0, &devices_now(&[(BOLT, "MPR05.03_B0021", None), (SSD, "5B2QGXA7", None)]));
    let Outcome::Ran(ran) = adapter.install_updates(&[BOLT.to_string(), SSD.to_string()], false) else { panic!("ran") };
    assert_eq!(ran.value, UpdatesInstalled { installed: vec![BOLT.into()], message: "Installed 1 firmware update. SSD 980 PRO 2TB was not updated: Cannot install update when not on AC power unless forced.".into(), error: true });
    assert!(!ran.restart, "the Bolt Receiver needs no restart");
}

#[test]
fn firmware_installs_enter_the_install_queue_as_fwupd_items() {
    assert_eq!(crate::addons::drivers::engine::update_queue_items(&[SSD.into(), BOLT.into()]), [("fwupd".to_string(), SSD.to_string()), ("fwupd".to_string(), BOLT.to_string())]);
}

#[test]
fn an_id_that_is_no_device_id_is_never_run() {
    let (_tree, adapter, runner) = firmware(true);
    assert_eq!(adapter.install_updates(&["--force".to_string()], false), Outcome::Failed("\"--force\" is no firmware device id: nothing was installed.".into()));
    assert!(runner.launches().is_empty());
}
