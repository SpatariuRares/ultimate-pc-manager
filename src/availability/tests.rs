//! Tests for `crate::availability`.

use super::*;

/// Every owner of a system facility, gathered from the facilities.
fn owners() -> Vec<Owner> {
    let mut all: Vec<Owner> = Vec::new();
    for &facility in SystemFacility::ALL {
        if !all.contains(&owner(facility)) {
            all.push(owner(facility));
        }
    }
    all
}

#[test]
fn an_owner_declares_and_words_only_the_system_facilities_it_owns() {
    for by in owners() {
        for facility in declared(by) {
            assert_eq!(owner(*facility), by, "{by:?} declares {facility:?}, which it does not own");
        }
        for (facility, _) in reasons(by) {
            assert_eq!(owner(*facility), by, "{by:?} words {facility:?}, which it does not own");
        }
    }
}

#[test]
fn moving_to_the_trash_needs_program_launch_on_every_system() {
    assert_eq!(needs(SystemFacility::MoveToTrash), &[SystemFacility::ProgramLaunch]);
    if !system_has(SystemFacility::ProgramLaunch) {
        assert!(!system_has(SystemFacility::MoveToTrash), "never offered without program launch");
    }
}

#[test]
fn the_not_available_sentence_and_its_reason_follow_the_language() {
    crate::i18n::apply_choice("it");
    assert_eq!(unavailable_error(SystemFacility::Homebrew), "Non disponibile su questo sistema: richiede Homebrew.");
    crate::i18n::apply_choice("en");
}

#[test]
fn the_package_manager_words_why_homebrew_is_missing_on_every_system() {
    assert_eq!(owner(SystemFacility::Homebrew), Owner::PackageManager);
    assert!(reasons(Owner::PackageManager).iter().any(|(f, r)| *f == SystemFacility::Homebrew && crate::i18n::t(r) == "needs Homebrew"));
}

#[test]
fn only_a_passed_value_answers_and_no_test_branch_or_old_name_remains() {
    // A Windows checkout has CRLF line ends: read the source with LF ones.
    let src = include_str!("../availability.rs").replace("\r\n", "\n");
    let shipped = &src[..src.find(concat!("#[cfg(test)]\n", "mod tests")).expect("the tests module")];
    for word in [
        concat!("pub fn ", "is_available(facility"),
        concat!("pub fn ", "unavailable_text(facility"),
        concat!("pub fn ", "unavailable_facilities()"),
        concat!("fn ", "current()"),
        concat!("thread", "_local!"),
        concat!("unavailable_", "in_test"),
        concat!("cfg(", "test)"),
        concat!("as ", "Feature;"),
    ] {
        assert!(!shipped.contains(word), "the availability module still has {word:?}");
    }
}

#[test]
fn winget_is_a_package_source_need_and_no_facility_names_powershell() {
    assert_eq!(owner(SystemFacility::Winget), Owner::PackageManager, "winget is what the package source needs");
    assert!(!declared(Owner::Platform).contains(&SystemFacility::Winget), "the platform declares no tool");
    assert!(!reasons(Owner::Platform).iter().any(|(f, _)| *f == SystemFacility::Winget));
    for facility in SystemFacility::ALL {
        assert!(!format!("{facility:?}").contains("PowerShell"), "{facility:?} names a tool");
    }
}

#[test]
fn the_wording_is_one_sentence_with_or_without_a_reason() {
    assert_eq!(unavailable_error(SystemFacility::Notifications), "Not available on this system.");
    assert_eq!(not_read_on_this_system(), "Not available on this system.");
    assert_eq!(unavailable_error(SystemFacility::Homebrew), "Not available on this system: needs Homebrew.");
}

#[cfg(windows)]
#[test]
fn on_windows_the_reasons_name_only_windows_facilities() {
    assert_eq!(unavailable_error(SystemFacility::Winget), "Not available on this system: needs winget.");
    assert_eq!(unavailable_error(SystemFacility::PowerOptionsPanel), "Not available on this system: a Windows panel.");
    assert_eq!(unavailable_error(SystemFacility::MoveToTrash), "Not available on this system.", "no gio on Windows");
}

#[cfg(target_os = "linux")]
#[test]
fn on_linux_the_reasons_name_only_linux_facilities() {
    assert_eq!(unavailable_error(SystemFacility::Winget), "Not available on this system.", "no package source on Linux yet");
    assert_eq!(unavailable_error(SystemFacility::PowerOptionsPanel), "Not available on this system.");
    assert_eq!(unavailable_error(SystemFacility::MoveToTrash), "Not available on this system: needs gio.", "program launch is there: gio is what can be missing");
    assert!(system_has(SystemFacility::ProgramLaunch) && system_has(SystemFacility::MoveToTrash), "programs run, so the trash is offered");
    assert!(system_has(SystemFacility::Notifications), "posted to the desktop's notification service");
    assert!(!system_has(SystemFacility::Elevation), "elevation still answers not available");
}

#[cfg(target_os = "macos")]
#[test]
fn on_macos_the_finder_moves_to_the_trash_without_gio() {
    assert_eq!(unavailable_error(SystemFacility::Winget), "Not available on this system.", "winget is a Windows facility");
    assert_eq!(unavailable_error(SystemFacility::MoveToTrash), "Not available on this system.", "the Finder moves to the Trash");
    assert_eq!(unavailable_error(SystemFacility::CpuClocks), "Not available on this system: needs root.", "powermetrics needs root");
}

#[test]
fn everything_has_every_system_facility_and_no_not_available_text() {
    let everything = Availability::everything();
    for &facility in SystemFacility::ALL {
        assert!(everything.is_available(facility), "{facility:?}");
        assert_eq!(everything.unavailable_text(facility), None);
    }
    assert_eq!(everything.unavailable_facilities(), Vec::<SystemFacility>::new());
}

#[test]
fn everything_without_these_lacks_only_the_named_ones_with_todays_wording() {
    let value = Availability::everything_without(&[SystemFacility::DriverStore, SystemFacility::Homebrew]);
    assert!(!value.is_available(SystemFacility::DriverStore));
    assert!(!value.is_available(SystemFacility::Homebrew));
    assert_eq!(value.unavailable_text(SystemFacility::DriverStore).as_deref(), Some("Not available on this system."));
    assert_eq!(value.unavailable_text(SystemFacility::Homebrew).as_deref(), Some("Not available on this system: needs Homebrew."));
    assert!(value.is_available(SystemFacility::Winget), "the others stay available");
    assert_eq!(value.unavailable_facilities(), vec![SystemFacility::Homebrew, SystemFacility::DriverStore]);
}

#[test]
fn a_facility_missing_what_it_needs_gives_the_reason_of_what_is_missing() {
    let value = Availability::everything_without(&[SystemFacility::ProgramLaunch]);
    assert_eq!(value.unavailable_text(SystemFacility::MoveToTrash), value.unavailable_text(SystemFacility::ProgramLaunch));
    if !system_has(SystemFacility::ProgramLaunch) {
        assert_eq!(unavailable_error(SystemFacility::MoveToTrash), unavailable_error(SystemFacility::ProgramLaunch), "never blames what is there");
    }
}

#[test]
fn nothing_has_no_system_facility() {
    assert_eq!(Availability::nothing().unavailable_facilities(), SystemFacility::ALL.to_vec());
}

#[test]
fn without_program_launch_moving_to_the_trash_is_not_available() {
    let value = Availability::everything_without(&[SystemFacility::ProgramLaunch]);
    assert!(!value.is_available(SystemFacility::MoveToTrash), "Move to trash needs program launch");
    assert!(value.unavailable_text(SystemFacility::MoveToTrash).is_some());
    assert!(Availability::everything_without(&[SystemFacility::MoveToTrash]).is_available(SystemFacility::ProgramLaunch));
}

#[test]
fn this_system_has_what_its_owners_declare() {
    let here = Availability::this_system();
    for &facility in SystemFacility::ALL {
        assert_eq!(here.is_available(facility), system_has(facility), "{facility:?}");
    }
    assert!(here.is_available(SystemFacility::ProcessControl), "every supported system controls processes");
    #[cfg(windows)]
    assert!(!here.is_available(SystemFacility::Homebrew));
    #[cfg(not(windows))]
    assert!(!here.is_available(SystemFacility::Winget));
}

#[test]
fn the_value_is_cheap_to_share_across_worker_threads() {
    fn shareable<T: Copy + Send + Sync + 'static>(_: T) {}
    let value = Availability::everything_without(&[SystemFacility::CpuPower]);
    shareable(value);
    let on_worker = std::thread::spawn(move || value.is_available(SystemFacility::CpuPower)).join().unwrap();
    assert!(!on_worker);
}
