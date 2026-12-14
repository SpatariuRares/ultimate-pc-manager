//! Tests of how an update check reaches the state.

use super::*;

/// Updates for the one device of [`state`] at these versions (empty:
/// for no known device).
fn found(versions: &[&str]) -> Result<Vec<DriverUpdate>, String> {
    Ok(versions
        .iter()
        .enumerate()
        .map(|(i, v)| DriverUpdate { id: format!("u{i}"), version: v.to_string(), hardware_id: if v.is_empty() { String::new() } else { "PCI\\X".into() }, ..Default::default() })
        .collect())
}

/// A state with one device at driver version 2.0.0.0.
fn state() -> State {
    let dev = DeviceDriver { instance_id: "dev".into(), hardware_ids: vec!["PCI\\X".into()], version: "2.0.0.0".into(), present: true, ..Default::default() };
    State { devices: vec![dev].into(), ..Default::default() }
}

#[test]
fn only_a_check_by_hand_is_kept_for_summary() {
    let mut st = state();
    publish_check(&mut st, found(&["3.0.0.0"]), false, "09:00");
    assert_eq!(st.hand_check, None, "a check made when the page opened does not count");
    assert_eq!(st.checked_at, "09:00", "the page still shows it");

    publish_check(&mut st, found(&["3.0.0.0", "", "1.0.0.0"]), true, "14:03");
    assert_eq!(st.hand_check, Some(HandCheck { newer: 2, at: "14:03".into() }));

    publish_check(&mut st, found(&[]), false, "15:00");
    assert_eq!(st.hand_check, Some(HandCheck { newer: 2, at: "14:03".into() }), "a later automatic check changes nothing on Summary");
    assert_eq!(st.updates.as_ref().map(|u| u.len()), Some(0), "but the page shows its outcome");
}

#[test]
fn a_failed_check_keeps_the_last_one() {
    let mut st = state();
    publish_check(&mut st, found(&[""]), true, "14:03");
    publish_check(&mut st, Err("offline".into()), true, "14:10");
    assert_eq!(st.hand_check, Some(HandCheck { newer: 1, at: "14:03".into() }));
    assert_eq!(st.message, Some((format!("{}: offline", crate::i18n::t(words().search_failed)), true)));
}
