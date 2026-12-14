//! The Disk Space add-on: used and free space of every drive, and a scan
//! that measures where the space of a drive or folder goes (largest
//! folders and files). The scan runs in its own low-priority thread only
//! when the user presses Start, and keeps running while the page is
//! hidden; turning the add-on off stops it and drops what it measured.
//!
//! Layout: this file owns the scan's state and the settings; `run`,
//! `view`, `commands` and `hooks` hold the add-on's methods (its thread,
//! what the page shows, what the user asks, the add-on's hooks); the other
//! submodules below hold the rest (pure logic apart from `page`, `dialogs`
//! and `canvas`, which draw).

/// The item actions (Show in File Explorer, Open the folder, Copy path).
pub mod actions;
/// The Balls layout: packed circles.
pub mod balls;
/// The Block layout: a squarified treemap.
pub mod block;
/// The canvas drawing a level as Balls or Block, with hover and clicks.
pub mod canvas;
/// History, navigation, item actions, the target and the menu commands.
mod commands;
/// The Stop / Clear History confirmations and the header menu.
mod dialogs;
/// The saved scans: snapshot format and the history folder.
pub mod history;
/// The add-on's hooks (`impl Addon`, `impl DiskReader`).
mod hooks;
/// The canvas' keyboard moves.
pub mod keys;
/// The file type categories (Media, Documents, ...).
pub mod kind;
/// Where the user is in the measured tree; the pieces of a level.
pub mod nav;
/// The nested Balls layout and what it shows of a level.
pub mod nest;
/// The page as drawn: toolbar, strip, side panel, main column.
mod page;
/// The scan's phases (running, paused, stopped...) and their words.
pub mod phase;
/// The scan's thread and its Pause / Resume / Stop steps.
mod run;
/// The walk of a folder that produces the tree's events.
pub mod scan;
/// What a scan measures (a drive, a folder, All disks) and `--scan`.
pub mod target;
/// The words and numbers shown.
pub mod text;
/// The space tree fed by the scan's events.
pub mod tree;
/// What the page shows of the scan ([`View`]) and how it is computed.
mod view;

pub use commands::{Command, Menu};
pub use view::{Chip, Drawing, Group, View};

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{RichText, Ui};

use crate::addons::overview::Intensity;
use crate::addons::{is_default, read_settings, write_settings, Addon, Asked, Capability, Consumption, Declared, DiskReader, Requirements};
use crate::i18n::{t as tr, tf};
use crate::platform::{lock_state, Action, AddonContext, Generation, PageContext};
use crate::sampler::{DiskRow, Snapshot};
use kind::Category;
use phase::{Phase, Step};
use target::{Plan, ScanRequest, Target};
use tree::{Event, SpaceTree};

/// How many entries the largest folders / files lists keep.
pub const LARGEST: usize = 8;
/// The shortest and longest lists the "listLength" setting allows.
pub const MIN_LIST: usize = 3;
/// The longest list the "listLength" setting allows.
pub const MAX_LIST: usize = 25;

/// A scan that takes at least this long is announced when it ends while
/// its page is hidden.
pub const LONG_SCAN_SECS: u64 = 10;

/// The time left of a scan is shown only after this long (the first
/// seconds' pace says little).
pub const ESTIMATE_AFTER_SECS: u64 = 5;

/// The "Keep only the latest" scans count offered first.
pub const KEEP_SCANS: usize = 50;

/// The warning under its requirements in Settings › Add-ons.
/// A catalog key: translate it where it is shown.
pub const READS_EVERYTHING: &str = "diskSpace.note";

/// The scan as the thread and the page share it.
#[derive(Default)]
pub struct ScanState {
    /// The folder being measured, while a scan runs.
    running: Option<String>,
    /// What was (or is being) measured; shared so a finished scan is
    /// saved off the lock while the page keeps drawing it.
    tree: Option<Arc<SpaceTree>>,
    /// The space used on the drive being measured (None for a folder):
    /// the scan's progress is estimated from it.
    expected: Option<u64>,
    started: Option<Instant>,
    /// Since when the scan is not running (pausing or paused).
    paused_at: Option<Instant>,
    /// How long the scan spent pausing or paused before.
    paused_for: Duration,
    done: Option<Done>,
    /// When the scan was stopped (its results are partial).
    stopped: Option<Done>,
    /// Running, paused, stopped… (only a Finished scan is saved).
    phase: Phase,
    /// The scan's own serial, new at every Start: its thread's last word
    /// (Finished, Stopping -> Stopped, its History save) lands only on
    /// its own scan.
    serial: Option<u64>,
    /// The skipped-items note was dismissed (until the next scan).
    dismissed: bool,
    /// A saved scan that does not say how many folders could not be read.
    unreadable_unknown: bool,
    /// The results shown are in History: a saved scan opened, or this
    /// scan once its save succeeded.
    saved: bool,
    /// Where the user is in the measured tree (canvas, lists, legend).
    /// It goes with the tree: a new one (a Start, a saved scan opened)
    /// is shown from its root with nothing selected.
    nav: nav::Nav,
}

/// When and how fast a scan finished.
#[derive(Clone, Debug)]
struct Done {
    secs: u64,
    /// Local "hh:mm".
    at: String,
    /// Local day number.
    day: i64,
}

impl Done {
    /// A scan that took `secs` and finished at local time `finished`.
    fn at(finished: i64, secs: u64) -> Done {
        let d = finished.rem_euclid(86_400);
        Done { secs, at: format!("{:02}:{:02}", d / 3600, d % 3600 / 60), day: finished.div_euclid(86_400) }
    }
}


/// The add-on: the scan's state, and the target the user chose.
#[derive(Default)]
pub struct DiskSpace {
    state: Arc<Mutex<ScanState>>,
    /// What the app says once the page is drawn: a folder picker that
    /// could not be shown.
    said: Vec<Action>,
    generation: Generation,
    /// What the Start button measures (its setting); None until chosen.
    target: Option<Target>,
    /// The "Group:" choice (its setting).
    group: Group,
    /// The "View:" choice (its setting).
    drawing: Drawing,
    /// The settings it was given, kept for the fields it does not know.
    saved: serde_json::Value,
    /// For the folder dialog.
    context: Option<AddonContext>,
    /// The Balls / Block canvas and its last layout.
    canvas: canvas::Canvas,
    /// The last link to an Installed Apps row (asked at most every 2 s).
    links: actions::Links,
    /// A `--scan` waiting for the first sample (it lists the drives).
    pending: Option<ScanRequest>,
    /// "Don't ask again" ticked in the Stop confirmation (its setting).
    suppress_stop_confirm: bool,
    /// How many items the largest lists show (None = [`LARGEST`]).
    list_len: Option<usize>,
    /// How many finished scans History keeps (None = all).
    keep_scans: Option<usize>,
    /// The Summary tile is on (off by default).
    summary_tile: bool,
    /// Its page was drawn and has not been hidden since.
    page_shown: bool,
    /// The scan (serial) already announced or seen on its page.
    noticed: Option<u64>,
    /// [`LONG_SCAN_SECS`] unless a test says otherwise.
    long_after: Option<u64>,
    /// The Stop confirmation, while it is open.
    confirm: Option<StopQuestion>,
    /// The Move to trash confirmation, while it is open.
    trash_asked: Option<TrashQuestion>,
    /// What the page last found never to move to the trash: the scanned folder and the drives' roots.
    protected: Vec<PathBuf>,
    /// The "History folder" setting (None = the app's folder).
    history_folder: Option<String>,
    /// The history folder (None until started; never the real one in tests).
    store: Option<Arc<history::Store>>,
    /// The saved scans as listed, shared with the thread that saves.
    shelf: Arc<Mutex<history::Shelf>>,
    /// The target whose last saved scan was looked up.
    shown_for: Option<String>,
    /// The Clear History confirmation is open.
    clear_asked: bool,
    /// Scan threads (a stopped one ends at its next folder) and threads
    /// reading a saved scan, still alive.
    threads: Arc<std::sync::atomic::AtomicUsize>,
    /// Run by the next scan's thread once that scan is published as
    /// finished, before it is saved (tests hold a finishing scan there).
    #[cfg(test)]
    ending: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Run by the next saved scan's reading thread before it reads the
    /// file (tests hold a saved scan being opened there).
    #[cfg(test)]
    loading: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// How far tests moved the clock ahead.
    #[cfg(test)]
    skew: Mutex<Duration>,
    /// The last view computed from the tree, kept until the tree, the
    /// level, the group or the list length changes.
    view_cache: Mutex<ViewCache>,
}

/// What a view computed from the tree depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ViewKey {
    revision: u64,
    level: tree::NodeId,
    this_folder_only: bool,
    group: Group,
    list_length: usize,
    /// The language its words are in.
    language: &'static str,
}

/// The tree's part of the last view (see [`DiskSpace::view`]).
#[derive(Default)]
struct ViewCache {
    key: Option<ViewKey>,
    view: View,
    /// Where the space goes: (short name, bytes), for the status sentence.
    big: Option<(String, u64)>,
    /// How many views were computed (a test counts them).
    computed: usize,
}

/// Counts a live scan thread until dropped.
struct Alive(Arc<std::sync::atomic::AtomicUsize>);

impl Alive {
    fn new(count: &Arc<std::sync::atomic::AtomicUsize>) -> Alive {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Alive(count.clone())
    }
}

impl Drop for Alive {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The open Move to trash confirmation.
#[derive(Clone, Debug, PartialEq)]
pub struct TrashQuestion {
    /// The item that would go to the trash.
    path: PathBuf,
    /// Its size in the scan, when the page showed it.
    bytes: Option<u64>,
}

/// The open Stop confirmation.
#[derive(Clone, Debug, PartialEq)]
pub struct StopQuestion {
    /// "Stop scanning C:\?"
    pub title: String,
    /// How far the scan is, and that a stopped scan is not saved.
    pub text: String,
    /// The target chosen while the scan ran, taken once it is stopped.
    then_target: Option<Target>,
    /// The "Don't ask again" box.
    dont_ask: bool,
}

/// Disk Space's own settings, as saved: a default value is left out,
/// and the fields it does not know are kept as they were.
#[derive(serde::Deserialize, serde::Serialize, Default)]
#[serde(default)]
struct Prefs {
    /// The drive or folder last chosen for a scan ("drive" before #81).
    #[serde(alias = "drive", skip_serializing_if = "String::is_empty")]
    target: String,
    #[serde(skip_serializing_if = "is_default")]
    group: Group,
    #[serde(skip_serializing_if = "is_default")]
    view: Drawing,
    #[serde(rename = "diskSpaceSuppressStopConfirm", skip_serializing_if = "is_default")]
    suppress_stop_confirm: bool,
    #[serde(rename = "listLength", skip_serializing_if = "Option::is_none")]
    list_length: Option<usize>,
    #[serde(rename = "keepScans", skip_serializing_if = "Option::is_none")]
    keep_scans: Option<usize>,
    #[serde(rename = "summaryTile", skip_serializing_if = "is_default")]
    summary_tile: bool,
    /// Where History is kept (None = the app's folder).
    #[serde(rename = "historyFolder", skip_serializing_if = "Option::is_none")]
    history_folder: Option<String>,
    /// The fields of newer versions, written back untouched.
    #[serde(flatten)]
    rest: serde_json::Map<String, serde_json::Value>,
}

/// A running scan's handle to the shared state.
pub type Job = crate::platform::Job<ScanState>;

/// The scanner's folder boundary: holds it while the scan is paused
/// (turning Pause pending into Paused) and says whether to go on.
pub fn checkpoint(job: &Job) -> bool {
    loop {
        let mut paused = false;
        job.publish(|s| {
            s.phase = s.phase.after(Step::Parked);
            paused = s.phase == Phase::Paused;
        });
        if job.cancelled() {
            return false;
        }
        if !paused {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Hands a batch of the scanner's events to the scan's tree.
pub fn deliver(job: &Job, events: Vec<Event>) {
    job.publish(|s| {
        if let Some(t) = s.tree.as_mut() {
            Arc::make_mut(t).apply(events);
        }
    });
}

fn path_text(p: &Path) -> String {
    p.display().to_string()
}

/// The last part of a path, for sentences ("DockerSandboxes").
fn short_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path_text(p))
}

impl DiskSpace {
    /// The system facilities it may use: its context's. Never started:
    /// none, so it fails closed.
    fn availability(&self) -> crate::availability::Availability {
        self.context.as_ref().map_or(crate::availability::Availability::nothing(), AddonContext::availability)
    }
}

/// The app's history folder (never in tests: they use temp folders).
#[cfg(not(test))]
fn app_history() -> Option<Result<history::Store, String>> {
    Some(history::Store::app())
}

#[cfg(test)]
fn app_history() -> Option<Result<history::Store, String>> {
    None
}

/// The Summary tile's lines: each drive's free space, then the last scan.
pub fn tile(disks: &[DiskRow], last: Option<&history::Summary>, today: i64) -> Vec<String> {
    let mut lines: Vec<String> = disks.iter().map(|d| tf("diskSpace.tile.drive", &[("mount", &d.mount), ("free", &text::size(d.free)), ("total", &text::size(d.total))])).collect();
    if lines.is_empty() {
        lines.push(tr("diskSpace.tile.reading").into());
    }
    lines.push(match last {
        Some(e) => {
            let done = Done::at(e.finished, 0);
            let when = tf("diskSpace.when.dayAt", &[("day", &text::day_word(done.day, today)), ("time", &done.at)]);
            tf("diskSpace.tile.last", &[("root", &target::shown_root(&e.root_path)), ("when", &when)])
        }
        None => tr("diskSpace.tile.none").into(),
    });
    lines
}

/// The item a piece stands for, in the level shown (see [`actions::item`]).
fn item_of(state: &Mutex<ScanState>, key: &nav::Key) -> Option<PathBuf> {
    let s = lock_state(state);
    let t = s.tree.as_ref()?;
    actions::item(key, &t.path(s.nav.level(t)))
}

#[cfg(test)]
mod tests;
