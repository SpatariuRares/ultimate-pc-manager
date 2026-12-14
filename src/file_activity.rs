//! File activity: one window per process, opened from its menu. Without
//! administrator rights it says so and offers Restart as Administrator;
//! with them a real-time ETW session on the Microsoft-Windows-Kernel-File
//! provider lists the process's file operations. The
//! session is stopped when the window closes, when the app exits and when
//! it unwinds from a panic, so none is left running.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SendError, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui::{vec2, Align, Layout, RichText, Ui};

use crate::app::Action;
use crate::availability::{Availability, SystemFacility};
use crate::platform::lock_state;
use crate::sampler::ProcRow;
use crate::theme::{self, Theme};
use crate::i18n::{t as tr, tf, tn};
use crate::locale_format::Format;
use crate::widgets::parts::{admin_button, outline_button};

// The window's words, as catalog keys (translated where drawn).

/// The window's title, before the process's name and PID.
pub const TITLE: &str = "processes.fileActivity.title";
/// Said instead of tracing when the app is not elevated.
pub const NEEDS_ADMIN: &str = "processes.fileActivity.needsAdmin";
/// The button that starts this app again elevated.
pub const RESTART: &str = "processes.fileActivity.restart";
pub const STARTING: &str = "processes.fileActivity.starting";
/// `{time}`: when the trace started.
pub const TRACING_SINCE: &str = "processes.fileActivity.tracingSince";
pub const STOPPED: &str = "processes.fileActivity.stopped";
/// `{code}`: the system's error code.
pub const FAILED: &str = "processes.fileActivity.failed";
pub const NONE_YET: &str = "processes.fileActivity.noneYet";
pub const NONE_MATCH: &str = "processes.fileActivity.noneMatch";
/// Plural keys (for `tn`).
pub const LOST: &str = "processes.fileActivity.lost";
pub const UNNAMED: &str = "processes.fileActivity.unnamed";
/// Said when Totals per file reached its cap (plural).
pub const UNLISTED: &str = "processes.fileActivity.unlisted";
/// Said once more files were left out than [`UNLISTED_CAP`] (plural).
pub const UNLISTED_AT_LEAST: &str = "processes.fileActivity.unlistedAtLeast";
/// What tells this window apart from the Inspector's open resources.
pub const NOTE: &str = "processes.fileActivity.note";

/// How many operations Recent activity keeps (the oldest go first).
pub const RECENT_CAP: usize = 5000;
/// How many files Totals per file lists (owner decision 2026-11-19); the
/// files seen after are only counted.
pub const TOTALS_CAP: usize = 50_000;
/// How many of the files past [`TOTALS_CAP`] are told apart (by name, so
/// one seen twice counts once); past this the footer says "at least".
pub const UNLISTED_CAP: usize = 50_000;

/// How many messages wait for the window at most. The window takes them
/// in only while it is drawn (not while minimized), so a busy process
/// cannot fill the memory: past this, events are dropped and counted.
const FEED_CAP: usize = 50_000;

/// The worker's side of the window's feed. Events never block the trace's
/// callback: when the window has not taken the feed in, they are dropped
/// and counted (the footer adds them to the lost events).
pub struct Feed {
    tx: SyncSender<TraceMsg>,
    dropped: Arc<AtomicU64>,
}

impl Clone for Feed {
    fn clone(&self) -> Self {
        Feed { tx: self.tx.clone(), dropped: Arc::clone(&self.dropped) }
    }
}

impl Feed {
    /// A feed holding at most `capacity` messages; the window's receiver;
    /// the count of events dropped.
    pub fn new(capacity: usize) -> (Feed, Receiver<TraceMsg>, Arc<AtomicU64>) {
        let (tx, rx) = sync_channel(capacity);
        let dropped = Arc::new(AtomicU64::new(0));
        (Feed { tx, dropped: Arc::clone(&dropped) }, rx, dropped)
    }

    /// Hands an event over without waiting; when the feed is full it is
    /// dropped and counted. False once the window is gone.
    #[cfg(any(windows, test))]
    pub fn event(&self, e: FileEvent) -> bool {
        match self.tx.try_send(TraceMsg::Event(e)) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                true
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    /// Hands a count over without waiting (a later one carries it when
    /// the feed is full). False once the window is gone.
    #[allow(dead_code)] // the Windows trace uses it
    fn count(&self, m: TraceMsg) -> bool {
        !matches!(self.tx.try_send(m), Err(TrySendError::Disconnected(_)))
    }

    /// Hands over how the trace stands, waiting for room: the worker's
    /// few status messages are never dropped.
    pub fn send(&self, m: TraceMsg) -> Result<(), SendError<TraceMsg>> {
        self.tx.send(m)
    }
}

/// How many messages of the trace one frame takes in (the rest wait for
/// the next frame, so a busy process cannot stall the UI).
const PER_FRAME: usize = 20_000;

/// The egui id of the File activity window of `pid`.
pub fn window_id(pid: u32) -> egui::Id {
    egui::Id::new(("file-activity", pid))
}

/// A file operation, as the window names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))] // only the Windows backend builds these; every platform matches on them
pub enum Op {
    Open,
    Read,
    Write,
    Delete,
    Rename,
}

impl Op {
    /// The catalog key of its name.
    pub fn key(self) -> &'static str {
        match self {
            Op::Open => "processes.fileActivity.ops.open",
            Op::Read => "processes.fileActivity.ops.read",
            Op::Write => "processes.fileActivity.ops.write",
            Op::Delete => "processes.fileActivity.ops.delete",
            Op::Rename => "processes.fileActivity.ops.rename",
        }
    }

    /// Its name, in the active language.
    pub fn label(self) -> &'static str {
        tr(self.key())
    }

    /// Whether the operation moves bytes (the Bytes column is blank otherwise).
    fn moves_bytes(self) -> bool {
        matches!(self, Op::Read | Op::Write)
    }
}

/// One operation the trace saw. `ms` is local time in milliseconds since
/// 1970; `path` is None for a file the trace never saw named (it was
/// opened before the trace started).
#[derive(Clone, Debug, PartialEq)]
pub struct FileEvent {
    pub ms: i64,
    pub op: Op,
    pub bytes: u64,
    pub path: Option<String>,
}

/// A row of Totals per file.
#[derive(Clone, Debug, PartialEq)]
pub struct Total {
    pub path: String,
    pub read: u64,
    pub written: u64,
    pub operations: u64,
    pub last_ms: i64,
}

/// What the trace saw, as the two lists and the footer show it.
#[derive(Clone, Debug, Default)]
pub struct Activity {
    /// Named operations, oldest first, at most [`RECENT_CAP`].
    recent: VecDeque<FileEvent>,
    /// One row per file, in the order first seen.
    totals: Vec<Total>,
    /// Where each file's row is, by its path in lower case (Windows paths
    /// ignore case).
    index: HashMap<String, usize>,
    /// Operations on files the trace never saw named.
    unnamed: u64,
    /// The session's count of lost events, and that count at the last Clear.
    lost: u64,
    lost_before: u64,
    /// Events dropped on a full feed, and that count at the last Clear.
    dropped: u64,
    dropped_before: u64,
    /// The files past [`TOTALS_CAP`], by their path in lower case: only
    /// counted, and at most [`UNLISTED_CAP`] of them kept.
    unlisted: HashSet<String>,
    /// Whether a file was left out of `unlisted` because it was full.
    unlisted_more: bool,
    /// Bumped on every change to the lists, so a filtered view knows
    /// when to build its rows again; kept across Clear.
    changes: u64,
}

impl Activity {
    /// Takes in one operation: a named one goes to both lists, an unnamed
    /// one is only counted.
    pub fn add(&mut self, e: FileEvent) {
        let Some(path) = &e.path else {
            self.unnamed += 1;
            return;
        };
        self.changes += 1;
        let key = path.to_lowercase();
        let at = match self.index.get(&key) {
            Some(&at) => Some(at),
            None if self.totals.len() < TOTALS_CAP => {
                self.totals.push(Total { path: path.clone(), read: 0, written: 0, operations: 0, last_ms: e.ms });
                self.index.insert(key, self.totals.len() - 1);
                Some(self.totals.len() - 1)
            }
            None => {
                if self.unlisted.len() < UNLISTED_CAP {
                    self.unlisted.insert(key);
                } else if !self.unlisted.contains(&key) {
                    self.unlisted_more = true;
                }
                None
            }
        };
        if let Some(at) = at {
            let t = &mut self.totals[at];
            match e.op {
                Op::Read => t.read += e.bytes,
                Op::Write => t.written += e.bytes,
                _ => {}
            }
            t.operations += 1;
            t.last_ms = t.last_ms.max(e.ms);
        }
        if self.recent.len() == RECENT_CAP {
            self.recent.pop_front();
        }
        self.recent.push_back(e);
    }

    /// The session's count of lost events so far.
    pub fn set_lost(&mut self, total: u64) {
        self.lost = total;
    }

    /// The count of events dropped on a full feed so far.
    pub fn set_dropped(&mut self, total: u64) {
        self.dropped = total;
    }

    /// Events lost since the trace started or the last Clear: those the
    /// session lost and those dropped on a full feed.
    pub fn lost(&self) -> u64 {
        self.lost.saturating_sub(self.lost_before) + self.dropped.saturating_sub(self.dropped_before)
    }

    /// Files seen past [`TOTALS_CAP`], not listed (told apart up to
    /// [`UNLISTED_CAP`]; there may be more when that is reached).
    pub fn unlisted(&self) -> u64 {
        self.unlisted.len() as u64
    }

    /// The footer's counts, in order; the files not listed only when
    /// there are some.
    pub fn footer(&self) -> Vec<String> {
        let mut out = vec![tn(LOST, self.lost(), &[]), tn(UNNAMED, self.unnamed(), &[])];
        if self.unlisted() > 0 {
            let key = if self.unlisted_more { UNLISTED_AT_LEAST } else { UNLISTED };
            out.push(tn(key, self.unlisted(), &[]));
        }
        out
    }

    /// Operations on files the trace never saw named.
    pub fn unnamed(&self) -> u64 {
        self.unnamed
    }

    /// Clear: empties both lists and the footer's counts.
    pub fn clear(&mut self) {
        *self = Activity { lost: self.lost, lost_before: self.lost, dropped: self.dropped, dropped_before: self.dropped, changes: self.changes + 1, ..Default::default() };
    }

    /// Whether nothing was seen since the start or the last Clear.
    pub fn is_empty(&self) -> bool {
        self.recent.is_empty() && self.unnamed == 0
    }

    /// Recent activity, oldest first: the operations whose path or
    /// operation contains `filter` (any case).
    pub fn recent(&self, filter: &str) -> Vec<&FileEvent> {
        self.recent_matching(filter).into_iter().map(|i| &self.recent[i]).collect()
    }

    /// Totals per file, first seen first: the files whose path contains
    /// `filter` (any case).
    #[cfg(test)]
    pub fn totals(&self, filter: &str) -> Vec<&Total> {
        self.totals_matching(filter).into_iter().map(|i| &self.totals[i]).collect()
    }

    /// Where the operations [`Activity::recent`] keeps are, in order.
    fn recent_matching(&self, filter: &str) -> Vec<usize> {
        let q = filter.trim().to_lowercase();
        (0..self.recent.len()).filter(|&i| q.is_empty() || { let e = &self.recent[i]; e.op.label().to_lowercase().contains(&q) || e.path.as_deref().is_some_and(|p| p.to_lowercase().contains(&q)) }).collect()
    }

    /// Where the files [`Activity::totals`] keeps are, in order.
    fn totals_matching(&self, filter: &str) -> Vec<usize> {
        let q = filter.trim().to_lowercase();
        (0..self.totals.len()).filter(|&i| q.is_empty() || self.totals[i].path.to_lowercase().contains(&q)).collect()
    }

    /// The `i`th operation of Recent activity, oldest first.
    fn recent_at(&self, i: usize) -> &FileEvent {
        &self.recent[i]
    }

    /// The `i`th row of Totals per file, first seen first.
    fn total_at(&self, i: usize) -> &Total {
        &self.totals[i]
    }

    /// Whether Recent activity has any operation (filter aside).
    fn has_recent(&self) -> bool {
        !self.recent.is_empty()
    }

    /// Bumped on every change to the lists, Clear included.
    fn changes(&self) -> u64 {
        self.changes
    }

    /// Copy: Recent activity as shown, under its titles, tab-separated.
    pub fn copy_text(&self, filter: &str) -> String {
        let mut lines = vec![RECENT_TITLES.map(tr).join("\t")];
        lines.extend(self.recent(filter).iter().map(|e| format!("{}\t{}\t{}\t{}", time_text(e.ms), e.op.label(), bytes_text(e), e.path.as_deref().unwrap_or_default())));
        lines.join("\r\n")
    }
}

/// The rows the filter keeps, kept between frames and built again only
/// when the filter or the lists changed.
#[derive(Default)]
struct View {
    /// The filter and [`Activity::changes`] the rows were built for.
    built_for: Option<(String, u64)>,
    /// Where the rows of Recent activity and Totals per file are.
    recent: Vec<usize>,
    totals: Vec<usize>,
    /// How many times the rows were built.
    builds: u64,
}

impl View {
    /// Builds the rows again if `filter` or `a` changed since the last time.
    fn refresh(&mut self, a: &Activity, filter: &str) {
        if self.built_for.as_ref().is_some_and(|(f, c)| f == filter && *c == a.changes()) {
            return;
        }
        self.recent = a.recent_matching(filter);
        self.totals = a.totals_matching(filter);
        self.built_for = Some((filter.to_string(), a.changes()));
        self.builds += 1;
    }
}

/// The Bytes cell: the size of a read or write, blank for the rest.
fn bytes_text(e: &FileEvent) -> String {
    if e.op.moves_bytes() {
        Format::active().bytes(e.bytes)
    } else {
        String::new()
    }
}

/// "22:04:11.208": a local time in milliseconds, as Recent activity shows it.
pub fn time_text(ms: i64) -> String {
    format!("{}.{:03}", clock_text(ms), ms.rem_euclid(1000))
}

/// "22:04:11": Last seen and Tracing since.
pub fn clock_text(ms: i64) -> String {
    let d = ms.div_euclid(1000).rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", d / 3600, d % 3600 / 60, d % 60)
}

/// Now, in local milliseconds since 1970.
#[cfg(windows)]
pub fn now_local_ms() -> i64 {
    let utc = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    utc + local_offset_ms()
}

/// How far local time is ahead of UTC, in milliseconds.
#[cfg(windows)]
fn local_offset_ms() -> i64 {
    let utc_secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    (crate::platform::local_secs() - utc_secs) * 1000
}

/// Where the trace stands.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    NeedsAdmin,
    Starting,
    Tracing { since_ms: i64 },
    Stopped,
    Failed(u32),
}

/// The status line's words.
pub fn status_text(s: &Status) -> String {
    match s {
        Status::NeedsAdmin => tr(NEEDS_ADMIN).to_string(),
        Status::Starting => tr(STARTING).to_string(),
        Status::Tracing { since_ms } => tf(TRACING_SINCE, &[("time", &clock_text(*since_ms))]),
        Status::Stopped => tr(STOPPED).to_string(),
        Status::Failed(code) => tf(FAILED, &[("code", code)]),
    }
}

/// What the trace's worker sends the window.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))] // only the Windows backend builds these; every platform matches on them
pub enum TraceMsg {
    Started { since_ms: i64 },
    Event(FileEvent),
    /// The session's count of lost events so far.
    Lost(u64),
    /// The session ended without the window asking.
    Stopped,
    Failed(u32),
}

/// Ends a trace session exactly once, whoever asks first: the window (its
/// [`Trace`] dropped), the worker (done, failed or unwinding) or a stop
/// that comes before the session is even started.
pub struct Stopper {
    /// (a stop was asked, the session's handle while it runs)
    state: Mutex<(bool, Option<u64>)>,
    /// Stops the session of a handle.
    end: fn(u64),
}

impl Stopper {
    pub fn new(end: fn(u64)) -> Self {
        Stopper { state: Mutex::new((false, None)), end }
    }

    /// Stops the session if one runs; any session registered later is
    /// stopped at once.
    pub fn stop(&self) {
        let mut s = lock_state(&self.state);
        s.0 = true;
        if let Some(handle) = s.1.take() {
            (self.end)(handle);
        }
    }

    /// Hands over a session just started; false (and the session stopped)
    /// when a stop came first.
    #[cfg(any(windows, test))]
    pub fn register(&self, handle: u64) -> bool {
        let mut s = lock_state(&self.state);
        if s.0 {
            (self.end)(handle);
            return false;
        }
        s.1 = Some(handle);
        true
    }

    /// Whether a stop was asked.
    #[cfg(any(windows, test))]
    pub fn requested(&self) -> bool {
        lock_state(&self.state).0
    }

    /// Runs `f` on the running session's handle (under the lock, so the
    /// session cannot be stopped meanwhile).
    #[allow(dead_code)] // the Windows trace uses it
    fn with_session<T>(&self, f: impl FnOnce(u64) -> Option<T>) -> Option<T> {
        let s = lock_state(&self.state);
        s.1.and_then(f)
    }
}

/// A running trace; dropping it stops the session.
pub struct Trace {
    stopper: Arc<Stopper>,
}

impl Drop for Trace {
    fn drop(&mut self) {
        self.stopper.stop();
    }
}

impl Trace {
    /// Starts tracing `pid` on a worker thread; what it sees comes on the
    /// receiver, the count of events dropped on a full feed in the last.
    pub fn start(pid: u32) -> (Trace, Receiver<TraceMsg>, Arc<AtomicU64>) {
        let (feed, rx, dropped) = Feed::new(FEED_CAP);
        let stopper = Arc::new(Stopper::new(imp::stop_session));
        let (worker_stopper, worker_feed) = (stopper.clone(), feed.clone());
        let spawned = std::thread::Builder::new().name("file-activity".into()).spawn(move || imp::run(pid, worker_stopper, worker_feed));
        if spawned.is_err() {
            // ERROR_NOT_ENOUGH_MEMORY: no thread, no session.
            let _ = feed.send(TraceMsg::Failed(8));
        }
        (Trace { stopper }, rx, dropped)
    }
}

/// One File activity window.
pub struct FileActivity {
    pub pid: u32,
    /// "NordVPN.exe (26920)".
    name: String,
    status: Status,
    activity: Activity,
    filter: String,
    /// The rows the filter keeps, built again only when needed.
    view: View,
    /// The session; dropped (and so stopped) with the window.
    trace: Option<Trace>,
    /// What the trace's worker sends.
    feed: Option<Receiver<TraceMsg>>,
    /// The events the worker dropped on a full feed.
    dropped: Arc<AtomicU64>,
}

/// Recent activity's column titles (catalog keys); Copy writes them too.
const RECENT_TITLES: [&str; 4] = ["processes.fileActivity.columns.time", "processes.fileActivity.columns.operation", "processes.fileActivity.columns.bytes", "processes.fileActivity.columns.path"];
/// Totals per file's column titles (catalog keys).
const TOTALS_TITLES: [&str; 5] = ["processes.fileActivity.columns.path", "processes.fileActivity.columns.read", "processes.fileActivity.columns.written", "processes.fileActivity.columns.operations", "processes.fileActivity.columns.lastSeen"];

mod ui;

#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(windows)]
use windows as imp;
#[cfg(target_os = "linux")]
use linux as imp;
#[cfg(target_os = "macos")]
use macos as imp;

/// The system facilities the file activity tracing implements, declared by each system's
/// code.
pub use imp::FACILITIES;
/// The reasons it names for a missing system facility: none, on any system.
pub const REASONS: &[(crate::availability::SystemFacility, &str)] = &[];

#[cfg(test)]
mod tests;
