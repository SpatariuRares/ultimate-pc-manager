//! The Flight Recorder add-on. Record starts a recorder thread that turns
//! every app sample (page open or not) into a trace sample, up to the safe
//! capture limit; Stop opens the Save dialog and writes the trace as JSON.
//! The page shows the live last minute meanwhile. Nothing runs before
//! Record; turned off, it ends the recording and drops what it kept.

/// The recorder's thread and its safe capture limit.
pub mod recorder;
/// Replay: opening and checking a trace, and its position.
pub mod replay;
/// The trace model: header, samples, JSON and the default file name.
pub mod trace;
/// "Export as CSV": a trace as a table.
pub mod export;
/// What the page shows, apart from how it is drawn.
pub mod layout;
/// The page's drawing (functional draft).
mod page;
/// Its [`Addon`] implementation and the host traits it answers.
mod addon;
/// The Thermals panel: temperatures from the shared sensor service.
pub mod thermals;
/// Its settings: the trace folder, the last Replay folder, the Summary tile.
pub mod prefs;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use egui::{RichText, Ui};

use crate::i18n::{t as tr, tf};
use crate::addons::overview::Intensity;
use crate::addons::{read_settings, write_settings, Addon, Asked, Capability, Consumption, Declared, ProcessSampleReader, Recording, Requirements, SensorRecorder, UnsavedWork};
use crate::platform::{Action, AddonContext, PageContext};
use crate::sampler::Snapshot;
use crate::sensors::npu;
use crate::sensors::Interest;

use layout::LiveHistory;
use prefs::Prefs;
use recorder::{Reading, Recorder, SAFE_CAPTURE_LIMIT};
use replay::{Replay, CLOSE_REPLAY_FIRST, PICKER_FAILED, PICKER_TITLE};
use trace::{format_elapsed, samples_label, Header, Panel, PanelHeader, Trace, trace_file};

// The texts below are catalog keys: translate them (`tr`) where they are
// shown or handed out.

/// Record pressed while a recording runs
pub const ALREADY_RECORDING: &str = "flightRecorder.record.alreadyRecording";

/// Why Record is off while the update speed is Paused.
pub const PAUSED: &str = "flightRecorder.record.paused";

/// Why Record is off while a stopped trace waits unsaved (or its save
/// failed): the approved prototype turns it off then without a reason.
pub const SAVE_OR_DISCARD_FIRST: &str = "flightRecorder.record.saveOrDiscardFirst";

/// Why Replay… is off during a recording (the prototype turns it off).
pub const STOP_RECORDING_FIRST: &str = "flightRecorder.record.stopRecordingFirst";

/// Asked when a save fails, with Discard / Cancel
pub const SAVE_FAILED: &str = "flightRecorder.save.failed";

/// The failed-save question's buttons.
pub const DISCARD: &str = "flightRecorder.save.discard";
pub const CANCEL: &str = "flightRecorder.save.cancel";

/// A recording that holds nothing
pub const NO_SAMPLES: &str = "flightRecorder.save.noSamples";

/// The chosen path is taken: it is never overwritten
pub const ALREADY_EXISTS: &str = "flightRecorder.save.alreadyExists";

/// The trace is over [`MAX_TRACE_BYTES`]
pub const TOO_LARGE: &str = "flightRecorder.save.tooLarge";

/// The chosen folder is missing and could not be made
pub const FOLDER_NOT_CREATED: &str = "flightRecorder.save.folderNotCreated";

/// The temporary file could not be written (worded like the folder
/// message).
pub const NOT_WRITTEN: &str = "flightRecorder.save.notWritten";

/// The written file could not take the chosen name (worded as above).
pub const NOT_PUBLISHED: &str = "flightRecorder.save.notPublished";

/// The largest trace saved: four times the ~64 MB a trace reaches at the
/// safe capture limit (#35), so only a runaway one is refused.
pub const MAX_TRACE_BYTES: usize = 256 * 1024 * 1024;

/// The line for a stopped trace whose Save dialog was cancelled.
pub const UNSAVED: &str = "flightRecorder.save.unsaved";

/// Why "Export as CSV" is off.
pub const NOTHING_TO_EXPORT: &str = "flightRecorder.export.nothing";

/// Its requirement in Settings › Add-ons: the traces it saves.
/// A catalog key: translate it where it is shown.
pub const DISK_NOTE: &str = "flightRecorder.note";

/// Asked before turning it off or closing the app during a recording
/// (Save / Discard / Cancel).
pub const OFF_RECORDING: &str = "flightRecorder.off.recording";

/// Asked before turning it off or closing the app with a stopped trace
/// not saved yet.
pub const OFF_UNSAVED: &str = "flightRecorder.off.unsaved";

/// What its Record can do for another add-on's page (see
/// [`SensorRecorder::sensor_recording`]): Running while it records; Locked while a
/// replay is open (`replaying`) or Record is `blocked`; Ready otherwise.
pub fn recording_state(recording: bool, replaying: bool, blocked: Option<&'static str>) -> Recording {
    if recording {
        Recording::Running
    } else if replaying {
        Recording::Locked(tr(CLOSE_REPLAY_FIRST))
    } else {
        blocked.map_or(Recording::Ready, Recording::Locked)
    }
}

/// The add-on: the recording, a trace left unsaved, a replay, and the
/// live last minute.
#[derive(Default)]
pub struct FlightRecorder {
    /// The running recording and its thread; None before Record.
    recorder: Option<Recorder>,
    /// A stopped trace whose Save dialog was cancelled, or whose save failed.
    unsaved: Option<Trace>,
    /// The trace being replayed and the replay position; None when live.
    replay: Option<Replay>,
    position_ms: u64,
    /// Why the last trace chosen for Replay was refused.
    replay_error: Option<String>,
    /// Record pressed during the replay: the note on the REPLAY card (a
    /// catalog key).
    replay_note: Option<&'static str>,
    /// Why the last save failed, while its Discard / Cancel question shows.
    failure: Option<String>,
    /// The trace just recorded and saved, kept for "Export as CSV".
    recorded: Option<Trace>,
    /// For the Save dialog; set while the add-on is on.
    context: Option<AddonContext>,
    /// Its settings, kept while it is off.
    prefs: Prefs,
    /// Held by every recorder thread while it runs: its count of clones
    /// beyond this one is the threads alive.
    alive: Arc<()>,
    /// The live last minute the charts show.
    history: LiveHistory,
    /// The latest sensor frame (Neural Engine, Thermals, the CPU and GPU
    /// temperatures and the GPU clock) the host's lease gave the page at its
    /// last draw while it shows live data (see
    /// [`FlightRecorder::live_shown`]). The host owns the interest behind it
    /// and ends it when the page is not drawn; the add-on keeps only the frame.
    page_frame: Option<Arc<crate::sensors::Frame>>,
    /// The one recording interest (NPU and temperatures), held until Stop.
    recording_sensors: Option<Interest>,
    /// The temperatures of the sensors read at Record, kept up to date.
    feed: thermals::Feed,
    /// Its page was drawn and not hidden since.
    page_open: bool,
    /// Refresh was pressed: the GPU engines are taken again before the
    /// page is next drawn.
    reload_engines: bool,
}

/// The GPU's engines in `s` (None without GPU engine counters).
fn engines_now(s: &Snapshot) -> Option<layout::Engines> {
    if s.perf.gpus.is_empty() {
        return None;
    }
    layout::engines_of(&s.perf.gpus, s.machine.as_deref().map_or(&[], |m| &m.gpus[..]))
}

/// What a sample keeps beside its panels: the disks' throughput of `s`,
/// its memory pressure level, and the thermal state and the pressure stall
/// figures (Linux) `frame` reads (each absent where it was not read).
fn figures_of(s: &Snapshot, frame: Option<&crate::sensors::Frame>) -> trace::Figures {
    let thermal_state = frame.and_then(|f| f.reading("system.thermal_state")).filter(|r| r.value.is_some()).map(|r| r.text());
    let counted = frame.and_then(|f| f.counter(crate::perfdata::counter::PRESSURE)).filter(|c| c.answered());
    let pressure = |what: &str| counted.and_then(|c| c.instance(what)).map(|i| i.value as f32);
    trace::Figures {
        disk_read_bps: Some(s.disk_read_bps),
        disk_write_bps: Some(s.disk_write_bps),
        memory_pressure: s.perf.memory_pressure_level.map(|l| l.label().to_owned()),
        thermal_state,
        pressure_cpu_some: pressure("cpu"),
        pressure_memory_some: pressure("memory"),
        pressure_memory_full: pressure("memory_full"),
        pressure_io_some: pressure("io"),
        pressure_io_full: pressure("io_full"),
    }
}

impl FlightRecorder {
    /// Whether a recording (and its thread) is running.
    pub fn is_recording(&self) -> bool {
        self.recorder.is_some()
    }

    /// Record: starts the recorder thread at the update speed
    /// `interval_ms`, describing the machine from `sample`. Refused while
    /// paused (0) or while a recording runs.
    pub fn record(&mut self, interval_ms: u64, sample: &Snapshot) -> Result<(), &'static str> {
        // The one recording interest in the shared sensor service (NPU and
        // temperatures), held until Stop. The temperature sensors and NPUs
        // it reports now (none while it still waits for them) enter the header.
        let interest = self.context.as_ref().map(|c| c.sensors().interest());
        let read = interest.as_ref().and_then(|i| {
            i.set_interval_ms(interval_ms);
            i.latest()
        });
        let sensors = read.as_ref().map(|f| thermals::sensors(f)).unwrap_or_default();
        if let (Some(frame), None) = (&read, self.history.npus()) {
            self.history.push_npus(npu::in_frame(frame));
        }
        self.record_sensors(interval_ms, sample, &sensors)?;
        self.recording_sensors = interest;
        Ok(())
    }

    /// Record with the temperature `sensors` read at Record: their names
    /// and keys enter the header, their values every sample.
    pub fn record_sensors(&mut self, interval_ms: u64, sample: &Snapshot, sensors: &[thermals::Sensor]) -> Result<(), &'static str> {
        if self.is_replaying() {
            return Err(tr(CLOSE_REPLAY_FIRST));
        }
        if self.recorder.is_some() {
            return Err(tr(ALREADY_RECORDING));
        }
        if let Some(why) = self.record_blocked(interval_ms) {
            return Err(why);
        }
        // The trace's data, not shown text: stays English.
        let machine = sysinfo::System::host_name().unwrap_or_else(|| "Unknown machine".into());
        let mut header = Header::new(&machine, crate::platform::local_secs(), interval_ms, sample.mem_total, sample.cpu_per_core.len()).split_cores(self.history.topology());
        if let Some(engines) = engines_now(sample) {
            let names = |cells: &[(String, f32)]| cells.iter().map(|c| c.0.clone()).collect::<Vec<_>>();
            header.panels.push(PanelHeader { panel: Panel::GpuCores, cells: names(&engines.cells) });
            let video = engines.video();
            if !video.is_empty() {
                header.panels.push(PanelHeader { panel: Panel::MediaEngine, cells: names(&video) });
            }
            header.gpu = engines.adapter;
        }
        // The NPUs as last read; not read yet, the trace has no Neural Engine.
        if let Some(npus) = self.history.npus() {
            header.panels.push(PanelHeader { panel: Panel::NeuralEngine, cells: npus.iter().map(|n| n.name.clone()).collect() });
        }
        if !sensors.is_empty() {
            header.panels.push(PanelHeader { panel: Panel::Thermals, cells: sensors.iter().map(|s| s.name.clone()).collect() });
            header.sensor_keys = sensors.iter().map(|s| s.key.clone()).collect();
        }
        self.feed = thermals::Feed::new(sensors);
        self.recorder = Some(Recorder::start_counted(header, SAFE_CAPTURE_LIMIT, self.alive.clone()));
        Ok(())
    }

    /// Why Record is off at the update speed `interval_ms` (None when it
    /// is on): updates paused, or a stopped trace not saved or discarded.
    pub fn record_blocked(&self, interval_ms: u64) -> Option<&'static str> {
        if interval_ms == 0 {
            Some(tr(PAUSED))
        } else if self.has_unsaved() || self.failure.is_some() {
            Some(tr(SAVE_OR_DISCARD_FIRST))
        } else {
            None
        }
    }

    /// Why Replay… is off (None when it is on): a recording runs.
    pub fn replay_blocked(&self) -> Option<&'static str> {
        self.is_recording().then(|| tr(STOP_RECORDING_FIRST))
    }

    /// Stop: ends the thread and hands back the trace (None when nothing
    /// was being recorded).
    pub fn finish(&mut self) -> Option<Trace> {
        self.recording_sensors = None;
        self.recorder.take().map(Recorder::stop)
    }

    /// Whether the page shows live data: drawn, and no trace replayed. The
    /// one rule for what the page itself takes: the GPU engines (also
    /// taken while recording) and the page interest in the sensors.
    pub fn live_shown(&self) -> bool {
        self.page_open && !self.is_replaying()
    }

    /// Before the page is drawn: opens it (the first time) and, after
    /// Refresh, takes the GPU engines of `sample` again.
    pub fn prepare_page(&mut self, sample: &Snapshot) {
        if !self.page_open {
            self.page_shown(sample);
        }
        if std::mem::take(&mut self.reload_engines) && self.live_shown() {
            self.history.push_engines(engines_now(sample));
        }
    }

    /// The sensors' latest frame: the live page's, else the recording's;
    /// None while neither is held or before it answered.
    fn latest_frame(&self) -> Option<Arc<crate::sensors::Frame>> {
        let page = self.live_shown().then(|| self.page_frame.clone()).flatten();
        page.or_else(|| self.recording_sensors.as_ref()?.latest())
    }

    /// Stop (on the page or the Summary tile): ends the recording and
    /// opens the Save dialog on it.
    pub fn stop_recording(&mut self, actions: &mut Vec<Action>) {
        if let Some(trace) = self.finish() {
            self.offer_save(trace, actions);
        }
    }

    /// The page opens: from now on (while it shows live data) the GPU
    /// engines are taken, starting with the last sample's, and the sensors
    /// are read for it.
    pub fn page_shown(&mut self, sample: &Snapshot) {
        self.page_open = true;
        if self.live_shown() {
            self.history.push_engines(engines_now(sample));
        }
    }

    /// Whether its Summary tile shows: only while recording, unless
    /// turned off in Settings.
    pub fn tile_shown(&self) -> bool {
        self.is_recording() && self.prefs.summary_tile
    }

    /// Whether a trace is being replayed (the page is not live).
    pub fn is_replaying(&self) -> bool {
        self.replay.is_some()
    }

    /// Replay with what the picker gave: a failed picker or a refused
    /// trace returns its message and replays nothing; a cancelled one
    /// changes nothing; a good trace replays from 00:00.
    pub fn replay_picked(&mut self, picked: crate::platform::Picked) -> Option<String> {
        if let Some(why) = self.replay_blocked() {
            return Some(why.into());
        }
        let path = match picked {
            Err(why) => return Some(format!("{} {}", tr(PICKER_FAILED), crate::platform::not_shown(&why))),
            Ok(None) => return None,
            Ok(Some(path)) => path,
        };
        match replay::open_trace_file(Path::new(&path)) {
            Ok(trace) => {
                self.prefs.remember_replay(Path::new(&path));
                self.replay = Some(Replay::new(trace));
                self.position_ms = 0;
                self.replay_error = None;
                self.replay_note = None;
                // Nothing on the page is live now: the host's lease ends.
                None
            }
            Err(e) => {
                self.replay_error = Some(e.clone());
                Some(e)
            }
        }
    }

    /// Close Replay: back to live.
    pub fn close_replay(&mut self) {
        self.replay = None;
        self.position_ms = 0;
        self.replay_note = None;
    }

    /// Replay…: the picker, filtered on trace files.
    fn open_replay(&mut self, actions: &mut Vec<Action>) {
        let picked = match &self.context {
            Some(c) => c.pick_open(tr(PICKER_TITLE), &[trace_file()], &self.prefs.replay_folder().to_string_lossy()),
            None => Ok(None),
        };
        if let Some(message) = self.replay_picked(picked) {
            actions.push(Action::Say(message));
        }
    }

    /// Opens the Save dialog in the trace folder on a dated name and
    /// writes `trace` there; cancelled or failed, the trace stays unsaved.
    fn offer_save(&mut self, trace: Trace, actions: &mut Vec<Action>) {
        let default = self.save_path(&trace);
        let chosen = self.context.as_ref().and_then(|c| crate::platform::chosen(c.pick_save_as(&trace_file(), &default.to_string_lossy()), actions));
        self.save_chosen(trace, chosen, actions);
    }

    /// Saves `trace` where the Save dialog chose; cancelled (None), the
    /// trace stays unsaved.
    fn save_chosen(&mut self, trace: Trace, chosen: Option<String>, actions: &mut Vec<Action>) {
        let Some(path) = chosen else {
            self.unsaved = Some(trace);
            return;
        };
        self.save_to(Path::new(&path), trace, actions);
    }

    /// Where the Save dialog opens for `trace`: the trace folder, on a
    /// name dated at the recording's start.
    fn save_path(&self, trace: &Trace) -> PathBuf {
        self.prefs.trace_folder().join(trace.header.file_name())
    }

    /// Writes `trace` to `path`. Saved, it is kept for "Export as CSV";
    /// failed, it stays unsaved and the failed-save question (Discard /
    /// Cancel) shows with the reason.
    fn save_to(&mut self, path: &Path, trace: Trace, actions: &mut Vec<Action>) {
        match save_trace(path, &trace) {
            Ok(()) => {
                actions.push(Action::Say(tf("flightRecorder.save.saved", &[("path", &path.display())])));
                self.recorded = Some(trace);
            }
            Err(e) => {
                self.unsaved = Some(trace);
                self.failure = Some(e);
            }
        }
    }

    /// Whether a trace waits to be saved or discarded.
    pub fn has_unsaved(&self) -> bool {
        self.unsaved.is_some()
    }

    /// Why the last save failed, while its question is open.
    pub fn save_failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// Discard on the failed-save question: the trace is dropped.
    pub fn discard_failed(&mut self) {
        self.failure = None;
        self.discard();
    }

    /// Cancel on the failed-save question: the trace stays unsaved, to
    /// save or discard later.
    pub fn cancel_failed(&mut self) {
        self.failure = None;
    }

    /// The trace "Export as CSV" exports: the one open in Replay, else
    /// the one just recorded, saved or not (None before a recording has
    /// stopped, or once discarded).
    pub fn exportable(&self) -> Option<&Trace> {
        self.replay.as_ref().map(Replay::trace).or(self.unsaved.as_ref()).or(self.recorded.as_ref())
    }

    /// Drops the trace just recorded (Discard on an unsaved trace).
    pub fn discard(&mut self) {
        self.unsaved = None;
        self.recorded = None;
    }

    /// "Export as CSV": opens the Save dialog in the trace folder on a
    /// dated `.csv` name and writes the exportable trace there.
    fn export_csv(&self, actions: &mut Vec<Action>) {
        let Some(trace) = self.exportable() else { return };
        let default = self.prefs.trace_folder().join(export::file_name(trace));
        let chosen = self.context.as_ref().and_then(|c| crate::platform::chosen(c.pick_save_as(&crate::platform::CSV_FILE, &default.to_string_lossy()), actions));
        self.export_chosen(chosen, actions);
    }

    /// Writes the exportable trace as CSV where the Save dialog chose;
    /// cancelled (None), nothing is written.
    fn export_chosen(&self, chosen: Option<String>, actions: &mut Vec<Action>) {
        let Some(trace) = self.exportable() else { return };
        let Some(path) = chosen else { return };
        match std::fs::write(&path, format!("\u{feff}{}", export::csv(trace))) {
            Ok(()) => actions.push(Action::Say(tf("flightRecorder.save.saved", &[("path", &path)]))),
            Err(e) => actions.push(Action::Say(tf("flightRecorder.save.couldNotSave", &[("error", &e)]))),
        }
    }
}

/// The Summary tile's line: the time recorded and the samples.
pub fn tile_line(elapsed_ms: u64, samples: usize) -> String {
    format!("{}  \u{2022}  {}", format_elapsed(elapsed_ms), samples_label(samples))
}

/// Writes `trace` as JSON to `path` (see [`save_trace_within`]), up to
/// [`MAX_TRACE_BYTES`].
pub fn save_trace(path: &Path, trace: &Trace) -> Result<(), String> {
    save_trace_within(path, trace, MAX_TRACE_BYTES)
}

/// Writes `trace` as JSON to `path`, atomically: a temporary file next to
/// it, then renamed, so a failure never leaves half a trace. Refused, with
/// a message, when the trace is empty, the path is taken, the
/// JSON is over `max_bytes` or the folder cannot be made.
pub fn save_trace_within(path: &Path, trace: &Trace, max_bytes: usize) -> Result<(), String> {
    if trace.samples.is_empty() {
        return Err(tr(NO_SAMPLES).into());
    }
    if path.exists() {
        return Err(tr(ALREADY_EXISTS).into());
    }
    let json = trace.to_json();
    if json.is_empty() || json.len() > max_bytes {
        return Err(tr(TOO_LARGE).into());
    }
    if let Some(folder) = path.parent().filter(|f| !f.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder).map_err(|_| tr(FOLDER_NOT_CREATED).to_string())?;
    }
    let temp = temp_path(path);
    if write_synced(&temp, json.as_bytes()).is_err() {
        if temp.is_file() {
            let _ = std::fs::remove_file(&temp);
        }
        return Err(tr(NOT_WRITTEN).into());
    }
    // Checked again: the path may have been taken while writing.
    if path.exists() {
        let _ = std::fs::remove_file(&temp);
        return Err(tr(ALREADY_EXISTS).into());
    }
    std::fs::rename(&temp, path).map_err(|_| {
        let _ = std::fs::remove_file(&temp);
        tr(NOT_PUBLISHED).to_string()
    })
}

/// The temporary file a trace is written to before it takes `path`'s
/// name: in the same folder, so the rename stays on one volume.
fn temp_path(path: &Path) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(format!(".{name}.{}.partial", std::process::id()))
}

/// Writes `bytes` to a new file at `path` and flushes it to the disk.
fn write_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests;
