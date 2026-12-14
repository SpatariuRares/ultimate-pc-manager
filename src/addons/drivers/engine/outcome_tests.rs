//! Tests of the kernel driver states and the unload offer.

use super::*;

fn kernel(running: bool, start_code: u32) -> KernelDriver {
    KernelDriver { running, start_code: Some(start_code), ..Default::default() }
}

#[test]
fn unload_is_not_offered_for_a_driver_that_is_not_loaded() {
    assert_eq!(kernel(false, 3).unload_note(true), (false, "Not loaded."));
    assert_eq!(kernel(false, 0).unload_note(false), (false, "Not loaded."));
}

#[test]
fn an_unread_configuration_offers_no_unload() {
    let unread = KernelDriver { running: true, start_code: None, ..Default::default() };
    let note = (false, "Not offered: its configuration could not be read.");
    assert_eq!(unread.unload_note(true), note);
    assert_eq!(unread.unload_note(false), note);
    assert_eq!(KernelDriver::default().unload_note(true), (false, "Not loaded."));
}

#[test]
fn every_service_state_has_its_own_label() {
    let names: Vec<_> = (1..=7).map(|c| crate::i18n::t(service_state_name(Some(c)).unwrap())).collect();
    assert_eq!(names, ["Stopped", "Start pending", "Stop pending", "Running", "Continue pending", "Pause pending", "Paused"]);
    assert_eq!(service_state_name(None), None);
    assert_eq!(service_state_name(Some(0)), None);
    assert_eq!(crate::i18n::t(KernelDriver { running: true, ..Default::default() }.state_label()), "Running");
    assert_eq!(crate::i18n::t(KernelDriver { running: false, ..Default::default() }.state_label()), "Stopped");
    assert_eq!(crate::i18n::t(KernelDriver { running: false, state_code: Some(3), ..Default::default() }.state_label()), "Stop pending");
}

#[test]
fn depends_on_text_lists_services_then_groups() {
    let d = KernelDriver { depends_services: vec!["Tcpip".into(), "Ndis".into()], depends_groups: vec!["Base".into()], ..Default::default() };
    assert_eq!(d.depends_on_text(), "Tcpip, Ndis, Base (group)");
    assert_eq!(KernelDriver::default().depends_on_text(), "");
}

#[test]
fn unload_is_not_offered_for_a_boot_or_system_start_driver() {
    let note = crate::i18n::t(words().started_at_boot);
    assert_eq!(kernel(true, 0).unload_note(true), (false, note));
    assert_eq!(kernel(true, 1).unload_note(false), (false, note));
}

#[test]
fn unload_without_administrator_rights_says_the_system_will_ask() {
    assert_eq!(kernel(true, 3).unload_note(false), (true, crate::i18n::t(words().unload_asks_rights)));
}

#[test]
fn unload_with_administrator_rights_is_offered() {
    assert_eq!(kernel(true, 2).unload_note(true), (true, "Offered: most drivers refuse the request while the system runs."));
}
