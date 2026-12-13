//! The lists, the legend, navigation through the tree, and the chip.

use super::*;

#[test]
fn the_file_type_legend_counts_every_category_in_a_fixed_order() {
    let v = finished_scan(vec![file(host("R:\\v\\a.MP4"), 3000), file(host("R:\\v\\b.jpg"), 1000), file(host("R:\\d\\c.pdf"), 50), file(host("R:\\setup.exe"), 400)]);
    let legend: Vec<_> = v.types.iter().map(|t| (t.category.name(), t.files, t.bytes)).collect();
    assert_eq!(
        legend,
        vec![("Media", 2, 4000), ("Documents", 1, 50), ("Code", 0, 0), ("Archives", 0, 0), ("Applications", 1, 400), ("System", 0, 0), ("Other", 0, 0)]
    );
    assert_eq!(text::files(v.types[0].files), "2 files");
    assert_eq!(text::files(v.types[1].files), "1 file");
}

#[test]
fn the_lists_follow_the_group_chosen() {
    let v = finished_scan(vec![
        file(host("R:\\v\\a.mp4"), 3000),
        file(host("R:\\v\\b.mp4"), 1000),
        file(host("R:\\d\\c.pdf"), 50),
        file(host("R:\\d\\e\\f.zip"), 2500),
        file(host("R:\\setup.exe"), 400),
    ]);
    let rows = |g: Group| v.rows(g).into_iter().map(|r| (r.label, r.bytes)).collect::<Vec<_>>();
    let names = |g: Group| v.rows(g).into_iter().map(|r| (name(&r.label).to_string(), r.bytes)).collect::<Vec<_>>();
    let s = |l: &[(&str, u64)]| l.iter().map(|(n, b)| (n.to_string(), *b)).collect::<Vec<_>>();
    assert_eq!(names(Group::FileSize), s(&[("a.mp4", 3000), ("f.zip", 2500), ("b.mp4", 1000), ("setup.exe", 400), ("c.pdf", 50)]));
    assert_eq!(rows(Group::FileType), s(&[("Media", 4000), ("Archives", 2500), ("Applications", 400), ("Documents", 50)]), "only types present, largest first");
    assert_eq!(v.rows(Group::FileType)[0].detail.as_deref(), Some("2 files"));
    assert_eq!(names(Group::FolderSize), s(&[("v", 4000), ("d", 2550)]));
    assert_eq!(v.rows(Group::FileSize)[0].category, Some(Category::Media), "files are coloured by type");
    assert_eq!(v.rows(Group::FolderSize)[0].path.as_deref().map(name), Some("v"));
    assert_eq!(v.rows(Group::FileType)[0].path, None, "a type is not a place");
    assert_eq!(text::file_types(v.rows(Group::FileType).len() as u64), "4 file types");
}

#[test]
fn the_lists_and_the_legend_follow_the_level_entered() {
    let mut d = DiskSpace::default();
    let events = vec![file(host("R:\\v\\a.mp4"), 3000), file(host("R:\\d\\c.pdf"), 50), file(host("R:\\d\\e\\f.zip"), 2500), file(host("R:\\setup.exe"), 400)];
    d.scan_with(host("R:\\"), None, move |job| deliver(job, events));
    wait_idle(&d);
    d.navigate(nav::Move::Crumb(PathBuf::from(host("R:\\d"))));
    let v = d.view();
    let crumbs: Vec<_> = v.crumbs.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(crumbs, [host("R:\\"), "d"]);
    let names = |g: Group| v.rows(g).into_iter().map(|r| (name(&r.label).to_string(), r.bytes)).collect::<Vec<_>>();
    assert_eq!(names(Group::FileSize), [("f.zip".to_string(), 2500), ("c.pdf".to_string(), 50)]);
    assert_eq!(names(Group::FolderSize), [("e".to_string(), 2500)]);
    let legend: Vec<_> = v.types.iter().filter(|t| t.files > 0).map(|t| (t.category.name(), t.bytes)).collect();
    assert_eq!(legend, [("Documents", 50), ("Archives", 2500)]);
    let pieces: Vec<_> = v.pieces.iter().map(|p| (p.label.as_str(), p.bytes)).collect();
    assert_eq!(pieces, [("e", 2500), ("this folder", 50)]);
    assert_eq!(v.largest_file.as_ref().map(|f| name(&f.0)), Some("a.mp4"), "the status band stays on the whole scan");

    d.navigate(nav::Move::ThisFolderOnly(true));
    let v = d.view();
    assert_eq!(names(Group::FolderSize), [("e".to_string(), 2500)], "the old view is unchanged");
    let only = |g: Group| v.rows(g).into_iter().map(|r| (name(&r.label).to_string(), r.bytes)).collect::<Vec<_>>();
    assert_eq!(only(Group::FileSize), [("c.pdf".to_string(), 50)]);
    assert!(only(Group::FolderSize).is_empty());
    assert_eq!(v.types.iter().map(|t| t.bytes).sum::<u64>(), 50);
    assert!(v.this_folder_only);
}

#[test]
fn navigating_moves_through_the_measured_tree() {
    let mut d = DiskSpace::default();
    d.navigate(nav::Move::Crumb(PathBuf::from(host("R:\\d"))));
    assert!(d.view().crumbs.is_empty(), "nothing measured, nowhere to go");
    let events = vec![file(host("R:\\d\\e\\f.zip"), 2500), file(host("R:\\setup.exe"), 400)];
    d.scan_with(host("R:\\"), None, move |job| deliver(job, events));
    wait_idle(&d);
    d.navigate(nav::Move::Open(PathBuf::from(host("R:\\d\\e\\f.zip"))));
    let crumbs: Vec<_> = d.view().crumbs.into_iter().map(|c| c.label).collect();
    assert_eq!(crumbs, [host("R:\\"), "d", "e"]);
    d.navigate(nav::Move::Parent);
    assert_eq!(d.view().crumbs.len(), 2);
}

/// A finished scan of R:\ with a folder of two videos and a file at the root.
fn chip_scan() -> DiskSpace {
    let d = DiskSpace::default();
    let events = vec![file(host("R:\\v\\a.mp4"), 3000), file(host("R:\\v\\b.mp4"), 1000), file(host("R:\\setup.exe"), 400)];
    d.scan_with(host("R:\\"), None, move |job| deliver(job, events));
    wait_idle(&d);
    d
}

type ChipWords = Option<(String, String, u64, Option<String>)>;

/// The chip's words: name, second line, size, path.
fn chip_words(d: &DiskSpace) -> ChipWords {
    d.view().chip.map(|c| (c.name, c.detail, c.bytes, c.path))
}

fn words(name: &str, detail: &str, bytes: u64, path: Option<&str>) -> ChipWords {
    Some((name.into(), detail.into(), bytes, path.map(String::from)))
}

#[test]
fn clicking_a_piece_shows_its_chip_at_the_click_point_with_name_files_or_type_size_and_path() {
    let mut d = chip_scan();
    assert_eq!(d.view().chip, None, "nothing clicked yet");
    let v = nav::Key::Folder(PathBuf::from(host("R:\\v")));
    d.navigate(nav::Move::Pick(v.clone(), [120.0, 80.0]));
    let chip = d.view().chip.expect("a chip");
    assert_eq!((chip.key, chip.at), (v.clone(), Some([120.0, 80.0])), "at the click point");
    assert_eq!(chip_words(&d), words("v", "2 files", 4000, Some(host("R:\\v"))));
    d.navigate(nav::Move::Pick(nav::Key::ThisFolder, [10.0, 20.0]));
    assert_eq!(chip_words(&d), words("this folder", "1 file", 400, Some(host("R:\\"))), "this folder is the level's folder");
    d.navigate(nav::Move::Activate(v.clone()));
    d.navigate(nav::Move::ThisFolderOnly(true));
    d.navigate(nav::Move::Pick(nav::Key::File(PathBuf::from(host("R:\\v\\a.mp4"))), [5.0, 5.0]));
    assert_eq!(chip_words(&d), words("a.mp4", "Media", 3000, Some(host("R:\\v\\a.mp4"))), "a file says its type");
}

#[test]
fn the_chip_goes_on_a_click_on_empty_canvas_and_on_another_level() {
    let mut d = chip_scan();
    let v = nav::Key::Folder(PathBuf::from(host("R:\\v")));
    let pick = |d: &mut DiskSpace, key: &nav::Key| {
        d.navigate(nav::Move::Pick(key.clone(), [50.0, 50.0]));
        assert!(d.view().chip.is_some(), "{key:?}");
    };
    pick(&mut d, &v);
    d.navigate(nav::Move::Select(None));
    assert_eq!(d.view().chip, None, "a click on empty canvas");
    pick(&mut d, &v);
    d.navigate(nav::Move::Activate(v.clone()));
    assert_eq!(d.view().chip, None, "entering a folder");
    pick(&mut d, &nav::Key::ThisFolder);
    d.navigate(nav::Move::ThisFolderOnly(true));
    assert_eq!(d.view().chip, None, "This Folder Only");
    pick(&mut d, &nav::Key::File(PathBuf::from(host("R:\\v\\a.mp4"))));
    d.navigate(nav::Move::Parent);
    assert_eq!(d.view().chip, None, "Parent");
    d.navigate(nav::Move::Parent);
    pick(&mut d, &nav::Key::ThisFolder);
    d.navigate(nav::Move::Crumb(PathBuf::from(host("R:\\"))));
    assert_eq!(d.view().chip, None, "a breadcrumb");
}

#[test]
fn start_clears_the_chip() {
    let store = TempStore::new("addon-chip-start");
    let t = TempTree::new("addon-chip-start");
    t.file("games/big.pak", 4000);
    let mut d = with_history(&store);
    d.command(Command::Target(Target::Folder(t.0.display().to_string())), &[]);
    d.command(Command::Start, &[]);
    wait_idle(&d);
    let games = nav::Key::Folder(t.0.join("games"));
    d.navigate(nav::Move::Pick(games.clone(), [50.0, 50.0]));
    assert!(d.view().chip.is_some());
    d.command(Command::Start, &[]);
    let v = wait_idle(&d);
    assert!(v.pieces.iter().any(|p| p.key == games), "the new scan has the same folder");
    assert_eq!(v.chip, None);
}

#[test]
fn the_selected_item_shows_its_chip_on_its_piece_for_the_keyboard() {
    let mut d = chip_scan();
    let v = nav::Key::Folder(PathBuf::from(host("R:\\v")));
    d.navigate(nav::Move::Select(Some(v.clone())));
    let chip = d.view().chip.expect("the selection's chip");
    assert_eq!((chip.key, chip.at), (v, None), "no click point: drawn on its piece");
    assert_eq!(chip_words(&d), words("v", "2 files", 4000, Some(host("R:\\v"))));
    d.navigate(nav::Move::Select(Some(nav::Key::Folder(PathBuf::from(host("R:\\elsewhere"))))));
    assert_eq!(d.view().chip, None, "an item that is no piece of the level has no chip");
}

#[test]
fn the_chips_show_in_file_explorer_and_copy_path_are_the_item_actions() {
    let t = TempTree::new("addon-chip-actions");
    t.file("games/big.pak", 4000);
    t.file("old/gone.pak", 1000);
    let (games, old) = (t.0.join("games"), t.0.join("old"));
    let mut d = DiskSpace::default();
    let events = vec![Event::File(games.join("big.pak"), 4000), Event::File(old.join("gone.pak"), 1000)];
    d.scan_with(t.0.clone(), None, move |job| deliver(job, events));
    wait_idle(&d);
    std::fs::remove_dir_all(&old).unwrap();
    let chip_of = |d: &mut DiskSpace, dir: &Path| {
        d.navigate(nav::Move::Pick(nav::Key::Folder(dir.to_path_buf()), [1.0, 1.0]));
        d.view().chip.expect("a chip").key
    };
    let said = with_page(|page| {
        let key = chip_of(&mut d, &games);
        d.act(actions::Verb::ShowInExplorer, &key, page);
        d.act(actions::Verb::CopyPath, &key, page);
        let key = chip_of(&mut d, &old);
        d.act(actions::Verb::ShowInExplorer, &key, page);
        d.act(actions::Verb::CopyPath, &key, page);
        std::mem::take(&mut page.actions)
    });
    assert!(matches!(&said[0], Action::ShowInExplorer(p) if *p == games));
    assert!(matches!(&said[1], Action::Copy(s) if *s == games.display().to_string()));
    for gone in &said[2..] {
        assert!(matches!(gone, Action::Say(s) if s == "This item may have moved or been deleted since the scan."), "{gone:?}");
    }
    assert_eq!(said.len(), 4);
}

#[test]
fn the_page_and_its_settings_speak_italian_when_italian_is_chosen() {
    let t = TempTree::new("addon-italian");
    t.file("games/big.pak", 4000);
    let mut d = DiskSpace::default();
    let events = vec![Event::File(t.0.join("games").join("big.pak"), 4000)];
    d.scan_with(t.0.clone(), None, move |job| deliver(job, events));
    wait_idle(&d);
    crate::i18n::apply_choice("it");
    let page = crate::test_ui::drawn_lines_in(egui::vec2(1400.0, 1000.0), |ui, page| d.ui(ui, page));
    let settings = crate::test_ui::drawn_lines(|ui, page| d.settings_section(ui, page));
    crate::i18n::apply_choice("");
    for italian in ["Raggruppa: Dimensione file", "Vista: Sfere", "Tipo di file", "Cronologia", "Cartella più grande", "Multimediali", "Completata"] {
        assert!(page.iter().any(|w| w == italian), "{italian} in {page:?}");
    }
    for italian in ["ANALISI", "Chiedi prima di interrompere un'analisi", "Cartella della cronologia", "Mostra un riquadro nel Riepilogo"] {
        assert!(settings.iter().any(|w| w == italian), "{italian} in {settings:?}");
    }
}
