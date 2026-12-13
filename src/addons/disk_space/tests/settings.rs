//! The `--scan` flag, the settings and what survives turning the add-on
//! off and on; the summary tile and the end-of-scan notice.

use super::*;

fn args(list: &[&str]) -> Vec<String> {
    std::iter::once("app.exe").chain(list.iter().copied()).map(String::from).collect()
}

#[test]
fn the_scan_flag_measures_the_given_folder_without_a_click_and_remembers_it() {
    let t = TempTree::new("addon-flag");
    t.file("a/x.bin", 5000);
    t.file("y.bin", 100);
    let (ctx, _) = AddonContext::recording();
    let mut d = DiskSpace::default();
    d.load_settings(&serde_json::json!({ "target": "all" }));
    d.start(&ctx);
    d.command_line(&args(&["--page", "diskspace", &format!("--scan={}", t.0.display())]));
    d.on_sample(&crate::sampler::Snapshot::default());
    let v = wait_idle(&d);
    assert_eq!(v.root, Some(t.0.display().to_string()));
    assert_eq!(v.files, 2);
    assert_eq!(d.settings()["target"], serde_json::json!(t.0.display().to_string()));
    d.on_sample(&crate::sampler::Snapshot::default());
    assert!(wait_idle(&d).finished.is_some(), "one scan per flag");
}

#[test]
fn the_scan_flag_on_a_drive_no_longer_connected_measures_nothing() {
    let (ctx, _) = AddonContext::recording();
    let mut d = DiskSpace::default();
    d.load_settings(&serde_json::json!({ "target": "F:\\" }));
    d.start(&ctx);
    d.command_line(&args(&["--scan"]));
    let sample = crate::sampler::Snapshot { disks: vec![DiskRow { mount: host("C:\\").into(), total: 10, ..Default::default() }], ..Default::default() };
    d.on_sample(&sample);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(d.view(), View::default());
    assert_eq!(d.target, Some(Target::Drive("F:\\".into())), "the choice is kept for when it is plugged in again");
}

#[test]
fn all_disks_measures_every_drive_under_one_root() {
    let (c, e) = (TempTree::new("addon-all-c"), TempTree::new("addon-all-d"));
    c.file("big/movie.mkv", 50_000);
    e.file("note.txt", 10);
    let d = DiskSpace::default();
    let roots = vec![c.0.display().to_string(), e.0.display().to_string()];
    d.measure(&Target::AllDisks, Plan { roots: roots.clone(), expected: None });
    let v = wait_idle(&d);
    assert_eq!(v.root.as_deref(), Some(target::ALL_DISKS));
    assert_eq!(v.files, 2);
    assert_eq!(v.folders.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>(), roots, "one entry per drive, largest first");
}

#[test]
fn its_page_opens_by_id_and_by_its_alias() {
    use crate::addons::{AddonHost, Landing, LAST_USED, SUMMARY};
    let host = AddonHost::standard();
    for request in ["disk-space", "diskspace", "Disk Space"] {
        assert_eq!(host.landing(Some(request), LAST_USED, SUMMARY), Landing::Page("disk-space"), "{request}");
    }
}

#[test]
fn nothing_is_scanned_until_start() {
    let (ctx, runner) = AddonContext::recording();
    let mut d = DiskSpace::default();
    d.load_settings(&serde_json::json!({ "target": host("C:\\") }));
    d.start(&ctx);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(d.view(), View::default());
    assert!(runner.launches().is_empty());
}

#[test]
fn turning_disk_space_off_during_a_scan_stops_it_and_its_results_never_show() {
    let (ctx, runner) = AddonContext::recording();
    let mut d = DiskSpace::default();
    d.start(&ctx);
    let (started, wait_started) = channel();
    let (finished, wait_finished) = channel();
    d.scan_with(host("C:\\"), None, move |job| {
        deliver(job, vec![file(host("C:\\a"), 10)]);
        started.send(()).unwrap();
        let t = Instant::now();
        while !job.cancelled() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let stopped = job.cancelled();
        deliver(job, vec![file(host("C:\\b"), 999)]);
        finished.send(stopped).unwrap();
    });
    wait_started.recv().unwrap();
    assert_eq!(d.view().running.as_deref(), Some(host("C:\\")));

    d.stop();
    assert!(wait_finished.recv_timeout(Duration::from_secs(2)).unwrap(), "the scan saw it was stopped");
    d.start(&ctx);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(d.view(), View::default(), "nothing of the stopped scan is left");
    assert!(runner.launches().is_empty());
}

#[test]
fn the_chosen_target_is_its_setting_and_survives_turning_off_and_on() {
    let (ctx, _) = AddonContext::recording();
    let mut d = DiskSpace::default();
    assert!(d.settings().is_null(), "no target chosen, no settings of its own");
    d.load_settings(&serde_json::json!({ "drive": "D:\\", "newer": 1 }));
    d.start(&ctx);
    assert_eq!(d.target, Some(Target::Drive("D:\\".into())), "the setting saved before #81 is read");
    d.target = Some(Target::Folder(host("E:\\Games").into())); // a folder picked with Choose Folder…
    assert_eq!(d.settings(), serde_json::json!({ "target": host("E:\\Games"), "newer": 1 }), "keeps what it does not know");
    d.stop();
    d.start(&ctx);
    assert_eq!(d.settings(), serde_json::json!({ "target": host("E:\\Games"), "newer": 1 }));
    d.load_settings(&serde_json::json!("garbage"));
    assert_eq!(d.target, None, "unreadable settings give the default");
    d.load_settings(&serde_json::json!({ "target": "all" }));
    assert_eq!(d.target, Some(Target::AllDisks));
    assert_eq!(d.settings(), serde_json::json!({ "target": "all" }));
}

#[test]
fn the_group_chosen_is_remembered() {
    let (ctx, _) = AddonContext::recording();
    let mut d = DiskSpace::default();
    assert_eq!(d.group, Group::FileSize, "the page opens on File Size");
    d.load_settings(&serde_json::json!({ "target": host("C:\\"), "newer": 1 }));
    d.group = Group::FolderSize;
    let saved = d.settings();
    assert_eq!(saved, serde_json::json!({ "target": host("C:\\"), "group": "folder-size", "newer": 1 }));
    let mut again = DiskSpace::default();
    again.load_settings(&saved);
    again.start(&ctx);
    assert_eq!(again.group, Group::FolderSize);
    let mut fresh = DiskSpace::default();
    fresh.group = Group::FileType;
    assert_eq!(fresh.settings(), serde_json::json!({ "group": "file-type" }), "remembered even before a target is chosen");
    let labels: Vec<_> = Group::ALL.iter().map(|g| g.label()).collect();
    assert_eq!(labels, ["File Size", "File Type", "Folder Size"]);
}

#[test]
fn the_view_chosen_is_remembered() {
    let mut d = DiskSpace::default();
    assert_eq!(d.drawing, Drawing::Balls, "the page opens on Balls");
    d.load_settings(&serde_json::json!({ "target": host("C:\\"), "newer": 1 }));
    d.drawing = Drawing::Block;
    let saved = d.settings();
    assert_eq!(saved, serde_json::json!({ "target": host("C:\\"), "view": "block", "newer": 1 }));
    let mut again = DiskSpace::default();
    again.load_settings(&saved);
    assert_eq!(again.drawing, Drawing::Block);
    again.drawing = Drawing::Balls;
    assert_eq!(again.settings(), serde_json::json!({ "target": host("C:\\"), "newer": 1 }), "the default is not written");
    let mut fresh = DiskSpace::default();
    fresh.drawing = Drawing::Block;
    assert_eq!(fresh.settings(), serde_json::json!({ "view": "block" }), "remembered even before a target is chosen");
    let labels: Vec<_> = Drawing::ALL.iter().map(|g| g.label()).collect();
    assert_eq!(labels, ["Balls", "Block"]);
}

#[test]
fn the_stop_confirmation_can_be_turned_back_on_from_settings() {
    let d = &mut DiskSpace::default();
    d.load_settings(&serde_json::json!({ "diskSpaceSuppressStopConfirm": true, "newer": 1 }));
    d.ask_before_stopping(true);
    assert_eq!(d.settings(), serde_json::json!({ "newer": 1 }));
    let (go, _kept_going) = two_step_scan(d);
    d.ask_stop(None);
    assert!(d.confirm.is_some(), "asked again");
    d.answer_stop(true, false);
    drop(go);
}

#[test]
fn the_list_length_setting_sets_how_many_items_the_largest_lists_show() {
    let mut d = DiskSpace::default();
    d.load_settings(&serde_json::json!({ "listLength": 3 }));
    let events = (1..=5).map(|i| file(&host_owned(&format!("R:\\f{i}.bin")), i * 100)).collect::<Vec<_>>();
    d.scan_with(host("R:\\"), None, move |job| deliver(job, events));
    let v = wait_idle(&d);
    assert_eq!(v.largest.iter().map(|(p, _)| name(p)).collect::<Vec<_>>(), ["f5.bin", "f4.bin", "f3.bin"]);
    assert_eq!(d.settings(), serde_json::json!({ "listLength": 3 }));
    d.load_settings(&serde_json::json!({ "listLength": 1000 }));
    assert_eq!(d.list_length(), MAX_LIST, "kept within its range");
    d.load_settings(&serde_json::json!({}));
    assert_eq!(d.list_length(), LARGEST);
}

#[test]
fn history_keeps_only_as_many_scans_as_the_setting_says() {
    let store = TempStore::new("addon-keep");
    let mut d = with_history(&store);
    d.load_settings(&serde_json::json!({ "keepScans": 2 }));
    for n in 1..=3 {
        d.scan_with(host("R:\\"), None, r_scan);
        wait_saved(&d, n.min(2));
        wait_no_thread(&d);
    }
    let shelf = store.0.list();
    assert_eq!(shelf.entries.len(), 2, "the oldest is removed");
    assert_eq!(d.history(), shelf);
    assert_eq!(d.settings(), serde_json::json!({ "keepScans": 2 }));
}

fn drive(mount: &str, total: u64, free: u64) -> DiskRow {
    DiskRow { mount: mount.into(), total, free, ..DiskRow::default() }
}

#[test]
fn the_summary_tile_gives_each_drives_free_space_and_the_last_scan() {
    const GB: u64 = 1 << 30;
    let disks = [drive("C:\\", 500 * GB, 120 * GB), drive("D:\\", 2000 * GB, 1500 * GB)];
    let last = history::Summary {
        id: "x".into(),
        root_path: "C:\\".into(),
        started: 0,
        finished: 10 * 86_400 + 14 * 3600 + 2 * 60,
        total_bytes: 380 * GB,
        file_count: 1_234_567,
        unreadable_count: 0,
    };
    assert_eq!(
        tile(&disks, Some(&last), 11),
        ["C:\\   120 GB free of 500 GB", "D:\\   1,500 GB free of 2,000 GB", "Last scan: C:\\ yesterday at 14:02"]
    );
    assert_eq!(tile(&[], None, 11), ["Reading drives\u{2026}", "No scan yet"]);
}

#[test]
fn it_reads_the_drives_on_its_page_while_a_scan_waits_for_them_and_on_its_summary_tile() {
    use crate::addons::{Asked, Capability};
    let reads = |d: &mut DiskSpace| match d.offers(Asked::DiskReader) {
        Some(Capability::DiskReader(r)) => (r.reads_disks_in_background(), r.shows_disks_on_summary()),
        _ => panic!("it reads the drives"),
    };
    let (ctx, _) = AddonContext::recording();
    let mut d = DiskSpace::default();
    d.start(&ctx);
    assert_eq!(reads(&mut d), (false, false), "only on its page");
    // A drive that is not connected: once the drives are known, the scan is
    // taken and measures nothing.
    d.command_line(&args(&["--scan=F:\\"]));
    assert_eq!(reads(&mut d), (true, false), "its --scan waits for the drives, whatever is shown");
    d.on_sample(&crate::sampler::Snapshot { disks: vec![DiskRow { mount: "/not-f".into(), total: 1, ..Default::default() }], ..Default::default() });
    assert_eq!(reads(&mut d), (false, false), "the scan was taken");
    d.load_settings(&serde_json::json!({ "summaryTile": true }));
    assert_eq!(reads(&mut d), (false, true), "its Summary tile");
    let (mut host, _) = crate::addons::AddonHost::for_tests(&serde_json::json!({}));
    assert!(host.disk_reads().pages.contains(&"disk-space"), "the host finds its page: {:?}", host.disk_reads());
    let (mut off, _) = crate::addons::AddonHost::for_tests(&serde_json::json!({ "disk-space": { "enabled": false } }));
    assert!(!off.disk_reads().pages.contains(&"disk-space"), "not while it is off");
}

#[test]
fn the_summary_tile_is_off_until_turned_on() {
    let mut d = DiskSpace::default();
    assert!(!d.shows_summary_tile());
    d.load_settings(&serde_json::json!({ "summaryTile": true }));
    assert!(d.shows_summary_tile());
}

fn long_finished_scan(d: &mut DiskSpace) {
    d.long_after = Some(0);
    d.scan_with(host("R:\\"), None, r_scan);
    wait_idle(d);
    wait_phase(d, Phase::Finished);
}

#[test]
fn a_long_scan_that_ends_while_its_page_is_hidden_is_announced_once() {
    let mut d = DiskSpace::default();
    d.page_seen();
    d.page_hidden();
    long_finished_scan(&mut d);
    assert_eq!(d.notice().as_deref(), Some(format!("Disk Space finished measuring {}: 5 KB in 2 files.", host("R:\\")).as_str()));
    assert_eq!(d.notice(), None, "once");
}

#[test]
fn a_scan_that_ends_on_its_page_or_quickly_is_not_announced() {
    let mut d = DiskSpace::default();
    d.page_seen();
    long_finished_scan(&mut d);
    d.page_seen();
    d.page_hidden();
    assert_eq!(d.notice(), None, "seen on its page");

    let mut quick = DiskSpace::default();
    quick.scan_with(host("R:\\"), None, r_scan);
    wait_idle(&quick);
    wait_phase(&quick, Phase::Finished);
    assert_eq!(quick.notice(), None, "a short scan");
}

#[test]
fn the_scan_flag_does_nothing_while_disk_space_is_off() {
    let (mut host, runner) = crate::addons::AddonHost::for_tests(&serde_json::json!({ "disk-space": { "enabled": false } }));
    assert!(!host.command_line(&args(&["--scan=R:\\"])).reached.contains(&"disk-space"));
    assert!(runner.launches().is_empty());
    assert!(!host.is_enabled("disk-space"));
}

#[test]
fn its_settings_survive_turning_it_off_and_on() {
    let (ctx, _) = AddonContext::recording();
    let mut d = DiskSpace::default();
    let saved = serde_json::json!({ "target": host("D:\\"), "group": "file-type", "view": "block", "diskSpaceSuppressStopConfirm": true, "listLength": 12, "keepScans": 5, "summaryTile": true });
    d.load_settings(&saved);
    d.start(&ctx);
    d.stop();
    d.start(&ctx);
    assert_eq!(d.settings(), saved);
}

#[test]
fn changing_the_target_during_a_scan_asks_to_stop_it_first() {
    let drive = |m: &str| Target::parse(m);
    let d = &mut DiskSpace::default();
    d.choose_target(drive("D:\\"));
    assert_eq!(d.target, drive("D:\\"), "no scan: chosen at once");
    let (go, _kept_going) = two_step_scan(d);
    d.choose_target(drive("E:\\"));
    assert_eq!(d.target, drive("D:\\"), "not yet");
    assert!(d.confirm.is_some());
    d.answer_stop(false, false);
    assert_eq!((d.target.clone(), d.view().phase), (drive("D:\\"), Phase::Running));
    d.choose_target(drive("E:\\"));
    d.answer_stop(true, false);
    assert_eq!((d.target.clone(), d.view().phase), (drive("E:\\"), Phase::Stopping));
    drop(go);
}
