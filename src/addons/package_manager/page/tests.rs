//! The page's tests: notes, statuses and the scope a job takes.

use super::*;

#[test]
fn the_waiting_note_names_the_source_of_the_system() {
    use super::super::catalog::sources_on;
    use crate::system::System;
    assert_eq!(waiting_note(sources_on(System::Windows)[0].name()), "Search, bundles and the installed list appear when winget is ready.");
    assert_eq!(waiting_note(sources_on(System::MacOs)[0].name()), "Search, bundles and the installed list appear when Homebrew is ready.");
}

#[test]
fn a_status_reads_as_its_word_and_its_reason() {
    assert_eq!(status_parts("Failed: exit code 1603"), ("Failed", "exit code 1603"));
    assert_eq!(status_parts("To install by hand: https://example.com/a"), ("To install by hand", "https://example.com/a"));
    assert_eq!(status_parts("Installed"), ("Installed", ""));
}

#[test]
fn the_scope_follows_the_command_and_a_new_job_takes_the_band_again() {
    let mut view = View { moved_on: true, ..View::default() };
    view.follow(&Command::ListInstalled);
    assert_eq!(view.scope, Scope::Installed);
    view.follow(&Command::CreateBundle);
    assert_eq!(view.scope, Scope::Bundles);
    view.follow(&Command::Search("vlc".into()));
    assert_eq!(view.scope, Scope::Results);
    view.follow(&Command::RetryFailed);
    assert_eq!((view.latest, view.moved_on), (Latest::Series, false));
    view.follow(&Command::Install(Default::default()));
    assert_eq!(view.latest, Latest::Single);
}
