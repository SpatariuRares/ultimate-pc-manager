//! The walk's tests, and the temp trees other Disk Space tests build on.

use super::*;
use std::collections::BTreeMap;

/// A fresh folder under the temp dir, removed when dropped.
pub(crate) struct TempTree(pub PathBuf);
impl TempTree {
    pub fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("mtm-disk-scan-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TempTree(p)
    }
    pub fn file(&self, rel: &str, size: usize) {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, vec![7u8; size]).unwrap();
    }
    /// Makes `link` a second hard link to the file `target`.
    pub fn hard_link(&self, link: &str, target: &str) {
        let p = self.0.join(link);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::hard_link(self.0.join(target), p).unwrap();
    }
    /// Makes `link` a junction (mount point) to the folder `target`.
    #[cfg(windows)]
    pub fn junction(&self, link: &str, target: &str) {
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(self.0.join(link))
            .arg(self.0.join(target))
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "mklink /J failed");
    }
}
impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scan(root: &Path) -> (BTreeMap<String, u64>, Vec<PathBuf>, usize) {
    let mut found = BTreeMap::new();
    let mut unreadable = Vec::new();
    let mut batches = 0;
    walk(root, &|| true, &mut |events| {
        batches += 1;
        for e in events {
            match e {
                Event::File(p, size) => {
                    let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                    assert!(found.insert(rel, size).is_none(), "a file was reported twice");
                }
                Event::Unreadable(p) | Event::Denied(p) => unreadable.push(p),
                Event::HardLinkLimit => {}
            }
        }
    });
    (found, unreadable, batches)
}

/// The space a file of `len` bytes takes: at least its length, within one 64 KB unit.
fn allocated(size: u64, len: u64) -> bool {
    size >= len && size < len + 65536
}

#[test]
fn it_finds_every_file_once_with_the_space_it_takes() {
    let t = TempTree::new("walk");
    t.file("big/movie.mkv", 50_000);
    t.file("big/deep/clip.mp4", 30_000);
    t.file("loose.bin", 7_000);
    let (found, unreadable, _) = scan(&t.0);
    assert_eq!(found.keys().cloned().collect::<Vec<_>>(), vec!["big/deep/clip.mp4", "big/movie.mkv", "loose.bin"]);
    assert!(allocated(found["big/movie.mkv"], 50_000), "{found:?}");
    assert!(allocated(found["big/deep/clip.mp4"], 30_000), "{found:?}");
    assert!(allocated(found["loose.bin"], 7_000), "{found:?}");
    assert!(unreadable.is_empty());
}

#[cfg(windows)]
#[test]
fn junctions_are_not_followed() {
    let t = TempTree::new("junction");
    t.file("real/data.bin", 20_000);
    let ok = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(t.0.join("link"))
        .arg(t.0.join("real"))
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "mklink /J failed");
    assert!(t.0.join("link/data.bin").exists(), "the junction works");
    let (found, _, _) = scan(&t.0);
    assert_eq!(found.keys().cloned().collect::<Vec<_>>(), vec!["real/data.bin"]);
}

#[test]
fn links_are_skipped_and_cloud_dedup_and_container_folders_are_descended() {
    // Mount points (junctions) and symbolic links: not followed.
    assert!(!descends(0xA000_0003), "mount point");
    assert!(!descends(0xA000_000C), "symbolic link");
    // Cloud files (OneDrive and other sync providers), deduplication and
    // container isolation: their content is on this disk.
    assert!(descends(0x9000_001A), "cloud");
    assert!(descends(0x9000_101A), "cloud 1");
    assert!(descends(0x9000_F01A), "cloud F");
    assert!(descends(0x8000_0013), "dedup");
    assert!(descends(0x8000_0018), "container isolation");
    assert!(descends(0x9000_1018), "container isolation 1");
    // Anything else is skipped.
    assert!(!descends(0x8000_001B), "app exec link");
    assert!(!descends(0), "no tag");
}

#[test]
fn a_zero_or_invalid_file_id_is_never_deduplicated() {
    assert_eq!(file_key(7, 0), None, "no ID");
    assert_eq!(file_key(7, u64::MAX as u128), None, "FILE_INVALID_FILE_ID");
    assert_eq!(file_key(7, u128::MAX), None, "an invalid 128-bit ID");
    assert_eq!(file_key(7, 42), Some((7, [42, 0])));
    assert_eq!(file_key(7, 1 << 64), Some((7, [0, 1])), "a 128-bit ID (ReFS)");
}

/// Several listers meeting the same files at once: each file counts
/// exactly once, whichever lister meets it first.
#[test]
fn listers_meeting_the_same_files_at_once_count_each_once() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let links = Links::new(LINK_CAP);
    let counted = AtomicUsize::new(0);
    const FILES: u64 = 20_000;
    std::thread::scope(|s| {
        for t in 0..8u64 {
            let (links, counted) = (&links, &counted);
            s.spawn(move || {
                let mut events = Vec::new();
                for i in 0..FILES {
                    // Each thread in its own order; one file on another volume.
                    let i = (i + t * 2_503) % FILES;
                    let key = if i == 5 { (2, [i + 1, 0]) } else { (1, [i + 1, if i == 6 { 9 } else { 0 }]) };
                    if links.counts(key, &mut events) {
                        counted.fetch_add(1, SeqCst);
                    }
                }
                assert!(events.is_empty(), "the limit is not reached");
            });
        }
    });
    assert_eq!(counted.load(SeqCst), FILES as usize);
}

/// A volume that rejects the listing with file IDs (FAT, some network
/// or virtual drives) is listed without them: every file is found,
/// none of its folders is unreadable, hard links are not deduplicated.
#[cfg(windows)]
#[test]
fn a_volume_without_file_ids_is_listed_without_deduplicating() {
    let t = TempTree::new("no-ids");
    t.file("a/data.bin", 20_000);
    t.hard_link("b/again.bin", "a/data.bin");
    t.file("c/other.bin", 5_000);
    let mut found = BTreeMap::new();
    let mut unreadable = Vec::new();
    walk_without_file_ids(&t.0, &|| true, &mut |events| {
        for e in events {
            match e {
                Event::File(p, size) => {
                    found.insert(p.strip_prefix(&t.0).unwrap().to_string_lossy().replace('\\', "/"), size);
                }
                Event::Unreadable(p) | Event::Denied(p) => unreadable.push(p),
                Event::HardLinkLimit => {}
            }
        }
    });
    assert_eq!(found.keys().cloned().collect::<Vec<_>>(), ["a/data.bin", "b/again.bin", "c/other.bin"]);
    assert!(allocated(found["b/again.bin"], 20_000) && allocated(found["c/other.bin"], 5_000), "{found:?}");
    assert!(unreadable.is_empty(), "{unreadable:?}");
}

/// Benchmark (story 18): what tracking hard links costs per file met,
/// in this process's private bytes, for 4 million files (a full C:),
/// and how long 4 listers take to meet 1 million files each.
/// Ignored: it needs the process to itself
/// (`cargo test --release --lib -- --ignored --exact <name> --nocapture --test-threads=1`).
#[cfg(windows)]
#[test]
#[ignore]
fn hard_link_tracking_memory_per_file() {
    use crate::addons::disk_space::tree::tests::private_bytes;
    // NTFS file IDs: a record number with a sequence number on top.
    let id = |i: u64| (0x1234_5678u64, [i | ((i % 7 + 1) << 48), 0]);
    let before = private_bytes();
    let links = Links::new(LINK_CAP);
    let mut events = Vec::new();
    for i in 0..4_000_000u64 {
        links.counts(id(i), &mut events);
    }
    let per_file = private_bytes().saturating_sub(before) as f64 / 4e6;
    drop(links);
    let links = Links::new(LINK_CAP);
    let t = std::time::Instant::now();
    std::thread::scope(|s| {
        for w in 0..4u64 {
            let links = &links;
            s.spawn(move || {
                let mut events = Vec::new();
                for i in 0..1_000_000u64 {
                    links.counts(id(w * 1_000_000 + i), &mut events);
                }
            });
        }
    });
    println!("hard-link tracking: {per_file:.1} bytes per file ({:.0} MB for 4 M files); 4 listers x 1 M files in {:.0} ms", per_file * 4.0, t.elapsed().as_secs_f64() * 1000.0);
    assert!(per_file < 24.0, "{per_file:.1} bytes per file");
}

#[test]
fn a_folder_that_cannot_be_listed_is_reported_unreadable() {
    let missing = std::env::temp_dir().join(format!("mtm-disk-scan-missing-{}", std::process::id()));
    let (found, unreadable, _) = scan(&missing);
    assert!(found.is_empty());
    assert_eq!(unreadable, vec![missing]);
}

#[test]
fn events_come_in_batches_and_stopping_ends_the_walk() {
    let t = TempTree::new("batches");
    for i in 0..(BATCH + 10) {
        t.file(&format!("d{}/f{i}", i % 3), 1);
    }
    let (found, _, batches) = scan(&t.0);
    assert_eq!(found.len(), BATCH + 10);
    assert_eq!(batches, 2);

    let mut seen = 0;
    walk(&t.0, &|| false, &mut |events| seen += events.len());
    assert_eq!(seen, 0, "a walk told to stop reports nothing more");
}

/// Small folders past the bound, each with one file.
const SMALL: usize = PENDING * 3;

/// A root holding one folder "a" with a full batch of files (so the
/// sink is called as soon as its listing arrives) and [`SMALL`]
/// subfolders of one file each, found only once "a" is listed.
fn backlog_tree(name: &str) -> TempTree {
    let t = TempTree::new(name);
    for i in 0..BATCH {
        t.file(&format!("a/f{i}"), 1);
    }
    for i in 0..SMALL {
        t.file(&format!("a/s{i}/f"), 1);
    }
    t
}

/// Waits until `count` stops moving (the listers are all waiting) and
/// returns it.
fn settled(count: &std::sync::atomic::AtomicUsize) -> usize {
    use std::sync::atomic::Ordering::SeqCst;
    let mut last = count.load(SeqCst);
    loop {
        std::thread::sleep(std::time::Duration::from_millis(300));
        let now = count.load(SeqCst);
        if now == last {
            return now;
        }
        last = now;
    }
}

/// Runs `walk` in its own thread and fails instead of hanging when it
/// does not end within a minute.
fn walk_in_time(root: PathBuf, keep_going: impl Fn() -> bool + Sync + Send + 'static, sink: impl FnMut(Vec<Event>) + Send + 'static) {
    let (done, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut sink = sink;
        walk(&root, &keep_going, &mut sink);
        let _ = done.send(());
    });
    ended.recv_timeout(std::time::Duration::from_secs(60)).expect("the walk ended (no deadlock)");
}

#[test]
fn a_slow_sink_holds_the_listers_back_instead_of_piling_results_up() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::sync::Arc;
    let t = backlog_tree("bound");
    // Folders taken up by a lister (each checks keep_going first).
    let listed = Arc::new(AtomicUsize::new(0));
    let found = Arc::new(AtomicUsize::new(0));
    let (l, f) = (listed.clone(), found.clone());
    let mut undelivered = None;
    let (report, outcome) = std::sync::mpsc::channel();
    walk_in_time(
        t.0.clone(),
        move || {
            l.fetch_add(1, SeqCst);
            true
        },
        move |events| {
            if undelivered.is_none() {
                // The sink is stuck in its first call: whatever the
                // listers find meanwhile is not delivered.
                let folders: std::collections::BTreeSet<_> = events.iter().map(|e| if let Event::File(p, _) = e { p.parent().unwrap().to_path_buf() } else { unreachable!() }).collect();
                // The root has no files, so it sends nothing.
                let waiting = settled(&listed) - 1 - folders.len();
                undelivered = Some(waiting);
                let _ = report.send(waiting);
            }
            f.fetch_add(events.len(), SeqCst);
        },
    );
    let waiting = outcome.recv().unwrap();
    // Up to PENDING in the channel, one held by each lister waiting to
    // send it and the rest of a listing split across two batches.
    assert!(waiting <= PENDING + WORKERS + 1, "{waiting} listings waited for a sink stuck on its first batch");
    assert_eq!(found.load(SeqCst), BATCH + SMALL, "every file is still found once the sink catches up");
}

#[test]
fn pause_resume_and_stop_work_while_the_listers_wait_on_a_full_channel() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
    use std::sync::Arc;
    let t = backlog_tree("bound-pause");

    // Pause while the listers are held back, then resume: the walk ends
    // with every file.
    let paused = Arc::new(AtomicBool::new(false));
    let listed = Arc::new(AtomicUsize::new(0));
    let found = Arc::new(AtomicUsize::new(0));
    let (p, l, f) = (paused.clone(), listed.clone(), found.clone());
    let (p2, l2) = (paused.clone(), listed.clone());
    let (held, at_pause) = std::sync::mpsc::channel();
    let before_pause = Arc::new(AtomicUsize::new(0));
    let before_pause2 = before_pause.clone();
    let mut first = true;
    walk_in_time(
        t.0.clone(),
        move || {
            l.fetch_add(1, SeqCst);
            while p.load(SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            true
        },
        move |events| {
            if std::mem::take(&mut first) {
                before_pause2.store(settled(&l2), SeqCst);
                p2.store(true, SeqCst);
                // Resume from elsewhere once the paused listers settle
                // (the sink returns now and drains the channel).
                let (p3, l3) = (p2.clone(), l2.clone());
                let held = held.clone();
                std::thread::spawn(move || {
                    let _ = held.send(settled(&l3));
                    p3.store(false, SeqCst);
                });
            }
            f.fetch_add(events.len(), SeqCst);
        },
    );
    let listed_while_paused = at_pause.recv().unwrap();
    // How many folders were listed before the pause depends on thread
    // timing; what counts is that, once it is set, no lister takes up
    // more than the one folder it was about to.
    let extra = listed_while_paused - before_pause.load(SeqCst);
    assert!(extra <= WORKERS, "the pause held the walk ({extra} more folders listed after it)");
    assert_eq!(found.load(SeqCst), BATCH + SMALL, "a resumed walk finds every file");

    // Stop while the listers are held back: the walk ends early.
    let stop = Arc::new(AtomicBool::new(false));
    let listed = Arc::new(AtomicUsize::new(0));
    let (s, l) = (stop.clone(), listed.clone());
    let (s2, l2) = (stop.clone(), listed.clone());
    let at_stop = Arc::new(AtomicUsize::new(0));
    let at_stop2 = at_stop.clone();
    let mut first = true;
    walk_in_time(
        t.0.clone(),
        move || {
            l.fetch_add(1, SeqCst);
            !s.load(SeqCst)
        },
        move |_| {
            if std::mem::take(&mut first) {
                at_stop2.store(settled(&l2), SeqCst);
                s2.store(true, SeqCst);
            }
        },
    );
    // How many folders were listed before the stop depends on thread
    // timing; what counts is that no lister takes up more than the one
    // folder it was about to, once the stop is set.
    let extra = listed.load(SeqCst) - at_stop.load(SeqCst);
    assert!(extra <= WORKERS, "a stopped walk lists no more folders ({extra} more after the stop)");
}
