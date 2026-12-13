//! Tests of the driver age rows.

use super::*;

fn driver(provider: &str, date: &str) -> DeviceDriver {
    // As the Windows adapter reads it.
    let third_party = crate::addons::drivers::windows_listing::third_party_on_windows(provider);
    DeviceDriver { provider: provider.into(), third_party, date: date.into(), ..Default::default() }
}

#[test]
fn the_systems_own_drivers_with_the_placeholder_date_read_as_shipped_with_it() {
    let words = PageWords { shipped_with_system: Some("With the system"), ..*WORDS };
    assert_eq!(shipped_with_system(&driver("Microsoft", "2006-06-21"), &words), Some("With the system"));
    assert_eq!(shipped_with_system(&driver("Microsoft", "2023-04-02"), &words), None, "a real date is shown");
    assert_eq!(shipped_with_system(&driver("Realtek", "2006-06-21"), &words), None, "a third-party driver keeps its date");
    assert_eq!(shipped_with_system(&driver("Microsoft", ""), &words), None, "no date, nothing to replace");
}

#[test]
fn where_the_system_has_no_placeholder_date_its_own_old_drivers_keep_their_date() {
    let words = PageWords { shipped_with_system: None, ..*WORDS };
    assert_eq!(shipped_with_system(&driver("Microsoft", "2006-06-21"), &words), None);
}

#[test]
fn where_the_system_names_no_driverless_case_a_device_without_a_service_has_no_driver_row() {
    let words = PageWords { driver_row: "Service", no_driver: None, ..*WORDS };
    assert_eq!(driver_row(&DeviceDriver { service: "nvlddmkm".into(), ..driver("Acme", "2025-01-01") }, &words), Some(("Service", "nvlddmkm".to_string())));
    assert_eq!(driver_row(&driver("Acme", "2025-01-01"), &words), None);
}

#[test]
fn third_party_drivers_older_than_the_threshold_get_check_the_maker() {
    let today = (2026, 11, 17);
    let old = driver("Realtek", "2023-11-17");
    assert_eq!(check_the_maker(&old, today, 3), Some(3), "exactly three years");
    assert_eq!(check_the_maker(&driver("Realtek", "2023-11-18"), today, 3), None, "a day short of three years");
    assert_eq!(check_the_maker(&old, today, 4), None, "a higher threshold");
    assert_eq!(check_the_maker(&old, today, 2), Some(3), "a lower threshold");
    assert_eq!(check_the_maker(&driver("Microsoft", "2015-01-01"), today, 3), None, "Windows' own drivers come with Windows Update");
    assert_eq!(check_the_maker(&driver("Realtek", "unknown"), today, 3), None);
}
