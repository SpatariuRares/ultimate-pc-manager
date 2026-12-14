//! Tests of how a listing reaches the state.

use super::*;

#[test]
fn a_failed_read_reaches_the_state_with_its_reason_not_as_an_empty_list() {
    let mut st = State { listing: true, ..Default::default() };
    publish_listing(&mut st, Err("the configuration manager answered 0x1f".into()), Err("access is denied".into()));
    assert!(!st.listing);
    assert_eq!(st.devices_error.as_deref(), Some("the configuration manager answered 0x1f"));
    assert_eq!(st.kernel_error.as_deref(), Some("access is denied"));
}

#[test]
fn a_successful_read_clears_the_last_error() {
    let mut st = State { devices_error: Some("old".into()), kernel_error: Some("old".into()), ..Default::default() };
    let kernel = vec![KernelDriver { service: "disk".into(), ..Default::default() }];
    publish_listing(&mut st, Ok(vec![]), Ok(kernel));
    assert_eq!(st.devices_error, None);
    assert_eq!(st.kernel_error, None);
    assert_eq!(st.kernel.len(), 1);
    assert!(st.devices.is_empty());
}

#[test]
fn a_failed_read_drops_the_rows_of_the_last_one() {
    let mut st = State { kernel: vec![KernelDriver::default()].into(), ..Default::default() };
    publish_listing(&mut st, Ok(vec![]), Err("gone".into()));
    assert!(st.kernel.is_empty(), "rows of an older read do not pass for this one");
}
