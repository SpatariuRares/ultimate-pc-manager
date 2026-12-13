//! Tests of the update search.

use super::*;
use crate::addons::drivers::action::Search;
use crate::addons::drivers::fake::{Asked, FakeAdapter};

/// A hub over the fake, its listing done, with one device at driver
/// version 2.0.0.0 for hardware PCI\X.
fn hub() -> (Hub, Arc<FakeAdapter>, Arc<crate::platform::RecordingRunner>) {
    let (ctx, runner) = AddonContext::recording();
    let fake = Arc::new(FakeAdapter::default());
    let hub = Hub::new(ctx, fake.clone());
    idle(&hub);
    let dev = DeviceDriver { instance_id: "dev".into(), hardware_ids: vec!["PCI\\X".into()], version: "2.0.0.0".into(), present: true, ..Default::default() };
    hub.lock().devices = vec![dev].into();
    (hub, fake, runner)
}

fn idle(hub: &Hub) {
    crate::addons::until("the hub is idle", || {
        let st = hub.lock();
        st.busy.is_none() && !st.listing
    });
}

/// An update for PCI\X at `version`.
fn offer(id: &str, version: &str) -> DriverUpdate {
    DriverUpdate { id: id.into(), title: format!("Acme ({version})"), hardware_id: "PCI\\X".into(), version: version.into(), ..Default::default() }
}

#[test]
fn a_search_by_hand_asks_the_adapter_and_shows_the_updates_matched_to_the_listed_drivers() {
    let (hub, fake, runner) = hub();
    fake.actions.answer_search(Search::Found(vec![offer("u1", "3.0.0.0"), offer("u2", "1.0.0.0")]));
    hub.check_updates();
    idle(&hub);
    assert_eq!(fake.actions.asked(), [Asked::SearchUpdates]);
    assert!(runner.launches().is_empty(), "the engine runs no program of its own");
    let st = hub.lock();
    let updates = st.updates.as_ref().expect("the updates are shown");
    let seen: Vec<_> = updates.iter().map(|u| (u.id.as_str(), u.device.as_deref(), u.newer)).collect();
    assert_eq!(seen, [("u1", Some("dev"), Some(true)), ("u2", Some("dev"), Some(false))]);
    assert!(!st.checked_at.is_empty(), "the page says when it checked");
    assert_eq!(st.hand_check.as_ref().map(|c| c.newer), Some(1), "Summary counts the one newer driver");
    assert_eq!(st.message, None);
}

#[test]
fn a_search_when_the_page_opens_shows_its_updates_but_is_not_kept_for_summary() {
    let (hub, fake, _) = hub();
    fake.actions.answer_search(Search::Found(vec![offer("u1", "3.0.0.0")]));
    hub.check_updates_on_open();
    idle(&hub);
    assert_eq!(fake.actions.asked(), [Asked::SearchUpdates]);
    let st = hub.lock();
    assert_eq!(st.updates.as_ref().map(|u| u.len()), Some(1));
    assert_eq!(st.hand_check, None);
}

#[test]
fn a_search_that_finds_nothing_shows_an_empty_list_and_no_newer_driver() {
    let (hub, fake, _) = hub();
    fake.actions.answer_search(Search::Found(Vec::new()));
    hub.check_updates();
    idle(&hub);
    let st = hub.lock();
    assert_eq!(st.updates.as_ref().map(|u| u.len()), Some(0));
    assert_eq!(st.hand_check.as_ref().map(|c| c.newer), Some(0));
    assert_eq!(st.message, None);
}

#[test]
fn a_failed_search_says_why_and_keeps_the_last_updates_and_summary() {
    let (hub, fake, _) = hub();
    fake.actions.answer_search(Search::Found(vec![offer("u1", "3.0.0.0")]));
    hub.check_updates();
    idle(&hub);
    fake.actions.answer_search(Search::Failed("0x8024402c".into()));
    hub.check_updates();
    idle(&hub);
    let st = hub.lock();
    assert_eq!(st.message, Some((format!("{}: 0x8024402c", crate::i18n::t(words().search_failed)), true)));
    assert_eq!(st.updates.as_ref().map(|u| u.len()), Some(1), "the last updates stay");
    assert_eq!(st.hand_check.as_ref().map(|c| c.newer), Some(1), "Summary keeps the last check");
}

#[test]
fn a_system_without_an_update_search_changes_nothing_on_the_page() {
    let (hub, fake, _) = hub();
    hub.check_updates();
    idle(&hub);
    assert_eq!(fake.actions.asked(), [Asked::SearchUpdates]);
    let st = hub.lock();
    assert!(st.updates.is_none() && st.hand_check.is_none() && st.message.is_none() && st.checked_at.is_empty());
}

#[test]
fn a_search_by_hand_while_another_job_runs_is_refused_and_says_so() {
    let (hub, fake, _) = hub();
    hub.lock().busy = Some("Installing\u{2026}".into());
    hub.check_updates();
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert!(fake.actions.asked().is_empty(), "no search starts");
    let st = hub.lock();
    assert!(st.busy_refused, "the user is told");
    assert_eq!(st.busy.as_deref(), Some("Installing\u{2026}"), "the running job is not affected");
}

#[test]
fn a_search_the_page_starts_by_itself_is_refused_silently() {
    let (hub, fake, _) = hub();
    hub.lock().busy = Some("Installing\u{2026}".into());
    hub.check_updates_on_open();
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert!(fake.actions.asked().is_empty());
    let st = hub.lock();
    assert!(!st.busy_refused);
    assert_eq!(st.message, None);
}

#[test]
fn a_search_that_runs_clears_an_old_refusal() {
    let (hub, fake, _) = hub();
    hub.lock().busy_refused = true;
    fake.actions.answer_search(Search::Found(Vec::new()));
    hub.check_updates();
    idle(&hub);
    assert!(!hub.lock().busy_refused);
}

#[test]
fn stopping_the_hub_halts_a_slow_search_at_once_and_drops_its_outcome() {
    let (hub, fake, _) = hub();
    fake.actions.hold_search();
    hub.check_updates();
    crate::addons::until("the search is asked", || fake.actions.asked() == [Asked::SearchUpdates]);
    hub.stop();
    crate::addons::until("the search is halted", || fake.actions.searches_halted() == 1);
    std::thread::sleep(std::time::Duration::from_millis(30));
    let st = hub.lock();
    assert!(st.updates.is_none() && st.message.is_none(), "its outcome is dropped");
}
