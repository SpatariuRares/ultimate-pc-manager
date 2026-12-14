//! The item actions: Move to Trash and its question, Show, Open, Copy
//! path, and the link to Installed Apps.

use super::*;

/// A scan of a temp tree holding `old/big.iso`, entered at `old`, with a recording runner.
fn trash_fixture(name: &str) -> (TempTree, DiskSpace, std::sync::Arc<crate::platform::RecordingRunner>, nav::Key) {
    trash_fixture_on(name, crate::availability::Availability::everything())
}

/// [`trash_fixture`] on a system with `availability`.
fn trash_fixture_on(name: &str, availability: crate::availability::Availability) -> (TempTree, DiskSpace, std::sync::Arc<crate::platform::RecordingRunner>, nav::Key) {
    let t = TempTree::new(name);
    t.file("old/big.iso", 4000);
    let (ctx, runner) = AddonContext::recording();
    let ctx = ctx.on(availability);
    let mut d = DiskSpace::default();
    d.start(&ctx);
    d.scan(&t.0, None);
    wait_idle(&d);
    d.navigate(nav::Move::Open(t.0.join("old")));
    let key = nav::Key::File(t.0.join("old").join("big.iso"));
    (t, d, runner, key)
}

fn said_by(d: &mut DiskSpace, f: impl FnOnce(&mut DiskSpace, &mut PageContext)) -> Vec<Action> {
    with_page(|page| {
        f(d, page);
        std::mem::take(&mut page.actions)
    })
}

fn key_path(key: &nav::Key) -> &Path {
    match key {
        nav::Key::File(p) | nav::Key::Folder(p) => p,
        _ => unreachable!(),
    }
}

#[test]
fn move_to_trash_asks_first_naming_the_item_and_its_size() {
    let (_t, mut d, runner, key) = trash_fixture("addon-trash-asks");
    let size = text::size(d.view().largest.iter().find(|(p, _)| Path::new(p) == key_path(&key)).expect("the file is among the largest").1);
    let said = said_by(&mut d, |d, page| d.act(actions::Verb::MoveToTrash, &key, page));
    assert!(said.is_empty(), "nothing is said before the answer: {said:?}");
    assert!(runner.launches().is_empty(), "nothing is run before the answer");
    let (title, question) = d.trash_question().expect("the confirmation is open");
    assert_eq!(title, "Move to trash?");
    assert!(question.contains("big.iso") && question.contains(&size), "{question}");
    // Cancel: nothing runs, nothing is said, the question is gone.
    let said = said_by(&mut d, |d, page| d.answer_trash(false, page));
    assert!(said.is_empty() && runner.launches().is_empty() && d.trash_question().is_none(), "{said:?}");
}

// Windows has no trash command (the trash is not offered there); see actions' own test.
#[cfg(not(windows))]
#[test]
fn a_confirmed_trash_runs_the_trash_command_on_the_item_and_says_the_result() {
    use crate::platform::{Launch, When};
    let (t, mut d, runner, key) = trash_fixture("addon-trash-runs");
    let file = t.0.join("old").join("big.iso");
    runner.prepare(When::Nth(0), 0, "");
    said_by(&mut d, |d, page| d.act(actions::Verb::MoveToTrash, &key, page));
    let said = said_by(&mut d, |d, page| d.answer_trash(true, page));
    let launches = runner.launches();
    let (trasher, trash_args) = actions::trash_command(&file).expect("this system's trash command");
    assert!(matches!(&launches[..], [Launch::Run { program, args, .. }] if program == trasher && *args == trash_args), "{launches:?}");
    assert!(matches!(&said[..], [Action::Say(s)] if *s == format!("Moved to the trash: {}. Rescan to update the sizes.", file.display())), "{said:?}");
    // The tool could not be started (the recording runner has no answer): the way to a missing tool.
    said_by(&mut d, |d, page| d.act(actions::Verb::MoveToTrash, &key, page));
    let said = said_by(&mut d, |d, page| d.answer_trash(true, page));
    let missing = crate::availability::unavailable_error(crate::availability::SystemFacility::MoveToTrash);
    assert!(matches!(&said[..], [Action::Say(s)] if s.ends_with(&missing) && !s.contains("cancel")), "{said:?}");
    // A vanished item is not even asked about.
    let gone = nav::Key::File(t.0.join("gone.bin"));
    let said = said_by(&mut d, |d, page| d.act(actions::Verb::MoveToTrash, &gone, page));
    assert!(matches!(&said[..], [Action::Say(s)] if s == crate::i18n::t(actions::MOVED)), "{said:?}");
    assert!(d.trash_question().is_none());
    assert_eq!(runner.launches().len(), 2, "nothing more was run");
}

#[test]
fn the_scanned_folder_is_never_moved_to_the_trash() {
    let (t, mut d, runner, _) = trash_fixture("addon-trash-root");
    d.navigate(nav::Move::Open(t.0.clone()));
    let said = said_by(&mut d, |d, page| d.act(actions::Verb::MoveToTrash, &nav::Key::ThisFolder, page));
    assert!(matches!(&said[..], [Action::Say(s)] if s == crate::i18n::t(actions::NOT_TRASHABLE)), "{said:?}");
    assert!(d.trash_question().is_none() && runner.launches().is_empty());
    let said = said_by(&mut d, |d, page| d.act(actions::Verb::MoveToTrash, &nav::Key::Folder(PathBuf::from("/")), page));
    assert!(matches!(&said[..], [Action::Say(_)]), "a filesystem root: said, not asked: {said:?}");
    assert!(d.trash_question().is_none());
}

#[test]
fn where_the_system_has_no_trash_the_action_says_so_through_availability() {
    use crate::availability::{Availability, SystemFacility};
    let value = Availability::everything_without(&[SystemFacility::MoveToTrash]);
    let (_t, mut d, runner, key) = trash_fixture_on("addon-trash-hidden", value);
    let said = said_by(&mut d, |d, page| d.act(actions::Verb::MoveToTrash, &key, page));
    // Program launch is in the value, so the reason is the trash's own, as this value words it.
    let why = value.unavailable_text(SystemFacility::MoveToTrash).expect("not available");
    assert!(matches!(&said[..], [Action::Say(s)] if *s == why), "{said:?}");
    assert!(d.trash_question().is_none() && runner.launches().is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn open_location_on_linux_launches_the_file_manager_on_the_folder_holding_the_item() {
    let (t, mut d, _, key) = trash_fixture("addon-open-location");
    let said = said_by(&mut d, |d, page| d.act(actions::Verb::ShowInExplorer, &key, page));
    let [Action::ShowInExplorer(path)] = &said[..] else { panic!("{said:?}") };
    let (opened, launches) = crate::run_open::recorded::launches(|| crate::run_open::reveal_in_explorer(path));
    assert_eq!(opened, Ok(()));
    assert_eq!(launches, [vec!["xdg-open".to_string(), t.0.join("old").display().to_string()]]);
}

#[test]
fn the_item_actions_show_open_or_copy_the_item_or_say_why_not() {
    let t = TempTree::new("addon-actions");
    t.file("games/big.pak", 4000);
    t.file("games/gone.pak", 1000);
    let (dir, pak, gone) = (t.0.join("games"), t.0.join("games").join("big.pak"), t.0.join("games").join("gone.pak"));
    let mut d = DiskSpace::default();
    let events = vec![Event::File(pak.clone(), 4000), Event::File(gone.clone(), 1000)];
    d.scan_with(t.0.clone(), None, move |job| deliver(job, events));
    wait_idle(&d);
    std::fs::remove_file(&gone).unwrap();
    let file = nav::Key::File(pak.clone());

    let said = with_page(|page| {
        d.act(actions::Verb::ShowInExplorer, &file, page);
        d.act(actions::Verb::CopyPath, &file, page);
        d.act(actions::Verb::ShowInExplorer, &nav::Key::File(gone.clone()), page);
        d.act(actions::Verb::CopyPath, &nav::Key::Rest, page);
        std::mem::take(&mut page.actions)
    });
    assert!(matches!(&said[0], Action::ShowInExplorer(p) if *p == pak), "Explorer, the file selected");
    assert!(matches!(&said[1], Action::Copy(s) if *s == pak.display().to_string()));
    assert!(matches!(&said[2], Action::Say(s) if s == "This item may have moved or been deleted since the scan."));
    assert!(matches!(&said[3], Action::Say(s) if s == "Item unavailable"));
    assert_eq!(said.len(), 4);

    with_page(|page| {
        d.act(actions::Verb::OpenFolder, &file, page);
        assert!(page.actions.is_empty(), "Open the folder stays in Disk Space");
    });
    let level = d.view().crumbs.last().map(|c| c.path.clone());
    assert_eq!(level, Some(dir.clone()), "it enters the folder holding the file");
    let this = with_page(|page| {
        d.act(actions::Verb::ShowInExplorer, &nav::Key::ThisFolder, page);
        std::mem::take(&mut page.actions)
    });
    assert!(matches!(&this[0], Action::ShowInExplorer(p) if *p == dir), "this folder is the level's folder");
}

#[test]
fn an_item_in_an_installed_apps_folder_links_to_its_row_there() {
    let d = DiskSpace::default();
    let events = vec![file(host("R:\\Apps\\Tool\\tool.exe"), 2500), file(host("R:\\setup.exe"), 400)];
    d.scan_with(host("R:\\"), None, move |job| deliver(job, events));
    wait_idle(&d);
    let (settings, sample) = (crate::settings::Settings::default(), Snapshot::default());
    let owns = std::cell::RefCell::new(|p: &Path| p.starts_with(host("R:\\Apps\\Tool")).then(|| crate::platform::Owner { addon: "installed-apps", page: "Installed Apps", label: "Tool".into() }));
    let mut page = PageContext::new(&settings, &sample);
    page.owners = Some(&owns);
    let tool = nav::Key::File(PathBuf::from(host("R:\\Apps\\Tool\\tool.exe")));
    assert_eq!(d.owner(&tool, &page).map(|o| o.label), Some("Tool".into()));
    assert_eq!(d.owner(&nav::Key::File(PathBuf::from(host("R:\\setup.exe"))), &page), None);
    assert_eq!(d.owner(&tool, &PageContext::new(&settings, &sample)), None, "Installed Apps off: no link");
    d.show_owner(&tool, &mut page);
    assert!(matches!(&page.actions[..], [Action::ShowIn { addon: "installed-apps", path }] if *path == PathBuf::from(host("R:\\Apps\\Tool\\tool.exe"))));
}
