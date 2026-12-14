//! History: saving finished scans, opening saved ones, the history
//! folder and Clear History; racing scan threads.

use super::*;

#[test]
fn a_finished_scan_is_saved_to_history_and_a_stopped_one_is_not() {
    let store = TempStore::new("addon-save");
    let d = with_history(&store);
    assert_eq!(d.history(), history::Shelf::default());
    d.scan_with(host("R:\\"), None, r_scan);
    let shelf = wait_saved(&d, 1);
    assert_eq!(shelf.entries.len(), 1);
    let e = &shelf.entries[0];
    assert_eq!((e.root_path.as_str(), e.total_bytes, e.file_count, e.unreadable_count), (host("R:\\"), 5100, 2, 1));
    assert_eq!(store.0.list(), shelf, "it is on disk");

    let (stopped, wait_stopped) = channel();
    d.scan_with(host("R:\\"), None, move |job| {
        r_scan(job);
        while !job.cancelled() {
            std::thread::sleep(Duration::from_millis(1));
        }
        stopped.send(()).unwrap();
    });
    d.stop_scan();
    wait_stopped.recv().unwrap();
    wait_phase(&d, Phase::Stopped);
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(d.history().entries.len(), 1, "a stopped scan is not saved");
    assert_eq!(store.0.list().entries.len(), 1);
}

fn wait_files(d: &DiskSpace, n: u64) -> View {
    let t = Instant::now();
    while d.view().files != n && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(1));
    }
    d.view()
}

fn wait_threads_down_to(d: &DiskSpace, n: usize) {
    let t = Instant::now();
    while d.scan_threads() > n && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A fake scan of S:\ that measures one file, waits for `go`, then
/// measures a second one.
fn s_scan_waiting(d: &DiskSpace) -> std::sync::mpsc::Sender<()> {
    let (go, wait_go) = channel::<()>();
    d.scan_with(host("S:\\"), None, move |job| {
        deliver(job, vec![file(host("S:\\new\\a.bin"), 7)]);
        let _ = wait_go.recv();
        deliver(job, vec![file(host("S:\\new\\b.bin"), 3)]);
    });
    wait_files(d, 1);
    go
}

#[test]
fn a_scan_started_while_the_last_one_is_finishing_is_finished_and_saved_only_by_itself() {
    let store = TempStore::new("addon-race");
    let d = with_history(&store);
    let (ending, wait_ending) = channel();
    let (release, held) = channel::<()>();
    d.gate_ending(move || {
        ending.send(()).unwrap();
        let _ = held.recv();
    });
    d.scan_with(host("R:\\"), None, r_scan);
    wait_ending.recv().unwrap();

    let go = s_scan_waiting(&d);
    release.send(()).unwrap();
    let shelf = wait_saved(&d, 1);
    wait_threads_down_to(&d, 1);
    let v = d.view();
    assert_eq!((v.phase, v.running.as_deref(), v.root.as_deref(), v.files, v.bytes), (Phase::Running, Some(host("S:\\")), Some(host("S:\\")), 1, 7), "the new scan is still running");
    let saved: Vec<_> = shelf.entries.iter().map(|e| (e.root_path.as_str(), e.total_bytes)).collect();
    assert_eq!(saved, [(host("R:\\"), 5100)], "only the old scan, which really finished, is saved");

    go.send(()).unwrap();
    let shelf = wait_saved(&d, 2);
    let v = wait_idle(&d);
    assert_eq!((v.phase, v.files, v.bytes), (Phase::Finished, 2, 10), "the new scan finishes itself");
    let saved: Vec<_> = shelf.entries.iter().map(|e| (e.root_path.as_str(), e.total_bytes)).collect();
    assert_eq!(saved, [(host("S:\\"), 10), (host("R:\\"), 5100)]);
}

#[test]
fn results_an_old_scan_publishes_after_a_new_start_are_ignored() {
    let d = DiskSpace::default();
    let (leak, leaked) = channel();
    d.scan_with(host("R:\\"), None, move |job| {
        r_scan(job);
        leak.send(job.clone()).unwrap();
    });
    let old = leaked.recv().unwrap();
    wait_idle(&d);
    wait_no_thread(&d);

    let go = s_scan_waiting(&d);
    deliver(&old, vec![file(host("S:\\new\\late.bin"), 999)]);
    let v = d.view();
    assert_eq!((v.phase, v.root.as_deref(), v.files, v.bytes), (Phase::Running, Some(host("S:\\")), 1, 7), "the old job's results do not land on the new scan");
    assert!(old.cancelled(), "a new Start cancels every older job");

    go.send(()).unwrap();
    let v = wait_idle(&d);
    assert_eq!((v.phase, v.files, v.bytes), (Phase::Finished, 2, 10));
}

#[test]
fn turning_off_during_a_scan_ends_its_thread_and_saves_nothing() {
    let store = TempStore::new("addon-off");
    let mut d = with_history(&store);
    d.scan_with(host("R:\\"), None, |job| {
        r_scan(job);
        while checkpoint(job) {
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    assert_eq!(d.scan_threads(), 1);
    d.stop();
    wait_no_thread(&d);
    assert_eq!(d.scan_threads(), 0, "no scan thread outlives turning off");
    assert!(store.0.list().entries.is_empty(), "the stopped scan is not saved");
    assert_eq!(d.view(), View::default(), "its tree is freed");
}

#[test]
fn a_saved_scan_loads_into_the_page() {
    let store = TempStore::new("addon-open");
    let d = with_history(&store);
    d.scan_with(host("R:\\"), None, r_scan);
    let id = wait_saved(&d, 1).entries[0].id.clone();
    let measured = d.view();
    d.scan_with(host("Q:\\"), None, |job| deliver(job, vec![file(host("Q:\\x"), 1)]));
    assert_eq!(wait_idle(&d).root.as_deref(), Some(host("Q:\\")));

    d.open_saved(&id);
    wait_no_thread(&d);
    let v = d.view();
    assert_eq!(v, measured, "the saved scan shows as it was measured");
    assert_eq!(v.phase, Phase::Finished);
}

#[test]
fn a_saved_scan_opens_at_its_root_with_nothing_selected() {
    let store = TempStore::new("addon-open-nav");
    let mut d = with_history(&store);
    d.scan_with(host("R:\\"), None, r_scan);
    let id = wait_saved(&d, 1).entries[0].id.clone();
    let big = PathBuf::from(host("R:\\big"));
    d.navigate(nav::Move::Crumb(big.clone()));
    d.navigate(nav::Move::Pick(nav::Key::ThisFolder, [10.0, 10.0]));
    let v = d.view();
    assert_eq!((v.crumbs.len(), v.chip.is_some()), (2, true), "in R:\\big with its files selected");

    d.open_saved(&id);
    wait_no_thread(&d);
    let v = d.view();
    assert_eq!(v.crumbs.iter().map(|c| c.path.clone()).collect::<Vec<_>>(), [PathBuf::from(host("R:\\"))], "back at the root, as a fresh open");
    assert_eq!(v.chip, None, "nothing selected");
}

/// Folders keep only their names (#231): every path the page shows or acts
/// on is still the full one, however deep, live and from History.
#[test]
fn deep_folders_show_and_act_on_their_full_paths_live_and_from_history() {
    let store = TempStore::new("addon-deep");
    let mut d = with_history(&store);
    // The folders exist on disk: actions check their item is still there.
    let tree = TempTree::new("addon-deep");
    let root = tree.0.clone();
    let deep = ["Users", "some one", "AppData", "Local", "Packages", "app.v2", "Cache", "a", "b", "c", "d"].iter().fold(root.clone(), |p, n| p.join(n));
    std::fs::create_dir_all(&deep).unwrap();
    let (parent, big) = (deep.parent().unwrap().to_path_buf(), deep.join("blob.bin"));
    let events = vec![Event::File(big.clone(), 9000), Event::File(parent.join("small.txt"), 10), Event::File(root.join("top.bin"), 100)];
    d.scan_with(root.clone(), None, move |job| deliver(job, events));
    let id = wait_saved(&d, 1).entries[0].id.clone();
    let text = |p: &Path| p.display().to_string();

    let check = |d: &mut DiskSpace, when: &str| {
        let v = d.view();
        assert_eq!(v.largest_folder, Some((text(&deep), 9000)), "{when}: the chip names the deepest folder in full");
        assert_eq!(v.largest_file, Some((text(&big), 9000)), "{when}");
        d.navigate(nav::Move::Crumb(parent.clone()));
        let v = d.view();
        assert_eq!(v.crumbs.last().map(|c| c.path.clone()), Some(parent.clone()), "{when}");
        assert_eq!(v.crumbs.len(), 11, "{when}: one crumb per level");
        assert_eq!(v.rows(Group::FolderSize)[0].path.as_deref(), Some(text(&deep).as_str()), "{when}");
        assert_eq!(v.rows(Group::FileSize).iter().map(|r| r.label.clone()).collect::<Vec<_>>(), [text(&big), text(&parent.join("small.txt"))], "{when}");
        let said = with_page(|page| {
            d.act(actions::Verb::CopyPath, &nav::Key::ThisFolder, page);
            d.act(actions::Verb::CopyPath, &nav::Key::Folder(deep.clone()), page);
            std::mem::take(&mut page.actions)
        });
        assert!(matches!(&said[..], [Action::Copy(a), Action::Copy(b)] if *a == text(&parent) && *b == text(&deep)), "{when}: {said:?}");
        d.navigate(nav::Move::Crumb(root.clone()));
    };
    check(&mut d, "live");
    d.scan_with(host("Q:\\"), None, |job| deliver(job, vec![file(host("Q:\\x"), 1)]));
    wait_idle(&d);
    d.open_saved(&id);
    wait_no_thread(&d);
    check(&mut d, "from History");
}

#[test]
fn a_saved_scan_shows_as_many_items_as_the_list_length_setting() {
    let store = TempStore::new("addon-open-length");
    let mut d = with_history(&store);
    d.load_settings(&serde_json::json!({ "listLength": 12 }));
    let events = (1..=12).map(|i| file(&host_owned(&format!("R:\\f{i:02}.bin")), i * 100)).collect::<Vec<_>>();
    d.scan_with(host("R:\\"), None, move |job| deliver(job, events));
    let id = wait_saved(&d, 1).entries[0].id.clone();
    d.open_saved(&id);
    wait_no_thread(&d);
    assert_eq!(d.view().largest.len(), 12, "as many as a live scan shows");
}

#[test]
fn the_history_folder_setting_moves_history_and_survives_turning_off_and_on() {
    let (first, second) = (TempStore::new("addon-folder-a"), TempStore::new("addon-folder-b"));
    let dir = |s: &TempStore| s.0.dir.display().to_string();
    let mut there = SpaceTree::new(host("Q:\\"), LARGEST);
    there.add_file(Path::new(host("Q:\\f")), 30);
    second.0.save(&history::Snapshot::of(&there, &history::new_id(), 0, 60, history::LIMIT)).unwrap();
    let (ctx, _) = AddonContext::recording();
    let mut d = DiskSpace::default();
    d.load_settings(&serde_json::json!({ "historyFolder": dir(&first) }));
    d.start(&ctx);
    assert_eq!(d.history(), history::Shelf::default(), "listed from the folder chosen");
    d.scan_with(host("R:\\"), None, r_scan);
    wait_saved(&d, 1);
    wait_no_thread(&d);
    assert_eq!(first.0.list().entries.len(), 1, "saved in the folder chosen");

    d.set_history_folder(Some(dir(&second)));
    assert_eq!(d.history(), second.0.list(), "changing it lists History again");
    assert_eq!(d.settings(), serde_json::json!({ "historyFolder": dir(&second) }));
    d.stop();
    d.start(&ctx);
    assert_eq!(d.history(), second.0.list(), "kept when turned off and on");

    d.set_history_folder(None);
    assert!(d.settings().get("historyFolder").is_none(), "Reset to default forgets it");
    assert_eq!(d.history(), history::Shelf::default(), "tests never list the real folder");
}

#[test]
fn a_saved_scan_without_an_unreadable_count_says_some_items_could_not_be_read() {
    let store = TempStore::new("addon-open-unknown");
    let d = with_history(&store);
    d.scan_with(host("R:\\"), None, |job| deliver(job, vec![file(host("R:\\a\\f"), 5)]));
    let id = wait_saved(&d, 1).entries[0].id.clone();
    let path = store.0.dir.join(format!("{id}.json"));
    let mut saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    saved.as_object_mut().unwrap().remove("unreadableCount");
    std::fs::write(&path, saved.to_string()).unwrap();
    d.open_saved(&id);
    wait_no_thread(&d);
    let v = d.view();
    assert_eq!(v.root.as_deref(), Some(host("R:\\")), "it still loads");
    assert_eq!(v.skipped.map(|s| s.sentence), Some(text::unreadable_unknown()));
}

#[test]
fn a_saved_scan_that_cannot_be_read_is_left_out() {
    let store = TempStore::new("addon-corrupt");
    let d = with_history(&store);
    d.scan_with(host("R:\\"), None, r_scan);
    let id = wait_saved(&d, 1).entries[0].id.clone();
    std::fs::write(store.0.dir.join(format!("{id}.json")), "garbage").unwrap();
    d.open_saved(&id);
    wait_no_thread(&d);
    let shelf = d.history();
    assert_eq!((shelf.entries.len(), shelf.left_out), (0, 1));
    assert_eq!(d.view().root.as_deref(), Some(host("R:\\")), "what was on screen stays");
}

#[test]
fn the_view_can_be_read_while_a_finished_scan_is_being_saved() {
    let store = TempStore::new("addon-saving");
    let d = with_history(&store);
    let (ending, wait_ending) = channel();
    let (release, held) = channel::<()>();
    d.gate_ending(move || {
        ending.send(()).unwrap();
        let _ = held.recv();
    });
    d.scan_with(host("R:\\"), None, r_scan);
    wait_ending.recv().unwrap();
    let v = d.view();
    assert_eq!((v.phase, v.running.as_deref(), v.files, v.bytes), (Phase::Finished, None, 2, 5100), "the finished scan stays on screen while it is saved");
    release.send(()).unwrap();
    assert_eq!(wait_saved(&d, 1).entries[0].total_bytes, 5100);
}

#[test]
fn opening_a_saved_scan_keeps_the_page_until_it_is_read() {
    let store = TempStore::new("addon-open-async");
    let d = with_history(&store);
    d.scan_with(host("R:\\"), None, r_scan);
    let id = wait_saved(&d, 1).entries[0].id.clone();
    let measured = d.view();
    d.scan_with(host("Q:\\"), None, |job| deliver(job, vec![file(host("Q:\\x"), 1)]));
    wait_idle(&d);
    // The Q: scan is saved in the background too: what the page shows is
    // taken once that is done, not while it is still being saved.
    wait_saved(&d, 2);
    wait_no_thread(&d);
    let shown = d.view();

    let (loading, wait_loading) = channel();
    let (release, held) = channel::<()>();
    d.gate_loading(move || {
        loading.send(()).unwrap();
        let _ = held.recv();
    });
    d.open_saved(&id);
    wait_loading.recv_timeout(Duration::from_secs(5)).expect("the saved scan is read in the background");
    assert_eq!(d.view(), shown, "the page keeps what it showed while the saved scan is read");
    release.send(()).unwrap();
    wait_no_thread(&d);
    assert_eq!(d.view(), measured, "then shows the saved scan");
}

#[test]
fn a_saved_scan_read_after_a_new_start_never_replaces_it() {
    let store = TempStore::new("addon-open-late");
    let d = with_history(&store);
    d.scan_with(host("R:\\"), None, r_scan);
    let id = wait_saved(&d, 1).entries[0].id.clone();
    wait_no_thread(&d);

    let (loading, wait_loading) = channel();
    let (release, held) = channel::<()>();
    d.gate_loading(move || {
        loading.send(()).unwrap();
        let _ = held.recv();
    });
    d.open_saved(&id);
    wait_loading.recv_timeout(Duration::from_secs(5)).expect("the saved scan is read in the background");
    let go = s_scan_waiting(&d);
    release.send(()).unwrap();
    wait_threads_down_to(&d, 1);
    let v = d.view();
    assert_eq!((v.phase, v.root.as_deref(), v.files), (Phase::Running, Some(host("S:\\")), 1), "the scan started meanwhile stays");
    go.send(()).unwrap();
    wait_idle(&d);
}

#[test]
fn a_size_capped_saved_scan_loads_and_can_be_navigated() {
    let store = TempStore::new("addon-open-capped");
    let mut t = SpaceTree::new(host("R:\\"), LARGEST);
    for i in 0..20u64 {
        for j in 0..20u64 {
            t.add_file(Path::new(&host_owned(&format!("R:\\top{i:02}\\sub{j:02}\\deep\\file.bin"))), 1000 + i * 100 + j);
        }
    }
    let full = history::encode(&history::Snapshot::of(&t, &history::new_id(), 0, 60, history::LIMIT)).unwrap().len();
    let capped = history::Snapshot::of(&t, &history::new_id(), 0, 60, full / 5);
    store.0.save(&capped).unwrap();
    let mut d = with_history(&store);
    d.open_saved(&capped.id);
    wait_no_thread(&d);
    assert_eq!((d.view().bytes, d.view().files), (t.bytes(SpaceTree::ROOT), 400), "the totals stay whole");

    d.navigate(nav::Move::Open(PathBuf::from(host("R:\\top19"))));
    let v = d.view();
    assert_eq!(v.level.first(), Some(&(host("R:\\top19\\sub19").to_string(), 2919)));
    d.navigate(nav::Move::Open(PathBuf::from(host("R:\\top19\\sub19"))));
    let v = d.view();
    let crumbs: Vec<_> = v.crumbs.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(crumbs, [host("R:\\"), "top19", "sub19"]);
    assert!(v.level.is_empty(), "its sub-folders were not saved");
    assert_eq!(v.types.iter().map(|r| r.bytes).sum::<u64>(), 2919, "its files are still counted");
}

#[test]
fn opening_the_page_shows_the_last_finished_scan_of_the_target() {
    let store = TempStore::new("addon-last");
    let tree = |root: &str, size| {
        let mut t = SpaceTree::new(root, LARGEST);
        t.add_file(&Path::new(root).join("f"), size);
        t
    };
    for (root, size, finished) in [(host("R:\\"), 10, 100), (host("R:\\"), 20, 300), (host("Q:\\"), 30, 400)] {
        store.0.save(&history::Snapshot::of(&tree(root, size), &history::new_id(), finished - 60, finished, history::LIMIT)).unwrap();
    }
    let mut d = DiskSpace::default();
    d.load_settings(&serde_json::json!({ "target": host("R:\\") }));
    d.use_history(store.0.clone());
    assert_eq!(d.view(), View::default(), "nothing shown before the page opens");
    d.show_last_of_target();
    wait_no_thread(&d);
    let v = d.view();
    assert_eq!((v.root.as_deref(), v.bytes), (Some(host("R:\\")), 20));
    assert!(v.finished.is_some(), "with its result line");

    d.choose_target(Some(Target::Drive(host("Z:\\").into())));
    d.show_last_of_target();
    wait_no_thread(&d);
    assert_eq!(d.view().root.as_deref(), Some(host("R:\\")), "a target never measured keeps what is shown");
    d.choose_target(Some(Target::Folder(host("Q:\\").into())));
    d.show_last_of_target();
    wait_no_thread(&d);
    assert_eq!(d.view().bytes, 30);
}

#[test]
fn clear_history_asks_first_and_removes_every_saved_scan() {
    let store = TempStore::new("addon-clear");
    let mut d = with_history(&store);
    d.ask_clear();
    assert_eq!(d.clear_question(), None, "nothing to clear, nothing asked");
    d.scan_with(host("R:\\"), None, r_scan);
    wait_saved(&d, 1);
    d.ask_clear();
    assert_eq!(d.clear_question(), Some((crate::i18n::t(history::CLEAR_TITLE), "One saved scan will be removed. This cannot be undone.".to_string())));
    d.answer_clear(false);
    assert_eq!((d.clear_question(), d.history().entries.len()), (None, 1), "Cancel keeps it");
    d.ask_clear();
    d.answer_clear(true);
    assert_eq!(d.history(), history::Shelf::default());
    assert_eq!(store.0.list(), history::Shelf::default());
}
