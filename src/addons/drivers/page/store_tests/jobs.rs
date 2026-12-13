//! Tests of the store jobs: ticks, removals, backups and firmware installs.

use super::*;

#[test]
fn a_tick_box_selects_a_package_and_an_inbox_row_has_none() {
    let (mut page, _) = page_with_runner();
    let mut screen = Screen::new();
    let t = screen.settle(&mut page);
    assert!(drawn(&t, &admin("Remove\u{2026}")) && !drawn(&t, &admin("Remove 1\u{2026}")), "nothing ticked yet");
    let name = last(&t, "oem50.inf") - vec2(8.0, 8.0);
    let t = screen.click(&mut page, tick_of(name));
    assert_eq!(page.drv_ui.ticked.names(), ["oem50.inf"]);
    assert!(drawn(&t, &admin("Remove 1\u{2026}")), "the count follows the ticks");
    assert_eq!(page.drv_ui.selected_store, None, "ticking is not selecting the row");
    let t = screen.click(&mut page, tick_of(name));
    assert!(page.drv_ui.ticked.is_empty() && drawn(&t, &admin("Remove\u{2026}")), "a second click unticks");

    let inbox = last(&t, "oem10.inf") - vec2(8.0, 8.0);
    screen.click(&mut page, tick_of(inbox));
    assert!(page.drv_ui.ticked.is_empty(), "the inbox package has no tick box");
}

#[test]
fn the_buttons_over_the_list_need_a_free_job_and_ticks_where_they_work_on_ticks() {
    let (mut page, _) = page_with_runner();
    page.drv.lock().busy = Some("Installing\u{2026}".into());
    let mut screen = Screen::new();
    let t = screen.settle(&mut page);
    for label in ["Remove old packages", "Back up selected", "Back up drivers\u{2026}"] {
        assert!(drawn(&t, &admin(label)), "{label} is shown even when it cannot be used");
    }
    let at = last(&t, &admin("Remove old packages"));
    screen.click(&mut page, at);
    assert!(page.drv_ui.confirm_remove.is_none(), "another job holds the busy text");
    page.drv.lock().busy = None;
    screen.click(&mut page, at);
    let ask = page.drv_ui.confirm_remove.clone().expect("the confirmation opens");
    assert_eq!((ask.kind, ask.names), (RemoveKind::Old, store::old_removable(&page.drv.lock().store)));
}

#[test]
fn a_refused_job_is_told_while_the_other_runs_and_the_last_outcome_returns_when_free() {
    let (mut page, _) = page_with_runner();
    page.drv.lock().message = Some(("Installed 2 driver updates.".into(), false));
    page.drv.lock().busy = Some("Scanning\u{2026}".into());
    page.drv.lock().busy_refused = true;
    let mut screen = Screen::new();
    let t = screen.settle(&mut page);
    assert!(drawn(&t, crate::i18n::t(BUSY_TEXT)), "the refusal is told while a job runs");
    assert!(!drawn(&t, "Installed 2 driver updates."), "the old outcome waits");
    page.drv.lock().busy = None;
    let t = screen.settle(&mut page);
    assert!(!drawn(&t, crate::i18n::t(BUSY_TEXT)), "nothing to tell once the page is free");
    assert!(drawn(&t, "Installed 2 driver updates."), "the last outcome is back");
}

#[test]
fn every_confirm_dialog_disables_its_button_and_says_why_while_another_job_runs() {
    let off = DeviceDriver { problem: 22, instance_id: r"ROOT\X\0000".into(), name: "Alpha NIC".into(), ..Default::default() };
    let open: Vec<(&str, String, fn(&mut DriversPage, &DeviceDriver))> = vec![
        ("install", admin("Install"), |p, _| p.drv_ui.confirm_job = Some(drivers::Redo::Updates(vec!["id-1".into()]))),
        ("install from an INF file", admin("Install"), |p, _| p.drv_ui.confirm_job = Some(drivers::Redo::Inf(r"C:\d\a.inf".into()))),
        ("remove", admin(crate::i18n::t(REMOVE_OLD_LABEL)), |p, _| {
            let names = store::old_removable(&p.drv.lock().store);
            p.drv_ui.confirm_remove = Some(RemoveAsk { kind: RemoveKind::Old, names, understood: false });
        }),
        ("device action", admin("Enable device"), |p, d| p.drv_ui.confirm_device = Some(DeviceConfirm::new(drivers::DeviceAction::Enable, d))),
        ("unload", admin("Unload"), |p, _| p.drv_ui.confirm_unload = Some("beep".into())),
        ("backup", admin("Back up 12 packages"), |p, _| {
            p.drv_ui.confirm_backup = Some(BackupAsk { names: None, folder: r"D:\B".into() });
        }),
    ];
    for (name, button, show) in open {
        let (mut page, runner, fake) = page_with_fake();
        // A job starts by launching a script or by asking the adapter.
        let started = || !runner.launches().is_empty() || !fake.actions.asked().is_empty();
        page.drv.lock().busy = Some("Installing\u{2026}".into());
        show(&mut page, &off);
        let mut screen = Screen::new();
        let t = screen.settle(&mut page);
        assert!(drawn(&t, crate::i18n::t(BUSY_TEXT)), "{name}: the dialog says another job runs");
        screen.click(&mut page, last(&t, &button));
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!(!started(), "{name}: the confirm button is off while a job runs");
        assert_eq!(page.drv.lock().busy.as_deref(), Some("Installing\u{2026}"), "{name}: the running job is not affected");

        page.drv.lock().busy = None;
        let t = screen.settle(&mut page);
        assert!(!drawn(&t, crate::i18n::t(BUSY_TEXT)), "{name}: nothing to say once idle");
        screen.click(&mut page, last(&t, &button));
        for _ in 0..100 {
            if started() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(started(), "{name}: the same click starts the job when idle");
    }
}

#[test]
fn remove_old_confirms_with_the_list_then_asks_the_adapter_once_without_force() {
    let (mut page, runner, fake) = page_with_fake();
    let old = store::old_removable(&page.drv.lock().store);
    assert_eq!(old.len(), 5);
    let mut screen = Screen::new();
    screen.settle(&mut page);
    page.drv_ui.confirm_remove = Some(RemoveAsk { kind: RemoveKind::Old, names: old.clone(), understood: false });
    let t = screen.settle(&mut page);
    assert!(drawn(&t, "Remove 5 old packages?") && drawn(&t, crate::i18n::t(REMOVE_OLD_NOTE)), "{t:?}");
    for name in &old {
        assert!(t.iter().any(|(_, x)| x.starts_with(name.as_str())), "{name} is listed");
    }
    assert!(drawn(&t, "Create a restore point first"));
    fake.actions.answer_remove_packages(all_done(&old, Some("Restore point created.")));
    let at = last(&t, &admin(crate::i18n::t(REMOVE_OLD_LABEL)));
    screen.click(&mut page, at);
    wait_for_the_job(&page);
    assert_eq!(fake.actions.asked(), [Asked::RemovePackages { names: old.clone(), force: false, restore_point: true }]);
    assert!(runner.launches().is_empty());
    assert!(page.drv_ui.confirm_remove.is_none());
    assert_eq!(page.drv.lock().message.as_ref().map(|m| m.0.as_str()), Some("Restore point created. Removed 5 packages, freed 5.0 MB."));
}

#[test]
fn cancel_in_the_removal_dialog_runs_nothing() {
    let (mut page, _, fake) = page_with_fake();
    let mut screen = Screen::new();
    page.drv_ui.confirm_remove = Some(RemoveAsk { kind: RemoveKind::Selected, names: vec!["oem50.inf".into(), store::old_removable(&page.drv.lock().store).remove(0)], understood: false });
    let t = screen.settle(&mut page);
    assert!(drawn(&t, "Remove 2 driver packages?") && drawn(&t, crate::i18n::t(REMOVE_SELECTED_NOTE)), "{t:?}");
    assert!(drawn(&t, "In use: will be refused"), "a ticked package in use is marked in the list");
    let at = last(&t, "Cancel");
    screen.click(&mut page, at);
    assert!(page.drv_ui.confirm_remove.is_none());
    assert!(fake.actions.asked().is_empty());
}

#[test]
fn a_package_in_use_says_a_plain_removal_is_refused_and_offers_the_forced_one() {
    let (mut page, _) = page_with_runner();
    let mut screen = Screen::new();
    page.drv_ui.selected_store = Some("oem50.inf".into());
    let t = screen.settle(&mut page);
    assert!(drawn(&t, crate::i18n::t(store::NOT_REMOVED_IN_USE)) && drawn(&t, crate::i18n::t(FORCE_LABEL)) && drawn(&t, &admin("Remove\u{2026}")), "{t:?}");
    let free = store::old_removable(&page.drv.lock().store).remove(0);
    page.drv_ui.selected_store = Some(free);
    let t = screen.settle(&mut page);
    assert!(!drawn(&t, crate::i18n::t(store::NOT_REMOVED_IN_USE)) && !drawn(&t, crate::i18n::t(FORCE_LABEL)), "a package no device uses has no forced removal");
    page.drv_ui.selected_store = Some("oem10.inf".into());
    let t = screen.settle(&mut page);
    assert!(drawn(&t, crate::i18n::t(WORDS.store_inbox_note)) && !drawn(&t, crate::i18n::t(FORCE_LABEL)), "an inbox package is not offered");
    assert_eq!(t.iter().filter(|(_, x)| *x == admin("Remove\u{2026}")).count(), 1, "only the list's button is left: none in the panel");
}

#[test]
fn the_forced_removal_asks_twice_and_is_the_only_one_that_sends_force() {
    let (mut page, _, fake) = page_with_fake();
    let mut screen = Screen::new();
    page.drv_ui.selected_store = Some("oem50.inf".into());
    let t = screen.settle(&mut page);
    let at = last(&t, crate::i18n::t(FORCE_LABEL));
    let t = screen.click(&mut page, at);
    let ask = page.drv_ui.confirm_remove.clone().expect("the stronger confirmation opens");
    assert_eq!((ask.kind, ask.names.as_slice()), (RemoveKind::Forced, ["oem50.inf".to_string()].as_slice()));
    assert!(drawn(&t, "Remove oem50.inf even if in use?") && drawn(&t, FORCE_UNDERSTOOD), "{t:?}");
    assert!(t.iter().any(|(_, x)| x.starts_with("Runs pnputil /delete-driver oem50.inf /uninstall /force")));
    assert!(t.iter().any(|(_, x)| x.contains("stops working and may not come back")), "the stronger warning names the consequence");
    // The button does nothing until the user says they understand.
    let button = last(&t, &admin("Remove even if in use"));
    screen.click(&mut page, button);
    assert!(fake.actions.asked().is_empty() && page.drv_ui.confirm_remove.is_some());
    let check = last(&t, FORCE_UNDERSTOOD);
    screen.click(&mut page, check);
    assert!(page.drv_ui.confirm_remove.as_ref().is_some_and(|a| a.understood));
    fake.actions.answer_remove_packages(all_done(&["oem50.inf".into()], Some("Restore point created.")));
    let t = screen.settle(&mut page);
    let button = last(&t, &admin("Remove even if in use"));
    screen.click(&mut page, button);
    wait_for_the_job(&page);
    assert_eq!(fake.actions.asked(), [Asked::RemovePackages { names: vec!["oem50.inf".into()], force: true, restore_point: true }]);
}

#[test]
fn a_plain_removal_of_a_package_in_use_is_refused_with_the_stated_words_and_runs_nothing() {
    let (mut page, _, fake) = page_with_fake();
    let mut screen = Screen::new();
    page.drv_ui.confirm_remove = Some(RemoveAsk { kind: RemoveKind::Selected, names: vec!["oem50.inf".into()], understood: false });
    let t = screen.settle(&mut page);
    let at = last(&t, &admin("Remove"));
    screen.click(&mut page, at);
    assert!(fake.actions.asked().is_empty(), "nothing is asked for a refusal");
    assert_eq!(page.drv.lock().message.as_ref().map(|m| m.0.as_str()), Some("Not removed: oem50.inf (a device uses it)"));
}

#[test]
fn the_header_button_and_back_up_selected_open_the_backup_dialog_with_the_note() {
    let (mut page, _, fake) = page_with_fake();
    let mut screen = Screen::new();
    let t = screen.settle(&mut page);
    let at = last(&t, &admin("Back up drivers\u{2026}"));
    let t = screen.click(&mut page, at);
    assert_eq!(page.drv_ui.confirm_backup.as_ref().map(|a| a.names.clone()), Some(None), "every third-party package");
    assert!(drawn(&t, "Back up every third-party driver") && drawn(&t, crate::i18n::t(store::BACKUP_RESTORE_NOTE)), "{t:?}");
    assert!(drawn(&t, &format!("A dated subfolder is created (Drivers {}).", store::backup_folder("", today()).trim_start_matches(std::path::MAIN_SEPARATOR).trim_start_matches("Drivers "))));
    assert!(drawn(&t, &admin("Back up 12 packages")), "twelve third-party packages: {t:?}");
    // No folder yet: the button does nothing.
    let go = last(&t, &admin("Back up 12 packages"));
    screen.click(&mut page, go);
    assert!(fake.actions.asked().is_empty() && page.drv_ui.confirm_backup.is_some());
    let cancel = last(&t, "Cancel");
    screen.click(&mut page, cancel);
    assert!(page.drv_ui.confirm_backup.is_none());

    // Back up selected names the ticked packages.
    let free = store::old_removable(&page.drv.lock().store).remove(0);
    let package = page.drv.lock().store.iter().find(|p| p.published == free).unwrap().clone();
    page.drv_ui.ticked.toggle(&package);
    let t = screen.settle(&mut page);
    let at = last(&t, &admin(crate::i18n::t(BACKUP_SELECTED_LABEL)));
    let t = screen.click(&mut page, at);
    assert_eq!(page.drv_ui.confirm_backup.as_ref().and_then(|a| a.names.clone()), Some(vec![free.clone()]));
    assert!(drawn(&t, "Back up 1 selected package") && drawn(&t, &admin("Back up 1 package")), "{t:?}");
}

#[test]
fn confirming_the_backup_asks_the_adapter_to_export_into_the_dated_subfolder() {
    let (mut page, runner, fake) = page_with_fake();
    let mut screen = Screen::new();
    page.drv_ui.confirm_backup = Some(BackupAsk { names: None, folder: r"D:\Backups".into() });
    let t = screen.settle(&mut page);
    let all = store::third_party(&page.drv.lock().store);
    fake.actions.answer_export_packages(all_done(&all, None));
    let go = last(&t, &admin("Back up 12 packages"));
    screen.click(&mut page, go);
    wait_for_the_job(&page);
    let folder = store::backup_folder(r"D:\Backups", today());
    assert_eq!(fake.actions.asked(), [Asked::ExportPackages { names: all.clone(), folder: folder.clone() }]);
    assert!(runner.launches().is_empty());
    assert_eq!(page.drv.lock().message.as_ref().map(|m| m.0.clone()), Some(format!("Backed up 12 driver packages to {folder}.")));
    assert_eq!(page.drv_ui.backup_folder, r"D:\Backups", "the folder is remembered for the next backup");
    assert!(page.drv_ui.confirm_backup.is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn on_linux_the_update_band_lists_each_firmware_update_with_its_versions_notes_and_restart_need() {
    let (mut page, _, _) = page_with_fake();
    page.drv_ui.scope = Scope::Hardware;
    {
        let mut st = page.drv.lock();
        st.updates = Some(vec![firmware_update()].into());
        st.checked_at = "09:00".into();
    }
    let t = Screen::new().settle(&mut page);
    assert!(drawn(&t, "1 firmware update is ready for this PC"), "{t:?}");
    for text in ["SSD 980 PRO 2TB", "5B2QGXA7", "5B2QGXA7.1", "This release fixes a wear-levelling problem.\n\u{2022} Lowers the idle temperature", "Needs a restart to finish."] {
        assert!(drawn(&t, text), "{text:?} is drawn: {t:?}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn on_linux_a_firmware_update_that_cannot_install_now_says_why_and_is_not_offered() {
    let (mut page, _, _) = page_with_fake();
    page.drv_ui.scope = Scope::Hardware;
    let blocked = DriverUpdate { id: "a1b2".into(), model: "Touchpad".into(), version: "1.3".into(), current_version: "1.2".into(), blocked: Some("Not offered now: connect the computer to AC power.".into()), ..Default::default() };
    {
        let mut st = page.drv.lock();
        st.updates = Some(vec![firmware_update(), blocked].into());
        st.checked_at = "09:00".into();
    }
    let t = Screen::new().settle(&mut page);
    assert!(drawn(&t, "1 firmware update is ready for this PC"), "{t:?}");
    assert!(drawn(&t, "Touchpad 1.3: Not offered now: connect the computer to AC power."), "{t:?}");
    assert!(!drawn(&t, "Install it anyway"), "never offered");
    assert!(drawn(&t, "      Install update"), "only the other update is installed: {t:?}");
}

#[cfg(target_os = "linux")]
#[test]
fn on_linux_the_install_dialog_names_firmware_warns_not_to_disconnect_and_offers_no_restore_point() {
    let (mut page, _, _) = page_with_fake();
    page.drv_ui.scope = Scope::Hardware;
    page.drv.lock().updates = Some(vec![firmware_update()].into());
    page.drv_ui.confirm_job = Some(drivers::Redo::Updates(vec![firmware_update().id]));
    let t = Screen::new().settle(&mut page);
    assert!(drawn(&t, "Install firmware updates?"), "{t:?}");
    assert!(drawn(&t, "1 firmware update will be downloaded and installed."), "{t:?}");
    assert!(drawn(&t, "Do not disconnect the device or the power while it installs."), "{t:?}");
    assert!(!drawn(&t, "Create a restore point first"), "Linux keeps no restore point");
}
