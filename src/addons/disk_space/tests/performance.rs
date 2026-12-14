//! Real folders of this PC, scan speed and how often the view is
//! computed (timing and cost tests).

use super::*;

/// Real folders of this PC: the project folder, and the default user
/// profile, whose "Application Data" etc. are junctions.
#[test]
#[ignore]
fn scans_real_folders_of_this_pc() {
    let project = Path::new(env!("CARGO_MANIFEST_DIR"));
    let d = DiskSpace::default();
    d.scan(project, None);
    let v = wait_idle(&d);
    println!("{}: {} in {}, largest {:?}", project.display(), text::size(v.bytes), text::files(v.files), v.largest.first());
    assert!(v.bytes > 0);
    let (largest, _) = v.largest.first().expect("a largest file");
    assert!(Path::new(largest).is_file(), "{largest} exists");
    println!("{:?}", v.rows(Group::FileType).iter().map(|r| (&r.label, text::size(r.bytes))).collect::<Vec<_>>());
    assert!(v.types.iter().any(|t| t.category == Category::Code && t.files > 0), "the project's sources count as Code");

    // The default user profile and its junctions exist only on Windows.
    #[cfg(windows)]
    {
        let profile = Path::new("C:\\Users\\Default");
        let d = DiskSpace::default();
        d.scan(profile, None);
        let v = wait_idle(&d);
        println!("{}: {} in {}, {} unreadable", profile.display(), text::size(v.bytes), text::files(v.files), v.unreadable);
        assert!(v.files > 0);
        let through_junction = v.folders.iter().chain(&v.largest).any(|(p, _)| p.contains("Application Data") || p.contains("Local Settings"));
        assert!(!through_junction, "junctions are not followed: {:?}", v.folders);
        assert!(v.unreadable == 0, "junctions are skipped, not counted as unreadable");
    }
}

/// Benchmark (not a check): scans `MTM_BENCH_DIR` (default C:\Windows)
/// along the scanner's paths and prints files per second for each.
/// `cargo test --release --lib -- --ignored scan_speed --nocapture`
#[test]
#[ignore]
fn scan_speed() {
    let dir = PathBuf::from(std::env::var("MTM_BENCH_DIR").unwrap_or_else(|_| r"C:\Windows".into()));
    let report = |label: &str, files: u64, secs: f64| println!("{label:<36} {files:>9} files {secs:>7.2}s {:>10.0} files/s", files as f64 / secs);
    let timed = |label: String, workers: usize, real_tree: bool| {
        let mut tree = SpaceTree::new(dir.clone(), 25);
        let mut files = 0u64;
        let t = Instant::now();
        scan::walk_with(workers, &dir, &|| true, &mut |events| {
            files += events.len() as u64;
            if real_tree {
                tree.apply(events);
            }
        });
        report(&label, files, t.elapsed().as_secs_f64());
    };
    timed("warm-up (4 workers, no-op sink)".into(), 4, false);
    for workers in [1, 2, 4, 8, 16] {
        timed(format!("walk, {workers} workers, no-op sink"), workers, false);
    }
    timed(format!("walk + tree, {} workers", scan::WORKERS), scan::WORKERS, true);
    // The cost of reading each file's hard-link count (#232), no-op sink;
    // the rows above read them.
    for _ in 0..2 {
        for (label, cap) in [("links not read (before #232)", None), ("links read and deduplicated", Some(scan::LINK_CAP))] {
            let mut files = 0u64;
            let t = Instant::now();
            scan::walk_links(scan::WORKERS, cap, &dir, &|| true, &mut |events| files += events.len() as u64);
            report(label, files, t.elapsed().as_secs_f64());
        }
    }

    // The add-on's own path: its thread, checkpoints, deliver under the
    // lock, while a "UI" reads the view every frame.
    let d = DiskSpace::default();
    let t = Instant::now();
    d.measure(&Target::Folder(path_text(&dir)), target::Plan { roots: vec![path_text(&dir)], expected: None });
    while d.view().running.is_some() {
        std::thread::sleep(Duration::from_millis(16));
    }
    report("add-on scan (measure + view/16ms)", d.view().files, t.elapsed().as_secs_f64());
    let t = Instant::now();
    for _ in 0..10 {
        d.view();
    }
    println!("view() on the finished tree: {:.2} ms", t.elapsed().as_secs_f64() * 100.0);

    let d = DiskSpace::default();
    let t = Instant::now();
    d.measure(&Target::Folder(path_text(&dir)), target::Plan { roots: vec![path_text(&dir)], expected: None });
    while d.scan_threads() > 0 {
        std::thread::sleep(Duration::from_millis(16));
    }
    report("add-on scan (measure, no view)", d.view().files, t.elapsed().as_secs_f64());
}

/// A scan held open by the test: each batch handed to [`Held::deliver`]
/// is in the tree when it returns; dropping it ends the scan.
struct Held {
    batches: std::sync::mpsc::Sender<Vec<Event>>,
    delivered: std::sync::mpsc::Receiver<()>,
}

impl Held {
    fn start(d: &DiskSpace, first: Vec<Event>) -> Held {
        let (batches, incoming) = channel::<Vec<Event>>();
        let (done, delivered) = channel();
        d.scan_with(host("R:\\"), None, move |job| {
            deliver(job, first);
            let _ = done.send(());
            for batch in incoming {
                deliver(job, batch);
                let _ = done.send(());
            }
        });
        delivered.recv().unwrap();
        Held { batches, delivered }
    }

    fn deliver(&self, batch: Vec<Event>) {
        self.batches.send(batch).unwrap();
        self.delivered.recv().unwrap();
    }
}

#[test]
fn the_view_is_computed_once_per_delivery_not_once_per_ask() {
    let mut d = DiskSpace::default();
    let scan = Held::start(&d, vec![file(host("R:\\d\\a.mp4"), 3000), file(host("R:\\d\\e\\b.zip"), 2000), file(host("R:\\c.pdf"), 50)]);
    let first = d.view();
    let computed = d.view_computations();
    assert_eq!(d.view(), first);
    let _menu = d.menu(&[]);
    assert_eq!(d.view_computations(), computed, "asking again without a delivery reuses the view");

    scan.deliver(vec![file(host("R:\\d\\e\\f.bin"), 9000)]);
    assert_eq!(d.view().largest[0].0, host("R:\\d\\e\\f.bin"));
    let after = d.view_computations();
    assert_eq!(after, computed + 1, "a delivery makes one new view");
    d.view();
    assert_eq!(d.view_computations(), after);

    d.navigate(nav::Move::Crumb(PathBuf::from(host("R:\\d"))));
    assert_eq!(d.view().crumbs.len(), 2, "entering a level makes its view");
    d.navigate(nav::Move::ThisFolderOnly(true));
    assert!(d.view().this_folder_only, "so does This Folder Only");
    d.list_len = Some(1);
    assert_eq!(d.view().largest.len(), 1, "and the list length");
    let computed = d.view_computations();
    d.view();
    assert_eq!(d.view_computations(), computed);
    drop(scan);
    let done = wait_idle(&d);
    assert!(done.finished.is_some(), "the end of the scan still shows: {done:?}");
}

#[test]
fn the_largest_files_of_a_level_are_those_of_its_whole_subtree_during_and_after_a_scan() {
    let mut d = DiskSpace::default();
    let scan = Held::start(&d, vec![file(host("R:\\d\\a.mp4"), 300), file(host("R:\\d\\e\\deep\\b.zip"), 200), file(host("R:\\x\\c.pdf"), 5000)]);
    d.navigate(nav::Move::Crumb(PathBuf::from(host("R:\\d"))));
    let largest = |v: View| v.largest;
    let s = |l: &[(&str, u64)]| l.iter().map(|(n, b)| (n.to_string(), *b)).collect::<Vec<_>>();
    assert_eq!(largest(d.view()), s(&[(host("R:\\d\\a.mp4"), 300), (host("R:\\d\\e\\deep\\b.zip"), 200)]));

    scan.deliver(vec![file(host("R:\\d\\e\\deep\\er\\z.iso"), 900), file(host("R:\\x\\y.bin"), 10_000), file(host("R:\\d\\e\\small.txt"), 1)]);
    assert_eq!(largest(d.view()), s(&[(host("R:\\d\\e\\deep\\er\\z.iso"), 900), (host("R:\\d\\a.mp4"), 300), (host("R:\\d\\e\\deep\\b.zip"), 200), (host("R:\\d\\e\\small.txt"), 1)]));

    drop(scan);
    wait_idle(&d);
    d.navigate(nav::Move::Crumb(PathBuf::from(host("R:\\d\\e"))));
    assert_eq!(largest(d.view()), s(&[(host("R:\\d\\e\\deep\\er\\z.iso"), 900), (host("R:\\d\\e\\deep\\b.zip"), 200), (host("R:\\d\\e\\small.txt"), 1)]));
}

#[test]
fn entering_a_large_level_during_a_scan_stays_fast() {
    // 600 folders of 500 sub-folders, one file each: 300,000 folders
    // under R:\big, like C:\ inside All Disks.
    let mut events = Vec::new();
    for i in 0..600u64 {
        for j in 0..500u64 {
            events.push(file(&host_owned(&format!("R:\\big\\d{i:03}\\s{j:03}\\f.bin")), 1 + i * 1000 + j));
        }
    }
    let mut d = DiskSpace::default();
    let scan = Held::start(&d, events);
    d.navigate(nav::Move::Crumb(PathBuf::from(host("R:\\big"))));
    // Counted in folders read, not in time, so a busy machine cannot fail it:
    // a view reads the lists kept as files arrive, it never walks the level.
    let reads = || tree::LOOSE_FILES_READS.with(|c| c.get());
    let mut most = 0;
    for k in 0..5u64 {
        scan.deliver(vec![file(&host_owned(&format!("R:\\big\\d000\\new{k}.bin")), 10)]);
        let before = reads();
        let v = d.view();
        most = most.max(reads() - before);
        assert_eq!(v.largest[0].0, host("R:\\big\\d599\\s499\\f.bin"));
    }
    // What a view cost when it walked the whole level (each folder's files,
    // merged): the count shows the measure sees such a walk.
    let tree = lock_state(&d.state).tree.clone().unwrap();
    let before = reads();
    let mut largest = Vec::new();
    let mut folders = vec![tree.find(Path::new(host("R:\\big"))).unwrap()];
    while let Some(n) = folders.pop() {
        largest.extend(tree.loose_files(n).into_iter().take(LARGEST));
        folders.extend(tree.children(n));
    }
    largest.sort_by(|a, b| b.1.cmp(&a.1));
    largest.truncate(LARGEST);
    assert_eq!(largest[0].0, PathBuf::from(host("R:\\big\\d599\\s499\\f.bin")));
    let walk = reads() - before;
    assert!(walk >= 300_000, "a walk of the level reads every folder: {walk}");
    assert!(most < 1000, "a view of R:\\big read {most} folders, a walk of the level reads {walk}");
}
