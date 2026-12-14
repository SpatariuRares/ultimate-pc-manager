//! The scan history's tests, and the temp store other Disk Space tests
//! use.

use super::super::kind::Category;
use super::super::tree::Event;
use super::*;
use crate::test_paths::{host, host_owned};
use std::path::Path;

const ID: &str = "0b5c3f7e-1d2a-4c6b-9e8f-112233445566";

fn p(s: &str) -> PathBuf {
    PathBuf::from(s)
}

fn sample() -> SpaceTree {
    let mut t = SpaceTree::new(host("R:\\"), 8);
    t.apply(vec![
        Event::File(p(host("R:\\big\\movie.mkv")), 5000),
        Event::File(p(host("R:\\big\\deep\\clip.mp4")), 3000),
        Event::File(p(host("R:\\small\\note.txt")), 100),
        Event::File(p(host("R:\\loose.bin")), 700),
        Event::Unreadable(p(host("R:\\locked"))),
    ]);
    t
}

/// What the page reads from a tree.
fn reading(t: &SpaceTree) -> (u64, u64, u64, Vec<(PathBuf, u64)>, Vec<(PathBuf, u64)>, Vec<(u64, u64)>, Vec<PathBuf>) {
    let r = SpaceTree::ROOT;
    (
        t.bytes(r),
        t.files(r),
        t.unreadable(r),
        t.largest_folders(r, 8),
        t.largest_files(r, 8),
        Category::ALL.iter().map(|&c| t.category(r, c)).collect(),
        t.unreadable_examples().to_vec(),
    )
}

#[test]
fn a_scan_comes_back_from_its_snapshot_as_it_was() {
    let t = sample();
    let s = Snapshot::of(&t, ID, 1_000, 1_142, LIMIT);
    let back = decode(&encode(&s).unwrap()).unwrap();
    assert_eq!(back, s);
    assert_eq!((back.started, back.finished), (1_000, 1_142));
    let again = back.tree(8);
    assert_eq!(reading(&again), reading(&t));
    let big = again.find(Path::new(host("R:\\big"))).unwrap();
    assert_eq!(again.bytes(big), 8000);
    assert_eq!(again.prevalent(again.find(Path::new(host("R:\\small"))).unwrap()), Category::Documents, "a sub-folder keeps its prevalent type");
    assert_eq!(again.category(big, Category::Media), (8000, 2));
    assert_eq!(again.largest_folders(big, 8), vec![(p(host("R:\\big\\deep")), 3000)]);
    assert_eq!(again.largest_files(big, 8), vec![(p(host("R:\\big\\movie.mkv")), 5000), (p(host("R:\\big\\deep\\clip.mp4")), 3000)]);
}

#[test]
fn an_all_disks_scan_comes_back_with_its_drives() {
    let mut t = SpaceTree::virtual_root("All disks", &[host("C:\\"), host("D:\\")], 8);
    t.apply(vec![Event::File(p(host("C:\\a\\x.bin")), 600), Event::File(p(host("D:\\y.bin")), 40)]);
    let back = decode(&encode(&Snapshot::of(&t, ID, 0, 1, LIMIT)).unwrap()).unwrap().tree(8);
    assert_eq!(reading(&back), reading(&t));
    let c = back.find(Path::new(host("C:\\"))).unwrap();
    assert_eq!(back.largest_folders(c, 8), vec![(p(host("C:\\a")), 600)]);
}

#[test]
fn a_snapshot_too_large_keeps_the_upper_levels_and_the_largest() {
    let mut t = SpaceTree::new(host("R:\\"), 8);
    for i in 0..20u64 {
        for j in 0..20u64 {
            t.add_file(&p(&host_owned(&format!("R:\\top{i:02}\\sub{j:02}\\deep\\file.bin"))), 1000 + i * 100 + j);
        }
    }
    let full = encode(&Snapshot::of(&t, ID, 0, 1, LIMIT)).unwrap().len();
    let limit = full / 5;
    let s = Snapshot::of(&t, ID, 0, 1, limit);
    let text = encode(&s).unwrap();
    assert!(text.len() <= limit, "{} > {limit}", text.len());
    let depths: Vec<usize> = s.folders.iter().map(|f| f.depth).collect();
    assert!(depths.windows(2).all(|w| w[0] <= w[1]), "upper levels first");
    assert_eq!(depths.iter().filter(|&&d| d == 1).count(), 20, "every top folder is kept");
    assert!(depths.iter().all(|&d| d <= 2), "the deepest level goes first: {depths:?}");
    let level2: Vec<&FolderEntry> = s.folders.iter().filter(|f| f.depth == 2).collect();
    assert!(!level2.is_empty() && level2.len() < 400);
    let smallest_kept = level2.iter().map(|f| f.bytes).min().unwrap();
    assert!(level2.iter().any(|f| f.path.starts_with(host("R:\\top19"))), "the largest folders are kept");
    assert!(smallest_kept > 1019, "the smallest folders (top00's) are dropped first");
    assert_eq!(s.files[..8].iter().map(|f| f.bytes).collect::<Vec<_>>(), (0..8).map(|k| 2919 - k).collect::<Vec<_>>(), "the largest files are kept");
    let back = decode(&text).unwrap().tree(8);
    assert_eq!((back.bytes(SpaceTree::ROOT), back.files(SpaceTree::ROOT)), (t.bytes(SpaceTree::ROOT), 400), "the totals stay whole");
}

#[test]
fn a_huge_scan_is_saved_under_16_mib() {
    let mut t = SpaceTree::new(host("R:\\"), 8);
    let long = "x".repeat(180);
    for i in 0..60_000u64 {
        t.add_file(&p(&host_owned(&format!("R:\\{}\\{long}{i:06}\\{long}.bin", i % 50))), i);
    }
    let text = encode(&Snapshot::of(&t, ID, 0, 1, LIMIT)).unwrap();
    assert!(text.len() <= LIMIT && text.len() > LIMIT - 1024 * 1024, "{}", text.len());
    assert_eq!(decode(&text).unwrap().file_count, 60_000);
}

/// A fresh history folder under the temp dir, removed when dropped.
pub(crate) struct TempStore(pub Store);
impl TempStore {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mtm-disk-history-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        TempStore(Store::new(dir))
    }
}
impl Drop for TempStore {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0.dir);
    }
}

#[test]
fn saved_scans_are_listed_newest_first_and_load_back() {
    let store = TempStore::new("list");
    assert_eq!(store.0.list(), Shelf::default(), "no folder yet: an empty history");
    let older = Snapshot::of(&sample(), &new_id(), 100, 200, LIMIT);
    let newer = Snapshot::of(&sample(), &new_id(), 300, 400, LIMIT);
    assert_ne!(older.id, newer.id);
    store.0.save(&older).unwrap();
    let summary = store.0.save(&newer).unwrap();
    assert_eq!(summary, Summary { id: newer.id.clone(), root_path: host("R:\\").into(), started: 300, finished: 400, total_bytes: 8800, file_count: 4, unreadable_count: 1 });
    let shelf = store.0.list();
    assert_eq!(shelf.entries.iter().map(|e| e.finished).collect::<Vec<_>>(), vec![400, 200]);
    assert_eq!((shelf.left_out, shelf.error), (0, None));
    assert_eq!(store.0.load(&older.id).unwrap(), older);
}

#[test]
fn a_corrupt_saved_scan_is_counted_and_left_out() {
    let store = TempStore::new("corrupt");
    let good = Snapshot::of(&sample(), &new_id(), 100, 200, LIMIT);
    let bad = Snapshot::of(&sample(), &new_id(), 300, 400, LIMIT);
    store.0.save(&good).unwrap();
    store.0.save(&bad).unwrap();
    std::fs::write(store.0.dir.join(format!("{}.summary.json", bad.id)), "{ not json").unwrap();
    let shelf = store.0.list();
    assert_eq!(shelf.entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), vec![good.id.as_str()]);
    assert_eq!(shelf.left_out, 1);
    assert_eq!(left_out(shelf.left_out), "One saved scan could not be read and was left out of History.");
    assert_eq!(left_out(3), "3 saved scans could not be read and were left out of History.");

    std::fs::write(store.0.dir.join(format!("{}.json", good.id)), "{\"id\": 5}").unwrap();
    assert!(store.0.load(&good.id).is_err(), "a corrupt snapshot does not load");
}

#[test]
fn a_saved_scan_whose_folder_is_smaller_than_its_sub_folders_does_not_load() {
    let store = TempStore::new("inconsistent");
    let at = |s: &Snapshot, path: &str| s.folders.iter().position(|f| f.path == path).unwrap();
    let mut bytes = Snapshot::of(&sample(), &new_id(), 100, 200, LIMIT);
    let big = at(&bytes, host("R:\\big"));
    bytes.folders[big].bytes = 100;
    let mut files = Snapshot::of(&sample(), &new_id(), 100, 200, LIMIT);
    let big = at(&files, host("R:\\big"));
    files.folders[big].files = 0;
    for s in [&bytes, &files] {
        store.0.save(s).unwrap();
        assert!(store.0.load(&s.id).is_err(), "{s:?} loads");
    }
    let good = Snapshot::of(&sample(), &new_id(), 300, 400, LIMIT);
    store.0.save(&good).unwrap();
    assert_eq!(store.0.load(&good.id).unwrap(), good, "a consistent one still loads");
}

#[test]
fn clearing_removes_every_saved_scan() {
    let store = TempStore::new("clear");
    store.0.save(&Snapshot::of(&sample(), &new_id(), 100, 200, LIMIT)).unwrap();
    store.0.save(&Snapshot::of(&sample(), &new_id(), 300, 400, LIMIT)).unwrap();
    assert_eq!(clear_text(2), "2 saved scans will be removed. This cannot be undone.");
    assert_eq!(clear_text(1), "One saved scan will be removed. This cannot be undone.");
    store.0.clear().unwrap();
    assert_eq!(store.0.list(), Shelf::default());
}

#[test]
fn on_linux_the_history_saves_and_reloads_from_the_xdg_data_folder() {
    use crate::app_folders::{resolve, Folder};
    use crate::system::System;
    let home = std::env::temp_dir().join(format!("mtm-disk-history-xdg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let env = |name: &str| (name == "XDG_DATA_HOME").then(|| home.clone().into_os_string());
    let data = resolve(System::Linux, Folder::Data, &env);
    let store = Store::in_data_folder(data).unwrap();
    assert_eq!(store.dir, home.join("UltimatePCManager").join("DiskScans"));
    let s = Snapshot::of(&sample(), &new_id(), 100, 200, LIMIT);
    store.save(&s).unwrap();
    assert_eq!(store.list().entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), vec![s.id.as_str()]);
    assert_eq!(store.load(&s.id).unwrap(), s);
    let _ = std::fs::remove_dir_all(&home);
    assert_eq!(Store::in_data_folder(None).unwrap_err(), crate::i18n::t(NO_FOLDER));
}

#[test]
fn the_setting_shows_the_default_history_folder_or_says_there_is_none() {
    use std::path::PathBuf;
    let shown = default_folder_in(Some(PathBuf::from("data")));
    assert_eq!(PathBuf::from(shown), PathBuf::from("data").join("DiskScans"));
    assert_eq!(default_folder_in(None), crate::i18n::t(NO_FOLDER), "no data folder: no folder from another system is shown");
    #[cfg(windows)]
    assert_eq!(default_folder(), "%APPDATA%\\UltimatePCManager\\DiskScans");
}

#[test]
fn a_malformed_id_is_never_written() {
    let store = TempStore::new("bad-id");
    let s = Snapshot::of(&sample(), "..\\..\\evil", 100, 200, LIMIT);
    assert_eq!(store.0.save(&s), Err("Couldn't save scan history because the scan id is malformed.".into()));
    assert!(!store.0.dir.exists());
}

/// Saves a scan of the project folder into the real history folder
/// (%APPDATA%\UltimatePCManager\DiskScans), reads it back, then removes it.
#[test]
#[ignore]
fn saves_and_reloads_from_the_real_history_folder() {
    let project = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut t = SpaceTree::new(project, super::super::LARGEST);
    super::super::scan::walk(project, &|| true, &mut |events| t.apply(events));
    let now = crate::platform::local_secs();
    let s = Snapshot::of(&t, &new_id(), now - 5, now, LIMIT);
    let store = Store::app().unwrap();
    store.save(&s).unwrap();
    let listed = store.list().entries.iter().any(|e| e.id == s.id);
    let back = store.load(&s.id);
    for name in [format!("{}.json", s.id), format!("{}.summary.json", s.id)] {
        let _ = std::fs::remove_file(store.dir.join(name));
    }
    println!("{}: {} folders, {} files saved", store.dir.display(), s.folders.len(), s.files.len());
    assert!(listed, "History lists it");
    let back = back.unwrap();
    assert_eq!(back, s);
    assert_eq!(reading(&back.tree(super::super::LARGEST)), reading(&t));
}

#[test]
fn the_snapshot_uses_fixed_field_names() {
    let text = encode(&Snapshot::of(&sample(), ID, 0, 60, LIMIT)).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    for key in ["id", "rootPath", "started", "finished", "totalBytes", "fileCount", "categoryBytes", "categoryCounts", "unreadableCount", "folders", "files"] {
        assert!(v.get(key).is_some(), "{key} missing in {text}");
    }
    assert_eq!(v["started"], "1970-01-01T00:00:00");
    assert_eq!(v["finished"], "1970-01-01T00:01:00");
    assert_eq!(v["categoryBytes"]["Media"], 8000);
    assert_eq!(v["categoryCounts"]["Documents"], 1);
    assert_eq!(v["folders"][0], serde_json::json!({ "path": host("R:\\"), "bytes": 8800, "depth": 0, "files": 4, "unreadable": 1, "categoryBytes": { "Documents": 100, "Media": 8000, "Other": 700 }, "categoryCounts": { "Documents": 1, "Media": 2, "Other": 1 } }));
    assert_eq!(v["files"][0], serde_json::json!({ "path": host("R:\\big\\movie.mkv"), "bytes": 5000, "category": "Media" }));
}
