//! Scanning a folder: what is measured, links and junctions, folders
//! that fail to list and paths deeper than 260 characters.

use super::*;

#[test]
fn a_scan_measures_the_folder_and_says_where_the_space_goes() {
    let t = TempTree::new("addon-measure");
    t.file("big/movie.mkv", 500_000);
    t.file("big/deep/clip.mp4", 300_000);
    t.file("small/note.txt", 10_000);
    t.file("loose.bin", 70_000);
    let d = DiskSpace::default();
    d.scan(&t.0, None);
    let v = wait_idle(&d);
    assert_eq!(v.files, 4);
    assert!(v.bytes >= 880_000, "allocated sizes are at least the lengths: {}", v.bytes);
    assert_eq!(v.unreadable, 0);
    assert_eq!(v.progress, None);
    assert_eq!(v.folders.iter().map(|(p, _)| name(p)).collect::<Vec<_>>(), vec!["big", "small"]);
    assert_eq!(v.largest.iter().map(|(p, _)| name(p)).collect::<Vec<_>>(), vec!["movie.mkv", "clip.mp4", "loose.bin", "note.txt"]);
    assert_eq!(v.largest_folder.as_ref().map(|(p, _)| name(p)), Some("big"));
    let finished = v.finished.unwrap();
    assert!(finished.starts_with("Finished today at "), "{finished}");
    assert!(finished.ends_with(" in 4 files."), "{finished}");
    let sentence = v.where_it_goes.unwrap();
    assert!(sentence.starts_with("big holds "), "{sentence}");
}

#[cfg(windows)]
#[test]
fn a_junction_to_a_sibling_folder_is_skipped_silently_and_the_sibling_counted_once() {
    let t = TempTree::new("addon-junction");
    t.file("real/data.bin", 20_000);
    t.junction("link", "real");
    let d = DiskSpace::default();
    d.scan(&t.0, None);
    let v = wait_idle(&d);
    assert_eq!(v.files, 1, "the sibling is counted once");
    assert!(v.bytes >= 20_000 && v.bytes < 2 * 20_000, "{}", v.bytes);
    assert_eq!(v.folders.iter().map(|(p, _)| name(p)).collect::<Vec<_>>(), vec!["real"]);
    assert_eq!(v.unreadable, 0, "a skipped link is not unreadable");
    assert_eq!(v.skipped, None);
}

#[cfg(windows)]
#[test]
fn a_file_with_a_second_hard_link_is_counted_once() {
    let t = TempTree::new("addon-hard-link");
    t.file("a/data.bin", 40_000);
    t.hard_link("b/same.bin", "a/data.bin");
    t.file("b/other.bin", 1_000);
    let d = DiskSpace::default();
    d.scan(&t.0, None);
    let v = wait_idle(&d);
    assert_eq!(v.files, 2, "the hard-linked file once, plus the other file");
    assert!(v.bytes >= 41_000 && v.bytes < 40_000 * 2, "its size counted once: {}", v.bytes);
    assert_eq!(v.hard_link_limit, None, "far from the tracking limit");
}

#[cfg(windows)]
#[test]
fn reaching_the_hard_link_tracking_limit_says_so_and_counts_further_links() {
    let t = TempTree::new("addon-hard-link-cap");
    t.file("a/one.bin", 10_000);
    t.hard_link("b/one.bin", "a/one.bin");
    t.file("a/two.bin", 10_000);
    t.hard_link("b/two.bin", "a/two.bin");
    let d = DiskSpace::default();
    let root = t.0.clone();
    // Tracks one hard-linked file only: the second is past the limit.
    d.scan_with(&t.0, None, move |job| scan::walk_links(scan::WORKERS, Some(1), &root, &|| checkpoint(job), &mut |events| deliver(job, events)));
    let v = wait_idle(&d);
    assert_eq!(v.files, 3, "the tracked file once, the other one at each of its links");
    assert_eq!(v.hard_link_limit.as_deref(), Some("Hard-link tracking limit reached. Scan a smaller folder."));
}

#[cfg(windows)]
#[test]
fn a_target_that_is_itself_a_junction_is_measured_through_the_link() {
    let t = TempTree::new("addon-junction-target");
    t.file("real/data.bin", 20_000);
    t.file("real/deep/more.bin", 10_000);
    t.junction("link", "real");
    let d = DiskSpace::default();
    d.scan(&t.0.join("link"), None);
    let v = wait_idle(&d);
    assert_eq!(v.files, 2, "the linked folder is measured");
    assert!(v.bytes >= 30_000, "{}", v.bytes);
    assert_eq!(v.unreadable, 0);
}

#[test]
fn a_folder_whose_listing_fails_part_way_keeps_what_was_read_and_counts_as_unreadable() {
    let t = TempTree::new("addon-part-way");
    for i in 0..6 {
        t.file(&format!("flaky/f{i}.bin"), 1_000);
    }
    t.file("fine/ok.bin", 1_000);
    let d = DiskSpace::default();
    let (root, flaky) = (t.0.clone(), t.0.join("flaky"));
    // The listing of "flaky" fails after its first two entries.
    d.scan_with(&t.0, None, move |job| scan::walk_failing(&flaky, 2, &root, &|| checkpoint(job), &mut |events| deliver(job, events)));
    let v = wait_idle(&d);
    assert_eq!(v.files, 3, "the two entries read before the error, plus the other folder's file");
    assert_eq!(v.unreadable, 1, "the folder still counts as unreadable");
}

#[test]
fn a_folder_deeper_than_260_characters_is_measured_shown_and_copied() {
    let t = TempTree::new("addon-long-path");
    let mut rel = PathBuf::new();
    while t.0.join(&rel).as_os_str().len() < 300 {
        rel.push("a-rather-long-folder-name-for-the-test");
    }
    let rel = rel.join("deep.bin");
    t.file(&rel.to_string_lossy(), 20_000);
    let deep = t.0.join(&rel);
    assert!(deep.as_os_str().len() > 260);
    let mut d = DiskSpace::default();
    d.scan(&t.0, None);
    let v = wait_idle(&d);
    assert_eq!(v.files, 1, "the deep file is measured");
    assert!(v.bytes >= 20_000, "{}", v.bytes);
    assert_eq!(v.unreadable, 0);

    let file = nav::Key::File(deep.clone());
    let said = with_page(|page| {
        d.act(actions::Verb::ShowInExplorer, &file, page);
        d.act(actions::Verb::CopyPath, &file, page);
        std::mem::take(&mut page.actions)
    });
    // The path stays unprefixed; the prefix is added only when it is handed to Windows.
    assert!(matches!(&said[..], [Action::ShowInExplorer(p), Action::Copy(s)] if *p == deep && *s == deep.display().to_string()), "{said:?}");
}
