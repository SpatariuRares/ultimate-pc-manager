//! The window: a sidebar of pages and one panel per page (see core_page.rs).

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use egui::{vec2, Align, Color32, Layout, Pos2, RichText, Sense, Stroke, Ui};

use crate::addons::{AddonHost, Core, Landing};
use crate::addons::system_report::ID as SYSTEM_REPORT;
pub use crate::platform::Action;
use crate::core_page::{Histories, PageCtx, SampleSlot};
use crate::i18n::{t as tr, tf, tn};
use crate::page_processes::{ProcView, ProcessInputs, ProcessesChange};
use crate::platform::PageContext;
use crate::sampler::{Sampler, Snapshot, Wanted};
use crate::settings::{Settings, SPEEDS};
use crate::widgets::{local_ip, logo, nav_entry_back, nav_heading, push, refresh_button};
use crate::system_lists::SystemLists;
use crate::process_actions;

mod actions;
mod chrome;
mod dialogs;
mod setup;
mod state;

/// The open page: one of the core pages, or the page of an add-on (by its
/// registry id; the add-on draws it through the host).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Core(Core),
    Addon(&'static str),
}

impl Page {
    /// The page's stable identifier in the add-on registry.
    pub fn id(self) -> &'static str {
        match self {
            Page::Core(core) => core.id(),
            Page::Addon(id) => id,
        }
    }
    /// The page with this registry id: a core page, else an add-on's page.
    pub fn of(id: &'static str) -> Page {
        Core::of(id).map_or(Page::Addon(id), Page::Core)
    }
}

/// One row of the sidebar's list.
#[derive(Debug)]
pub struct NavItem {
    pub page: Page,
    pub name: &'static str,
    /// The "Add-ons" heading goes above this row.
    heading: bool,
}

/// The sidebar's list: the core pages, then an "Add-ons" heading and the
/// add-ons that are on, in registry order. Settings sits at the bottom
/// and the report opens inside System Info.
pub fn nav_items(host: &AddonHost) -> Vec<NavItem> {
    let mut heading = false;
    host.visible()
        .into_iter()
        .filter(|id| *id != SYSTEM_REPORT && Page::of(id) != Page::Core(Core::Settings))
        .map(|id| {
            let first_addon = !heading && !host.is_core(id);
            heading |= first_addon;
            NavItem { page: Page::of(id), name: page_name(host, Page::of(id)), heading: first_addon }
        })
        .collect()
}

/// The page's shown name: a core page's in the active language, an
/// add-on's from the registry.
pub fn page_name(host: &AddonHost, page: Page) -> &'static str {
    if let Page::Core(core) = page {
        return core.label();
    }
    let id = page.id();
    host.entries().find(|(e, _)| e.id() == id).map_or(id, |(e, _)| e.name())
}

/// How the native providers did in the current sample. The status bar, the
/// Summary band and the Summary view all read this one state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ProviderState {
    /// No sample has arrived yet.
    #[default]
    Waiting,
    /// Every performance counter and the GetPerformanceInfo call answered.
    Healthy,
    /// Some of them failed: their figures are gaps.
    Degraded,
    /// None of them answered.
    Unavailable,
}

impl ProviderState {
    /// The state of a sample, from the sources (counters and the
    /// GetPerformanceInfo call) that answered in it.
    pub fn of(s: &Snapshot) -> Self {
        let failed = crate::perfdata::sources().filter(|c| !s.perf.answered(c)).count();
        match failed {
            _ if s.seq == 0 => ProviderState::Waiting,
            0 => ProviderState::Healthy,
            n if n == crate::perfdata::sources().count() => ProviderState::Unavailable,
            _ => ProviderState::Degraded,
        }
    }
}

/// The colour of the status bar's health dot: amber while updates are
/// paused or some counters failed, green when every counter answered, red
/// when none did, faint while starting.
pub fn health_colour(t: &crate::theme::Theme, paused: bool, providers: ProviderState) -> Color32 {
    match providers {
        _ if paused => t.amber,
        ProviderState::Healthy => t.green,
        ProviderState::Degraded => t.amber,
        ProviderState::Unavailable => t.red,
        ProviderState::Waiting => t.faint,
    }
}

/// The fallback redraw while updates are paused (Refresh wakes the window
/// through the sampler's [`repaint_on_sample`] anyway).
const PAUSED_REPAINT: Duration = Duration::from_millis(500);

/// How long a status-bar message ([`TaskApp::say`]) stays shown.
const MESSAGE_SHOWN_FOR: Duration = Duration::from_secs(6);

/// The wait between frames while the pointer is held (a drag) or an
/// elevated task is pending: prompt, but not every frame. Input itself
/// brings frames through egui.
const HELD_OR_PENDING_REPAINT: Duration = Duration::from_millis(100);

/// The wait before the next frame of a frame: [`HELD_OR_PENDING_REPAINT`]
/// while the pointer is held or an elevated task is pending
/// (`held_or_pending`), otherwise the update speed (`interval_ms`, 0 is
/// paused), since the sampler brings a frame when the next sample comes
/// ([`repaint_on_sample`]). Pages that need sooner frames (timers,
/// animations) ask egui themselves; the shortest request wins.
pub fn next_repaint(interval_ms: u64, held_or_pending: bool) -> Duration {
    match interval_ms {
        _ if held_or_pending => HELD_OR_PENDING_REPAINT,
        0 => PAUSED_REPAINT,
        ms => Duration::from_millis(ms),
    }
}

/// What reads the samples besides the page shown, as one frame finds it:
/// it decides the parts of a sample wanted ([`wanted_parts`]) and how often
/// the process list refreshes ([`process_list_interval_ms`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SampleReaders {
    /// The window is minimized or not visible: nothing shown reads.
    pub hidden: bool,
    /// A Process Inspector is open (they float over every page).
    pub inspector_open: bool,
    /// The MCP endpoint answers AI clients: its system summary and
    /// performance snapshot list the drives, and it reads every process
    /// sample.
    pub mcp_on: bool,
    /// Where the add-ons that are on read the drives.
    pub disk_reads: crate::addons::DiskReads,
    /// An add-on that is on reads every process sample now (one that is
    /// recording, say).
    pub addon_reads_processes: bool,
}

/// The parts of a sample something reads, from what is shown: the
/// `proc_info` facts and the services while Processes or a Process
/// Inspector is shown; the mounted drives while System Info, or a page or
/// Summary tile of the add-ons' disk reads is shown. Nothing shown reads
/// them while the window is hidden, but the drives stay wanted while MCP is
/// on or an add-on reads them in the background (such as a pending disk
/// scan).
pub fn wanted_parts(page: Page, readers: &SampleReaders) -> Wanted {
    let disk_reads = &readers.disk_reads;
    let background_disks = readers.mcp_on || disk_reads.background;
    if readers.hidden {
        return Wanted { disks: background_disks, ..Wanted::NONE };
    }
    let processes = page == Page::Core(Core::Processes) || readers.inspector_open;
    let shown_disks = match page {
        Page::Core(Core::SystemInfo) => true,
        Page::Core(Core::Summary) => disk_reads.summary,
        Page::Addon(id) => disk_reads.pages.contains(&id),
        Page::Core(_) => false,
    };
    Wanted { facts: processes, services: processes, disks: background_disks || shown_disks }
}

/// The milliseconds between two refreshes of the process list (0: on every
/// tick, at the update speed): `minimized_ms` while the window is hidden,
/// unless something in the background reads every process sample (MCP, or
/// an add-on).
pub fn process_list_interval_ms(readers: &SampleReaders, minimized_ms: u64) -> u64 {
    if readers.hidden && !readers.mcp_on && !readers.addon_reads_processes {
        minimized_ms
    } else {
        0
    }
}

/// What the sampler calls after each sample it sends: a frame at once, so
/// the sample is drawn without waiting. One frame: egui follows a zero
/// delay request with a second frame, which would draw the sample twice;
/// a non-zero delay (shortened by the frame time, so still at once) does not.
pub(crate) fn repaint_on_sample(ctx: egui::Context) -> crate::sampler::OnSample {
    Box::new(move || ctx.request_repaint_after(Duration::from_millis(1)))
}

/// The status bar's words, as in the Design A anatomy: provider health,
/// process count, IP address and sample generation (joined with " · ").
pub fn status_parts(paused: bool, providers: ProviderState, procs: usize, ip: &str, generation: u64) -> [String; 4] {
    let state = match providers {
        _ if paused => tr("shell.status.paused"),
        ProviderState::Healthy => tr("shell.status.healthy"),
        ProviderState::Degraded => tr("shell.status.degraded"),
        ProviderState::Unavailable => tr("shell.status.unavailable"),
        ProviderState::Waiting => tr("shell.status.starting"),
    };
    [
        state.to_string(),
        tn("shell.status.processes", procs as u64, &[]),
        tf("shell.status.ip", &[("ip", &ip)]),
        tf("shell.status.generation", &[("generation", &generation)]),
    ]
}

/// A column of the Processes table, in display order.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ProcCol {
    Name,
    Pid,
    Status,
    User,
    Cpu,
    Mem,
    DiskRead,
    DiskWrite,
    Threads,
    Gpu,
    PeakMem,
    CpuTime,
    PageFaults,
    Handles,
    Priority,
    Arch,
    Cmd,
    /// The program file's verified signer (a marked addition).
    Publisher,
    /// The program file's version-details description (a marked addition).
    Description,
    /// The column an add-on that is on adds, by the add-on's id (an
    /// addition; see `Addon::process_column`).
    Addon(&'static str),
}

/// A device in the Performance page's list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PerfItem {
    Cpu,
    Memory,
    /// Physical disk number.
    Disk(u32),
    /// All network interfaces combined.
    Network,
    /// GPU adapter LUID.
    Gpu(u64),
    /// CPU package power.
    Power,
}

impl PerfItem {
    /// Saved in settings so the page reopens on the same device.
    pub fn key(self) -> String {
        match self {
            PerfItem::Cpu => "cpu".into(),
            PerfItem::Memory => "memory".into(),
            PerfItem::Disk(n) => format!("disk:{n}"),
            PerfItem::Network => "network".into(),
            PerfItem::Gpu(l) => format!("gpu:{l}"),
            PerfItem::Power => "power".into(),
        }
    }
    pub fn from_key(s: &str) -> PerfItem {
        let (kind, arg) = s.split_once(':').unwrap_or((s, ""));
        match kind {
            "memory" => PerfItem::Memory,
            "disk" => arg.parse().map(PerfItem::Disk).unwrap_or(PerfItem::Cpu),
            "network" => PerfItem::Network,
            "gpu" => arg.parse().map(PerfItem::Gpu).unwrap_or(PerfItem::Cpu),
            "power" => PerfItem::Power,
            _ => PerfItem::Cpu,
        }
    }
}

pub struct TaskApp {
    pub settings: Settings,
    /// The add-on registry and which add-ons are on.
    pub addons: AddonHost,
    pub sampler: Sampler,
    pub snap: Snapshot,
    /// `snap`, shared with other threads (see [`LatestSnapshot`]).
    latest: crate::sampler::LatestSnapshot,
    pub cpu_hist: VecDeque<f32>,
    pub mem_hist: VecDeque<f32>,
    /// The core pages that moved to the shared interface (see
    /// [`crate::core_page`]).
    pub pages: crate::core_page::CorePages,
    /// Long histories for the Performance page graphs, by series name.
    pub ph: crate::core_page::PerfHistory,
    /// The machine's fixed facts (base clock, disk models, GPUs) a test set;
    /// otherwise the machine's are read (see [`TaskApp::machine`]).
    #[cfg(test)]
    pub machine_info: Option<crate::perfdata::StaticInfo>,
    pub page: Page,
    /// The Processes table's layout as last saved (see
    /// [`TaskApp::process_table_unsaved`]).
    process_table_saved: crate::settings::ProcessTable,
    /// What the Services and Startup apps pages read and control: the
    /// machine in the app, a fake in tests (see [`crate::system_lists`]).
    pub(crate) system: std::sync::Arc<dyn SystemLists>,
    /// The system facilities this system has, built once at start-up; pages
    /// read it from their draw state.
    pub availability: crate::availability::Availability,
    /// Who signed each program file, checked off the UI thread.
    pub signatures: crate::signature::Signatures,
    pub run_dialog: Option<String>,
    /// "Create this task with administrator privileges" is ticked.
    pub run_dialog_admin: bool,
    /// Why the last start from the dialog failed; shown in the dialog until
    /// the text is edited or the dialog closes.
    run_dialog_error: Option<String>,
    /// The text the pending administrator start was asked for, so a refusal
    /// reopens the dialog with it.
    run_admin_text: Option<String>,
    /// The answer of a task started as administrator, which waits for the
    /// permission prompt on its own thread.
    run_admin_pending: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    pub message: Option<(String, Instant)>,
    /// What the app asks of the system (see [`crate::system_actions`]): the
    /// Windows adapter, or in tests a recording one that acts on nothing.
    pub actions: std::sync::Arc<dyn crate::system_actions::SystemActions>,
    /// The recording adapter behind `actions` when the app is headless.
    #[cfg(test)]
    recording: Option<std::sync::Arc<crate::system_actions::RecordingActions>>,
    applied: Option<bool>,
    applied_top: Option<bool>,
    screenshot: Option<String>,
    frames: u32,
    shot_sent_at: Option<u32>,
    /// The add-ons' questions shown before closing (see
    /// [`AddonHost::close_questions`]).
    close_questions: Option<Vec<String>>,
    /// Closing was confirmed: the app closes once the add-ons' current
    /// steps end ([`AddonHost::can_close`]).
    closing: bool,
    /// The MCP endpoint, listening while "Answer AI clients (MCP)" is on.
    mcp: crate::mcp::endpoint::Switch,
}

/// The least height a page's body gets under the header; a shorter
/// window scrolls the whole page to reach the rest.
const MIN_PAGE_BODY: f32 = 420.0;

/// The proportional face of `size` points, made smaller (down to 9) when
/// `text` would be wider than `width` in it.
fn fitting_font(ui: &Ui, text: &str, size: f32, width: f32) -> egui::FontId {
    // Laid out only to measure it: the colour is never drawn.
    let natural = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(size), crate::theme::UNTINTED).size().x;
    let fitted = if natural > width { (size * width / natural).max(9.0) } else { size };
    egui::FontId::proportional(fitted)
}

/// What an action done on each of several processes did, for the status
/// line (see [`TaskApp::each_process`]).
#[derive(Clone, Copy)]
enum Done {
    Suspended,
    Resumed,
    Efficiency,
    Affinity,
}

impl Done {
    /// Said of the one process `name`.
    fn one(self, name: &str) -> String {
        let key = match self {
            Done::Suspended => "shell.notify.suspended",
            Done::Resumed => "shell.notify.resumed",
            Done::Efficiency => "shell.notify.efficiency",
            Done::Affinity => "shell.notify.affinity",
        };
        tf(key, &[("name", &name)])
    }

    /// Said of `count` processes.
    fn many(self, count: u64) -> String {
        match self {
            Done::Suspended => tn("shell.notify.suspendedMany", count, &[]),
            Done::Resumed => tn("shell.notify.resumedMany", count, &[]),
            Done::Efficiency => tn("shell.notify.efficiencyMany", count, &[]),
            Done::Affinity => tn("shell.notify.affinityMany", count, &[]),
        }
    }
}

/// Run new task's shortcut, in the File menu.
const RUN_NEW_TASK: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::N);
/// macOS's close-window shortcut, Cmd+W (see `TaskApp::shortcuts`).
const CLOSE_WINDOW: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::MAC_CMD, egui::Key::W);

#[cfg(test)]
mod system_words;

#[cfg(test)]
mod tests;
