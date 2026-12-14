//! The Disk Space add-on's tests (scan, History, settings, menu): shared
//! helpers, with the tests by topic in the submodules below.

use super::*;
use crate::test_paths::{host, host_owned};
use crate::addons::Addon;
use crate::platform::AddonContext;
use history::tests::TempStore;
use scan::tests::TempTree;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

fn wait_idle(d: &DiskSpace) -> View {
    let t = Instant::now();
    while d.view().running.is_some() && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(1));
    }
    d.view()
}

fn name(p: &str) -> &str {
    Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or(p)
}

fn file(p: &str, size: u64) -> Event {
    Event::File(PathBuf::from(p), size)
}

/// Runs `f` with a page context whose other add-ons own nothing.
fn with_page<T>(f: impl FnOnce(&mut PageContext) -> T) -> T {
    let (settings, sample) = (crate::settings::Settings::default(), Snapshot::default());
    f(&mut PageContext::new(&settings, &sample))
}

fn wait_phase(d: &DiskSpace, phase: Phase) -> View {
    let t = Instant::now();
    while d.view().phase != phase && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(1));
    }
    d.view()
}

/// A fake scanner: one file, then waits for `go`, then a folder
/// boundary (where a pause holds it), then another file.
fn two_step_scan(d: &DiskSpace) -> (std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<bool>) {
    let (go, wait_go) = channel::<()>();
    let (started, wait_started) = channel();
    let (kept_going, wait_kept_going) = channel();
    d.scan_with(host("C:\\"), Some(1000), move |job| {
        deliver(job, vec![file(host("C:\\a\\x"), 100)]);
        started.send(()).unwrap();
        let _ = wait_go.recv();
        let go_on = checkpoint(job);
        if go_on {
            deliver(job, vec![file(host("C:\\b\\y"), 50)]);
        }
        kept_going.send(go_on).unwrap();
    });
    wait_started.recv().unwrap();
    (go, wait_kept_going)
}

fn finished_scan(events: Vec<Event>) -> View {
    let d = DiskSpace::default();
    d.scan_with(host("R:\\"), None, move |job| deliver(job, events));
    wait_idle(&d)
}

fn wait_saved(d: &DiskSpace, n: usize) -> history::Shelf {
    let t = Instant::now();
    while d.history().entries.len() < n && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(1));
    }
    d.history()
}

fn wait_no_thread(d: &DiskSpace) {
    let t = Instant::now();
    while d.scan_threads() > 0 && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn with_history(store: &TempStore) -> DiskSpace {
    let mut d = DiskSpace::default();
    d.use_history(store.0.clone());
    d
}

fn r_scan(job: &Job) {
    deliver(job, vec![file(host("R:\\big\\movie.mkv"), 5000), file(host("R:\\small\\note.txt"), 100), Event::Unreadable(PathBuf::from(host("R:\\locked")))]);
}

mod scanning;
mod item_actions;
mod status;
mod settings;
mod stopping;
mod levels;
mod saved_scans;
mod performance;
