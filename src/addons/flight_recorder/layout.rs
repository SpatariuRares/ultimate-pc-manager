//! What the Flight Recorder page shows, apart from how it is drawn: the
//! band's heading and hardware line, the mode, the panels in their order
//! and each panel's value, series and cells, live or at a replay position.

use std::collections::VecDeque;

use super::replay::Replay;
use super::thermals::{self, Extras, Sensor};
use super::trace::{core_names, samples_label, Header, Panel};
use crate::cpu_topology::{self, CoreTopology};
use crate::perfdata::{GpuInfo, GpuLive};
use crate::sampler::Snapshot;
use crate::sensors::npu::{NpuSample, NO_NPU};
use crate::sensors::Frame;
use crate::i18n::{t as tr, tf, tn};
use crate::widgets::{fmt_bytes, push};

/// The band's heading while live (a catalog key, as every text constant
/// below: translate it where it is shown).
pub const THIS_MACHINE: &str = "flightRecorder.page.thisMachine";

/// The page's texts that name the system or its tools, as catalog keys
/// (`<group>.<name>.<system>`): translate them where they are shown.
pub struct SystemWords {
    /// What Record does, under the band (PRD story 4).
    pub explanation: &'static str,
    /// The Neural Engine panel's note with an NPU.
    pub npu_note: &'static str,
    /// The Neural Engine panel's note without one.
    pub no_npu_note: &'static str,
    /// Under "Saving" while no trace waits.
    pub save_hint: &'static str,
    /// Who reports the GPU engines, in the GPU cores panel's note.
    pub gpu_engines_by: &'static str,
}

// Each system states its own words; a system without them does not compile.
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as imp;
#[cfg(target_os = "macos")]
use macos as imp;
#[cfg(windows)]
use windows as imp;

/// The panels' views, live and replayed.
mod panels;
pub use panels::{live_counts, live_panels, npu_series, replay_panels, replay_pressure};

/// The page's texts on the system the app runs on.
pub const SYSTEM_WORDS: SystemWords = imp::WORDS;

/// What Record does, under the band (PRD story 4).
pub const EXPLANATION: &str = SYSTEM_WORDS.explanation;

/// The band's hardware line.
pub fn hardware_line(performance: usize, efficiency: usize, gpu_engines: usize) -> String {
    tf("flightRecorder.page.hardware", &[("performance", &performance), ("efficiency", &efficiency), ("gpu", &gpu_engines)])
}

/// The "Recordings" panel's Limit row: the safe capture limit and how
/// long it lasts at one sample a second.
pub fn limit_line(limit: usize) -> String {
    let hours = limit as f64 / 3600.0;
    // One hour exactly is singular; any other figure (0.5, 4) plural.
    let n = u64::from(hours == 1.0);
    tn("flightRecorder.page.limitLine", n, &[("samples", &samples_label(limit)), ("hours", &hours)])
}

/// The band's heading: "This machine" live, the trace's machine in a
/// replay ("Unknown machine" when it names none).
pub fn machine_heading(replay: Option<&Replay>) -> &str {
    replay.map_or(tr(THIS_MACHINE), Replay::machine)
}

/// The hardware line's counts in a trace: its performance and efficiency
/// cores and its GPU engines, from the header (not this PC).
pub fn header_counts(header: &Header) -> (usize, usize, usize) {
    let count = |panel| header.panels.iter().find(|p| p.panel == panel).map_or(0, |p| p.cells.len());
    (count(Panel::PerformanceCores), count(Panel::EfficiencyCores), count(Panel::GpuCores))
}

/// What the page shows: live data, a recording, or a replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Live,
    Recording,
    Replay,
}

impl Mode {
    /// The mode from the page's state; a replay wins (Record is refused
    /// during one).
    pub fn of(recording: bool, replaying: bool) -> Mode {
        match (recording, replaying) {
            (_, true) => Mode::Replay,
            (true, false) => Mode::Recording,
            (false, false) => Mode::Live,
        }
    }

    /// The word on the mode card.
    pub fn word(self) -> &'static str {
        match self {
            Mode::Live => tr("flightRecorder.mode.live"),
            Mode::Recording => tr("flightRecorder.mode.recording"),
            Mode::Replay => tr("flightRecorder.mode.replay"),
        }
    }

    /// Whether the control bar shows the "LIVE" indicator: whenever the
    /// page shows live data, recording or not.
    pub fn is_live(self) -> bool {
        self != Mode::Replay
    }
}

/// A panel of the page's grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    PerformanceCores,
    EfficiencyCores,
    GpuCores,
    NeuralEngine,
    MediaEngine,
    Thermals,
    Memory,
}

/// Every slot in the grid's order, with its title (a catalog key) and the trace panel it
/// shows (None for Memory, kept apart in a trace).
const SLOTS: [(Slot, &str, Option<Panel>); 7] = [
    (Slot::PerformanceCores, "flightRecorder.panels.performanceCores", Some(Panel::PerformanceCores)),
    (Slot::EfficiencyCores, "flightRecorder.panels.efficiencyCores", Some(Panel::EfficiencyCores)),
    (Slot::GpuCores, "flightRecorder.panels.gpuCores", Some(Panel::GpuCores)),
    (Slot::NeuralEngine, "flightRecorder.panels.neuralEngine", Some(Panel::NeuralEngine)),
    (Slot::MediaEngine, "flightRecorder.panels.mediaEngine", Some(Panel::MediaEngine)),
    (Slot::Thermals, "flightRecorder.panels.thermals", Some(Panel::Thermals)),
    (Slot::Memory, "flightRecorder.panels.memory", None),
];

impl Slot {
    /// Its row of [`SLOTS`].
    fn row(self) -> &'static (Slot, &'static str, Option<Panel>) {
        SLOTS.iter().find(|r| r.0 == self).expect("every slot is in the table")
    }

    /// Its title, in the active language.
    pub fn title(self) -> &'static str {
        tr(self.row().1)
    }

    /// The trace panel it shows (None for Memory).
    pub fn panel(self) -> Option<Panel> {
        self.row().2
    }

    /// Whether its cells are engines, read as their busiest (as Task
    /// Manager) rather than their average.
    fn is_engines(self) -> bool {
        matches!(self, Slot::GpuCores | Slot::MediaEngine)
    }
}

/// The panels in the grid's order (two a row): Efficiency cores only when
/// there are some.
pub fn slots(efficiency_cores: usize) -> Vec<Slot> {
    SLOTS.iter().map(|r| r.0).filter(|&s| s != Slot::EfficiencyCores || efficiency_cores > 0).collect()
}

/// How a series is drawn in its panel's chart (#35): solid for the load,
/// dashed for the clock, the third for a temperature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Solid,
    Dashed,
    Third,
}

/// One series of a panel's chart: its values, oldest first, drawn
/// against `max`.
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub line: Line,
    pub values: Vec<f32>,
    pub max: f32,
}

/// A panel as the page draws it: the value at the top right, up to three
/// series and one cell per core, engine or sensor (0..=100). A panel with
/// no data yet has no series and no cells.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelView {
    pub slot: Slot,
    pub value: String,
    pub series: Vec<Series>,
    pub cells: Vec<f32>,
    /// Each cell's name (a core, engine or sensor), in the cells' order.
    pub names: Vec<String>,
    /// What the panel covers, beside its title (empty without data).
    pub sub: String,
    /// What its cells and lines mean, under them (empty without data).
    pub note: String,
}

/// The cores panels' note: the effective clock and the CPU temperature
/// named only when drawn (with the clock and no temperature, the approved
/// prototype's text).
pub fn cores_note(clock: bool, temperature: bool) -> String {
    let mut note = vec![tr("flightRecorder.panels.coresNote")];
    if clock {
        note.push(tr("flightRecorder.panels.coresClock"));
    }
    note.push(if temperature { tr("flightRecorder.panels.coresTemperature") } else { tr("flightRecorder.panels.coresNoTemperature") });
    note.join(" ")
}

/// The Memory panel's note (the approved prototype's text).
pub const MEMORY_NOTE: &str = "flightRecorder.panels.memoryNote";

/// A cores panel's line beside its title.
fn cores_sub(cores: usize) -> String {
    tn("flightRecorder.panels.logicalProcessors", cores as u64, &[])
}

/// The value of a panel with no data yet.
pub const NO_VALUE: &str = "\u{2013}";

/// The GPU cores panel's note (the approved prototype's "All 14 engines
/// Windows reports. Dashed: GPU clock. Dotted: GPU temperature.", naming
/// the running system's reporter): the clock and temperature named only
/// when drawn.
pub fn gpu_note(engines: usize, clock: bool, temperature: bool) -> String {
    let mut note = vec![tn("flightRecorder.panels.gpuNote", engines as u64, &[("by", &tr(SYSTEM_WORDS.gpu_engines_by))])];
    if clock {
        note.push(tr("flightRecorder.panels.gpuClock").to_owned());
    }
    if temperature {
        note.push(tr("flightRecorder.panels.gpuTemperature").to_owned());
    }
    note.join(" ")
}

/// The Media Engine panel's note (the approved prototype's text).
pub const MEDIA_NOTE: &str = "flightRecorder.panels.mediaNote";

/// The GPU the page shows and every engine Windows reports for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Engines {
    /// The adapter's name ("GPU" when DXGI does not list it).
    pub adapter: String,
    /// Each engine's name and utilisation (0..=100), in engine order.
    pub cells: Vec<(String, f32)>,
}

impl Engines {
    /// The video decode and encode engines (the Media Engine panel).
    pub fn video(&self) -> Vec<(String, f32)> {
        self.cells.iter().filter(|(n, _)| is_video_engine(n)).cloned().collect()
    }
}

/// Whether an engine decodes or encodes video ("Video decode", "Video
/// encode 1", "Video codec 0").
pub fn is_video_engine(name: &str) -> bool {
    let n = name.to_lowercase();
    n.starts_with("video") && (n.contains("decode") || n.contains("encode") || n.contains("codec"))
}

/// The GPU's engines: of the adapters with engine counters, the one with
/// the most dedicated memory (the discrete card), then the most engines.
pub fn engines_of(gpus: &[GpuLive], infos: &[GpuInfo]) -> Option<Engines> {
    let info = |g: &GpuLive| infos.iter().find(|i| i.luid == g.luid);
    let best = gpus.iter().filter(|g| !g.cells.is_empty()).max_by_key(|g| (info(g).map_or(0, |i| i.dedicated), g.cells.len()))?;
    let adapter = info(best).map_or_else(|| "GPU".to_owned(), |i| i.name.clone());
    Some(Engines { adapter, cells: best.cells.clone() })
}

/// The Media Engine panel's line beside its title: the video engines'
/// types, a repeated one counted ("Video decode, video encode ×2").
pub fn media_sub(video: &[String]) -> String {
    let mut kinds: Vec<(String, usize)> = Vec::new();
    for name in video {
        let base = name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end().to_lowercase();
        match kinds.iter_mut().find(|k| k.0 == base) {
            Some(k) => k.1 += 1,
            None => kinds.push((base, 1)),
        }
    }
    let text = kinds.iter().map(|(k, n)| if *n > 1 { format!("{k} \u{d7}{n}") } else { k.clone() }).collect::<Vec<_>>().join(", ");
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |f| f.to_uppercase().collect::<String>() + chars.as_str())
}

/// The Neural Engine panel's note with an NPU.
pub const NPU_NOTE: &str = SYSTEM_WORDS.npu_note;

/// The Neural Engine panel's note without one (the approved prototype's text).
pub const NO_NPU_NOTE: &str = SYSTEM_WORDS.no_npu_note;

/// Under "Saving" while no trace waits (the approved prototype's text).
pub const SAVE_HINT: &str = SYSTEM_WORDS.save_hint;

/// The Neural Engine panel's value without an NPU (the prototype's text).
pub const UNAVAILABLE: &str = "flightRecorder.panels.unavailable";

/// The live last minute the charts show, fed one app sample at a time.
#[derive(Clone, Debug, Default)]
pub struct LiveHistory {
    load: VecDeque<f32>,
    clock_ghz: VecDeque<f32>,
    /// The efficiency cores' load and clock (empty without hybrid cores).
    efficiency_load: VecDeque<f32>,
    efficiency_clock_ghz: VecDeque<f32>,
    memory: VecDeque<f32>,
    /// The GPU's engines at the last sample taken while the page was open
    /// or recording (None before).
    engines: Option<Engines>,
    gpu: VecDeque<f32>,
    media: VecDeque<f32>,
    /// Which cores are efficiency cores; None reads this PC's.
    topology: Option<CoreTopology>,
    /// The NPUs last read; None until the sensors first answered.
    npus: Option<Vec<NpuSample>>,
    npu_load: VecDeque<f32>,
    npu_clock_ghz: VecDeque<f32>,
    npu_temp_c: VecDeque<f32>,
    /// The sensor frame last taken (its number), its temperature sensors
    /// (None until the sensors first answered) and what else it gave.
    frame_seq: Option<u64>,
    sensors: Option<Vec<Sensor>>,
    extras: Extras,
    cpu_temp_c: VecDeque<f32>,
    gpu_clock_ghz: VecDeque<f32>,
    gpu_temp_c: VecDeque<f32>,
    /// The hottest temperature, sample by sample.
    hottest_c: VecDeque<f32>,
}

/// A last-minute history as a chart's values, oldest first.
fn list(v: &VecDeque<f32>) -> Vec<f32> {
    v.iter().copied().collect()
}

impl LiveHistory {
    /// A history that divides the cores by `topology` instead of this PC's.
    #[cfg(test)]
    pub fn with_topology(topology: CoreTopology) -> Self {
        LiveHistory { topology: Some(topology), ..Default::default() }
    }

    /// Which cores are efficiency cores (this PC's unless set).
    pub fn topology(&self) -> &CoreTopology {
        self.topology.as_ref().unwrap_or_else(|| cpu_topology::this_pc())
    }

    /// Adds one app sample (the oldest beyond a minute is dropped).
    pub fn push(&mut self, s: &Snapshot) {
        match split_cores(self.topology(), s) {
            None => {
                push(&mut self.load, s.cpu_total);
                push(&mut self.clock_ghz, s.average_clock_ghz());
            }
            Some([performance, efficiency]) => {
                push(&mut self.load, average(&performance.load));
                push(&mut self.clock_ghz, average(&performance.ghz));
                push(&mut self.efficiency_load, average(&efficiency.load));
                push(&mut self.efficiency_clock_ghz, average(&efficiency.ghz));
            }
        }
        push(&mut self.memory, percent(s.mem_used, s.mem_total));
    }

    /// Adds the GPU's engines of one sample (None: no GPU counters).
    pub fn push_engines(&mut self, engines: Option<Engines>) {
        if let Some(e) = &engines {
            push(&mut self.gpu, busiest(e.cells.iter().map(|c| c.1)));
            push(&mut self.media, busiest(e.video().iter().map(|c| c.1)));
        }
        self.engines = engines;
    }

    /// The GPU's engines last added.
    pub fn engines(&self) -> Option<&Engines> {
        self.engines.as_ref()
    }

    /// Adds what the shared sensors give at one sample: `frame`, their
    /// latest (None while none is held or before they answered), read
    /// again only when it is a newer one; else the last values stay.
    pub fn push_sensors(&mut self, frame: Option<&Frame>) {
        if let Some(f) = frame.filter(|f| self.frame_seq != Some(f.seq)) {
            self.frame_seq = Some(f.seq);
            self.sensors = Some(thermals::sensors(f));
            self.extras = thermals::extras(f, self.engines.as_ref().map(|e| e.adapter.as_str()));
        }
        let e = self.extras;
        push(&mut self.cpu_temp_c, e.cpu_temp_c.unwrap_or(0.0));
        push(&mut self.gpu_clock_ghz, e.gpu_clock_ghz.unwrap_or(0.0));
        push(&mut self.gpu_temp_c, e.gpu_temp_c.unwrap_or(0.0));
        if let Some(h) = e.hottest_c {
            push(&mut self.hottest_c, h);
        }
    }

    /// What the sensors last gave beyond the Thermals cells.
    pub fn extras(&self) -> Extras {
        self.extras
    }

    /// The NPUs last read; None until the sensors first answered.
    pub fn npus(&self) -> Option<&[NpuSample]> {
        self.npus.as_deref()
    }

    /// Adds the NPUs the sensors read (none: this PC has no NPU).
    pub fn push_npus(&mut self, npus: Vec<NpuSample>) {
        if !npus.is_empty() {
            let [load, clock, temp] = npu_series(&npus);
            push(&mut self.npu_load, average(&load));
            push(&mut self.npu_clock_ghz, average(&clock));
            push(&mut self.npu_temp_c, average(&temp));
        }
        self.npus = Some(npus);
    }
}

/// The busiest of `values` (0 when there are none).
fn busiest(values: impl IntoIterator<Item = f32>) -> f32 {
    values.into_iter().fold(0.0, f32::max)
}

/// One class of cores in a sample: each core's name, load and clock (GHz).
struct ClassCores {
    names: Vec<String>,
    load: Vec<f32>,
    ghz: Vec<f32>,
}

/// The sample's cores divided into performance and efficiency cores; None
/// without efficiency cores.
fn split_cores(topology: &CoreTopology, s: &Snapshot) -> Option<[ClassCores; 2]> {
    let n = s.cpu_per_core.len();
    if topology.efficiency_count(n) == 0 {
        return None;
    }
    let (p_names, e_names) = topology.split(&core_names(n));
    let (p_load, e_load) = topology.split(&s.cpu_per_core);
    let (p_ghz, e_ghz) = topology.split(&core_clocks_ghz(s));
    Some([ClassCores { names: p_names, load: p_load, ghz: p_ghz }, ClassCores { names: e_names, load: e_load, ghz: e_ghz }])
}

/// Each logical processor's clock in GHz; empty unless the sample has one
/// per core.
pub fn core_clocks_ghz(s: &Snapshot) -> Vec<f32> {
    if s.cpu_freqs.len() == s.cpu_per_core.len() {
        s.cpu_freqs.iter().map(|&mhz| mhz as f32 / 1000.0).collect()
    } else {
        Vec::new()
    }
}

/// The mean of `values` (0 when there are none).
fn average(values: &[f32]) -> f32 {
    values.iter().sum::<f32>() / values.len().max(1) as f32
}

/// `used` in percent of `total` (0 when the total is unknown).
fn percent(used: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        used as f32 * 100.0 / total as f32
    }
}

#[cfg(test)]
mod tests;
