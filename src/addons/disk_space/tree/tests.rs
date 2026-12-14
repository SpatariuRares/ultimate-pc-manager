//! The space tree's tests.

use super::*;
use crate::test_paths::host;

fn p(s: &str) -> PathBuf {
    PathBuf::from(s)
}

fn files() -> Vec<Event> {
    vec![
        Event::File(p("R/big/movie.mkv"), 5000),
        Event::File(p("R/big/deep/clip.mp4"), 3000),
        Event::File(p("R/small/note.txt"), 100),
        Event::File(p("R/loose.bin"), 700),
        Event::File(p("R/big/deep/a.txt"), 10),
    ]
}

fn totals(t: &SpaceTree) -> Vec<(String, u64, u64)> {
    ["R", "R/big", "R/big/deep", "R/small"]
        .iter()
        .map(|d| {
            let n = t.find(Path::new(d)).unwrap();
            (d.to_string(), t.bytes(n), t.files(n))
        })
        .collect()
}

#[test]
fn a_virtual_root_holds_several_drives() {
    let mut t = SpaceTree::virtual_root("All disks", &[host("C:\\"), host("D:\\")], 8);
    t.apply([Event::File(p(host("C:\\a\\x")), 600), Event::File(p(host("D:\\y")), 40), Event::File(p(host("E:\\z")), 1), Event::Unreadable(p(host("D:\\locked")))]);
    assert_eq!(t.path(SpaceTree::ROOT), Path::new("All disks"));
    assert_eq!((t.bytes(SpaceTree::ROOT), t.files(SpaceTree::ROOT), t.unreadable(SpaceTree::ROOT)), (640, 2, 1), "E: is not one of its drives");
    let slashed = |windows: &'static str| host(windows).replace('\\', "/");
    assert_eq!(names(&t.largest_folders(SpaceTree::ROOT, 8)), vec![(slashed("C:\\"), 600), (slashed("D:\\"), 40)]);
    assert_eq!(names(&t.largest_files(SpaceTree::ROOT, 8)), vec![(slashed("C:\\a\\x"), 600), (slashed("D:\\y"), 40)]);
}

#[test]
fn totals_are_the_same_whatever_the_order_of_the_files() {
    let mut forward = SpaceTree::new("R", 8);
    forward.apply(files());
    let mut backward = SpaceTree::new("R", 8);
    backward.apply(files().into_iter().rev());
    let expected = vec![
        ("R".to_string(), 8810, 5),
        ("R/big".to_string(), 8010, 3),
        ("R/big/deep".to_string(), 3010, 2),
        ("R/small".to_string(), 100, 1),
    ];
    assert_eq!(totals(&forward), expected);
    assert_eq!(totals(&backward), expected);
}

fn names(list: &[(PathBuf, u64)]) -> Vec<(String, u64)> {
    list.iter().map(|(p, b)| (p.to_string_lossy().replace('\\', "/"), *b)).collect()
}

fn s(v: &[(&str, u64)]) -> Vec<(String, u64)> {
    v.iter().map(|(p, b)| (p.to_string(), *b)).collect()
}

#[test]
fn sub_folders_come_largest_first() {
    let mut t = SpaceTree::new("R", 8);
    t.apply(vec![
        Event::File(p("R/a/x"), 10),
        Event::File(p("R/b/x"), 30),
        Event::File(p("R/c/x"), 20),
        Event::File(p("R/a/y"), 15),
    ]);
    assert_eq!(names(&t.largest_folders(SpaceTree::ROOT, 8)), s(&[("R/b", 30), ("R/a", 25), ("R/c", 20)]));
    assert_eq!(names(&t.largest_folders(SpaceTree::ROOT, 2)), s(&[("R/b", 30), ("R/a", 25)]));
}

#[test]
fn it_keeps_the_largest_files_of_the_scan_and_of_each_folder() {
    let mut t = SpaceTree::new("R", 3);
    t.apply(files());
    assert_eq!(names(&t.largest_files(SpaceTree::ROOT, 3)), s(&[("R/big/movie.mkv", 5000), ("R/big/deep/clip.mp4", 3000), ("R/loose.bin", 700)]));
    let big = t.find(Path::new("R/big")).unwrap();
    assert_eq!(names(&t.largest_files(big, 2)), s(&[("R/big/movie.mkv", 5000), ("R/big/deep/clip.mp4", 3000)]));
    let deep = t.find(Path::new("R/big/deep")).unwrap();
    assert_eq!(names(&t.largest_files(deep, 3)), s(&[("R/big/deep/clip.mp4", 3000), ("R/big/deep/a.txt", 10)]));
    assert_eq!(names(&t.largest_files(SpaceTree::ROOT, 1)), s(&[("R/big/movie.mkv", 5000)]));
}

#[test]
fn unreadable_folders_are_counted_with_up_to_eight_examples() {
    let mut t = SpaceTree::new("R", 8);
    for i in 0..10 {
        t.add_unreadable(&p(&format!("R/locked/{i}")));
    }
    t.add_file(&p("R/open/f"), 5);
    assert_eq!(t.unreadable(SpaceTree::ROOT), 10);
    assert_eq!(t.unreadable(t.find(Path::new("R/locked")).unwrap()), 10);
    assert_eq!(t.unreadable(t.find(Path::new("R/open")).unwrap()), 0);
    assert_eq!(t.unreadable_examples().len(), EXAMPLES);
    assert_eq!(t.unreadable_examples()[0], p("R/locked/0"));
}

#[test]
fn the_dominant_folder_is_where_at_least_half_the_space_goes_deepest() {
    let mut t = SpaceTree::new("R", 8);
    t.apply(vec![
        Event::File(p("R/Users/me/AppData/Docker/disk.vhdx"), 700),
        Event::File(p("R/Users/me/AppData/Docker/b"), 13),
        Event::File(p("R/Users/me/Videos/v"), 300),
        Event::File(p("R/Windows/w"), 500),
    ]);
    // Users 1013 of 1513 (>= half), me 1013, AppData 713 of 1013, Docker 713 of 713,
    // then no sub-folder: Docker is where the space goes.
    assert_eq!(t.dominant_folder().map(|n| t.path(n).to_path_buf()), Some(p("R/Users/me/AppData/Docker")));
    assert_eq!(t.largest_folder().map(|n| t.path(n).to_path_buf()), Some(p("R/Users")));

    let mut even = SpaceTree::new("R", 8);
    even.apply(vec![Event::File(p("R/a/x"), 10), Event::File(p("R/b/x"), 10), Event::File(p("R/c/x"), 10)]);
    assert_eq!(even.dominant_folder(), None, "no folder holds half");
}

/// The page asks for the dominant folder several times a frame while
/// the scan waits for the same lock: with a crowded folder on the way
/// (WinSxS, node_modules) it must not sort that folder's sub-folders
/// each time (it took 110 ms on C:\Windows and starved the scan).
#[test]
fn the_dominant_folder_is_found_quickly_past_a_crowded_folder() {
    let mut t = SpaceTree::new("R", 8);
    t.add_file(&p("R/big/0/huge"), 1 << 40);
    for i in 1..60_000 {
        t.add_file(&p(&format!("R/big/{i}/f")), 1);
    }
    // Ties go to the earlier path, as in the sorted listing.
    t.add_file(&p("R/even/b/x"), 5);
    t.add_file(&p("R/even/a/x"), 5);
    assert_eq!(t.dominant_folder().map(|n| t.path(n).to_path_buf()), Some(p("R/big/0")));
    // Counted, not timed: a timing depends on the machine's load. Asking
    // for the dominant or the largest folder must sort no folder's
    // sub-folders, however crowded (each sort is of the whole folder).
    let sorts_before = CHILDREN_SORTS.with(|c| c.get());
    for _ in 0..20 {
        std::hint::black_box(t.dominant_folder());
        std::hint::black_box(t.largest_folder());
    }
    assert_eq!(CHILDREN_SORTS.with(|c| c.get()), sorts_before, "the lookups sorted a crowded folder's sub-folders");
    assert_eq!(t.children(t.find(&p("R/big")).unwrap()).len(), 60_000, "sorting the crowded folder is what the count would show");
    assert_eq!(CHILDREN_SORTS.with(|c| c.get()), sorts_before + 1);

    let mut tie = SpaceTree::new("R", 8);
    tie.add_file(&p("R/b/x"), 5);
    tie.add_file(&p("R/a/x"), 5);
    assert_eq!(tie.largest_folder().map(|n| tie.path(n).to_path_buf()), Some(p("R/a")));
}

#[test]
fn every_folder_keeps_the_bytes_and_files_of_each_type_under_it() {
    let mut t = SpaceTree::new("R", 8);
    t.apply(files());
    let of = |d: &str, c: Category| t.category(t.find(Path::new(d)).unwrap(), c);
    assert_eq!(of("R", Category::Media), (8000, 2));
    assert_eq!(of("R", Category::Documents), (110, 2));
    assert_eq!(of("R", Category::Other), (700, 1));
    assert_eq!(of("R", Category::Code), (0, 0));
    assert_eq!(of("R/big", Category::Documents), (10, 1));
    assert_eq!(of("R/big/deep", Category::Media), (3000, 1));
    assert_eq!(of("R/small", Category::Media), (0, 0));
}

#[test]
fn files_outside_the_root_are_ignored() {
    let mut t = SpaceTree::new("R", 8);
    t.add_file(&p("Other/x"), 10);
    t.add_unreadable(&p("Other/y"));
    assert_eq!((t.bytes(SpaceTree::ROOT), t.files(SpaceTree::ROOT), t.unreadable(SpaceTree::ROOT)), (0, 0, 0));
}

#[test]
fn this_folder_holds_the_loose_files_of_a_folder() {
    let mut t = SpaceTree::new("R", 8);
    t.apply(files());
    // R: loose.bin (700, Other) directly in it; big holds 8010, small 100.
    assert_eq!(t.loose(SpaceTree::ROOT), (700, 1));
    assert_eq!(t.loose_category(SpaceTree::ROOT, Category::Other), (700, 1));
    assert_eq!(t.loose_category(SpaceTree::ROOT, Category::Media), (0, 0));
    let big = t.find(Path::new("R/big")).unwrap();
    assert_eq!(t.loose(big), (5000, 1));
    assert_eq!(names(&t.loose_files(big)), s(&[("R/big/movie.mkv", 5000)]));
    let small = t.find(Path::new("R/small")).unwrap();
    assert_eq!(t.parent(small), Some(SpaceTree::ROOT));
    assert_eq!(t.parent(SpaceTree::ROOT), None);
}

#[test]
fn the_prevalent_type_is_the_category_with_the_most_bytes() {
    let mut t = SpaceTree::new("R", 8);
    t.apply(files());
    assert_eq!(t.prevalent(SpaceTree::ROOT), Category::Media);
    assert_eq!(t.prevalent(t.find(Path::new("R/small")).unwrap()), Category::Documents);
    assert_eq!(t.loose_prevalent(SpaceTree::ROOT), Category::Other);
    assert_eq!(SpaceTree::new("E", 8).prevalent(SpaceTree::ROOT), Category::Other, "an empty folder is Other");
}

/// Folders are found by parent and the hash of their name (#231): two
/// names with the same hash under one folder are both kept and found.
#[test]
fn folders_whose_names_share_a_hash_are_both_found() {
    let mut t = SpaceTree::new("R", 8);
    t.add_file(&p("R/a/x"), 1);
    let a = t.find(Path::new("R/a")).unwrap();
    let clash = t.names.hash_one(OsStr::new("b"));
    t.index.insert((SpaceTree::ROOT, clash), a);
    t.add_file(&p("R/b/y"), 2);
    let b = t.find(Path::new("R/b")).unwrap();
    assert_ne!(a, b);
    assert_eq!((t.path(b), t.bytes(b)), (p("R/b"), 2));
    assert_eq!(t.find(Path::new("R/a")), Some(a));
    assert_eq!(t.find(Path::new("R/c")), None);
    assert_eq!(names(&t.largest_folders(SpaceTree::ROOT, 8)), s(&[("R/b", 2), ("R/a", 1)]));
}

/// Bytes this process has committed for itself.
#[cfg(windows)]
pub(crate) fn private_bytes() -> usize {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: the counters are plain data, written by the call for the
    // size given in `cb`.
    unsafe {
        let mut c: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS, c.cb);
        c.PrivateUsage
    }
}

/// Story 18 (#231): a tree of 500k folders, one file each, measured by
/// the process's private bytes. Folders keep their name, not their
/// path: measured 925 bytes per folder (441 MB) with a full path in the
/// node and another in the index, 512 (244 MB) with names only.
/// Ignored: it needs the process to itself
/// (`cargo test --release -- --ignored --exact <name> --test-threads=1`).
#[cfg(windows)]
#[test]
#[ignore]
fn a_tree_of_500k_folders_keeps_their_names_not_their_paths() {
    let before = private_bytes();
    let mut t = SpaceTree::new(host("C:\\"), 8);
    let mut path = String::new();
    for i in 0..500_000 {
        use std::fmt::Write;
        path.clear();
        write!(path, "C:\\Users\\someone\\Projects\\area_{}\\group_{:04}\\folder_number_{i:06}\\file.dat", i / 100_000, i / 1000).unwrap();
        t.add_file(Path::new(&path), 1000);
    }
    let used = private_bytes().saturating_sub(before);
    let folders = t.nodes.len();
    std::hint::black_box(&t);
    let per_folder = used / folders;
    println!("{folders} folders: {} MB, {per_folder} bytes per folder", used / (1 << 20));
    assert!(per_folder < 700,"{per_folder} bytes per folder");
}
