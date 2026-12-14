//! Tests of the device menu, the device actions and the problems scope.

use super::*;

#[test]
fn the_device_menu_offers_disable_and_restart_and_a_disabled_device_offers_enable() {
    let (mut page, mut screen) = (page_with(vec![device("Alpha NIC", "Net")], vec![]), Screen::new());
    let shown = device_menu(&mut screen, &mut page, "Alpha NIC");
    assert!(drawn(&shown, "Disable device") && drawn(&shown, "Restart device") && !drawn(&shown, "Enable device"), "{shown:?}");
    for old in ["Open the driver's folder", "Copy details", "Search online"] {
        assert!(drawn(&shown, old), "{old} is still in the menu");
    }

    let off = DeviceDriver { problem: 22, ..device("Beta NIC", "Net") };
    let (mut page, mut screen) = (page_with(vec![off], vec![]), Screen::new());
    let shown = device_menu(&mut screen, &mut page, "Beta NIC");
    assert!(drawn(&shown, "Enable device") && drawn(&shown, "Restart device") && !drawn(&shown, "Disable device"), "{shown:?}");
}

#[test]
fn the_panel_offers_the_device_actions_with_the_same_words() {
    let (mut page, mut screen) = (page_with(vec![device("Alpha NIC", "Net")], vec![]), Screen::new());
    page.drv_ui.selected_device = Some(r"ROOT\Alpha NIC\0000".into());
    let shown = screen.settle(&mut page);
    assert!(drawn(&shown, "Disable device") && drawn(&shown, "Restart device"), "{shown:?}");
    assert!(!shown.iter().any(|(_, t)| t.contains("stronger confirmation")), "an ordinary device has no stronger warning");
}

#[test]
fn the_menu_and_the_panel_offer_roll_back_driver_first_in_the_device_group() {
    let (mut page, mut screen) = (page_with(vec![device("Alpha NIC", "Net")], vec![]), Screen::new());
    let shown = device_menu(&mut screen, &mut page, "Alpha NIC");
    assert!(drawn(&shown, "Roll back driver") && drawn(&shown, "Disable device"), "{shown:?}");
    let y = |s: &str| shown.iter().find(|(_, t)| t.trim() == s).map(|(p, _)| p.y).unwrap();
    assert!(y("Roll back driver") < y("Disable device"), "it goes first in the group");
    let (mut page, mut screen) = (page_with(vec![device("Alpha NIC", "Net")], vec![]), Screen::new());
    page.drv_ui.selected_device = Some(r"ROOT\Alpha NIC\0000".into());
    let shown = screen.settle(&mut page);
    assert!(drawn(&shown, "Roll back driver"), "{shown:?}");
}

#[test]
fn rolling_back_asks_first_and_asks_the_adapter_with_the_restore_point_option() {
    let ((mut page, fake), mut screen) = (page_and_fake(vec![device("Alpha NIC", "Net")], vec![]), Screen::new());
    let shown = device_menu(&mut screen, &mut page, "Alpha NIC");
    screen.click(&mut page, at_button(&shown, "Roll back driver"), egui::PointerButton::Primary);
    let dialog = screen.settle(&mut page);
    assert!(drawn(&dialog, crate::i18n::t(drivers::words().rollback_consequence)), "{dialog:?}");
    assert!(fake.actions.asked().is_empty(), "nothing starts before the answer");
    screen.click(&mut page, at_button(&dialog, "Roll back driver"), egui::PointerButton::Primary);
    fake.actions.wait_for(1);
    assert_eq!(fake.actions.asked(), [asked_device(drivers::DeviceAction::Rollback, "Alpha NIC", true)]);
}

#[test]
fn rolling_back_a_protected_device_needs_the_stronger_warning_ticked() {
    let ((mut page, fake), mut screen) = (page_and_fake(vec![device("Alpha GPU", "Display")], vec![]), Screen::new());
    let shown = device_menu(&mut screen, &mut page, "Alpha GPU");
    screen.click(&mut page, at_button(&shown, "Roll back driver"), egui::PointerButton::Primary);
    let dialog = screen.settle(&mut page);
    assert!(drawn(&dialog, &format!("This is a display adapter: you may lose your screen or your boot disk until {}.", crate::i18n::t(drivers::words().system_restarts))), "{dialog:?}");
    screen.click(&mut page, at_button(&dialog, "Roll back driver"), egui::PointerButton::Primary);
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(fake.actions.asked().is_empty(), "inert before the tick");
}

#[test]
fn the_panel_says_a_protected_device_asks_for_a_stronger_confirmation() {
    let (mut page, mut screen) = (page_with(vec![device("Alpha GPU", "Display")], vec![]), Screen::new());
    page.drv_ui.selected_device = Some(r"ROOT\Alpha GPU\0000".into());
    let shown = screen.settle(&mut page);
    assert!(shown.iter().any(|(_, t)| t.starts_with("This is a display adapter") && t.contains("stronger confirmation")), "{shown:?}");
}

#[test]
fn no_problem_means_no_scope_and_no_band_line() {
    let (mut page, mut screen) = (page_with(vec![device("Alpha NIC", "Net"), DeviceDriver { present: false, problem: 45, ..device("Gone NIC", "Net") }], vec![]), Screen::new());
    page.drv_ui.show_disconnected = true;
    let shown = screen.settle(&mut page);
    assert!(!says(&shown, "Problems") && !says(&shown, "have a problem") && !says(&shown, "has a problem") && !drawn(&shown, "Show them"), "{shown:?}");
}

#[test]
fn the_band_counts_the_devices_with_a_problem_and_show_them_opens_the_problems_scope() {
    let devices = vec![device("Alpha NIC", "Net"), broken("Beta NIC", 10), broken("Gamma NIC", 28), DeviceDriver { present: false, ..broken("Gone NIC", 45) }];
    let (mut page, mut screen) = (page_with(devices, vec![]), Screen::new());
    page.drv_ui.show_disconnected = true;
    let shown = screen.settle(&mut page);
    assert!(drawn(&shown, "2 devices have a problem"), "a disconnected device is not counted: {shown:?}");
    assert!(shown.iter().any(|(_, t)| t.starts_with("Problems")), "the scope is there: {shown:?}");
    assert!(drawn(&shown, "Alpha NIC"), "the usual scope lists every device");

    let shown = screen.click(&mut page, at(&shown, "Show them"), egui::PointerButton::Primary);
    assert!(page.drv_ui.scope == Scope::Problems);
    assert!(drawn(&shown, "Beta NIC") && drawn(&shown, "Gamma NIC"), "{shown:?}");
    assert!(!drawn(&shown, "Alpha NIC") && !drawn(&shown, "Gone NIC"), "only the devices with a problem: {shown:?}");
    assert!(drawn(&shown, "Code 10: The device cannot start.") && drawn(&shown, "Code 28: No driver is installed."), "{shown:?}");
}

#[test]
fn a_single_problem_is_told_in_the_singular() {
    let (mut page, mut screen) = (page_with(vec![broken("Beta NIC", 43)], vec![]), Screen::new());
    let shown = screen.settle(&mut page);
    assert!(drawn(&shown, "1 device has a problem"), "{shown:?}");
}

#[test]
fn the_problems_scope_is_searched_like_the_others_and_says_so_when_empty() {
    let (mut page, mut screen) = (page_with(vec![broken("Beta NIC", 10), broken("Gamma NIC", 28)], vec![]), Screen::new());
    page.drv_ui.scope = Scope::Problems;
    page.drv_ui.search = "gamma".into();
    let shown = screen.settle(&mut page);
    assert!(drawn(&shown, "Gamma NIC") && !drawn(&shown, "Beta NIC"), "{shown:?}");

    let (mut page, mut screen) = (page_with(vec![device("Alpha NIC", "Net")], vec![]), Screen::new());
    page.drv_ui.scope = Scope::Problems;
    let shown = screen.settle(&mut page);
    assert!(drawn(&shown, "No device has a problem."), "{shown:?}");
}

#[test]
fn the_scope_count_is_worked_out_with_the_other_counts_once_per_change() {
    let (mut page, mut screen) = (page_with(vec![device("Alpha NIC", "Net"), broken("Beta NIC", 10)], vec![]), Screen::new());
    for _ in 0..4 {
        screen.settle(&mut page);
    }
    assert_eq!(page.derived_builds(), 1, "the count came with the first build");
    page.drv_ui.scope = Scope::Problems;
    screen.settle(&mut page);
    screen.settle(&mut page);
    assert_eq!(page.derived_builds(), 2, "the scope changed once");
    page.drv.lock().devices = vec![broken("Beta NIC", 10), broken("Gamma NIC", 28)].into();
    let shown = screen.settle(&mut page);
    screen.settle(&mut page);
    assert_eq!(page.derived_builds(), 3, "a new read of the devices");
    assert!(drawn(&shown, "2 devices have a problem"), "{shown:?}");
}

#[test]
fn the_panel_explains_the_code_and_links_each_suggestion_to_its_action() {
    // 43: Restart the device opens the same dialog as the Restart device button.
    let (mut page, mut screen) = (page_with(vec![broken("Beta NIC", 43)], vec![]), Screen::new());
    page.drv_ui.selected_device = Some(r"ROOT\Beta NIC\0000".into());
    let shown = screen.settle(&mut page);
    assert!(drawn(&shown, "Code 43: Windows stopped the device because it reported problems."), "{shown:?}");
    screen.click(&mut page, at(&shown, "Restart the device"), egui::PointerButton::Primary);
    let pending = page.drv_ui.confirm_device.clone().expect("the dialog opens");
    assert!(pending.action == drivers::DeviceAction::Restart && pending.instance_id == r"ROOT\Beta NIC\0000");

    // 22: Enable the device.
    let (mut page, mut screen) = (page_with(vec![broken("Off NIC", 22)], vec![]), Screen::new());
    page.drv_ui.selected_device = Some(r"ROOT\Off NIC\0000".into());
    let shown = screen.settle(&mut page);
    assert!(drawn(&shown, "Code 22: The device is disabled."), "{shown:?}");
    screen.click(&mut page, at(&shown, "Enable the device"), egui::PointerButton::Primary);
    assert!(page.drv_ui.confirm_device.as_ref().is_some_and(|c| c.action == drivers::DeviceAction::Enable));

    // 10: the page has no driver action for it without an offer, so it is advice only.
    let (mut page, mut screen) = (page_with(vec![broken("Bad NIC", 10)], vec![]), Screen::new());
    page.drv_ui.selected_device = Some(r"ROOT\Bad NIC\0000".into());
    let shown = screen.settle(&mut page);
    assert!(drawn(&shown, "Update or reinstall the driver"), "{shown:?}");
    screen.click(&mut page, at(&shown, "Update or reinstall the driver"), egui::PointerButton::Primary);
    assert!(page.drv_ui.confirm_device.is_none() && page.drv_ui.confirm_job.is_none(), "nothing to link to");
}

#[test]
fn a_working_device_has_no_problem_section_in_the_panel() {
    let (mut page, mut screen) = (page_with(vec![device("Alpha NIC", "Net")], vec![]), Screen::new());
    page.drv_ui.selected_device = Some(r"ROOT\Alpha NIC\0000".into());
    let shown = screen.settle(&mut page);
    assert!(!says(&shown, "Code ") && !drawn(&shown, "Try:"), "{shown:?}");
}

#[test]
fn a_device_action_asks_first_saying_what_will_happen_and_launches_nothing_before_the_answer() {
    let ((mut page, fake), mut screen) = (page_and_fake(vec![device("Alpha NIC", "Net")], vec![]), Screen::new());
    let shown = device_menu(&mut screen, &mut page, "Alpha NIC");
    screen.click(&mut page, at_button(&shown, "Disable device"), egui::PointerButton::Primary);
    let dialog = screen.settle(&mut page);
    assert!(drawn(&dialog, "The device stops working until you enable it again."), "{dialog:?}");
    assert!(drawn(&dialog, "Create a restore point first") || dialog.iter().any(|(_, t)| t.contains("restore point")), "{dialog:?}");
    assert!(fake.actions.asked().is_empty());
    screen.click(&mut page, at(&dialog, "Cancel"), egui::PointerButton::Primary);
    assert!(page.drv_ui.confirm_device.is_none());
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert!(fake.actions.asked().is_empty(), "cancel changes nothing");
}

#[test]
fn confirming_an_ordinary_device_action_asks_the_adapter_with_the_restore_point_option() {
    let ((mut page, fake), mut screen) = (page_and_fake(vec![device("Alpha NIC", "Net")], vec![]), Screen::new());
    let shown = device_menu(&mut screen, &mut page, "Alpha NIC");
    screen.click(&mut page, at_button(&shown, "Restart device"), egui::PointerButton::Primary);
    let dialog = screen.settle(&mut page);
    screen.click(&mut page, at_button(&dialog, "Restart device"), egui::PointerButton::Primary);
    fake.actions.wait_for(1);
    assert_eq!(fake.actions.asked(), [asked_device(drivers::DeviceAction::Restart, "Alpha NIC", true)], "the option is on by default");
}

#[test]
fn a_protected_device_needs_the_stronger_warning_ticked_before_the_confirm_button_works() {
    let ((mut page, fake), mut screen) = (page_and_fake(vec![device("Alpha GPU", "Display")], vec![]), Screen::new());
    let shown = device_menu(&mut screen, &mut page, "Alpha GPU");
    screen.click(&mut page, at_button(&shown, "Disable device"), egui::PointerButton::Primary);
    let dialog = screen.settle(&mut page);
    assert!(
        drawn(&dialog, &format!("This is a display adapter: you may lose your screen or your boot disk until {}.", crate::i18n::t(drivers::words().system_restarts))),
        "{dialog:?}"
    );
    // The button is off until the box is ticked: a click launches nothing.
    screen.click(&mut page, at_button(&dialog, "Disable device"), egui::PointerButton::Primary);
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(fake.actions.asked().is_empty(), "the confirm button is inert before the explicit tick");
    assert!(page.drv_ui.confirm_device.is_some(), "the dialog stays open");

    let dialog = screen.settle(&mut page);
    screen.click(&mut page, at(&dialog, "I understand, continue anyway"), egui::PointerButton::Primary);
    assert!(page.drv_ui.confirm_device.as_ref().is_some_and(|c| c.understood));
    let dialog = screen.settle(&mut page);
    screen.click(&mut page, at_button(&dialog, "Disable device"), egui::PointerButton::Primary);
    fake.actions.wait_for(1);
    assert_eq!(fake.actions.asked(), [asked_device(drivers::DeviceAction::Disable, "Alpha GPU", true)]);
}

#[test]
fn enabling_a_protected_device_needs_no_stronger_warning() {
    let off = DeviceDriver { problem: 22, ..device("Alpha GPU", "Display") };
    let mut page = page_with(vec![off.clone()], vec![]);
    page.drv_ui.confirm_device = Some(DeviceConfirm::new(drivers::DeviceAction::Enable, &off));
    assert!(page.drv_ui.confirm_device.as_ref().unwrap().confirmable());
    let restart = DeviceConfirm::new(drivers::DeviceAction::Restart, &off);
    assert!(!restart.confirmable(), "restarting it does");
}

#[test]
fn the_device_actions_are_off_while_another_job_runs() {
    let ((mut page, fake), mut screen) = (page_and_fake(vec![device("Alpha NIC", "Net")], vec![]), Screen::new());
    page.drv.lock().busy = Some("Installing\u{2026}".into());
    let shown = device_menu(&mut screen, &mut page, "Alpha NIC");
    screen.click(&mut page, at_button(&shown, "Disable device"), egui::PointerButton::Primary);
    screen.settle(&mut page);
    assert!(page.drv_ui.confirm_device.is_none(), "a disabled entry opens nothing");
    assert!(fake.actions.asked().is_empty());
}
