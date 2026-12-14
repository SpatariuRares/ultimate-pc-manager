//! The Benchmarks add-on: quick CPU, GPU, memory and disk speed tests, run by
//! the benchmark [`engine`] one at a time in its own thread. A running test
//! can be cancelled; turning the add-on off cancels it and waits for its
//! thread to end.

mod addon;
mod cpu_memory;
mod disk;
mod engine;
mod gpu;
mod history;
mod history_panel;
mod internet;
mod page;
mod results;
mod score;
mod test_view;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Color32, RichText, Ui};

use crate::addons::overview::Intensity;
use crate::addons::{is_default, Addon, Consumption, Declared, Requirements};
use crate::i18n::{t as tr, tf, tn};
use crate::platform::{Action, AddonContext, PageContext};
use crate::theme::{self, Theme};
use crate::widgets::{self, parts};

use disk::DiskJob;
use engine::{Engine, Measure, Probe, Unit, GBS, GOPS, MBITS, MBS, MOPS};
use gpu::NO_CARD;
use history::History;
use cpu_memory::{cpu, memory, CPU_SECONDS, MEMORY_BLOCK, MEMORY_ROUNDS};
use page::View;

/// One of the speed tests the page offers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Test {
    Cpu,
    Gpu,
    Memory,
    Disk,
    Internet,
}

impl Test {
    /// Its short name, as in "%1 test failed: %2": its identity, the name
    /// its runs are saved under and the engine knows it by (English; see
    /// [`Test::label`] for the shown one).
    pub fn name(self) -> &'static str {
        match self {
            Test::Cpu => "CPU",
            Test::Gpu => gpu::NAME,
            Test::Memory => "Memory",
            Test::Disk => "Disk",
            Test::Internet => "Internet",
        }
    }

    /// The catalog key of its shown short name.
    pub fn key(self) -> &'static str {
        match self {
            Test::Cpu => "benchmarks.tests.cpu",
            Test::Gpu => "benchmarks.tests.gpu",
            Test::Memory => "benchmarks.tests.memory",
            Test::Disk => "benchmarks.tests.disk",
            Test::Internet => "benchmarks.tests.internet",
        }
    }

    /// Its short name as shown, in the active language.
    pub fn label(self) -> &'static str {
        tr(self.key())
    }

    /// What it does, in one line.
    pub fn about(self) -> &'static str {
        match self {
            Test::Cpu => tr("benchmarks.about.cpu"),
            Test::Gpu => tr("benchmarks.about.gpu"),
            Test::Memory => tr("benchmarks.about.memory"),
            Test::Disk => tr("benchmarks.about.disk"),
            Test::Internet => tr("benchmarks.about.internet"),
        }
    }

    /// The figures it shows, in order, with their units.
    pub fn figures(self) -> &'static [(&'static str, Measure)] {
        match self {
            Test::Cpu => &[(SINGLE_CORE, MOPS), (MULTI_CORE, GOPS)],
            Test::Gpu => &[(gpu::COMPUTE, gpu::GFLOPS), (gpu::GRAPHICS, gpu::GPIXELS)],
            Test::Memory => &[(COPY_SPEED, GBS)],
            Test::Disk => &[(WRITE_SPEED, MBS), (READ_SPEED, MBS)],
            Test::Internet => &[(internet::DOWNLOAD, MBITS), (internet::UPLOAD, MBITS)],
        }
    }

    /// The engine unit that runs it (the GPU test on the high-performance card).
    fn unit(self) -> Unit {
        match self {
            Test::Cpu => Unit::new(self.name(), |p| cpu(p, CPU_SECONDS)),
            Test::Gpu => gpu::unit(gpu::adapters().into_iter().next()),
            Test::Memory => Unit::new(self.name(), |p| memory(p, MEMORY_BLOCK, MEMORY_ROUNDS)),
            Test::Disk => disk_unit(test_folder(None)),
            Test::Internet => Unit::new(self.name(), |p| internet::run(p, &mut internet::Cloudflare::new(), &internet::PLAN)),
        }
    }
}

/// The shown name of the test the engine knows as `name` (unknown names
/// are shown as they are).
pub fn shown_test(name: &str) -> &str {
    [Test::Cpu, Test::Gpu, Test::Memory, Test::Disk, Test::Internet].into_iter().find(|t| t.name() == name).map_or(name, |t| t.label())
}

/// The shown name of the figure saved as `name` (unknown names are shown
/// as they are).
fn shown_figure(name: &str) -> &str {
    match name {
        SINGLE_CORE => tr("benchmarks.figures.singleCore"),
        MULTI_CORE => tr("benchmarks.figures.multiCore"),
        COPY_SPEED => tr("benchmarks.figures.copySpeed"),
        WRITE_SPEED => tr("benchmarks.figures.writeSpeed"),
        READ_SPEED => tr("benchmarks.figures.readSpeed"),
        gpu::COMPUTE => tr("benchmarks.figures.compute"),
        gpu::GRAPHICS => tr("benchmarks.figures.graphics"),
        internet::DOWNLOAD => tr("benchmarks.figures.download"),
        internet::UPLOAD => tr("benchmarks.figures.upload"),
        _ => name,
    }
}

/// The folder the disk test writes in: the chosen one, else this system's default.
fn test_folder(chosen: Option<&str>) -> Result<PathBuf, &'static str> {
    disk::test_folder(chosen, disk::default_folder())
}

/// The tests "Run All Benchmarks" runs, in order.
pub const RUN_ALL: [Test; 4] = [Test::Cpu, Test::Gpu, Test::Disk, Test::Internet];

/// The warning shown in a debug build, whose numbers mean nothing (a
/// catalog key).
pub const DEBUG_BUILD: &str = "benchmarks.debug.warning";

/// The debug-build warning, in a debug build only (in the active language).
pub fn debug_build_warning() -> Option<&'static str> {
    cfg!(debug_assertions).then(|| tr(DEBUG_BUILD))
}

/// How the last run of a test ended, as its rail entry tells.
#[derive(Clone, Copy, Debug, PartialEq)]
enum RunEnd {
    /// Completed at this local time (seconds since 1970).
    Complete { at: i64 },
    Cancelled,
    Failed,
}

/// The add-on: the engine that runs its tests and keeps their results,
/// and what its page shows.
#[derive(Default)]
pub struct Benchmarks {
    engine: Engine,
    /// The rail entry whose view is shown.
    selected: View,
    /// The tests of the run started from this page, in order, until their
    /// ends are noted (more than one: "Run All").
    watching: Vec<Test>,
    /// How the last run of each test ended.
    ended: HashMap<&'static str, RunEnd>,
    /// The CPU's brand, cores and threads ("AMD Ryzen 5 7600X · 6 cores,
    /// 12 threads"), read once and on Refresh.
    cpu_line: Option<(String, usize, usize)>,
    /// The video cards DXGI lists, read once and on Refresh.
    adapters: Option<Vec<gpu::Adapter>>,
    /// The LUID of the card chosen for the GPU test (none: the high-performance one).
    gpu_choice: Option<i64>,
    /// The name of the card chosen for the GPU test, as saved: LUIDs change
    /// on every boot, so a saved choice is found again by its name.
    gpu_name: Option<String>,
    /// The card the last GPU run was started on.
    gpu_tested: Option<String>,
    /// The disk test's folder, as chosen (none: the temp folder).
    disk_folder: Option<String>,
    /// The Summary tile is on (off by default).
    summary_tile: bool,
    /// The settings as loaded, to write back the fields it does not know.
    saved: serde_json::Value,
    /// The platform (its folder picker), once started.
    context: Option<AddonContext>,
    /// The completed runs, read when the add-on starts.
    history: History,
    /// The history file to use instead of the app's (tests); kept when the
    /// add-on is turned off.
    history_file: Option<PathBuf>,
    /// Why the history could not be read or saved, shown in the band.
    history_warning: Option<String>,
    /// The one-time line about GPU results removed at this start.
    history_notice: Option<String>,
    /// The Clear History confirmation is open (for the selected test).
    clear_asked: bool,
    /// A debug build, whose numbers mean nothing: its runs are shown but
    /// never saved (set when the add-on starts).
    debug_build: bool,
    /// The total RAM, for the Memory hardware line, read once and on
    /// Refresh.
    mem_total: Option<u64>,
    /// The widgets of the last frame, for the keyboard test.
    #[cfg(test)]
    drawn: Drawn,
}

/// The ids of the rail entries and of Start in the last frame.
#[cfg(test)]
#[derive(Default)]
struct Drawn {
    rail: Vec<egui::Id>,
    start: Option<egui::Id>,
}

impl Benchmarks {
    /// Starts `test` unless one is running.
    pub fn run(&mut self, test: Test) -> bool {
        let unit = self.unit_of(test);
        self.launch(test, unit)
    }

    /// The engine unit of `test` as chosen on this page: the GPU test on the
    /// chosen card, the disk test in the test folder.
    fn unit_of(&mut self, test: Test) -> Unit {
        match test {
            Test::Gpu => gpu::unit(self.gpu_card()),
            Test::Disk => disk_unit(self.test_folder()),
            _ => test.unit(),
        }
    }

    /// The disk test's folder: the chosen one, else the temp folder.
    fn test_folder(&self) -> Result<std::path::PathBuf, &'static str> {
        test_folder(self.disk_folder.as_deref())
    }

    /// The video cards, listed on first use.
    fn adapters(&mut self) -> &[gpu::Adapter] {
        self.adapters.get_or_insert_with(gpu::adapters)
    }

    /// The card the GPU test would run on now.
    fn gpu_card(&mut self) -> Option<gpu::Adapter> {
        let (choice, name) = (self.gpu_choice, self.gpu_name.clone());
        let cards = self.adapters();
        let choice = choice.or_else(|| cards.iter().find(|c| Some(&c.name) == name.as_ref()).map(|c| c.id));
        gpu::chosen(cards, choice).cloned()
    }

    /// Chooses `card` for the GPU test (saved by its name).
    fn choose_card(&mut self, card: &gpu::Adapter) {
        self.gpu_choice = Some(card.id);
        self.gpu_name = Some(card.name.clone());
    }

    /// Starts `unit` as the run of `test` unless one is running.
    fn launch(&mut self, test: Test, unit: Unit) -> bool {
        self.launch_all(vec![(test, unit)])
    }

    /// Starts the runs of `units`, in order, unless one is running; notes
    /// the card a GPU run starts on.
    fn launch_all(&mut self, units: Vec<(Test, Unit)>) -> bool {
        self.settle();
        let (tests, units): (Vec<Test>, Vec<Unit>) = units.into_iter().unzip();
        let card = tests.contains(&Test::Gpu).then(|| self.gpu_card().map(|c| c.name));
        let started = self.engine.start(units);
        if started {
            if let Some(card) = card {
                self.gpu_tested = card;
            }
            self.watching = tests;
        }
        started
    }

    /// "Run All Benchmarks": CPU, GPU (on the chosen card), Disk (in the
    /// test folder) and Internet, in a row, unless a test is running.
    pub fn run_all(&mut self) -> bool {
        self.run_all_with(Self::unit_of)
    }

    /// Runs the [`RUN_ALL`] tests in a row, each as `unit` builds it,
    /// unless a test is running.
    fn run_all_with(&mut self, mut unit: impl FnMut(&mut Self, Test) -> Unit) -> bool {
        if !self.can_start() {
            return false;
        }
        let units = RUN_ALL.iter().map(|&test| (test, unit(self, test))).collect();
        self.launch_all(units)
    }

    /// While "Run All" runs: "Running all benchmarks: CPU done, now
    /// testing GPU graphics".
    fn run_all_line(&self, st: &engine::EngineState) -> Option<String> {
        if self.watching.len() < 2 {
            return None;
        }
        let running = st.running?;
        let now = match st.phase {
            Some(phase) => lowercase_first(tr(phase)),
            None => tf("benchmarks.runAll.testing", &[("test", &shown_test(running))]),
        };
        // "CPU done, GPU failed": the tests that ended so far, as they ended.
        let ended: Vec<String> = st
            .ended
            .iter()
            .map(|(name, outcome)| {
                let test = shown_test(name);
                match outcome {
                    engine::Outcome::Complete => tf("benchmarks.runAll.done", &[("test", &test)]),
                    engine::Outcome::Failed { .. } => tf("benchmarks.runAll.failed", &[("test", &test)]),
                    engine::Outcome::Cancelled => tf("benchmarks.runAll.cancelled", &[("test", &test)]),
                }
            })
            .collect();
        Some(if ended.is_empty() {
            tf("benchmarks.runAll.now", &[("now", &now)])
        } else {
            tf("benchmarks.runAll.progress", &[("ended", &ended.join(", ")), ("now", &now)])
        })
    }

    /// A test can be started now (no test is running).
    pub fn can_start(&self) -> bool {
        !self.engine.busy()
    }

    /// Asks the running test to stop.
    pub fn cancel(&self) {
        self.engine.cancel();
    }

    /// Notes how each watched test ended, once the run has; tests a cancel
    /// kept from starting are left as they were.
    fn settle(&mut self) {
        if self.engine.busy() || self.watching.is_empty() {
            return;
        }
        let st = self.engine.state();
        let at = crate::platform::local_secs();
        for test in std::mem::take(&mut self.watching) {
            let Some((_, outcome)) = st.ended.iter().find(|(name, _)| *name == test.name()) else { continue };
            let end = match outcome {
                engine::Outcome::Complete => RunEnd::Complete { at },
                engine::Outcome::Failed { .. } => RunEnd::Failed,
                engine::Outcome::Cancelled => RunEnd::Cancelled,
            };
            if let RunEnd::Complete { at } = end {
                if !self.debug_build {
                    self.save_run(test, st.results(test.name()), at);
                }
            }
            self.ended.insert(test.name(), end);
        }
    }
}

/// The title of the disk test's folder picker (a catalog key).
const CHOOSE_FOLDER: &str = "benchmarks.picker.title";
/// The folder picker's button (a catalog key).
const CHOOSE: &str = "benchmarks.picker.button";

/// The disk test in `folder` (or failing with why there is none).
fn disk_unit(folder: Result<std::path::PathBuf, &'static str>) -> Unit {
    Unit::new(Test::Disk.name(), move |p| disk::disk(p, &DiskJob::new(folder.map_err(String::from)?)))
}

/// The add-on's own settings, as saved: a default value is left out, and
/// the fields it does not know are kept as they were.
#[derive(serde::Deserialize, serde::Serialize, Default)]
#[serde(default)]
struct Prefs {
    /// The disk test's folder.
    #[serde(rename = "diskBenchmarkFolder", skip_serializing_if = "Option::is_none")]
    disk_folder: Option<String>,
    /// The name of the card the GPU test runs on (none: the high-performance one).
    #[serde(rename = "gpuAdapter", skip_serializing_if = "Option::is_none")]
    gpu_adapter: Option<String>,
    /// The rail entry shown, by its key (none: CPU, the first one).
    #[serde(rename = "selectedTest", skip_serializing_if = "Option::is_none")]
    selected_test: Option<String>,
    /// The Summary tile is on.
    #[serde(rename = "summaryTile", skip_serializing_if = "is_default")]
    summary_tile: bool,
    /// The fields of other versions, written back untouched.
    #[serde(flatten)]
    rest: serde_json::Map<String, serde_json::Value>,
}

/// The heading of a test's history: "CPU history".
fn history_title(test: Test) -> String {
    tf("benchmarks.history.title", &[("test", &test.label())])
}

/// The columns of a test's history: Run, its figures with their units,
/// Score (scored tests only), Version.
fn history_columns(test: Test) -> Vec<String> {
    let mut columns = vec![tr("benchmarks.history.columns.run").to_string()];
    columns.extend(test.figures().iter().map(|(name, unit)| format!("{} ({unit})", shown_figure(name))));
    if score::SCORED.contains(&test) {
        columns.push(tr("benchmarks.history.columns.score").into());
    }
    columns.push(tr("benchmarks.history.columns.version").into());
    columns
}

// The texts below are catalog keys, translated where drawn.

/// The history's help on failures, for every test (then the test's own tip).
const IF_A_TEST_FAILS: &str = "benchmarks.history.ifFails";
/// The rail line of a test whose last run failed.
const FAILED_KEPT: &str = "benchmarks.rail.failed";
/// After the debug-build warning in its banner.
const NOT_SAVED: &str = "benchmarks.debug.notSaved";

/// What to try when `test` fails.
fn failure_tip(test: Test) -> &'static str {
    match test {
        Test::Cpu | Test::Memory => tr("benchmarks.tips.closeApps"),
        Test::Gpu => tr("benchmarks.tips.gpu"),
        Test::Disk => tr("benchmarks.tips.disk"),
        Test::Internet => tr("benchmarks.tips.internet"),
    }
}

/// What a test or the score says before its first run.
const NOT_RUN: &str = "benchmarks.rail.notRun";
/// A test Run All has still to run.
const WAITING: &str = "benchmarks.rail.waiting";
/// Width of the rail of tests; the selected test's view gets the rest of the row.
const RAIL_WIDTH: f32 = 220.0;
/// The runs a card's sparkline shows, newest last.
const SPARK_RUNS: usize = 10;
/// A figure card of a test without a score.
const NO_FIGURE_SCORE: &str = "benchmarks.score.none";
/// The Score entry's line on the rail.
const SCORE_RAIL: &str = "benchmarks.score.rail";
/// The Score view's line under its title.
const SCORE_HARDWARE: &str = "benchmarks.score.hardware";
/// What the overall score is, beside it.
const SCORE_HOW: &str = "benchmarks.score.how";
/// Which tests have no score.
const NO_SCORE_TESTS: &str = "benchmarks.score.noScoreTests";
/// After the Clear History question.
const CANT_BE_UNDONE: &str = "benchmarks.history.cantUndo";
/// The band's line while idle.
const READY_LINE: &str = "benchmarks.band.readyLine";
/// The band's line during Run All.
const RUN_ALL_LINE: &str = "benchmarks.runAll.line";

/// The colour of `test`: its device's colour in the theme's graph palette
/// (as on the Performance page).
fn test_color(t: &Theme, test: Test) -> Color32 {
    let g = &t.graphs;
    match test {
        Test::Cpu => g.cpu,
        Test::Gpu => g.gpu,
        Test::Internet => g.network,
        Test::Disk => g.disk,
        Test::Memory => g.memory,
    }
}

/// Runs `add` in a box of exactly `size` that the button it adds fills
/// (Start and Cancel are 120 x 38).
fn sized(ui: &mut Ui, size: egui::Vec2, add: impl FnOnce(&mut Ui) -> egui::Response) -> egui::Response {
    ui.allocate_ui_with_layout(size, egui::Layout::centered_and_justified(egui::Direction::LeftToRight), add).inner
}

/// The Summary tile before the first scored run (a catalog key).
const NO_SCORE: &str = "benchmarks.score.noneYet";

/// `text` with its first letter in lower case ("Testing memory" after a
/// colon: "testing memory").
fn lowercase_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| c.to_lowercase().chain(chars).collect())
}

/// "2026-11-17 21:30" from an ISO date "2026-11-17T21:30:00".
fn short_date(iso: &str) -> String {
    iso.get(..16).unwrap_or(iso).replace('T', " ")
}


/// The app's history file (never in tests: they use temp folders).
#[cfg(not(test))]
fn app_history_file() -> Option<PathBuf> {
    history::app_file()
}

#[cfg(test)]
fn app_history_file() -> Option<PathBuf> {
    None
}

/// The total RAM, in bytes.
fn total_ram() -> u64 {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    sys.total_memory()
}

/// The CPU's brand, cores and threads ("AMD Ryzen 5 7600X", 6, 12).
fn cpu_line() -> (String, usize, usize) {
    let cores = sysinfo::System::physical_core_count().unwrap_or(0);
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
    (crate::widgets::cpu_brand().to_string(), cores, threads)
}

// The figures' names: saved in the history as they are (English), shown
// through `shown_figure`.

/// CPU figure: work steps per second on one core.
const SINGLE_CORE: &str = "Single core";
/// CPU figure: work steps per second on every core.
const MULTI_CORE: &str = "Multi core";
/// Memory figure.
const COPY_SPEED: &str = "Copy speed";
/// Disk figures.
const WRITE_SPEED: &str = "Write speed";
const READ_SPEED: &str = "Read speed";

#[cfg(test)]
mod tests;

#[cfg(test)]
mod settings_tests;

#[cfg(test)]
mod score_tests;

#[cfg(test)]
mod run_all_tests;
