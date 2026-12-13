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

impl TaskApp {
    pub fn new(cc: &eframe::CreationContext<'_>, screenshot: Option<String>, availability: crate::availability::Availability) -> Self {
        let mut settings = Settings::load();
        // `--theme dark|light` picks the theme for this run, not the saved one.
        if let Some(mode) = crate::theme::mode_from_args(&std::env::args().collect::<Vec<_>>()) {
            settings.theme_for_this_run(mode == crate::theme::Mode::Dark);
        }
        let mut addons = AddonHost::from_section(&settings.addons, availability);
        // The sampler reads the performance counters through the sensor
        // service every page shares, so each counter is read once.
        // The sampler wakes the window when it sends a sample, so a new
        // sample is drawn at once and an idle window is not redrawn.
        let sampler = Sampler::start(settings.interval_ms(), addons.context().sensors().clone(), repaint_on_sample(cc.egui_ctx.clone()));
        // `--page <id or name>` opens a given page (handy for pictures of it).
        let args: Vec<String> = std::env::args().collect();
        // Flags owned by add-ons (e.g. `--scan`); one that is off ignores them.
        // An add-on's flag may ask for its page; `--page` wins.
        let line = addons.command_line(&args);
        let asked = line.page;
        let request = args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)).map(String::as_str).or(asked);
        let (page, addon_selected, show_addons) = match addons.landing(request, &settings.start_page, &settings.last_page) {
            Landing::Page(id) => (Page::of(id), None, false),
            Landing::AddonSettings(sel) => (Page::Core(Core::Settings), sel, true),
        };
        let mut app = Self::build(settings, sampler, addons, page, screenshot, std::sync::Arc::new(crate::system_lists::native::NativeSystem), std::sync::Arc::new(crate::system_actions::WindowsActions));
        if show_addons {
            app.pages.settings.open_addons(addon_selected);
        }
        // An add-on's flag that is wrong is told in the status line.
        for error in line.errors {
            app.say(error);
        }
        // `--startup-tab <tab>` shows Startup apps on that tab (for pictures of it).
        if let Some(tab) = crate::cli::startup_tab(&args) {
            if !app.pages.startup.open_tab(tab) {
                app.say(crate::i18n::tf("startup.invalidTab", &[("value", &tab)]));
            }
        }
        crate::theme::install_fonts(&cc.egui_ctx);
        app.apply_theme(&cc.egui_ctx);
        app.follow_mcp_switch();
        app
    }

    /// An app on `page` with `settings`, before any frame is drawn.
    fn build(
        settings: Settings,
        sampler: Sampler,
        addons: AddonHost,
        page: Page,
        screenshot: Option<String>,
        system: std::sync::Arc<dyn SystemLists>,
        actions: std::sync::Arc<dyn crate::system_actions::SystemActions>,
    ) -> Self {
        let availability = addons.context().availability();
        crate::i18n::apply_choice(&settings.language);
        let mut app = TaskApp {
            addons,
            settings,
            sampler,
            snap: Snapshot::default(),
            latest: Default::default(),
            cpu_hist: VecDeque::new(),
            mem_hist: VecDeque::new(),
            pages: Default::default(),
            ph: BTreeMap::new(),
            #[cfg(test)]
            machine_info: None,
            page,
            process_table_saved: Default::default(),
            system,
            // The add-ons' value: one availability for pages and add-ons.
            availability,
            signatures: Default::default(),
            run_dialog: None,
            run_dialog_admin: false,
            run_dialog_error: None,
            run_admin_text: None,
            run_admin_pending: None,
            message: None,
            actions,
            #[cfg(test)]
            recording: None,
            applied: None,
            applied_top: None,
            screenshot,
            frames: 0,
            shot_sent_at: None,
            close_questions: None,
            closing: false,
            mcp: crate::mcp::endpoint::Switch::new(crate::mcp::endpoint::address()),
        };
        app.process_table_saved = app.settings.process_table.clone();
        app
    }

    /// An app for tests: no sampler thread, the standard add-ons, the
    /// snapshot given, on a system with every facility (a test that needs
    /// one missing sets the app's value).
    #[cfg(test)]
    pub fn headless(settings: Settings, snap: Snapshot) -> Self {
        let (_, rx) = std::sync::mpsc::channel();
        let sampler = Sampler::detached(rx);
        let addons = AddonHost::from_section(&serde_json::json!({}), crate::availability::Availability::everything());
        let mut app = Self::recording_build(settings, sampler, addons);
        app.snap = snap;
        app
    }

    /// [`TaskApp::headless`] over the add-ons of `addons` (a registry of
    /// the test's own), with an empty snapshot.
    #[cfg(test)]
    pub fn headless_with(settings: Settings, addons: AddonHost) -> Self {
        let (_, rx) = std::sync::mpsc::channel();
        Self::recording_build(settings, Sampler::detached(rx), addons)
    }

    /// An app for tests over a sensor service made of fake providers: a real
    /// sampler holds its interest in the counter providers (the rest of a
    /// snapshot, `fill`, is the test's) and the add-ons read the same
    /// service. Samples reach the app when the test calls `pull_samples`.
    #[cfg(test)]
    pub fn headless_over(settings: Settings, sensors: crate::sensors::SensorService, mut fill: impl FnMut(&mut Snapshot) + Send + 'static) -> Self {
        let sampler = Sampler::start_with(settings.interval_ms(), sensors.clone(), Box::new(|| {}), move || Box::new(move |snap: &mut Snapshot, _: Wanted, _| fill(snap)));
        let addons = AddonHost::over_sensors(sensors);
        Self::recording_build(settings, sampler, addons)
    }

    /// A headless app on Summary whose system actions are recorded and
    /// acted on nothing (see [`TaskApp::recording`]).
    #[cfg(test)]
    fn recording_build(settings: Settings, sampler: Sampler, addons: AddonHost) -> Self {
        let recording = std::sync::Arc::new(crate::system_actions::RecordingActions::default());
        let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
        let mut app = Self::build(settings, sampler, addons, Page::Core(Core::Summary), None, fake, recording.clone());
        app.recording = Some(recording);
        app
    }

    /// The recording adapter of a headless app: what it was asked, and
    /// what it is scripted to refuse.
    #[cfg(test)]
    pub fn recording(&self) -> std::sync::Arc<crate::system_actions::RecordingActions> {
        self.recording.clone().expect("only a headless app records")
    }

    /// This app over `system` instead of the default fake: tests keep their
    /// own `Arc<FakeSystem>` to script it and read what was asked.
    #[cfg(test)]
    pub fn on_system(mut self, system: std::sync::Arc<dyn SystemLists>) -> Self {
        self.system = system;
        self
    }

    /// [`TaskApp::headless`] with a sender standing in for the sampler.
    #[cfg(test)]
    pub fn fed(settings: Settings, snap: Snapshot) -> (Self, std::sync::mpsc::Sender<Snapshot>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = Self::headless(settings, snap);
        app.sampler.rx = rx;
        (app, tx)
    }

    /// Whether the Processes table's layout changed since it was last
    /// saved (it is then counted as saved). Not while the mouse is down, so
    /// dragging a divider saves once, on release.
    pub fn process_table_unsaved(&mut self, pointer_down: bool) -> bool {
        if pointer_down || self.settings.process_table == self.process_table_saved {
            return false;
        }
        self.process_table_saved = self.settings.process_table.clone();
        true
    }

    /// Sets egui's visuals from the theme of the dark or light setting.
    fn apply_theme(&mut self, ctx: &egui::Context) {
        let dark = self.settings.dark;
        if self.applied == Some(dark) {
            return;
        }
        self.applied = Some(dark);
        crate::theme::apply(ctx, crate::theme::Mode::from_dark(dark));
    }

    /// Draws the page shown: one arm per core page that has not moved to
    /// the shared interface (a moved page's arm is deleted; the last arm
    /// reaches it through [`crate::core_page::CorePages`]).
    /// The page, header included, in one vertical scroll: a header that
    /// takes much of a short window never hides the list below it.
    pub(crate) fn draw_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        egui::ScrollArea::vertical().id_salt("page-scroll").auto_shrink([false, false]).show(ui, |ui| match self.page {
            Page::Addon(id) => self.addon_page(ui, id, actions),
            Page::Core(core) => self.draw_core_page(core, ui, actions),
        });
    }

    /// Draws a page's body in at least [`MIN_PAGE_BODY`] of height: the
    /// rest of the window when there is more, else a body the page
    /// scroll reaches.
    fn page_body(ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
        let size = vec2(ui.available_width(), ui.available_height().max(MIN_PAGE_BODY));
        ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
            ui.set_min_height(size.y);
            draw(ui);
        });
    }

    /// A core page behind the shared interface: the standard header when
    /// the page asks for one, then the page.
    fn draw_core_page(&mut self, core: Core, ui: &mut Ui, actions: &mut Vec<Action>) {
        let Some(title) = self.pages.page_mut(core).map(|p| p.title()) else { return };
        if core == Core::Settings {
            self.pages.settings.ai_clients.shown = self.ai_clients();
        }
        if core == Core::SystemInfo && self.addons.is_enabled(SYSTEM_REPORT) {
            self.report_header(ui, title.unwrap_or_else(|| core.label()), actions);
        } else if let Some(title) = title {
            self.header(ui, title);
        }
        let histories = Histories { cpu: &self.cpu_hist, mem: &self.mem_hist, perf: &self.ph };
        let processes = ProcessInputs::new(&self.signatures, &*self.actions);
        let ctx = PageCtx { settings: &self.settings, snapshot: &self.snap, histories, system: &*self.system, processes, availability: self.availability };
        if let Some(page) = self.pages.page_mut(core) {
            let addons = &mut self.addons;
            Self::page_body(ui, |ui| page.draw_with_addons(ui, &ctx, addons, actions));
        }
    }

    /// The Design A theme of the dark or light setting.
    fn theme(&self) -> crate::theme::Theme {
        crate::theme::Theme::of(crate::theme::Mode::from_dark(self.settings.dark))
    }

    pub fn sub_text(&self) -> Color32 {
        crate::widgets::sub_text(&self.theme())
    }

    pub fn say(&mut self, msg: impl Into<String>) {
        self.message = Some((msg.into(), Instant::now()));
    }

    /// Turns an add-on on or off at once and saves the choice.
    pub fn set_addon(&mut self, id: &str, on: bool) {
        if self.addons.set_enabled(id, on) {
            self.save_addons();
        }
    }

    /// Saves every add-on's state and, if the open page's add-on is now
    /// off, goes to Summary.
    fn save_addons(&mut self) {
        self.addons.write_section(&mut self.settings.addons);
        self.settings.save();
        self.page = Page::of(self.addons.resolve_page(self.page.id()));
    }

    /// Completes the stops that waited for an operation to end (see
    /// [`AddonHost::settle`]) and saves them.
    fn settle_addons(&mut self) {
        if !self.addons.settle().is_empty() {
            self.save_addons();
        }
    }

    /// Saves the settings the add-ons changed on their pages (not while
    /// taking a screenshot, which must leave the user's settings alone).
    fn save_addon_settings(&mut self) {
        if self.addons.sync_settings() && self.screenshot.is_none() {
            self.addons.write_section(&mut self.settings.addons);
            self.settings.save();
        }
    }

    pub(crate) fn pull_samples(&mut self) {
        let mut got = None;
        let paused = self.settings.interval_ms() == 0;
        while let Ok(s) = self.sampler.rx.try_recv() {
            // Paused, only a sample taken on Refresh counts (one already on
            // its way when the user paused does not change the pages).
            if paused && !s.forced {
                continue;
            }
            // Every new sample reaches the add-ons that are on, page open or not.
            self.addons.on_sample(&s);
            got = Some(s);
        }
        let Some(s) = got else { return };
        // The order a sample is handled in (the add-ons came first, above):
        // the Performance history, the short histories, App history,
        // process tracking, the Summary rebuild, signatures. A page's
        // `on_sample` runs at its `SampleSlot`.
        self.push_perf(&s);
        self.sample_pages(SampleSlot::Performance, &s);
        push(&mut self.cpu_hist, s.cpu_total);
        let mem_pct = if s.mem_total > 0 { s.mem_used as f32 * 100.0 / s.mem_total as f32 } else { 0.0 };
        push(&mut self.mem_hist, mem_pct);
        self.sample_pages(SampleSlot::AppHistory, &s);
        // The Processes view notices the processes that ended (it keeps
        // them a moment; the sampler does not).
        self.sample_pages(SampleSlot::ProcessTracking, &s);
        self.sample_pages(SampleSlot::Summary, &s);
        self.latest.publish(s.clone());
        self.snap = s;
        let histories = Histories { cpu: &self.cpu_hist, mem: &self.mem_hist, perf: &self.ph };
        let processes = ProcessInputs::new(&self.signatures, &*self.actions);
        self.pages.on_sample(SampleSlot::Last, &PageCtx { settings: &self.settings, snapshot: &self.snap, histories, system: &*self.system, processes, availability: self.availability });
        self.ask_signatures();
    }

    /// The snapshot the pages show, readable from another thread (the MCP
    /// endpoint's).
    pub fn latest_snapshot(&self) -> crate::sampler::LatestSnapshot {
        self.latest.clone()
    }

    /// The App history totals the page shows, readable from another thread.
    pub fn app_history(&self) -> crate::app_history::AppHistory {
        self.pages.app_history.history()
    }

    /// Delivers the new sample `s` to the core pages of `slot`.
    fn sample_pages(&mut self, slot: SampleSlot, s: &Snapshot) {
        let histories = Histories { cpu: &self.cpu_hist, mem: &self.mem_hist, perf: &self.ph };
        let processes = ProcessInputs::new(&self.signatures, &*self.actions);
        self.pages.on_sample(slot, &PageCtx { settings: &self.settings, snapshot: s, histories, system: &*self.system, processes, availability: self.availability });
    }

    /// Keeps the settings a page changed: the sampler runs at the speed
    /// they name, Hide Microsoft Services and Processes asks for the
    /// signatures when it was just turned on, and they are saved. Summary
    /// notices what it shows changed when it is next drawn.
    fn change_settings(&mut self, change: crate::settings::SettingsChange) {
        let mut new = self.settings.clone();
        change.apply(&mut new);
        self.adopt_settings(new);
        self.settings.save();
    }

    /// [`Self::change_settings`] without the saving.
    fn adopt_settings(&mut self, new: Settings) {
        let hide_was_on = self.settings.hide_microsoft;
        self.settings = new;
        // The next frame is drawn in the language chosen.
        crate::i18n::apply_choice(&self.settings.language);
        self.sampler.set_interval_ms(self.settings.interval_ms());
        if self.settings.hide_microsoft && !hide_was_on {
            self.ask_signatures();
        }
        self.follow_mcp_switch();
    }

    /// "Answer AI clients (MCP)" is on, and no screenshot is being taken:
    /// the MCP endpoint is open (or trying to open).
    fn answers_ai_clients(&self) -> bool {
        self.settings.answer_ai_clients && self.screenshot.is_none()
    }

    /// Opens the MCP endpoint while "Answer AI clients (MCP)" is on (not
    /// while taking a screenshot) and closes it while it is off; tells in
    /// the status line why it could not open.
    fn follow_mcp_switch(&mut self) {
        let on = self.answers_ai_clients();
        let (latest, availability, history) = (self.latest_snapshot(), self.availability, self.app_history());
        let readers = move || -> std::sync::Arc<dyn crate::mcp::Readers + Send + Sync> {
            // The machine's own lists, as the app's pages read them (the
            // page's handle is not shared across threads).
            std::sync::Arc::new(crate::mcp::live::Live { latest, availability, system: std::sync::Arc::new(crate::system_lists::native::NativeSystem), history })
        };
        if let Some(problem) = self.mcp.follow(on, readers) {
            self.say(problem);
        }
    }

    /// What Settings › General › AI clients shows: the endpoint's real
    /// status and this program's own path plus `--mcp`.
    fn ai_clients(&self) -> crate::page_settings::AiClients {
        let command = std::env::current_exe().ok().map(|exe| crate::mcp::endpoint::command_line(&exe));
        crate::page_settings::AiClients { status: self.mcp.status(), command }
    }

    pub fn set_speed(&mut self, idx: usize) {
        self.settings.speed = idx;
        self.sampler.set_interval_ms(self.settings.interval_ms());
        self.settings.save();
    }

    /// What reads the samples this frame besides the page shown (see
    /// [`SampleReaders`]); `hidden`: the window is minimized or not visible.
    fn sample_readers(&mut self, hidden: bool) -> SampleReaders {
        SampleReaders {
            hidden,
            inspector_open: !self.pages.processes.inspectors.is_empty(),
            mcp_on: self.answers_ai_clients(),
            disk_reads: self.addons.disk_reads(),
            addon_reads_processes: self.addons.reads_process_samples(),
        }
    }

    /// Tells the sampler what this frame's readers want: the parts of a
    /// sample (see [`wanted_parts`]) and how often to refresh the process
    /// list (see [`process_list_interval_ms`]; restored, the list is
    /// refreshed at once). `hidden`: the window is minimized or not visible.
    pub(crate) fn follow_sample_readers(&mut self, hidden: bool) {
        let readers = self.sample_readers(hidden);
        self.sampler.set_wanted(wanted_parts(self.page, &readers));
        self.sampler.set_process_interval_ms(process_list_interval_ms(&readers, self.settings.minimized_process_ms()));
    }

    /// Ends a frame after the page is drawn: the add-on host drops what is no
    /// longer shown, and Summary's sensor frame goes with it when Summary was
    /// not drawn (coming back never shows an old one).
    pub(crate) fn end_frame(&mut self) {
        let dropped = self.addons.end_frame();
        if dropped.contains(&crate::addons::leases::Surface::Summary) {
            self.pages.summary.drop_frame();
        }
    }

    pub fn refresh_now(&mut self) {
        self.sampler.refresh();
        match self.page {
            Page::Core(c) if self.pages.page_mut(c).is_some() => {
                let histories = Histories { cpu: &self.cpu_hist, mem: &self.mem_hist, perf: &self.ph };
                let processes = ProcessInputs::new(&self.signatures, &*self.actions);
                let ctx = PageCtx { settings: &self.settings, snapshot: &self.snap, histories, system: &*self.system, processes, availability: self.availability };
                if let Some(page) = self.pages.page_mut(c) {
                    page.refresh(&ctx);
                }
                self.addons.read_held_sensors();
            }
            p => {
                // An add-on refreshes itself and reads its sensors; for a core
                // page, only the sensors it holds (Summary's) are read.
                if !self.addons.refresh(p.id()) {
                    self.addons.read_held_sensors();
                }
            }
        }
    }

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot.clone() else { return };
        ctx.request_repaint();
        self.frames += 1;
        let resend = self.shot_sent_at.map(|f| self.frames > f + 240).unwrap_or(false);
        // Wait for real data (two samples) before the picture, at most ~900 frames.
        let ready = self.snap.seq >= 2 || self.frames >= 900;
        if (self.frames >= 120 && ready && self.shot_sent_at.is_none()) || resend {
            self.shot_sent_at = Some(self.frames);
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        let image = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = image {
            let [w, h] = img.size;
            let mut bytes = Vec::with_capacity(w * h * 4);
            for p in &img.pixels {
                bytes.extend_from_slice(&p.to_array());
            }
            if let Some(dir) = std::path::Path::new(&path).parent() {
                if !dir.as_os_str().is_empty() {
                    let _ = std::fs::create_dir_all(dir);
                }
            }
            if let Err(e) = image::save_buffer(&path, &bytes, w as u32, h as u32, image::ColorType::Rgba8) {
                eprintln!("could not save screenshot: {e}");
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for TaskApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.apply_theme(ctx);
        // Chinese needs a system font the app's faces lack (once, on demand).
        crate::cjk_font::ensure(ctx, crate::i18n::language(), &crate::cjk_font::NativeFonts);
        if self.applied_top != Some(self.settings.always_on_top) && self.screenshot.is_none() {
            self.applied_top = Some(self.settings.always_on_top);
            let level = if self.settings.always_on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal };
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
        }
        self.pull_samples();
        self.settle_addons();
        self.addons.tell_package_changes();
        self.guard_close(ctx);
        // Minimized, the frame only takes the samples (eframe 0.33 has no
        // `App::logic`): [`repaint_on_sample`] brings one per sample, so
        // the add-ons and the histories keep up, nothing is drawn and no
        // repaint is asked. Restoring draws what was recorded meanwhile.
        // A screenshot run always draws: its picture is the frame itself.
        let egui_minimized = ctx.input(|i| i.viewport().minimized);
        let hidden = self.screenshot.is_none() && crate::window_state::hidden(egui_minimized, crate::window_state::native_hidden(frame));
        self.follow_sample_readers(hidden);
        if hidden {
            return;
        }
        self.shortcuts(ctx);
        let mut actions: Vec<Action> = Vec::new();

        self.menu_bar(ctx, &mut actions);
        self.nav_panel(ctx);
        self.status_bar(ctx, &mut actions);
        let frame = egui::Frame::new().fill(self.theme().page).inner_margin(egui::Margin { left: 22, right: 18, top: 0, bottom: 8 });
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| self.draw_page(ui, &mut actions));
        self.end_frame();
        self.dialogs(ctx, &mut actions);
        self.off_question(ctx);
        self.close_question(ctx);
        for a in actions {
            self.run_action(ctx, a);
        }
        self.save_addon_settings();
        // Columns hidden, moved or resized on Processes (or reset on
        // Settings) are saved like the other settings.
        let pointer_down = ctx.input(|i| i.pointer.any_down());
        if self.process_table_unsaved(pointer_down) && self.screenshot.is_none() {
            self.settings.save();
        }

        if self.screenshot.is_none() && self.settings.last_page != self.page.id() {
            self.settings.last_page = self.page.id().to_string();
            self.settings.save();
        }
        self.handle_screenshot(ctx);
        // The frame that took a sample has drawn it: the next one follows
        // the update speed (the sampler brings it with the next sample).
        let held_or_pending = pointer_down || self.run_admin_pending.is_some();
        ctx.request_repaint_after(next_repaint(self.settings.interval_ms(), held_or_pending));
    }

    /// The app quits: no File activity trace outlives it (dropping the app
    /// stops them too; this stops them before anything else is torn down),
    /// and the notification icon goes with it (no ghost icon in the
    /// notification area).
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.close_file_activity();
        crate::platform::toast::shutdown();
    }
}

/// The least height a page's body gets under the header; a shorter
/// window scrolls the whole page to reach the rest.
const MIN_PAGE_BODY: f32 = 420.0;

/// The proportional face of `size` points, made smaller (down to 9) when
/// `text` would be wider than `width` in it.
fn fitting_font(ui: &Ui, text: &str, size: f32, width: f32) -> egui::FontId {
    let natural = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(size), Color32::WHITE).size().x;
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

impl TaskApp {
    /// The keyboard shortcuts: F5 refreshes once per press,
    /// Ctrl+N opens Run new task (File), keeping the text of one already open.
    fn shortcuts(&mut self, ctx: &egui::Context) {
        // A held key repeats; only a fresh press refreshes.
        let f5 = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::F5, pressed: true, repeat: false, .. })));
        if f5 {
            self.refresh_now();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&RUN_NEW_TASK)) {
            self.run_dialog.get_or_insert_with(String::new);
        }
    }

    /// Asks before closing while an add-on works (e.g. a series of
    /// installs). Once confirmed, the add-ons stop as when turned off and
    /// the window closes when their current steps end.
    fn guard_close(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.closing {
                if !self.addons.can_close() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
            } else if self.addons.request_close() {
                // Unsaved work is asked about first (see `close_question`);
                // the next close request comes here again.
                let questions = self.addons.close_questions();
                if !questions.is_empty() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    self.close_questions = Some(questions);
                }
            }
        }
        if self.closing && self.addons.can_close() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let Some(questions) = self.close_questions.clone() else { return };
        let sub = self.sub_text();
        let mut answer = None;
        egui::Window::new(tr("shell.close.title"))
            .id(egui::Id::new("close-the-app"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                if self.closing {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(tr("shell.close.closing"));
                    });
                    return;
                }
                for q in &questions {
                    ui.label(RichText::new(q).color(sub));
                }
                ui.horizontal(|ui| {
                    use crate::widgets::parts::{outline_button, primary_button};
                    if primary_button(ui, tr("shell.close.close"), true).clicked() {
                        answer = Some(true);
                    }
                    if outline_button(ui, tr("shell.close.cancel"), true).clicked() {
                        answer = Some(false);
                    }
                });
            });
        match answer {
            Some(true) => {
                self.addons.close();
                self.closing = true;
                ctx.request_repaint();
            }
            Some(false) => self.close_questions = None,
            None => {}
        }
    }

    /// The classic menu bar: File, View, Help.
    fn menu_bar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        egui::TopBottomPanel::top("menu")
            .frame(egui::Frame::new().fill(self.theme().page).inner_margin(egui::Margin::symmetric(4, 2)))
            .show(ctx, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    ui.menu_button(tr("shell.menu.file"), |ui| {
                        if ui.add(egui::Button::new(tr("shell.run.title")).shortcut_text(ui.ctx().format_shortcut(&RUN_NEW_TASK))).clicked() {
                            self.run_dialog.get_or_insert_with(String::new);
                            ui.close();
                        }
                        if ui.button(Core::Settings.label()).clicked() {
                            self.page = Page::Core(Core::Settings);
                            ui.close();
                        }
                        ui.separator();
                        if ui.button(tr("shell.menu.exit")).clicked() {
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                    ui.menu_button(tr("shell.menu.view"), |ui| {
                        if ui.button(tr("shell.menu.refreshNow")).clicked() {
                            self.refresh_now();
                            ui.close();
                        }
                        ui.menu_button(tr("shell.menu.updateSpeed"), |ui| {
                            for (i, (label, _)) in SPEEDS.iter().enumerate() {
                                let mark = if self.settings.speed == i { "\u{2022} " } else { "   " };
                                if ui.button(format!("{mark}{}", tr(label))).clicked() {
                                    self.set_speed(i);
                                    ui.close();
                                }
                            }
                        });
                        let mut top = self.settings.always_on_top;
                        if ui.checkbox(&mut top, tr("shell.menu.alwaysOnTop")).changed() {
                            self.settings.always_on_top = top;
                            self.settings.save();
                        }
                        let mut dark = self.settings.dark;
                        if ui.checkbox(&mut dark, tr("shell.menu.darkMode")).changed() {
                            self.settings.set_dark(dark);
                            self.settings.save();
                        }
                    });
                    if self.page == Page::Core(Core::Performance) {
                        let histories = Histories { cpu: &self.cpu_hist, mem: &self.mem_hist, perf: &self.ph };
                        let processes = ProcessInputs::new(&self.signatures, &*self.actions);
                        let ctx = PageCtx { settings: &self.settings, snapshot: &self.snap, histories, system: &*self.system, processes, availability: self.availability };
                        self.pages.performance.menu(ui, &ctx, actions);
                    }
                    // An add-on's own menu, when it belongs in the menu bar.
                    if let Page::Addon(id) = self.page {
                        let mut page = PageContext::new(&self.settings, &self.snap);
                        self.addons.menu_bar_menu(id, ui, &mut page);
                        actions.append(&mut page.actions);
                    }
                    ui.menu_button(tr("shell.menu.help"), |ui| {
                        ui.label("Ultimate PC Manager");
                        ui.label(RichText::new(tr("shell.menu.tagline")).color(self.sub_text()));
                    });
                });
            });
    }

    fn nav_panel(&mut self, ctx: &egui::Context) {
        let theme = self.theme();
        let fill = theme.sidebar;
        let line = theme.line;
        egui::SidePanel::left("nav")
            .exact_width(210.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(fill).inner_margin(egui::Margin { left: 14, right: 14, top: 10, bottom: 8 }).stroke(Stroke::new(1.0, line)))
            .show(ctx, |ui| {
                // Bottom first: Settings, and the logo above it.
                egui::TopBottomPanel::bottom("nav_bottom")
                    .frame(egui::Frame::new().fill(fill))
                    .show_inside(ui, |ui| {
                        logo(ui);
                        ui.add_space(14.0);
                        let p = Page::Core(Core::Settings);
                        let label = page_name(&self.addons, p);
                        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                        let ink = nav_entry_back(ui, r, self.page == p, resp.hovered());
                        self.page_icon(ui.painter(), Pos2::new(r.left() + 12.0, r.center().y), p, ink);
                        let font = fitting_font(ui, label, 13.0, r.width() - 28.0);
                        ui.painter().text(Pos2::new(r.left() + 26.0, r.center().y), egui::Align2::LEFT_CENTER, label, font, ink);
                        let selected = self.page == p;
                        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, label));
                        if resp.clicked() {
                            self.page = p;
                        }
                    });
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    // The core first, then an "Add-ons" heading and the add-ons that are on.
                    for item in nav_items(&self.addons) {
                        if item.heading {
                            nav_heading(ui, tr("shell.nav.addons"));
                        }
                        self.nav_item(ui, item.page, item.name);
                    }
                });
            });
    }

    fn nav_item(&mut self, ui: &mut Ui, p: Page, name: &str) {
        let selected = self.page == p || (self.page == Page::Addon(SYSTEM_REPORT) && p == Page::Core(Core::SystemInfo));
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 41.6), Sense::click());
        let ink = nav_entry_back(ui, rect.shrink2(vec2(0.0, 4.0)), selected, resp.hovered());
        let painter = ui.painter();
        let c = Pos2::new(rect.left() + 12.0, rect.center().y);
        self.page_icon(painter, c, p, ink);
        painter.text(
            Pos2::new(rect.left() + 35.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            name,
            egui::FontId::proportional(13.0),
            ink,
        );
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, name));
        let resp = resp.on_hover_text(name);
        if resp.clicked() {
            self.page = p;
            match p {
                Page::Core(Core::Services) if !self.pages.services.is_loaded() => self.reload_services(),
                Page::Core(Core::Startup) if !self.pages.startup.is_loaded() => self.reload_startup(),
                _ => {}
            }
        }
    }

    /// The status line: health dot, process count, IP address and
    /// sample counter on the left; on the right, the area where the add-ons
    /// that are on draw their controls.
    fn status_bar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let s = &self.snap;
        let paused = self.settings.interval_ms() == 0;
        let providers = ProviderState::of(s);
        let shown = self.message.as_ref().and_then(|(m, at)| Some((m, MESSAGE_SHOWN_FOR.checked_sub(at.elapsed()).filter(|left| !left.is_zero())?)));
        let msg = shown.map(|(m, left)| {
            // A frame when the message goes, not at the next sample.
            ctx.request_repaint_after(left);
            m.clone()
        });
        // Settings › Add-ons keeps its status line here while it is open.
        let note = (self.page == Page::Core(Core::Settings) && self.pages.settings.showing_addons())
            .then(|| crate::addons::overview::Overview::of(&self.addons, None).status());
        let theme = self.theme();
        let [state, procs, ip, generation] = status_parts(paused, providers, s.procs.len(), &local_ip(), s.seq);
        let mut page = PageContext::new(&self.settings, &self.snap);
        let addons = &mut self.addons;
        egui::TopBottomPanel::bottom("status")
            .exact_height(44.0)
            .frame(egui::Frame::new().fill(theme.panel).inner_margin(egui::Margin::symmetric(16, 0)).stroke(Stroke::new(1.0, theme.line)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, health_colour(&theme, paused, providers));
                    let words = |text: String, color: Color32| RichText::new(text).font(theme.fonts.label.clone()).color(color);
                    let dot = " \u{00b7} ";
                    let gap = ui.spacing().item_spacing.x;
                    ui.add_space(gap);
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.label(words(format!("{state}{dot}{procs}{dot}"), theme.label));
                    ui.label(words(ip, theme.link));
                    ui.label(words(format!("{dot}{generation}"), theme.label));
                    if let Some(m) = msg {
                        ui.label(words(format!("{dot}{m}"), theme.link));
                    } else if let Some(n) = note {
                        ui.label(words(format!("{dot}{n}"), theme.label));
                    }
                    // The areas of the add-ons that are on, right to left.
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        addons.status_bar_areas(ui, &mut page);
                    });
                });
            });
        actions.append(&mut page.actions);
    }

    /// A page's icon: the core's from the shared set, an add-on's its own.
    /// The page's icon from `assets/icons`; a page without one (a test
    /// add-on) gets a plain square outline in `ink`.
    pub fn page_icon(&self, painter: &egui::Painter, center: Pos2, page: Page, ink: Color32) {
        if !crate::widgets::icons::draw(painter, center, page.id()) {
            crate::widgets::plain_icon(painter, center, ink);
        }
    }

    /// The page of a migrated add-on: the app's header, then the add-on
    /// draws the rest through the host.
    fn addon_page(&mut self, ui: &mut Ui, id: &str, actions: &mut Vec<Action>) {
        if id == SYSTEM_REPORT {
            self.report_header(ui, page_name(&self.addons, self.page), actions);
        } else {
            self.addon_header(ui, id, actions);
        }
        let mut page = PageContext::new(&self.settings, &self.snap);
        let addons = &mut self.addons;
        Self::page_body(ui, |ui| {
            addons.ui(id, ui, &mut page);
        });
        actions.append(&mut page.actions);
    }

    fn report_header(&mut self, ui: &mut Ui, title: &str, actions: &mut Vec<Action>) {
        let (label, action) = if self.page == Page::Addon(SYSTEM_REPORT) {
            (tr("systemReport.back"), Action::OpenCore(Core::SystemInfo))
        } else {
            (tr("systemReport.generate"), Action::OpenPage(SYSTEM_REPORT))
        };
        // Keep the action on its own line when the standard controls need the space.
        let compact = ui.available_width() < 850.0;
        let mut clicked = false;
        self.header_with(ui, title, None, |_, ui| {
            if !compact {
                clicked = crate::widgets::parts::header_button(ui, label, true).clicked();
            }
        });
        if compact {
            clicked = crate::widgets::parts::header_button(ui, label, true).clicked();
            ui.add_space(10.0);
        }
        if clicked {
            actions.push(action);
        }
    }

    fn addon_header(&mut self, ui: &mut Ui, id: &str, actions: &mut Vec<Action>) {
        // The add-on's own menu, if it has one, sits in the header.
        let subtitle = self.addons.subtitle(id);
        self.header_with(ui, page_name(&self.addons, self.page), subtitle, |app, ui| {
            let mut page = PageContext::new(&app.settings, &app.snap);
            app.addons.header_menu(id, ui, &mut page);
            app.addons.header_status(id, ui, &mut page);
            actions.append(&mut page.actions);
        });
    }

    pub fn header(&mut self, ui: &mut Ui, title: &str) {
        self.header_with(ui, title, None, |_, _| {});
    }

    /// The header: the title, then `subtitle` next to it, with `extra`
    /// drawn right to left after Refresh and "+ Run new task" (an add-on's
    /// menu and status).
    fn header_with(&mut self, ui: &mut Ui, title: &str, subtitle: Option<&str>, mut extra: impl FnMut(&mut Self, &mut Ui)) {
        let (mut refresh, mut run) = (false, false);
        ui.horizontal(|ui| {
            crate::core_page::page_title(ui, self.page.id(), title);
            if let Some(sub) = subtitle {
                ui.label(RichText::new(sub).color(ui.visuals().weak_text_color()));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                refresh = refresh_button(ui).clicked();
                run = crate::widgets::run_task_button(ui).clicked();
                extra(self, ui);
            });
        });
        if refresh {
            self.refresh_now();
        }
        if run {
            self.run_dialog = Some(String::new());
        }
        ui.add_space(10.0);
    }

    /// The common question before turning off an add-on that holds
    /// unsaved work (see [`AddonHost::off_question`]): Save, Discard or
    /// Cancel; the answer is saved when the add-on turned off.
    fn off_question(&mut self, ctx: &egui::Context) {
        let Some(q) = self.addons.off_question() else { return };
        if let Some(answer) = Self::ask_unsaved(ctx, &tf("shell.unsaved.turnOff", &[("name", &q.name)]), q.question) {
            if self.addons.answer_off(answer) {
                self.save_addons();
            }
        }
    }

    /// Closing the window (X, File › Exit, Alt+F4) while an add-on holds
    /// unsaved work: the close is held back and the same question is asked
    /// (see [`AddonHost::request_close`]); the window closes once every
    /// such add-on saved or discarded its work.
    fn close_question(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.addons.request_close() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let Some(q) = self.addons.close_save_question() else { return };
        let title = tf("shell.unsaved.title", &[("name", &q.name)]);
        if let Some(answer) = Self::ask_unsaved(ctx, &title, q.question) {
            if self.addons.answer_close(answer) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// The common Save / Discard / Cancel modal; the button clicked.
    fn ask_unsaved(ctx: &egui::Context, title: &str, question: &str) -> Option<crate::addons::OffAnswer> {
        let mut answer = None;
        egui::Modal::new(egui::Id::new("addon-off-question")).show(ctx, |ui| {
            ui.set_max_width(400.0);
            ui.label(RichText::new(title).strong());
            ui.add_space(4.0);
            ui.label(question);
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                use crate::widgets::parts::{outline_button, primary_button};
                for (choice, key) in crate::addons::OFF_ANSWERS.iter().rev() {
                    let word = tr(key);
                    // Save is the main action; Discard and Cancel are outlined.
                    let button = if *choice == crate::addons::OffAnswer::Save { primary_button(ui, word, true) } else { outline_button(ui, word, true) };
                    if button.clicked() {
                        answer = Some(*choice);
                    }
                }
            });
        });
        answer
    }

    fn dialogs(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if let Some(rx) = &self.run_admin_pending {
            match rx.try_recv() {
                Ok(Err(e)) => {
                    self.run_admin_pending = None;
                    // The dialog comes back with the typed text and the reason.
                    if let Some(text) = self.run_admin_text.take() {
                        self.run_dialog = Some(text);
                        self.run_dialog_error = Some(e.clone());
                    }
                    self.say(e);
                }
                Ok(Ok(())) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.run_admin_pending = None;
                    self.run_admin_text = None;
                    self.run_dialog_admin = false; // elevation is asked for each task
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        if let Some(mut text) = self.run_dialog.take() {
            let mut open = true;
            let mut done = false;
            egui::Window::new(tr("shell.run.title"))
                .id(egui::Id::new("run-new-task"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.label(tr("shell.run.prompt"));
                    let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(380.0).hint_text("notepad"));
                    if r.changed() {
                        self.run_dialog_error = None;
                    }
                    if let Some(why) = &self.run_dialog_error {
                        ui.colored_label(ui.visuals().error_fg_color, why);
                    }
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if !r.has_focus() && !enter {
                        r.request_focus();
                    }
                    if self.actions.offers_run_as_admin() {
                        ui.checkbox(&mut self.run_dialog_admin, tr("shell.run.admin"));
                    }
                    ui.horizontal(|ui| {
                        if ui.button(tr("shell.run.ok")).clicked() || enter {
                            done = true;
                        }
                        if ui.button(tr("shell.run.cancel")).clicked() {
                            open = false;
                        }
                    });
                });
            if done && self.run_dialog_admin && self.actions.offers_run_as_admin() {
                // The permission prompt waits for the user: off the UI thread.
                let (tx, rx) = std::sync::mpsc::channel();
                let system = self.actions.clone();
                let cmdline = text.clone();
                let ctx = ctx.clone();
                let spawned = std::thread::Builder::new().name("run-as-admin".into()).spawn(move || {
                    let _ = tx.send(system.run_new_task_as_admin(&cmdline));
                    ctx.request_repaint();
                });
                match spawned {
                    Ok(_) => {
                        self.run_admin_pending = Some(rx);
                        self.run_admin_text = Some(text.clone());
                        self.run_dialog_error = None;
                        self.say(tf("shell.run.asking", &[("name", &text.trim())]));
                    }
                    Err(e) => self.say(e.to_string()),
                }
            } else if done {
                match self.actions.run_new_task(&text) {
                    Ok(()) => {
                        self.run_dialog_error = None;
                        self.say(tf("shell.run.started", &[("name", &text.trim())]));
                    }
                    Err(e) => {
                        // The dialog stays open with the reason, to edit and try again.
                        self.run_dialog_error = Some(e.clone());
                        self.run_dialog = Some(text);
                        self.say(e);
                    }
                }
            } else if open {
                self.run_dialog = Some(text);
            }
            if self.run_dialog.is_none() {
                self.run_dialog_error = None;
                if self.run_admin_pending.is_none() {
                    self.run_dialog_admin = false; // elevation is asked for each task
                }
            }
        }
        let processes = ProcessInputs::new(&self.signatures, &*self.actions);
        let histories = Histories { cpu: &self.cpu_hist, mem: &self.mem_hist, perf: &self.ph };
        let page_ctx = PageCtx { settings: &self.settings, snapshot: &self.snap, histories, system: &*self.system, processes, availability: self.availability };
        self.pages.windows(ctx, &page_ctx, actions);
    }

    /// Closes every File activity window, stopping their traces (on exit).
    pub fn close_file_activity(&mut self) {
        self.pages.processes.close_file_activity();
    }

    /// Restart on the shell's Windows Explorer: the system call (which waits
    /// up to several seconds) runs on a worker thread; the status bar says
    /// how it went on a later frame ([`crate::page_processes::ProcessesPage::watch_restart`]).
    fn restart_explorer(&mut self, ctx: &egui::Context, pid: u32) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        let system = self.actions.clone();
        let spawned = std::thread::Builder::new().name("restart-explorer".into()).spawn(move || {
            let _ = tx.send(system.restart_explorer(pid));
            ctx.request_repaint();
        });
        match spawned {
            Ok(_) => self.pages.processes.watch_restart(rx),
            Err(_) => self.say(tr(crate::platform::EXPLORER_NOT_RESTARTED)),
        }
    }

    /// Runs `call` on each of `pids` and says how it went: what was `done`
    /// to the process by name for one, to N processes for several, or the
    /// first failure.
    fn each_process(&mut self, pids: &[u32], done: Done, call: impl Fn(u32) -> Result<(), String>) {
        let failed: Vec<String> = pids.iter().filter_map(|&pid| call(pid).err()).collect();
        match failed.into_iter().next() {
            Some(e) => self.say(e),
            None => match pids {
                [pid] => {
                    let name = self.snap.procs.iter().find(|p| p.pid == *pid).map_or_else(|| pid.to_string(), |p| p.name.clone());
                    self.say(done.one(&name))
                }
                _ => self.say(done.many(pids.len() as u64)),
            },
        }
        self.sampler.refresh();
    }

    /// "Turn it off": Hide Microsoft Services and Processes goes off and
    /// Processes shows the process asked for.
    pub fn show_microsoft_and_go(&mut self) {
        if let Some(pid) = self.pages.processes.ask_show_microsoft.take() {
            self.settings.hide_microsoft = false;
            self.go_to_process(pid);
        }
    }

    /// Go to service(s): opens Services filtered to the PID of the host
    /// `pid`, with `service` or the host's first service selected.
    fn go_to_services(&mut self, pid: u32, service: Option<String>) {
        let first = || self.snap.services.get(&pid).and_then(|v| v.first()).map(|s| s.name.clone());
        self.pages.services.show(service.or_else(first), pid.to_string());
        self.reload_services();
        self.page = Page::Core(Core::Services);
    }

    /// A Process View item: the saved options toggle here; the page keeps
    /// the open rows and the exited processes.
    pub(crate) fn apply_process_view(&mut self, item: ProcView) {
        match item {
            ProcView::Tree => {
                self.settings.process_tree = !self.settings.process_tree;
                self.settings.save();
            }
            ProcView::Smooth => {
                self.settings.smooth_cpu = !self.settings.smooth_cpu;
                self.settings.save();
            }
            ProcView::ShowExited => {
                self.settings.show_exited = !self.settings.show_exited;
                if !self.settings.show_exited {
                    self.pages.processes.drop_exited();
                }
                self.settings.save();
            }
            ProcView::ExpandAll => self.pages.processes.expand_all(&self.snap.procs, self.snap.services.keys().copied()),
            ProcView::CollapseAll => self.pages.processes.collapse_all(),
        }
    }

    /// What the Processes page asked to change in the settings.
    fn apply_processes_change(&mut self, change: ProcessesChange) {
        match change {
            ProcessesChange::Table(layout) => self.settings.process_table = layout,
            ProcessesChange::InspectorWidth(width) => self.settings.process_table.inspector_width = width,
            ProcessesChange::FileActivityWidth(width) => self.settings.process_table.file_activity_width = width,
            ProcessesChange::EfficiencyAskOff => {
                self.settings.ask_efficiency = false;
                self.settings.save();
            }
            ProcessesChange::ShowMicrosoft => {
                self.show_microsoft_and_go();
                self.settings.save();
            }
        }
    }

    /// Opens Processes on `pid`: clears the search so the process is
    /// listed, selects it and scrolls to it.
    fn go_to_process(&mut self, pid: u32) {
        self.pages.processes.go_to(pid);
        self.page = Page::Core(Core::Processes);
    }

    /// The processes Settings keeps out of the Processes table now.
    pub fn hide(&self) -> crate::process_view::Hide {
        crate::process_view::Hide::new(&self.settings, std::process::id(), self.signatures.microsoft())
    }

    /// Asks the signature worker about the program files of the latest
    /// snapshot (only while Hide Microsoft Services and Processes needs them).
    pub fn ask_signatures(&self) {
        if self.settings.hide_microsoft {
            self.signatures.ask(self.snap.procs.iter().map(|p| p.exe.as_str()));
        }
    }

    fn run_action(&mut self, ctx: &egui::Context, a: Action) {
        match a {
            Action::End { pid, force, tree, name } => match self.actions.end_process(pid, force, tree) {
                Ok(()) => {
                    self.say(tf("shell.notify.ended", &[("name", &name)]));
                    self.sampler.refresh();
                }
                Err(e) => self.say(e),
            },
            Action::EndMany { pids, force, tree } => {
                // Every one is tried; the first failure is said.
                let system = self.actions.clone();
                let failed: Vec<String> = pids.iter().filter_map(|&pid| system.end_process(pid, force, tree).err()).collect();
                match failed.into_iter().next() {
                    None => self.say(tn("shell.notify.endedMany", pids.len() as u64, &[])),
                    Some(e) => self.say(e),
                }
                self.sampler.refresh();
            }
            Action::Priority(pid, p) => match self.actions.set_priority(pid, p) {
                Ok(()) => self.say(tf("shell.notify.priority", &[("priority", &p)])),
                Err(e) => self.say(e),
            },
            Action::OpenLocation(path) => {
                if let Err(e) = self.actions.open_file_location(&path) {
                    self.say(e);
                }
            }
            Action::SearchOnline(name) => {
                let q: String = name
                    .bytes()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == b'.' || c == b'-' {
                            (c as char).to_string()
                        } else {
                            format!("%{c:02X}")
                        }
                    })
                    .collect();
                ctx.open_url(egui::OpenUrl::new_tab(format!("https://www.bing.com/search?q={q}")));
            }
            Action::Say(text) => self.say(text),
            Action::ShowInExplorer(path) => {
                if self.actions.reveal_in_explorer(&path).is_err() {
                    self.say(tr(crate::platform::REVEAL_FAILED));
                }
            }
            Action::ShowIn { addon, path } => {
                if self.addons.reveal(addon, &path) {
                    self.page = Page::of(addon);
                }
            }
            Action::ShowProcessIn { addon, pid } => {
                if self.addons.reveal_process(addon, pid) {
                    self.page = Page::of(addon);
                }
            }
            Action::OpenPage(addon) => {
                if self.addons.is_enabled(addon) {
                    self.page = Page::of(addon);
                }
            }
            Action::ManageAddon(addon) => {
                self.page = Page::Core(Core::Settings);
                self.pages.settings.open_addons(Some(addon));
            }
            Action::RecordSensors(on) => {
                // Another add-on's page asked; the host reaches the add-on
                // that records sensors, whose own Stop may queue actions.
                let mut page = PageContext::new(&self.settings, &self.snap);
                let result = self.addons.record_sensors(on, &mut page);
                let queued = page.actions;
                if let Err(why) = result {
                    self.say(why.to_string());
                }
                for a in queued {
                    self.run_action(ctx, a);
                }
            }
            Action::OpenCore(core) => self.page = Page::Core(core),
            Action::GoToProcess(pid) => {
                // A process Hide Microsoft Services and Processes keeps out
                // of the table: ask whether to turn the option off first.
                let hidden = self.snap.procs.iter().find(|p| p.pid == pid).and_then(|p| self.hide().why(p));
                if hidden == Some(crate::process_view::Hidden::Microsoft) {
                    self.pages.processes.ask_show_microsoft = Some(pid);
                } else {
                    self.go_to_process(pid);
                }
            }
            Action::UpdateSpeed(i) => self.set_speed(i),
            Action::ChangeSettings(change) => self.change_settings(change),
            Action::SetAddon(id, on) => self.set_addon(id, on),
            Action::Refresh => self.refresh_now(),
            Action::PerfSetting(change) => {
                change.apply(&mut self.settings);
                self.settings.save();
            }
            Action::ExportCsv { file_name, text } => {
                let path = match crate::platform::pick_csv(file_name) {
                    Ok(Some(path)) => path,
                    Ok(None) => return,
                    Err(why) => return self.say(crate::platform::not_shown(&why)),
                };
                // With a byte order mark, as the other exports: Excel then
                // reads the names right.
                match std::fs::write(&path, format!("\u{feff}{text}")) {
                    Ok(()) => self.say(tf("shell.notify.saved", &[("path", &path)])),
                    Err(e) => self.say(tf("shell.notify.notSaved", &[("error", &e)])),
                }
            }
            Action::Inspect(pid) => self.pages.processes.inspect(ctx, pid, &self.snap.procs),
            Action::AnalyzeWaitChain(pid) => self.pages.processes.analyze_wait_chain(ctx, pid, &self.snap.procs),
            Action::FileActivity(pid) => {
                // The administrator check runs on the click (the menu item is
                // never greyed).
                let admin = self.actions.is_admin();
                self.pages.processes.open_file_activity(ctx, pid, &self.snap.procs, admin);
            }
            Action::RestartAsAdministrator => match self.actions.restart_elevated(Core::Processes.id()) {
                // The elevated copy takes over; this one closes.
                Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                Err(e) => self.say(e),
            },
            Action::ResourceValues { percents } => {
                self.settings.process_percents = percents;
                self.settings.save();
            }
            Action::Suspend(pids) => {
                let system = self.actions.clone();
                self.each_process(&pids, Done::Suspended, |pid| system.suspend_process(pid))
            }
            Action::Resume(pids) => {
                let system = self.actions.clone();
                self.each_process(&pids, Done::Resumed, |pid| system.resume_process(pid))
            }
            Action::Efficiency(pids) => {
                let system = self.actions.clone();
                self.each_process(&pids, Done::Efficiency, |pid| system.set_efficiency(pid))
            }
            Action::Affinity(pids, mask) => {
                let system = self.actions.clone();
                self.each_process(&pids, Done::Affinity, |pid| system.set_affinity(pid, mask))
            }
            Action::ProcessView(item) => self.apply_process_view(item),
            Action::Processes(change) => self.apply_processes_change(change),
            Action::Dump { pid, name } => {
                // A full dump can take seconds: written off the UI thread,
                // taken by the Processes page.
                let (tx, rx) = std::sync::mpsc::channel();
                let ctx = ctx.clone();
                let system = self.actions.clone();
                let spawned = std::thread::Builder::new().name("memory-dump".into()).spawn(move || {
                    let _ = tx.send(system.write_dump(pid, &name, &std::env::temp_dir()));
                    ctx.request_repaint();
                });
                match spawned {
                    Ok(_) => self.pages.processes.watch_dump(rx),
                    Err(_) => self.say(process_actions::dump_failed()),
                }
            }
            Action::UacVirtualization(pids) => {
                // Every one is tried; the first refusal is said.
                if let Some(e) = pids.iter().find_map(|&pid| self.actions.toggle_uac_virtualization(pid).err()) {
                    self.say(e);
                }
            }
            Action::BringToFront(pid) => {
                if let Err(e) = self.actions.bring_to_front(pid) {
                    self.say(e);
                }
            }
            Action::Follow(pid) => self.pages.processes.follow(pid),
            Action::RestartExplorer(pid) => self.restart_explorer(ctx, pid),
            Action::GoToServices { pid, service } => self.go_to_services(pid, service),
            Action::OpenPowerOptions => {
                if let Err(e) = self.actions.open_power_options() {
                    self.say(e);
                }
            }
            Action::Copy(text) => {
                ctx.copy_text(text.clone());
                self.say(tf("shell.notify.copied", &[("text", &text)]));
            }
            Action::Service(service, what) => {
                let name = &service.name;
                match self.system.control_service(&service, what) {
                    Ok(()) => match what {
                        "start" => self.say(tf("shell.notify.serviceStarted", &[("name", name)])),
                        "stop" => self.say(tf("shell.notify.serviceStopped", &[("name", name)])),
                        "enable" => self.say(tf("shell.notify.serviceAtBoot", &[("name", name)])),
                        "disable" => self.say(tf("shell.notify.serviceNotAtBoot", &[("name", name)])),
                        _ => self.say(tf("shell.notify.serviceRestarted", &[("name", name)])),
                    },
                    Err(e) => self.say(e),
                }
                self.reload_services();
            }
            Action::Startup(id, enable) => {
                // The entry is named by its id, so a reread since the click
                // cannot change the target; a name is only for the message.
                let name = self.pages.startup.name_of(&id);
                match name {
                    Some(name) => match self.system.set_startup_enabled(&id, enable) {
                        Ok(()) => self.say(tf(if enable { "shell.notify.startupEnabled" } else { "shell.notify.startupDisabled" }, &[("name", &name)])),
                        Err(e) => self.say(e),
                    },
                    None => self.say(crate::i18n::t(crate::system_lists::STARTUP_GONE)),
                }
                self.reload_startup();
            }
            Action::ScheduledEnable(id, enable) => {
                // As for Startup: the task is named by its id; its row only
                // gives the message. A refusal leaves the list as it was.
                match self.pages.startup.scheduled_named(&id) {
                    Some(row) => match self.system.set_scheduled_enabled(&id, enable) {
                        Ok(()) => {
                            self.say(tf(if enable { "shell.notify.scheduledOn" } else { "shell.notify.scheduledOff" }, &[("name", &row.name)]));
                            self.reload_scheduled();
                        }
                        Err(e) => self.say(e),
                    },
                    None => self.say(crate::i18n::t(crate::scheduled_tasks::GONE)),
                }
            }
            Action::RunScheduled(id) => match self.pages.startup.scheduled_named(&id) {
                Some(row) => match self.system.run_scheduled(&id) {
                    Ok(()) => {
                        // What it starts, or the task itself when it names nothing.
                        let started = if row.starts.trim().is_empty() { &row.name } else { &row.starts };
                        self.say(tf("shell.notify.scheduledStarted", &[("name", started)]));
                        self.reload_scheduled();
                    }
                    Err(e) => self.say(e),
                },
                None => self.say(crate::i18n::t(crate::scheduled_tasks::GONE)),
            },
        }
    }
}

#[cfg(test)]
mod system_words;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::AddonHost;
    use crate::page_processes::{DUMP_QUESTION, SHOW_MICROSOFT_QUESTION};

    use crate::addons::fake::test_registry;
    use serde_json::json;

    #[test]
    fn facts_and_services_are_wanted_while_processes_or_an_inspector_is_shown_and_the_window_is_not_hidden() {
        let processes = Page::Core(Core::Processes);
        let summary = Page::Core(Core::Summary);
        let both = Wanted { facts: true, services: true, disks: false };
        let shown = SampleReaders::default();
        let inspector = SampleReaders { inspector_open: true, ..SampleReaders::default() };
        let hidden = |r: &SampleReaders| SampleReaders { hidden: true, ..r.clone() };
        assert_eq!(wanted_parts(processes, &shown), both, "Processes");
        assert_eq!(wanted_parts(summary, &inspector), both, "an inspector over Summary");
        assert_eq!(wanted_parts(processes, &inspector), both, "both");
        assert_eq!(wanted_parts(summary, &shown), Wanted::NONE, "a page that shows no process facts");
        assert_eq!(wanted_parts(Page::Core(Core::Users), &shown), Wanted::NONE, "Users");
        assert_eq!(wanted_parts(processes, &hidden(&shown)), Wanted::NONE, "Processes, hidden");
        assert_eq!(wanted_parts(summary, &hidden(&inspector)), Wanted::NONE, "an inspector, hidden");
    }

    #[test]
    fn the_drives_are_wanted_while_a_page_shows_them_mcp_is_on_or_an_add_on_reads_them_in_the_background() {
        use crate::addons::DiskReads;
        let disks = |page: Page, hidden: bool, mcp_on: bool, disk_reads: &DiskReads| wanted_parts(page, &SampleReaders { hidden, mcp_on, disk_reads: disk_reads.clone(), ..SampleReaders::default() }).disks;
        let summary = Page::Core(Core::Summary);
        let reader = DiskReads { pages: vec!["a-reader"], ..DiskReads::default() };
        let pending = DiskReads { background: true, ..reader.clone() };
        let tile = DiskReads { summary: true, ..reader.clone() };
        assert!(disks(Page::Core(Core::SystemInfo), false, false, &DiskReads::default()), "System Info lists the drives");
        assert!(disks(Page::Addon("a-reader"), false, false, &reader), "the page of an add-on that reads them");
        assert!(disks(summary, false, false, &tile), "a Summary tile that shows them");
        assert!(disks(summary, true, false, &pending), "an add-on that reads them in the background, also while hidden");
        assert!(disks(summary, true, true, &reader), "MCP, also while hidden");
        assert!(!disks(summary, false, false, &reader), "Summary without such a tile");
        assert!(!disks(Page::Core(Core::Processes), false, false, &tile), "a page that shows no drives");
        assert!(!disks(Page::Addon("another"), false, false, &reader), "another add-on's page");
        assert!(!disks(Page::Core(Core::SystemInfo), true, false, &tile), "System Info, hidden");
        assert!(!disks(Page::Addon("a-reader"), true, false, &tile), "the reader's page, hidden");
    }

    /// One frame of `app`'s page in a Settings-sized window; the actions
    /// it queued are run as the app runs them.
    fn page_frame(ctx: &egui::Context, app: &mut TaskApp, events: Vec<egui::Event>) -> egui::FullOutput {
        let mut actions = Vec::new();
        let out = crate::test_ui::run(ctx, (1400.0, 1600.0), events, |ui| app.draw_page(ui, &mut actions));
        for a in actions {
            app.run_action(ctx, a);
        }
        out
    }

    /// Clicks the text `word` on `app`'s page, as a user does.
    fn click_page(ctx: &egui::Context, app: &mut TaskApp, word: &str) {
        let at = crate::core_page::testing::place(&page_frame(ctx, app, vec![]), word);
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        page_frame(ctx, app, vec![egui::Event::PointerMoved(at), press(true)]);
        page_frame(ctx, app, vec![press(false)]);
    }

    #[test]
    fn on_an_italian_system_with_no_saved_choice_the_app_starts_in_italian() {
        crate::i18n::fake_system_locale(Some("it-IT"));
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        app.page = Page::Core(Core::Settings);
        let words = crate::test_ui::texts(&page_frame(&ctx, &mut app, vec![]));
        crate::i18n::fake_system_locale(None);
        crate::i18n::apply_choice("");
        assert!(words.iter().any(|w| w == "Impostazioni"), "{words:?}");
        assert!(words.iter().any(|w| w == "Velocità di aggiornamento in tempo reale"), "{words:?}");
        assert!(!words.iter().any(|w| w == "Settings"), "{words:?}");
    }

    #[test]
    fn picking_a_language_on_settings_changes_its_labels_at_once_and_saves_the_choice() {
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        app.page = Page::Core(Core::Settings);
        click_page(&ctx, &mut app, "Appearance");
        click_page(&ctx, &mut app, "System (English)");
        click_page(&ctx, &mut app, "Italiano");
        assert_eq!(app.settings.language, "it", "the choice is kept with the other settings");
        let words = crate::test_ui::texts(&page_frame(&ctx, &mut app, vec![]));
        assert!(words.iter().any(|w| w == "Lingua dell'app") && words.iter().any(|w| w == "Aspetto"), "{words:?}");
        assert!(!words.iter().any(|w| w == "Appearance"), "{words:?}");
        // A restart reads the saved choice.
        let mut again = TaskApp::headless(Settings::from_json(&app.settings.to_json()), Snapshot::default());
        again.page = Page::Core(Core::Settings);
        let words = crate::test_ui::texts(&page_frame(&ctx, &mut again, vec![]));
        crate::i18n::apply_choice("");
        assert!(words.iter().any(|w| w == "Impostazioni"), "{words:?}");
    }

    #[test]
    fn an_idle_frame_is_redrawn_at_the_update_speed_not_four_times_a_second() {
        let idle = |ms| next_repaint(ms, false);
        assert_eq!(idle(1_000), Duration::from_millis(1_000));
        assert_eq!(idle(2_000), Duration::from_millis(2_000));
        assert_eq!(idle(100), Duration::from_millis(100));
        assert_eq!(idle(0), Duration::from_millis(500), "paused keeps a slow fallback");
    }

    #[test]
    fn a_held_pointer_or_a_pending_elevated_task_is_redrawn_promptly_without_spinning() {
        for ms in [0, 100, 1_000, 5_000] {
            let wait = next_repaint(ms, true);
            assert!(wait > Duration::ZERO, "not every frame at {ms} ms: {wait:?}");
            assert!(wait <= Duration::from_millis(100), "promptly at {ms} ms: {wait:?}");
        }
    }

    #[test]
    fn the_status_line_reads_like_the_design_a_anatomy() {
        let words = |paused, providers| status_parts(paused, providers, 389, "100.90.15.31", 15).join(" · ");
        assert_eq!(words(false, ProviderState::Healthy), "Native providers healthy · 389 processes · IP 100.90.15.31 · Generation 15");
        assert_eq!(words(true, ProviderState::Healthy), "Updates paused · 389 processes · IP 100.90.15.31 · Generation 15");
        assert_eq!(words(false, ProviderState::Waiting), "Starting\u{2026} · 389 processes · IP 100.90.15.31 · Generation 15");
    }

    #[test]
    fn the_status_line_says_when_the_counters_are_degraded_or_unavailable() {
        let state = |providers| status_parts(false, providers, 389, "100.90.15.31", 15)[0].clone();
        assert_eq!(state(ProviderState::Degraded), "Native providers degraded");
        assert_eq!(state(ProviderState::Unavailable), "Native providers unavailable");
        assert_eq!(state(ProviderState::Healthy), "Native providers healthy");
    }

    /// One frame with `key` pressed (with `modifiers`), run through the
    /// app's keyboard shortcuts.
    fn press(app: &mut TaskApp, key: egui::Key, modifiers: egui::Modifiers) {
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let down = egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        crate::test_ui::run(&ctx, (400.0, 300.0), vec![down], |ui| app.shortcuts(ui.ctx()));
    }

    #[test]
    fn ctrl_n_opens_run_new_task() {
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        press(&mut app, egui::Key::N, egui::Modifiers::NONE);
        assert_eq!(app.run_dialog, None, "N alone opens nothing");
        press(&mut app, egui::Key::N, egui::Modifiers::CTRL | egui::Modifiers::COMMAND);
        assert_eq!(app.run_dialog.as_deref(), Some(""), "Ctrl+N opens an empty Run new task");
    }

    #[test]
    fn hidden_the_process_list_slows_to_the_minimized_rate_and_restoring_refreshes_it_at_once() {
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        app.follow_sample_readers(false);
        assert_eq!(app.sampler.process_interval_ms(), 0, "visible: at the update speed");
        app.follow_sample_readers(true);
        assert_eq!(app.sampler.process_interval_ms(), crate::sampler::MINIMIZED_PROCESS_MS, "hidden: every 5 s");
        assert!(!app.sampler.take_refresh(), "slowing down takes no sample");
        app.follow_sample_readers(false);
        assert_eq!(app.sampler.process_interval_ms(), 0);
        assert!(app.sampler.take_refresh(), "restored: the list is refreshed at once");
    }

    #[test]
    fn changing_the_minimized_rate_reaches_the_sampler_at_once() {
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        app.follow_sample_readers(true);
        let mut every_minute = Settings::default();
        every_minute.minimized_process_list = 3;
        app.adopt_settings(every_minute);
        app.follow_sample_readers(true);
        assert_eq!(app.sampler.process_interval_ms(), 60_000, "every 60 s");
        let mut at_the_update_speed = Settings::default();
        at_the_update_speed.minimized_process_list = 0;
        app.adopt_settings(at_the_update_speed);
        app.follow_sample_readers(true);
        assert_eq!(app.sampler.process_interval_ms(), 0, "at the update speed, hidden too");
        assert!(app.sampler.take_refresh(), "a faster rate refreshes the list at once");
        let mut mcp_on = Settings::default();
        (mcp_on.minimized_process_list, mcp_on.answer_ai_clients) = (3, true);
        app.settings = mcp_on;
        app.follow_sample_readers(true);
        assert_eq!(app.sampler.process_interval_ms(), 0, "MCP on keeps the full rate, whatever the setting says");
    }

    #[test]
    fn with_mcp_on_or_an_addon_reading_every_process_sample_the_process_list_keeps_the_update_speed() {
        use crate::addons::fake::{reader_registry, READER};
        let (addons, _) = AddonHost::for_tests_with(reader_registry(), &json!({}));
        let mut app = TaskApp::headless_with(Settings::default(), addons);
        app.follow_sample_readers(true);
        let ms = crate::sampler::MINIMIZED_PROCESS_MS;
        assert_eq!(app.sampler.process_interval_ms(), ms, "nothing reads it in the background");
        // The switch alone, without opening the endpoint.
        app.settings.answer_ai_clients = true;
        app.follow_sample_readers(true);
        assert_eq!(app.sampler.process_interval_ms(), 0, "MCP on, hidden: at the update speed");
        app.settings.answer_ai_clients = false;
        app.addons.set_settings(READER, json!({ "processes": true }));
        app.follow_sample_readers(true);
        assert_eq!(app.sampler.process_interval_ms(), 0, "an add-on that reads every process sample");
        app.addons.set_enabled(READER, false);
        app.follow_sample_readers(true);
        assert_eq!(app.sampler.process_interval_ms(), ms, "not once it is off");
    }

    #[test]
    fn f5_still_asks_for_a_new_snapshot() {
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        press(&mut app, egui::Key::F5, egui::Modifiers::NONE);
        assert!(app.sampler.refresh_requested());
        assert_eq!(app.run_dialog, None);
    }

    #[test]
    fn f5_held_down_refreshes_once_per_press() {
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let f5 = || egui::Event::Key { key: egui::Key::F5, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        crate::test_ui::run(&ctx, (400.0, 300.0), vec![f5()], |ui| app.shortcuts(ui.ctx()));
        assert!(app.sampler.take_refresh(), "the press refreshes");
        // Held down: the key repeats without a release in between.
        crate::test_ui::run(&ctx, (400.0, 300.0), vec![f5(), f5()], |ui| app.shortcuts(ui.ctx()));
        assert!(!app.sampler.refresh_requested(), "key repeats refresh nothing more");
        let up = egui::Event::Key { key: egui::Key::F5, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE };
        crate::test_ui::run(&ctx, (400.0, 300.0), vec![up, f5()], |ui| app.shortcuts(ui.ctx()));
        assert!(app.sampler.refresh_requested(), "the next press refreshes again");
    }

    #[test]
    fn ctrl_n_keeps_the_text_of_an_open_run_new_task() {
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        app.run_dialog = Some("notep".into());
        press(&mut app, egui::Key::N, egui::Modifiers::CTRL | egui::Modifiers::COMMAND);
        assert_eq!(app.run_dialog.as_deref(), Some("notep"));
    }

    #[test]
    fn column_changes_on_the_processes_page_are_saved_once_the_mouse_is_up() {
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        assert!(!app.process_table_unsaved(false), "nothing changed");
        crate::page_processes::set_column_shown(&mut app.settings.process_table, ProcCol::Pid, false);
        assert!(!app.process_table_unsaved(true), "not while a divider is dragged");
        assert!(app.process_table_unsaved(false));
        assert!(!app.process_table_unsaved(false), "saved once");
    }

    /// An add-on that notes the sequence number of each sample it gets.
    struct Tap(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

    impl crate::addons::Addon for Tap {
        fn id(&self) -> &'static str {
            "tap"
        }
        fn name(&self) -> &'static str {
            "Tap"
        }
        fn description(&self) -> &'static str {
            "Notes the samples."
        }
        fn requirements(&self) -> crate::addons::Requirements {
            Default::default()
        }
        fn consumption(&self) -> crate::addons::Consumption {
            crate::addons::Consumption { cpu: crate::addons::Declared::NONE, network: crate::addons::Declared::NONE, disk: crate::addons::Declared::NONE, when: "Never" }
        }
        fn tier(&self) -> crate::addons::Tier {
            crate::addons::Tier::Free
        }
        fn ui(&mut self, _: &mut egui::Ui, _: &mut PageContext) {}
        fn on_sample(&mut self, s: &Snapshot) {
            self.0.lock().unwrap().push(s.seq.to_string());
        }
    }

    #[test]
    fn a_new_sample_reaches_the_addons_and_then_the_processes_page() {
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let row = |name: &str, pid| crate::sampler::ProcRow { pid, name: name.into(), ..Default::default() };
        let (mut app, tx) = TaskApp::fed(Settings::default(), Snapshot::default());
        app.addons = AddonHost::for_tests_with(vec![crate::addons::Entry::Addon(Box::new(Tap(log.clone())))], &json!({ "tap": { "enabled": true } })).0;
        tx.send(Snapshot { seq: 1, procs: vec![row("ended.exe", 31), row("stays.exe", 32)], ..Default::default() }).unwrap();
        app.pull_samples();
        tx.send(Snapshot { seq: 2, procs: vec![row("stays.exe", 32)], ..Default::default() }).unwrap();
        app.pull_samples();
        assert_eq!(*log.lock().unwrap(), ["1", "2"], "each sample reaches the add-on");
        assert_eq!(app.snap.seq, 2);
        // The page was given sample 2 after sample 1: it noticed the end.
        let names = table_names(&mut app);
        assert!(names.contains(&"ended.exe".to_string()) && names.contains(&"stays.exe".to_string()), "{names:?}");
    }

    /// Runs one whole frame of `app` (its `eframe::App::update`) with the
    /// window `minimized` or not, as eframe would.
    fn whole_frame(app: &mut TaskApp, ctx: &egui::Context, minimized: bool) -> egui::FullOutput {
        let mut raw = egui::RawInput::default();
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().minimized = Some(minimized);
        let mut frame = eframe::Frame::_new_kittest();
        ctx.run(raw, |ctx| eframe::App::update(app, ctx, &mut frame))
    }

    /// The delay before the frame after `out` (`Duration::MAX` is none asked).
    fn repaint_delay(out: &egui::FullOutput) -> Duration {
        out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay)
    }

    #[test]
    fn the_frame_that_takes_a_sample_asks_for_no_extra_frame_at_once() {
        let (mut app, tx) = TaskApp::fed(Settings::default(), Snapshot::default());
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        whole_frame(&mut app, &ctx, false);
        whole_frame(&mut app, &ctx, false);
        tx.send(Snapshot { seq: 1, ..Default::default() }).unwrap();
        // As the sampler does after sending it.
        repaint_on_sample(ctx.clone())();
        let out = whole_frame(&mut app, &ctx, false);
        assert_eq!(app.snap.seq, 1, "the sample is drawn by the frame the sampler brought");
        assert!(about_the_idle_wait(repaint_delay(&out), 1_000), "then the idle wait, not a second drawing: {:?}", repaint_delay(&out));
    }

    /// `delay` is the wait of `interval_ms` a frame asked (egui takes the
    /// frame time off it).
    fn about_the_idle_wait(delay: Duration, interval_ms: u64) -> bool {
        let interval = Duration::from_millis(interval_ms);
        delay <= interval && delay > interval - Duration::from_millis(50)
    }

    #[test]
    fn a_status_message_goes_away_when_it_expires_even_at_the_slow_speed() {
        let slow = SPEEDS.iter().position(|s| s.1 == 2_000).unwrap();
        let mut settings = Settings::default();
        settings.speed = slow;
        let (mut app, _tx) = TaskApp::fed(settings, Snapshot::default());
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        whole_frame(&mut app, &ctx, false);
        whole_frame(&mut app, &ctx, false);
        app.message = Some(("Copied".into(), Instant::now() - Duration::from_millis(5_500)));
        let out = whole_frame(&mut app, &ctx, false);
        let wait = repaint_delay(&out);
        assert!(wait <= Duration::from_millis(500), "a frame when the message expires, not at the next sample: {wait:?}");
        std::thread::sleep(wait + Duration::from_millis(50));
        let gone = whole_frame(&mut app, &ctx, false);
        assert!(about_the_idle_wait(repaint_delay(&gone), 2_000), "once gone, the idle wait again: {:?}", repaint_delay(&gone));
    }

    #[test]
    fn a_minimized_window_requests_no_repaints_while_sampling_continues() {
        let (mut app, tx) = TaskApp::fed(Settings::default(), Snapshot::default());
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        // The window opens shown, then is minimized: egui follows the last
        // shown frame's repaint request with one more frame, then none.
        whole_frame(&mut app, &ctx, false);
        whole_frame(&mut app, &ctx, true);
        for seq in 1..=3 {
            tx.send(Snapshot { seq, ..Default::default() }).unwrap();
            let out = whole_frame(&mut app, &ctx, true);
            assert_eq!(app.snap.seq, seq, "sample {seq} is taken while minimized");
            assert_eq!(repaint_delay(&out), Duration::MAX, "no repaint asked after sample {seq}");
            assert!(out.shapes.is_empty(), "nothing is drawn while minimized");
        }
        let idle = whole_frame(&mut app, &ctx, true);
        assert_eq!(repaint_delay(&idle), Duration::MAX, "an idle minimized frame asks for none either");
    }

    #[test]
    fn a_screenshot_run_draws_even_while_the_window_is_hidden() {
        let (mut app, _tx) = TaskApp::fed(Settings::default(), Snapshot::default());
        app.screenshot = Some(String::from("unused.png"));
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        whole_frame(&mut app, &ctx, true);
        let out = whole_frame(&mut app, &ctx, true);
        assert!(!out.shapes.is_empty(), "the picture is the drawn frame");
    }

    #[test]
    fn samples_taken_while_minimized_reach_the_addons_and_the_histories_and_show_on_restore() {
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (mut app, tx) = TaskApp::fed(Settings::default(), Snapshot::default());
        app.addons = AddonHost::for_tests_with(vec![crate::addons::Entry::Addon(Box::new(Tap(log.clone())))], &json!({ "tap": { "enabled": true } })).0;
        app.page = Page::Core(Core::Performance);
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        whole_frame(&mut app, &ctx, false);
        for seq in 1..=3 {
            tx.send(Snapshot { seq, cpu_total: 10.0 * seq as f32, ..Default::default() }).unwrap();
            whole_frame(&mut app, &ctx, true);
        }
        assert_eq!(*log.lock().unwrap(), ["1", "2", "3"], "each sample reaches the add-on's on_sample while minimized");
        assert_eq!(app.cpu_hist.iter().copied().collect::<Vec<_>>(), [10.0, 20.0, 30.0], "and the CPU history");
        let restored = whole_frame(&mut app, &ctx, false);
        assert!(!restored.shapes.is_empty(), "restoring draws the window at once");
        assert_eq!(app.cpu_hist.len(), 3, "with the history recorded while minimized");
        assert_eq!(app.snap.seq, 3, "and the latest figures");
        assert!(repaint_delay(&restored) < Duration::MAX, "shown again, frames follow the update speed");
    }

    #[test]
    fn a_sample_is_handled_in_the_order_the_spec_names() {
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (mut app, tx) = TaskApp::fed(Settings::default(), Snapshot::default());
        app.addons = AddonHost::for_tests_with(vec![crate::addons::Entry::Addon(Box::new(Tap(log.clone())))], &json!({ "tap": { "enabled": true } })).0;
        app.pages.trace = Some(log.clone());
        tx.send(Snapshot { seq: 1, ..Default::default() }).unwrap();
        app.pull_samples();
        assert_eq!(
            *log.lock().unwrap(),
            ["1", "pages Performance", "pages AppHistory", "pages ProcessTracking", "pages Summary", "pages Last"],
            "the add-ons first, then the pages in the order of their slots"
        );
        assert_eq!(app.cpu_hist.len(), 1, "the short histories are filled between the Performance and App history slots");
    }

    #[test]
    fn a_settings_change_applies_only_what_its_page_changed() {
        use crate::page_perf::PerfSetting;
        use crate::page_processes::ProcessesChange;
        let ctx = egui::Context::default();
        let start = Settings::default();
        let mut colours = start.clone();
        colours.cpu_color = [1, 2, 3];
        let queue = || {
            vec![
                Action::ChangeSettings(crate::settings::SettingsChange::new(&start, colours.clone())),
                Action::PerfSetting(PerfSetting::Logical(false)),
                Action::Processes(ProcessesChange::InspectorWidth(321.0)),
                Action::ResourceValues { percents: true },
            ]
        };
        for reversed in [false, true] {
            let mut actions = queue();
            if reversed {
                actions.reverse();
            }
            let mut app = TaskApp::headless(start.clone(), Snapshot::default());
            for a in actions {
                app.run_action(&ctx, a);
            }
            let s = &app.settings;
            assert_eq!(s.cpu_color, [1, 2, 3], "the page's own change (reversed: {reversed})");
            assert!(!s.perf_logical, "Performance's change (reversed: {reversed})");
            assert_eq!(s.process_table.inspector_width, 321.0, "Processes' change (reversed: {reversed})");
            assert!(s.process_percents, "Resource values (reversed: {reversed})");
        }
    }

    #[test]
    fn a_settings_change_keeps_the_add_on_choices_made_in_the_same_frame() {
        let ctx = egui::Context::default();
        let start = Settings::default();
        let mut colours = start.clone();
        colours.cpu_color = [1, 2, 3];
        let mut app = TaskApp::headless(start.clone(), Snapshot::default());
        app.settings.addons = json!({ "tap": { "enabled": false } });
        app.run_action(&ctx, Action::ChangeSettings(crate::settings::SettingsChange::new(&start, colours)));
        assert_eq!(app.settings.cpu_color, [1, 2, 3]);
        assert_eq!(app.settings.addons, json!({ "tap": { "enabled": false } }));
    }

    #[test]
    fn processes_keeps_its_selection_and_search_while_another_page_is_shown() {
        let (mut app, _tx) = TaskApp::fed(Settings::default(), Snapshot { procs: vec![crate::sampler::ProcRow { pid: A, name: "alpha.exe".into(), ..Default::default() }, crate::sampler::ProcRow { pid: B, name: "beta.exe".into(), ..Default::default() }], ..Default::default() });
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let frame = |app: &mut TaskApp| crate::test_ui::texts(&crate::test_ui::run(&ctx, (1400.0, 900.0), vec![], |ui| app.draw_page(ui, &mut Vec::new())));
        app.page = Page::Core(Core::Processes);
        app.pages.processes.go_to(B);
        app.pages.processes.search = "bet".into();
        frame(&mut app);
        app.page = Page::Core(Core::Settings);
        frame(&mut app);
        frame(&mut app);
        app.page = Page::Core(Core::Processes);
        let shown = frame(&mut app);
        assert_eq!(app.pages.processes.selected.single(), Some(B), "the selection survives the other page");
        assert_eq!(app.pages.processes.search, "bet", "so does the search");
        assert!(shown.iter().any(|t| t == "beta.exe") && !shown.iter().any(|t| t == "alpha.exe"), "and the page shows them again: {shown:?}");
    }

    #[test]
    fn each_frame_tells_the_sampler_the_parts_the_shown_page_and_inspectors_read() {
        let me = crate::sampler::ProcRow { pid: std::process::id(), name: "tests.exe".into(), ..Default::default() };
        let mut app = TaskApp::headless(Settings::default(), Snapshot { procs: vec![me], ..Default::default() });
        app.page = Page::Core(Core::Summary);
        app.follow_sample_readers(false);
        assert_eq!(app.sampler.wanted(), Wanted::NONE, "Summary");
        app.page = Page::Core(Core::Processes);
        app.follow_sample_readers(false);
        let processes = Wanted { facts: true, services: true, ..Wanted::NONE };
        assert_eq!(app.sampler.wanted(), processes, "Processes");
        app.follow_sample_readers(true);
        assert_eq!(app.sampler.wanted(), Wanted::NONE, "Processes, window hidden");
        app.page = Page::Core(Core::Summary);
        app.run_action(&egui::Context::default(), Action::Inspect(std::process::id()));
        app.follow_sample_readers(false);
        assert_eq!(app.sampler.wanted(), processes, "an inspector over Summary");
    }

    #[test]
    fn each_frame_wants_the_drives_while_mcp_is_on_or_an_add_on_reads_them() {
        use crate::addons::fake::{reader_registry, READER};
        let (addons, _) = AddonHost::for_tests_with(reader_registry(), &json!({}));
        let mut app = TaskApp::headless_with(Settings::default(), addons);
        app.page = Page::Core(Core::Summary);
        app.follow_sample_readers(true);
        assert!(!app.sampler.wanted().disks, "nothing reads them");
        app.settings.answer_ai_clients = true;
        app.follow_sample_readers(true);
        assert!(app.sampler.wanted().disks, "MCP is on");
        app.settings.answer_ai_clients = false;
        app.addons.set_settings(READER, json!({ "background": true }));
        app.follow_sample_readers(true);
        assert!(app.sampler.wanted().disks, "an add-on reads them in the background, also while hidden");
        app.addons.set_settings(READER, json!({}));
        app.follow_sample_readers(true);
        assert!(!app.sampler.wanted().disks, "nothing reads them while hidden");
        app.follow_sample_readers(false);
        assert!(!app.sampler.wanted().disks, "Summary without a tile that shows them");
        app.addons.set_settings(READER, json!({ "summary": true }));
        app.follow_sample_readers(false);
        assert!(app.sampler.wanted().disks, "a Summary tile that shows them");
        app.addons.set_settings(READER, json!({}));
        app.page = Page::Addon(READER);
        app.follow_sample_readers(false);
        assert!(app.sampler.wanted().disks, "the reader's page");
        app.addons.set_enabled(READER, false);
        app.follow_sample_readers(false);
        assert!(!app.sampler.wanted().disks, "not once it is off");
    }

    #[test]
    fn inspect_opens_one_inspector_window_per_process() {
        let me = crate::sampler::ProcRow { pid: std::process::id(), name: "tests.exe".into(), ..Default::default() };
        let mut app = TaskApp::headless(Settings::default(), Snapshot { procs: vec![me], ..Default::default() });
        let ctx = egui::Context::default();
        app.run_action(&ctx, Action::Inspect(std::process::id()));
        app.run_action(&ctx, Action::Inspect(std::process::id()));
        assert_eq!(app.pages.processes.inspectors.iter().map(|i| i.pid).collect::<Vec<_>>(), [std::process::id()], "inspecting it again opens no second window");
    }

    #[test]
    fn analyze_wait_chain_opens_one_window_per_process() {
        let me = crate::sampler::ProcRow { pid: std::process::id(), name: "tests.exe".into(), ..Default::default() };
        let mut app = TaskApp::headless(Settings::default(), Snapshot { procs: vec![me], ..Default::default() });
        let ctx = egui::Context::default();
        app.run_action(&ctx, Action::AnalyzeWaitChain(std::process::id()));
        app.run_action(&ctx, Action::AnalyzeWaitChain(std::process::id()));
        assert_eq!(app.pages.processes.wait_chains.iter().map(|w| w.pid).collect::<Vec<_>>(), [std::process::id()], "analysing it again opens no second window");
    }

    #[test]
    fn file_activity_opens_one_window_per_process_and_starts_no_trace_without_administrator_rights() {
        let me = crate::sampler::ProcRow { pid: std::process::id(), name: "tests.exe".into(), ..Default::default() };
        let mut app = TaskApp::headless(Settings::default(), Snapshot { procs: vec![me], ..Default::default() });
        let ctx = egui::Context::default();
        app.recording().set_admin(false);
        app.run_action(&ctx, Action::FileActivity(std::process::id()));
        app.run_action(&ctx, Action::FileActivity(std::process::id()));
        assert_eq!(app.pages.processes.file_activity.iter().map(|w| w.pid).collect::<Vec<_>>(), [std::process::id()], "asking again opens no second window");
        assert!(!app.pages.processes.file_activity[0].tracing(), "the admin check runs on click; the seam says not elevated, no trace");
        // Closing the app stops every trace with its window.
        app.close_file_activity();
        assert!(app.pages.processes.file_activity.is_empty());
    }

    #[test]
    fn the_pages_are_drawn_with_the_add_on_contexts_value() {
        use crate::availability::{Availability, SystemFacility};
        let without = Availability::everything_without(&[SystemFacility::ProcessControl]);
        let (host, _) = AddonHost::for_tests_having(crate::addons::registry(), &serde_json::json!({}), without);
        let (_, rx) = std::sync::mpsc::channel();
        let app = TaskApp::recording_build(Settings::default(), Sampler::detached(rx), host);
        assert_eq!(app.availability, without, "one value for the pages and the add-ons");
    }

    // ---- Process actions through the system-actions seam ----

    const A: u32 = 4_000_000_001;
    const B: u32 = 4_000_000_002;
    const C: u32 = 4_000_000_003;

    /// A headless app listing alpha.exe, beta.exe and gamma.exe (made-up
    /// PIDs no real process has), nothing said and no refresh asked yet.
    fn app_with_three_processes() -> TaskApp {
        use crate::sampler::ProcRow;
        let row = |pid, name: &str| ProcRow { pid, name: name.into(), ..Default::default() };
        let procs = vec![row(A, "alpha.exe"), row(B, "beta.exe"), row(C, "gamma.exe")];
        let app = TaskApp::headless(Settings::default(), Snapshot { procs, ..Default::default() });
        app.sampler.take_refresh();
        app
    }

    fn said(app: &TaskApp) -> Option<String> {
        app.message.as_ref().map(|(m, _)| m.clone())
    }

    fn refreshed(app: &TaskApp) -> bool {
        app.sampler.refresh_requested()
    }

    fn end(pid: u32, force: bool, tree: bool, name: &str) -> Action {
        Action::End { pid, force, tree, name: name.into() }
    }

    #[test]
    fn ending_a_process_says_ended_with_its_name_and_refreshes() {
        use crate::system_actions::Request;
        let ctx = egui::Context::default();
        let mut app = app_with_three_processes();
        app.run_action(&ctx, end(A, false, false, "alpha.exe"));
        assert_eq!(said(&app).as_deref(), Some("Ended alpha.exe"));
        assert!(refreshed(&app));
        assert_eq!(app.recording().requests(), [Request::End { pid: A, force: false, tree: false }]);
    }

    #[test]
    fn force_quit_and_end_tree_ask_the_system_for_exactly_that() {
        use crate::system_actions::Request;
        let ctx = egui::Context::default();
        let mut app = app_with_three_processes();
        app.run_action(&ctx, end(A, true, false, "alpha.exe"));
        app.run_action(&ctx, end(B, false, true, "beta.exe"));
        assert_eq!(
            app.recording().requests(),
            [Request::End { pid: A, force: true, tree: false }, Request::End { pid: B, force: false, tree: true }]
        );
    }

    #[test]
    fn a_process_that_cannot_be_ended_says_why_and_does_not_refresh() {
        use crate::system_actions::Request;
        let ctx = egui::Context::default();
        let mut app = app_with_three_processes();
        app.recording().fail(Request::End { pid: A, force: false, tree: false }, "Access is denied.");
        app.run_action(&ctx, end(A, false, false, "alpha.exe"));
        assert_eq!(said(&app).as_deref(), Some("Access is denied."));
        assert!(!refreshed(&app));
    }

    #[test]
    fn ending_many_processes_says_how_many_were_ended_and_refreshes() {
        use crate::system_actions::Request;
        let ctx = egui::Context::default();
        let mut app = app_with_three_processes();
        app.run_action(&ctx, Action::EndMany { pids: vec![A, B, C], force: true, tree: true });
        assert_eq!(said(&app).as_deref(), Some("Ended 3 processes"));
        assert!(refreshed(&app));
        let ended = |pid| Request::End { pid, force: true, tree: true };
        assert_eq!(app.recording().requests(), [ended(A), ended(B), ended(C)]);
    }

    #[test]
    fn ending_many_tries_every_process_and_reports_the_first_failure() {
        use crate::system_actions::Request;
        let ctx = egui::Context::default();
        let mut app = app_with_three_processes();
        let ended = |pid| Request::End { pid, force: false, tree: false };
        app.recording().fail(ended(A), "Access is denied.");
        app.recording().fail(ended(B), "The process was not found.");
        app.run_action(&ctx, Action::EndMany { pids: vec![A, B, C], force: false, tree: false });
        assert_eq!(said(&app).as_deref(), Some("Access is denied."), "the first failure, in the order of the pids");
        assert!(refreshed(&app));
        assert_eq!(app.recording().requests(), [ended(A), ended(B), ended(C)], "a failure does not stop the rest");
    }

    /// What every "each process" action says: "<done> <name>" for one
    /// process, "<done> N processes" for several, the first failure when any
    /// failed (every process is tried); the table is refreshed each time.
    fn each_process_action_reports(action: fn(Vec<u32>) -> Action, request: fn(u32) -> crate::system_actions::Request, done: &str) {
        let ctx = egui::Context::default();
        let mut app = app_with_three_processes();
        app.run_action(&ctx, action(vec![B]));
        assert_eq!(said(&app), Some(format!("{done} beta.exe")), "one process");
        assert!(refreshed(&app));
        app.sampler.take_refresh();
        app.run_action(&ctx, action(vec![A, B, C]));
        assert_eq!(said(&app), Some(format!("{done} 3 processes")), "several processes");
        assert!(refreshed(&app));
        app.recording().fail(request(A), "Access denied: first.");
        app.recording().fail(request(B), "Access denied: second.");
        let before = app.recording().requests().len();
        app.run_action(&ctx, action(vec![A, B, C]));
        assert_eq!(said(&app).as_deref(), Some("Access denied: first."), "the first failure");
        assert_eq!(app.recording().requests()[before..], [request(A), request(B), request(C)], "every process is tried");
    }

    #[test]
    fn set_priority_says_it_and_asks_the_seam() {
        let ctx = egui::Context::default();
        let mut app = app_with_three_processes();
        app.run_action(&ctx, Action::Priority(B, "High"));
        assert_eq!(said(&app).as_deref(), Some("Priority set to High"));
        assert_eq!(app.recording().requests(), [crate::system_actions::Request::Priority(B, "High".into())]);
    }

    #[test]
    fn set_priority_says_the_failure_and_does_not_refresh() {
        let ctx = egui::Context::default();
        let mut app = app_with_three_processes();
        app.recording().fail(crate::system_actions::Request::Priority(B, "Low".into()), "Access denied: this process can't be changed.");
        app.run_action(&ctx, Action::Priority(B, "Low"));
        assert_eq!(said(&app).as_deref(), Some("Access denied: this process can't be changed."));
        assert!(!refreshed(&app), "Priority does not refresh the table");
        assert_eq!(app.recording().requests(), [crate::system_actions::Request::Priority(B, "Low".into())]);
    }

    #[test]
    fn suspend_reports_for_one_process_for_several_or_the_first_failure() {
        each_process_action_reports(Action::Suspend, crate::system_actions::Request::Suspend, "Suspended");
    }

    #[test]
    fn resume_reports_for_one_process_for_several_or_the_first_failure() {
        each_process_action_reports(Action::Resume, crate::system_actions::Request::Resume, "Resumed");
    }

    #[test]
    fn efficiency_mode_reports_for_one_process_for_several_or_the_first_failure() {
        each_process_action_reports(Action::Efficiency, crate::system_actions::Request::Efficiency, "Efficiency mode on for");
    }

    #[test]
    fn set_affinity_reports_for_one_process_for_several_or_the_first_failure() {
        fn affinity(pids: Vec<u32>) -> Action {
            Action::Affinity(pids, 0b101)
        }
        fn request(pid: u32) -> crate::system_actions::Request {
            crate::system_actions::Request::Affinity(pid, 0b101)
        }
        each_process_action_reports(affinity, request, "Processor affinity set for");
    }


    // ---- Elevation, administrator check and the remaining actions ----

    #[test]
    fn restart_as_administrator_closes_the_app_when_the_elevated_copy_takes_over() {
        use crate::system_actions::Request;
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut app = app_with_three_processes();
        app.run_action(&ctx, Action::RestartAsAdministrator);
        assert_eq!(app.recording().requests(), [Request::RestartElevated(Core::Processes.id().into())], "asks to reopen on Processes");
        assert!(closes(&ctx), "the elevated copy takes over: this one closes");
        assert_eq!(said(&app), None, "nothing to say when it goes through");
    }

    #[test]
    fn restart_as_administrator_that_is_cancelled_says_why_and_keeps_the_app_open() {
        use crate::system_actions::Request;
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut app = app_with_three_processes();
        app.recording().fail(Request::RestartElevated(Core::Processes.id().into()), "Administrator rights were not granted.");
        app.run_action(&ctx, Action::RestartAsAdministrator);
        assert_eq!(said(&app).as_deref(), Some("Administrator rights were not granted."));
        assert!(!closes(&ctx), "cancelled: the app stays open");
    }

    /// Whether the app asked its window to close since the last frame.
    fn closes(ctx: &egui::Context) -> bool {
        let out = crate::test_ui::run(ctx, (400.0, 300.0), vec![], |_| {});
        out.viewport_output.values().any(|v| v.commands.iter().any(|c| matches!(c, egui::ViewportCommand::Close)))
    }

    #[test]
    fn file_activity_follows_the_administrator_answer_of_the_seam() {
        let ctx = egui::Context::default();
        let mut app = app_with_three_processes();
        app.recording().set_admin(false);
        app.run_action(&ctx, Action::FileActivity(A));
        assert!(!app.pages.processes.file_activity[0].tracing(), "the seam says not administrator: no trace, whatever the test run is");
        app.close_file_activity();
    }

    #[test]
    fn uac_virtualization_tries_every_process_and_reports_only_the_first_refusal() {
        use crate::system_actions::Request;
        let ctx = egui::Context::default();
        let mut app = app_with_three_processes();
        app.run_action(&ctx, Action::UacVirtualization(vec![A, B]));
        assert_eq!(said(&app), None, "nothing to say when all go through");
        assert_eq!(app.recording().requests(), [Request::UacVirtualization(A), Request::UacVirtualization(B)]);
        app.recording().fail(Request::UacVirtualization(A), "Access is denied.");
        app.recording().fail(Request::UacVirtualization(B), "Not supported.");
        app.run_action(&ctx, Action::UacVirtualization(vec![A, B, C]));
        assert_eq!(said(&app).as_deref(), Some("Access is denied."), "the first refusal only");
        assert_eq!(app.recording().requests()[2..], [Request::UacVirtualization(A)], "the search stops at the first refusal");
    }

    /// The actions that say nothing unless they fail: asks the seam for
    /// exactly `request`, says nothing when it goes through and its error
    /// when it does not.
    fn error_only_action(action: Action, request: crate::system_actions::Request) {
        let ctx = egui::Context::default();
        let mut app = app_with_three_processes();
        app.run_action(&ctx, action.clone());
        assert_eq!(said(&app), None, "nothing to say when it goes through");
        assert_eq!(app.recording().requests(), [request.clone()]);
        app.recording().fail(request, "It failed: reason.");
        app.run_action(&ctx, action);
        assert_eq!(said(&app).as_deref(), Some("It failed: reason."));
    }

    #[test]
    fn bring_to_front_says_only_its_error() {
        error_only_action(Action::BringToFront(A), crate::system_actions::Request::BringToFront(A));
    }

    #[test]
    fn open_file_location_says_only_its_error() {
        error_only_action(Action::OpenLocation(r"C:\Tools\tool.exe".into()), crate::system_actions::Request::OpenFileLocation(r"C:\Tools\tool.exe".into()));
    }

    #[test]
    fn open_power_options_says_only_its_error() {
        error_only_action(Action::OpenPowerOptions, crate::system_actions::Request::OpenPowerOptions);
    }

    #[test]
    fn show_in_file_explorer_says_that_it_could_not_when_it_fails_and_nothing_otherwise() {
        use crate::system_actions::Request;
        let ctx = egui::Context::default();
        let mut app = app_with_three_processes();
        let path = std::path::PathBuf::from(r"C:\Tools\tool.dmp");
        app.run_action(&ctx, Action::ShowInExplorer(path.clone()));
        assert_eq!(said(&app), None);
        assert_eq!(app.recording().requests(), [Request::RevealInExplorer(path.clone())]);
        app.recording().fail(Request::RevealInExplorer(path.clone()), "any");
        app.run_action(&ctx, Action::ShowInExplorer(path));
        assert_eq!(said(&app).as_deref(), Some(tr(crate::platform::REVEAL_FAILED)));
    }

    #[test]
    fn run_new_task_starts_the_trimmed_text_and_says_so_or_says_its_error() {
        use crate::system_actions::Request;
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut app = app_with_three_processes();
        app.run_dialog = Some("  notepad ".into());
        let enter = egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        // One frame to take focus, one with Enter.
        for events in [vec![], vec![enter]] {
            crate::test_ui::run(&ctx, (800.0, 600.0), events, |ui| app.dialogs(ui.ctx(), &mut Vec::new()));
        }
        assert_eq!(app.recording().requests(), [Request::RunNewTask("  notepad ".into())]);
        assert_eq!(said(&app).as_deref(), Some("Started \"notepad\""));
        app.recording().fail(Request::RunNewTask("nope".into()), "Windows cannot find 'nope'.");
        app.run_dialog = Some("nope".into());
        for events in [vec![], vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]] {
            crate::test_ui::run(&ctx, (800.0, 600.0), events, |ui| app.dialogs(ui.ctx(), &mut Vec::new()));
        }
        assert_eq!(said(&app).as_deref(), Some("Windows cannot find 'nope'."));
    }

    #[test]
    fn run_new_task_as_administrator_asks_off_the_ui_thread_and_says_a_refusal() {
        use crate::system_actions::Request;
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut app = app_with_three_processes();
        app.recording().fail(Request::RunNewTaskAsAdmin("gparted".into()), "Administrator permission was refused.");
        app.run_dialog = Some("gparted".into());
        app.run_dialog_admin = true;
        let enter = || egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        for events in [vec![], vec![enter()]] {
            crate::test_ui::run(&ctx, (800.0, 600.0), events, |ui| app.dialogs(ui.ctx(), &mut Vec::new()));
        }
        assert_eq!(app.recording().requests().iter().filter(|r| matches!(r, Request::RunNewTask(_))).count(), 0, "not the plain start");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while said(&app).as_deref() != Some("Administrator permission was refused.") {
            assert!(std::time::Instant::now() < until, "said {:?}", said(&app));
            crate::test_ui::run(&ctx, (800.0, 600.0), vec![], |ui| app.dialogs(ui.ctx(), &mut Vec::new()));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(app.recording().requests(), [Request::RunNewTaskAsAdmin("gparted".into())]);
        assert_eq!(app.run_dialog.as_deref(), Some("gparted"), "the dialog comes back with the typed text");
    }

    #[test]
    fn the_run_dialog_itself_shows_why_a_start_failed_and_stays_open() {
        use crate::system_actions::Request;
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut app = app_with_three_processes();
        let reason = "Running as administrator needs pkexec, which is not installed.";
        app.recording().fail(Request::RunNewTask("nope".into()), "Windows cannot find 'nope'.");
        app.run_dialog = Some("nope".into());
        let enter = || egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        let mut last = Vec::new();
        for events in [vec![], vec![enter()], vec![]] {
            last = crate::test_ui::texts(&crate::test_ui::run(&ctx, (800.0, 600.0), events, |ui| app.dialogs(ui.ctx(), &mut Vec::new())));
        }
        assert_eq!(app.run_dialog.as_deref(), Some("nope"), "the dialog stays open");
        assert!(last.iter().any(|t| t == "Windows cannot find 'nope'."), "the dialog says why: {last:?}");
        // The administrator path says it in the dialog too.
        app.recording().fail(Request::RunNewTaskAsAdmin("gparted".into()), reason);
        app.run_dialog = Some("gparted".into());
        app.run_dialog_admin = true;
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        for events in [vec![], vec![enter()]] {
            crate::test_ui::run(&ctx, (800.0, 600.0), events, |ui| app.dialogs(ui.ctx(), &mut Vec::new()));
        }
        loop {
            assert!(std::time::Instant::now() < until, "no refusal shown");
            last = crate::test_ui::texts(&crate::test_ui::run(&ctx, (800.0, 600.0), vec![], |ui| app.dialogs(ui.ctx(), &mut Vec::new())));
            if last.iter().any(|t| t == reason) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(app.run_dialog.as_deref(), Some("gparted"));
    }

    #[cfg(windows)]
    #[test]
    fn a_headless_app_never_acts_on_a_real_process() {
        // A real process that would live for half a minute.
        let mut child = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let ctx = egui::Context::default();
        let mut app = app_with_three_processes();
        let pid = child.id();
        for action in [end(pid, true, true, "ping.exe"), Action::EndMany { pids: vec![pid], force: true, tree: true }, Action::Suspend(vec![pid])] {
            app.run_action(&ctx, action);
        }
        let alive = child.try_wait().unwrap().is_none();
        let _ = child.kill();
        let _ = child.wait();
        assert!(alive, "the headless app ended or acted on a real process");
        assert_eq!(app.recording().requests().len(), 3, "the requests were recorded instead");
    }

    /// An app with svchost.exe (Windows's, PID 900) and tool.exe (PID 901),
    /// Hide Microsoft Services and Processes on or off.
    fn with_windows_process(hide_microsoft: bool) -> TaskApp {
        use crate::sampler::ProcRow;
        const SVCHOST: &str = r"C:\Windows\System32\svchost.exe";
        let procs = vec![
            ProcRow { pid: 900, name: "svchost.exe".into(), exe: SVCHOST.into(), ..Default::default() },
            ProcRow { pid: 901, name: "tool.exe".into(), exe: r"C:\Tools\tool.exe".into(), ..Default::default() },
        ];
        let mut app = TaskApp::headless({ let mut s = Settings::default(); s.hide_microsoft = hide_microsoft; s }, Snapshot { procs, ..Default::default() });
        app.signatures = crate::signature::Signatures::known(&[SVCHOST]);
        app
    }

    #[test]
    fn going_to_a_process_hide_microsoft_hides_asks_to_turn_it_off() {
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut app = with_windows_process(true);
        app.run_action(&ctx, Action::GoToProcess(900));
        assert_eq!(app.page, Page::Core(Core::Summary), "it does not open a table without the process");
        assert_eq!(app.pages.processes.ask_show_microsoft, Some(900));
        // A modal sizes itself on its first frame and shows on the next.
        let mut draw = || crate::test_ui::texts(&crate::test_ui::run(&ctx, (1200.0, 800.0), vec![], |ui| app.dialogs(ui.ctx(), &mut Vec::new())));
        draw();
        let texts = draw();
        assert!(texts.iter().any(|t| t == crate::i18n::t(SHOW_MICROSOFT_QUESTION)), "{texts:?}");
        assert_eq!(crate::i18n::t(SHOW_MICROSOFT_QUESTION), "Processes does not list this process while Hide Microsoft Services and Processes is on. Turn it off?");
        // "Turn it off": the option goes off and Processes shows the process.
        app.show_microsoft_and_go();
        assert!(!app.settings.hide_microsoft);
        assert_eq!((app.page, app.pages.processes.selected.single(), app.pages.processes.ask_show_microsoft), (Page::Core(Core::Processes), Some(900), None));
    }

    #[test]
    fn going_to_a_process_that_is_listed_asks_nothing() {
        let ctx = egui::Context::default();
        let mut app = with_windows_process(true);
        app.run_action(&ctx, Action::GoToProcess(901));
        assert_eq!((app.page, app.pages.processes.selected.single(), app.pages.processes.ask_show_microsoft), (Page::Core(Core::Processes), Some(901), None), "not Microsoft's");
        let mut app = with_windows_process(false);
        app.run_action(&ctx, Action::GoToProcess(900));
        assert_eq!((app.page, app.pages.processes.selected.single(), app.pages.processes.ask_show_microsoft), (Page::Core(Core::Processes), Some(900), None), "the option is off");
    }

    /// One frame of the dialogs and what they queue, run as the app does:
    /// the Processes page takes the finished background jobs here.
    fn pump_jobs(app: &mut TaskApp) {
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut actions = Vec::new();
        crate::test_ui::run(&ctx, (800.0, 600.0), vec![], |ui| app.dialogs(ui.ctx(), &mut actions));
        for a in actions {
            app.run_action(&ctx, a);
        }
    }

    /// Frames until the status bar says something (or 10 s pass): the
    /// finished background jobs are taken on each.
    fn frames_until_said(app: &mut TaskApp) -> Option<String> {
        use std::time::{Duration, Instant};
        let until = Instant::now() + Duration::from_secs(10);
        while app.message.is_none() && app.pages.processes.dump_question.is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
            pump_jobs(app);
        }
        said(app)
    }

    #[test]
    fn restarting_explorer_runs_off_the_ui_thread_and_says_how_it_went_on_a_later_frame() {
        use crate::system_actions::Request;
        use std::time::{Duration, Instant};
        let ctx = egui::Context::default();
        let mut app = with_windows_process(false);
        app.message = None;
        app.recording().delay(Request::RestartExplorer(4242), Duration::from_millis(500));
        let started = Instant::now();
        app.run_action(&ctx, Action::RestartExplorer(4242));
        assert!(started.elapsed() < Duration::from_millis(250), "the UI thread does not wait: {:?}", started.elapsed());
        assert_eq!(app.message, None, "nothing to say yet");
        assert_eq!(frames_until_said(&mut app).as_deref(), Some("Restarted Windows Explorer"));
        assert_eq!(app.recording().requests(), [Request::RestartExplorer(4242)]);
    }

    #[test]
    fn a_restart_of_explorer_that_could_not_end_or_restart_it_says_why() {
        use crate::system_actions::Request;
        let ctx = egui::Context::default();
        for said in [tr(crate::platform::EXPLORER_NOT_ENDED), tr(crate::platform::EXPLORER_NOT_RESTARTED)] {
            let mut app = with_windows_process(false);
            app.message = None;
            app.recording().fail(Request::RestartExplorer(4242), said);
            app.run_action(&ctx, Action::RestartExplorer(4242));
            assert_eq!(frames_until_said(&mut app).as_deref(), Some(said));
        }
    }

    #[test]
    fn a_dump_is_written_off_the_ui_thread_then_asks_to_show_the_file() {
        use crate::system_actions::Request;
        use std::time::{Duration, Instant};
        let ctx = egui::Context::default();
        let mut app = with_windows_process(false);
        app.message = None;
        let dir = std::env::temp_dir();
        let asked = Request::Dump { pid: 4242, name: "Code.exe".into(), dir: dir.clone() };
        app.recording().delay(asked.clone(), Duration::from_millis(500));
        let started = Instant::now();
        app.run_action(&ctx, Action::Dump { pid: 4242, name: "Code.exe".into() });
        assert!(started.elapsed() < Duration::from_millis(250), "the UI thread does not wait: {:?}", started.elapsed());
        assert_eq!(app.pages.processes.dump_question, None, "not written yet");
        frames_until_said(&mut app);
        assert_eq!(app.pages.processes.dump_question, Some(dir.join("Code.exe-4242.dmp")));
        assert_eq!(app.message, None);
        assert_eq!(app.recording().requests(), [asked]);
    }

    #[test]
    fn a_dump_that_fails_says_the_dump_failure_text_and_asks_nothing() {
        use crate::system_actions::Request;
        let ctx = egui::Context::default();
        let mut app = with_windows_process(false);
        app.message = None;
        let asked = Request::Dump { pid: 4242, name: "Code.exe".into(), dir: std::env::temp_dir() };
        app.recording().fail(asked.clone(), process_actions::dump_failed());
        app.run_action(&ctx, Action::Dump { pid: 4242, name: "Code.exe".into() });
        assert_eq!(frames_until_said(&mut app).as_deref(), Some(process_actions::dump_failed()));
        assert_eq!(app.pages.processes.dump_question, None);
        assert_eq!(app.recording().requests(), [asked]);
    }

    #[test]
    fn a_written_dump_asks_to_show_it_in_file_explorer() {
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut app = with_windows_process(false);
        let path = std::path::PathBuf::from(r"C:\Temp\TaskManager-tool-901.dmp");
        app.pages.processes.dump_done(Ok(path.clone()), &mut Vec::new());
        assert_eq!(app.pages.processes.dump_question, Some(path.clone()));
        // A modal sizes itself on its first frame and shows on the next.
        let mut draw = || crate::test_ui::texts(&crate::test_ui::run(&ctx, (1200.0, 800.0), vec![], |ui| app.dialogs(ui.ctx(), &mut Vec::new())));
        draw();
        let texts = draw();
        assert!(texts.iter().any(|t| t == crate::i18n::t(DUMP_QUESTION)), "{texts:?}");
        assert_eq!(crate::i18n::t(DUMP_QUESTION), "Show it in File Explorer?");
        // Yes: File Explorer shows the file; No: nothing.
        let mut actions = Vec::new();
        app.pages.processes.answer_dump(true, &mut actions);
        assert_eq!((actions, app.pages.processes.dump_question.clone()), (vec![Action::ShowInExplorer(path.clone())], None));
        app.pages.processes.dump_done(Ok(path), &mut Vec::new());
        let mut actions = Vec::new();
        app.pages.processes.answer_dump(false, &mut actions);
        assert_eq!((actions, app.pages.processes.dump_question.clone()), (vec![], None));
        // A dump Windows refused: the status bar says why, nothing is asked.
        let mut said = Vec::new();
        app.pages.processes.dump_done(Err("Windows could not write the memory dump file.".into()), &mut said);
        for a in said {
            app.run_action(&ctx, a);
        }
        assert_eq!(app.message.as_ref().map(|(m, _)| m.as_str()), Some("Windows could not write the memory dump file."));
        assert_eq!(app.pages.processes.dump_question, None);
    }

    #[test]
    fn every_registry_id_opens_its_page() {
        let host = AddonHost::standard();
        for id in host.ids() {
            assert_eq!(Page::of(id).id(), id);
            assert_eq!(matches!(Page::of(id), Page::Addon(_)), !host.is_core(id), "{id}");
        }
    }

    #[test]
    fn the_sidebar_lists_the_core_then_the_addons_that_are_on_under_a_heading() {
        let (host, _) = AddonHost::for_tests(&json!({ "drivers": { "enabled": false } }));
        let nav = nav_items(&host);
        let names: Vec<&str> = nav.iter().map(|n| n.name).collect();
        assert_eq!(
            names,
            [
                "Summary", "Performance", "Processes", "System Info", "App history", "Startup apps", "Users", "Services",
                "Power & Freq", "Flight Recorder", "Connections", "Installed Apps", "Disk Space", "Benchmarks", "Package Manager"
            ]
        );
        let headed: Vec<&str> = nav.iter().filter(|n| n.heading).map(|n| n.name).collect();
        assert_eq!(headed, ["Power & Freq"], "one Add-ons heading, before the first add-on");
        assert_eq!(nav[0].page, Page::Core(Core::Summary));
        assert_eq!(nav[8].page, Page::Addon("power-freq"));
    }

    #[test]
    fn go_to_connections_opens_connections_only_while_it_is_on() {
        let ctx = egui::Context::default();
        let mut app = TaskApp::headless(Settings::default(), crate::sampler::Snapshot::default());
        app.page = Page::Core(Core::Processes);
        app.run_action(&ctx, Action::ShowProcessIn { addon: "connections", pid: 9000 });
        assert_eq!(app.page, Page::of("connections"));
        app.page = Page::Core(Core::Processes);
        app.addons.set_enabled("connections", false);
        app.run_action(&ctx, Action::ShowProcessIn { addon: "connections", pid: 9000 });
        assert_eq!(app.page, Page::Core(Core::Processes), "an add-on that is off opens nothing");
    }

    #[test]
    fn go_to_services_opens_services_on_the_services_of_the_host() {
        let ctx = egui::Context::default();
        let info = |name: &str| crate::sampler::ServiceInfo { name: name.into(), ..Default::default() };
        let snap = crate::sampler::Snapshot { services: std::sync::Arc::new([(200, vec![info("Winmgmt"), info("Schedule")])].into_iter().collect()), ..Default::default() };
        let row = |name: &str, pid| crate::system_lists::ServiceRow { name: name.into(), pid, status: "Running".into(), ..Default::default() };
        let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
        fake.script_services(vec![row("Winmgmt", 200), row("Schedule", 200), row("Spooler", 300)]);
        let mut app = TaskApp::headless(Settings::default(), snap).on_system(fake);
        app.page = Page::Core(Core::Processes);
        app.run_action(&ctx, Action::GoToServices { pid: 200, service: None });
        assert_eq!(app.page, Page::Core(Core::Services));
        let shown = page_texts(&mut app);
        assert_eq!(shown.iter().filter(|w| *w == "Winmgmt").count(), 2, "its first service selected: in the list and its panel: {shown:?}");
        assert!(!shown.iter().any(|w| w == "Spooler"), "filtered to the services of its host: {shown:?}");
        app.run_action(&ctx, Action::GoToServices { pid: 200, service: Some("Schedule".into()) });
        let shown = page_texts(&mut app);
        assert_eq!(shown.iter().filter(|w| *w == "Schedule").count(), 2, "a service row's own service: {shown:?}");
        assert_eq!(shown.iter().filter(|w| *w == "Winmgmt").count(), 1, "no longer selected: {shown:?}");
    }

    #[test]
    fn services_and_startup_keep_their_selection_while_another_page_is_shown() {
        let ctx = egui::Context::default();
        let row = |name: &str, pid| crate::system_lists::ServiceRow { name: name.into(), pid, status: "Running".into(), ..Default::default() };
        let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
        fake.script_services(vec![row("Winmgmt", 200), row("Spooler", 300)]);
        let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake);
        app.run_action(&ctx, Action::GoToServices { pid: 200, service: Some("Winmgmt".into()) });
        app.page = Page::Core(Core::Processes);
        page_texts(&mut app);
        app.page = Page::Core(Core::Services);
        let shown = page_texts(&mut app);
        assert_eq!(shown.iter().filter(|w| *w == "Winmgmt").count(), 2, "still selected: {shown:?}");
        assert!(!shown.iter().any(|w| w == "Spooler"), "still filtered: {shown:?}");
    }

    #[test]
    fn go_to_services_reads_the_list_through_the_seam() {
        let row = |name: &str, pid| crate::system_lists::ServiceRow { name: name.into(), pid, status: "Running".into(), ..Default::default() };
        let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
        fake.script_services(vec![row("Winmgmt", 200), row("Spooler", 0)]);
        let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake.clone());
        app.run_action(&egui::Context::default(), Action::GoToServices { pid: 200, service: None });
        assert_eq!(app.page, Page::Core(Core::Services));
        assert_eq!(fake.service_reads(), 1);
        let shown = page_texts(&mut app);
        assert_eq!(fake.service_reads(), 1, "the page does not read it again");
        assert!(shown.iter().any(|w| w == "Winmgmt") && !shown.iter().any(|w| w == "Spooler"), "the host's services only: {shown:?}");
    }

    fn timer(name: &str, enabled: bool) -> crate::system_lists::ScheduledRow {
        let starts = name.replace(".timer", ".service");
        crate::system_lists::ScheduledRow { id: format!("timers|{name}"), name: name.into(), starts, enabled: Some(enabled), can_change: true, can_run: true, ..Default::default() }
    }

    /// An app on the Scheduled tab of Startup apps, over a fake holding `rows`.
    fn scheduled_app(rows: Vec<crate::system_lists::ScheduledRow>) -> (TaskApp, std::sync::Arc<crate::system_lists::fake::FakeSystem>) {
        let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
        fake.script_scheduled(rows);
        let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake.clone());
        app.page = Page::Core(Core::Startup);
        click_page(&crate::test_ui::context(crate::theme::Mode::Dark), &mut app, "Scheduled");
        (app, fake)
    }

    #[test]
    fn turning_a_timer_off_or_on_reports_and_the_row_shows_its_new_state() {
        let (mut app, fake) = scheduled_app(vec![timer("backup.timer", true)]);
        let ctx = egui::Context::default();
        let reads = fake.scheduled_reads();
        fake.script_scheduled(vec![timer("backup.timer", false)]);
        app.run_action(&ctx, Action::ScheduledEnable("timers|backup.timer".into(), false));
        assert_eq!(fake.scheduled_requests(), vec![("timers|backup.timer".to_string(), false)]);
        assert_eq!(said(&app).as_deref(), Some("backup.timer turned off"));
        assert_eq!(fake.scheduled_reads(), reads + 1, "the list is read again");
        assert!(page_texts(&mut app).iter().any(|w| w == "0 of 1 tasks are on"), "the reread state is shown");
        fake.script_scheduled(vec![timer("backup.timer", true)]);
        app.run_action(&ctx, Action::ScheduledEnable("timers|backup.timer".into(), true));
        assert_eq!(said(&app).as_deref(), Some("backup.timer turned on"));
        assert!(page_texts(&mut app).iter().any(|w| w == "1 of 1 tasks is on"));
    }

    #[test]
    fn a_refused_timer_change_says_why_and_leaves_the_list_as_it_was() {
        let (mut app, fake) = scheduled_app(vec![timer("backup.timer", true)]);
        let why = "Failed to disable unit: Unit file backup.timer does not exist.";
        fake.fail_scheduled_change(why);
        fake.script_scheduled(vec![]);
        let reads = fake.scheduled_reads();
        app.run_action(&egui::Context::default(), Action::ScheduledEnable("timers|backup.timer".into(), false));
        assert_eq!(said(&app).as_deref(), Some(why));
        assert_eq!(fake.scheduled_reads(), reads, "the list is not read again");
        let shown = page_texts(&mut app);
        assert!(shown.iter().any(|w| w == "1 of 1 tasks is on") && shown.iter().any(|w| w == "backup.timer"), "{shown:?}");
    }

    #[test]
    fn run_now_says_the_unit_started_or_why_it_did_not() {
        let (mut app, fake) = scheduled_app(vec![timer("backup.timer", true)]);
        let ctx = egui::Context::default();
        app.run_action(&ctx, Action::RunScheduled("timers|backup.timer".into()));
        assert_eq!(fake.scheduled_runs(), vec!["timers|backup.timer".to_string()]);
        assert_eq!(said(&app).as_deref(), Some("Started backup.service"));
        let why = "Job for backup.service failed because the control process exited with error code.";
        fake.fail_scheduled_run(why);
        app.run_action(&ctx, Action::RunScheduled("timers|backup.timer".into()));
        assert_eq!(said(&app).as_deref(), Some(why));
    }

    #[test]
    fn run_now_of_a_task_that_names_nothing_it_starts_says_the_task_started() {
        let row = crate::system_lists::ScheduledRow { starts: String::new(), ..timer("backup.timer", true) };
        let (mut app, _fake) = scheduled_app(vec![row]);
        app.run_action(&egui::Context::default(), Action::RunScheduled("timers|backup.timer".into()));
        assert_eq!(said(&app).as_deref(), Some("Started backup.timer"));
    }

    #[test]
    fn a_change_or_run_of_a_timer_that_left_the_list_runs_nothing() {
        let (mut app, fake) = scheduled_app(vec![timer("backup.timer", true)]);
        let ctx = egui::Context::default();
        app.run_action(&ctx, Action::ScheduledEnable("timers|gone.timer".into(), false));
        assert_eq!(said(&app).as_deref(), Some(crate::i18n::t(crate::scheduled_tasks::GONE)));
        app.run_action(&ctx, Action::RunScheduled("timers|gone.timer".into()));
        assert_eq!(said(&app).as_deref(), Some(crate::i18n::t(crate::scheduled_tasks::GONE)));
        assert!(fake.scheduled_requests().is_empty() && fake.scheduled_runs().is_empty());
    }

    fn entry(id: &str, name: &str, enabled: bool) -> crate::system_lists::StartupRow {
        crate::system_lists::StartupRow { id: id.into(), name: name.into(), enabled, ..Default::default() }
    }

    /// An app on the Startup apps page, over a fake holding `rows`.
    fn startup_app(rows: Vec<crate::system_lists::StartupRow>) -> (TaskApp, std::sync::Arc<crate::system_lists::fake::FakeSystem>) {
        let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
        fake.script_startup(rows);
        let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake.clone());
        app.page = Page::Core(Core::Startup);
        app.refresh_now();
        (app, fake)
    }

    #[test]
    fn a_startup_toggle_reports_and_rereads() {
        let (mut app, fake) = startup_app(vec![entry("run|Steam", "Steam", true)]);
        let ctx = egui::Context::default();
        let reads = fake.startup_reads();
        fake.script_startup(vec![entry("run|Steam", "Steam", false)]);
        app.run_action(&ctx, Action::Startup("run|Steam".into(), false));
        assert_eq!(fake.startup_requests(), vec![("run|Steam".to_string(), false)]);
        assert_eq!(said(&app).as_deref(), Some("Steam disabled"));
        assert_eq!(fake.startup_reads(), reads + 1, "the list is read again");
        assert!(page_texts(&mut app).iter().any(|w| w == "0 of 1 startup apps are enabled"), "the reread state is kept");
        app.run_action(&ctx, Action::Startup("run|Steam".into(), true));
        assert_eq!(said(&app).as_deref(), Some("Steam enabled"));
    }

    #[test]
    fn a_refused_startup_toggle_says_the_error_and_rereads() {
        let (mut app, fake) = startup_app(vec![entry("run|Steam", "Steam", true)]);
        fake.fail_startup_toggle("Access denied. Run the app as administrator to change this entry.");
        let reads = fake.startup_reads();
        app.run_action(&egui::Context::default(), Action::Startup("run|Steam".into(), false));
        assert_eq!(said(&app).as_deref(), Some("Access denied. Run the app as administrator to change this entry."));
        assert_eq!(fake.startup_reads(), reads + 1);
    }

    #[test]
    fn a_startup_toggle_targets_the_chosen_entry_after_the_list_changed() {
        let (mut app, fake) = startup_app(vec![entry("run|Alpha", "Alpha", true), entry("run|Beta", "Beta", true)]);
        // Between the click and the action the list is read again and a new
        // entry sorts in front: Beta moves from index 1 to index 2.
        fake.script_startup(vec![entry("run|Aardvark", "Aardvark", true), entry("run|Alpha", "Alpha", true), entry("run|Beta", "Beta", true)]);
        app.refresh_now();
        app.run_action(&egui::Context::default(), Action::Startup("run|Beta".into(), false));
        assert_eq!(fake.startup_requests(), vec![("run|Beta".to_string(), false)]);
        assert_eq!(said(&app).as_deref(), Some("Beta disabled"));
    }

    #[test]
    fn a_startup_toggle_of_an_entry_that_left_the_list_changes_nothing() {
        let (mut app, fake) = startup_app(vec![entry("run|Steam", "Steam", true)]);
        fake.script_startup(vec![]);
        app.refresh_now();
        let reads = fake.startup_reads();
        app.run_action(&egui::Context::default(), Action::Startup("run|Steam".into(), false));
        assert!(fake.startup_requests().is_empty(), "no entry is toggled");
        assert_eq!(said(&app).as_deref(), Some("That startup app is no longer in the list"));
        assert_eq!(fake.startup_reads(), reads + 1, "the list is read again");
    }

    #[test]
    fn the_sidebar_reads_the_startup_list_through_the_seam() {
        let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
        fake.script_startup(vec![entry("run|Steam", "Steam", true)]);
        let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake.clone());
        app.refresh_now();
        assert_eq!(fake.startup_reads(), 0, "refresh on another page reads no startup list");
        app.page = Page::Core(Core::Startup);
        app.refresh_now();
        assert_eq!(fake.startup_reads(), 1);
        assert!(page_texts(&mut app).iter().any(|w| w == "1 of 1 startup apps is enabled"), "the list is the one read");
    }

    #[test]
    fn a_service_control_reports_and_rereads_through_the_seam() {
        let ctx = egui::Context::default();
        for (what, said_text) in [("start", "Started Spooler"), ("stop", "Stopped Spooler"), ("restart", "Restarted Spooler")] {
            let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
            let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake.clone());
            app.run_action(&ctx, Action::Service("Spooler".into(), what));
            assert_eq!(fake.service_requests(), vec![("Spooler".to_string(), what.to_string())]);
            assert_eq!(said(&app).as_deref(), Some(said_text));
            assert_eq!(fake.service_reads(), 1, "{what} rereads the list");
        }
    }

    #[test]
    fn a_service_control_carries_the_manager_and_scope_and_says_what_changed_at_boot() {
        let ctx = egui::Context::default();
        let key = crate::system_lists::ServiceKey { name: "sync.service".into(), source: "systemd".into(), scope: "User".into() };
        for (what, said_text) in [("enable", "sync.service will start at boot"), ("disable", "sync.service will not start at boot")] {
            let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
            let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake.clone());
            app.run_action(&ctx, Action::Service(key.clone(), what));
            assert_eq!(fake.service_targets(), vec![key.clone()], "the seam gets the whole key, not the name");
            assert_eq!(said(&app).as_deref(), Some(said_text));
            assert_eq!(fake.service_reads(), 1);
        }
    }

    #[test]
    fn a_failed_service_control_says_the_error_and_still_rereads() {
        let reason = "Access denied for \"Spooler\". Run the app as administrator to change services.";
        let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
        fake.fail_service_control(reason);
        let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake.clone());
        app.run_action(&egui::Context::default(), Action::Service("Spooler".into(), "stop"));
        assert_eq!(fake.service_requests().len(), 1);
        assert_eq!(said(&app).as_deref(), Some(reason));
        assert_eq!(fake.service_reads(), 1);
    }

    #[test]
    fn the_app_names_no_addon() {
        let sources = [
            ("app.rs", include_str!("app.rs")),
            ("page_settings.rs", include_str!("page_settings.rs")),
            ("platform.rs", include_str!("platform.rs")),
            ("widgets.rs", include_str!("widgets.rs")),
            ("settings.rs", include_str!("settings.rs")),
            ("process_view.rs", include_str!("process_view.rs")),
            ("inspector.rs", include_str!("inspector.rs")),
            ("wait_chain.rs", include_str!("wait_chain.rs")),
            ("file_activity.rs", include_str!("file_activity.rs")),
            ("list_pages.rs", include_str!("list_pages.rs")),
            ("page_perf.rs", include_str!("page_perf.rs")),
            ("summary_view.rs", include_str!("summary_view.rs")),
            ("summary_tiles.rs", include_str!("summary_tiles.rs")),
        ];
        let host = AddonHost::standard();
        for (file, src) in sources {
            let code = crate::test_ui::non_test_code(src);
            for (addon, _) in host.addons() {
                for word in [addon.id(), addon.name()] {
                    assert!(!code.contains(word), "{file} names the {} add-on ({word})", addon.name());
                }
            }
        }
    }

    #[test]
    fn the_registry_is_the_only_list_of_core_ids_and_names() {
        let code = crate::test_ui::non_test_code(include_str!("app.rs"));
        let host = AddonHost::standard();
        for (entry, _) in host.entries().filter(|(e, _)| host.is_core(e.id())) {
            assert!(!code.contains(&format!("\"{}\"", entry.id())), "app.rs repeats the core id {}", entry.id());
            assert!(!code.contains(&format!("\"{}\"", entry.name())), "app.rs repeats the core name {}", entry.name());
        }
    }

    #[test]
    fn a_new_addon_needs_only_its_module_and_a_registry_line() {
        let (host, _) = AddonHost::for_tests_with(test_registry(), &json!({}));
        let nav = nav_items(&host);
        let fake = nav.last().expect("in the sidebar");
        assert_eq!((fake.name, fake.page, fake.heading), ("Fake", Page::Addon("fake"), false));
        let page = match host.landing(Some("Fake"), "Last used", "summary") {
            Landing::Page(id) => Page::of(id),
            other => panic!("{other:?}"),
        };
        assert_eq!(page, Page::Addon("fake"), "--page opens it");
        assert_eq!(page_name(&host, page), "Fake", "its page title");
    }

    /// The process names the Processes table draws.
    fn table_names(app: &mut TaskApp) -> Vec<String> {
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        app.page = Page::Core(Core::Processes);
        let out = crate::test_ui::run(&ctx, (1800.0, 900.0), vec![], |ui| app.draw_page(ui, &mut Vec::new()));
        crate::test_ui::texts(&out).into_iter().filter(|t| t.ends_with(".exe")).collect()
    }

    #[test]
    fn pausing_stops_new_snapshots_from_changing_the_table() {
        let one = |pid, name: &str| Snapshot { procs: vec![crate::sampler::ProcRow { pid, name: name.into(), ..Default::default() }], ..Default::default() };
        // Exited processes are not kept, so the table holds the last sample only.
        let mut settings = Settings::default();
        settings.show_exited = false;
        let (mut app, feed) = TaskApp::fed(settings, one(1, "before.exe"));
        app.settings.speed = SPEEDS.iter().position(|s| s.1 == 0).expect("a Paused speed");
        feed.send(one(2, "late.exe")).expect("sent");
        app.pull_samples();
        assert_eq!(table_names(&mut app), ["before.exe"], "paused, the table stays");
        feed.send(Snapshot { forced: true, ..one(3, "refreshed.exe") }).expect("sent");
        app.pull_samples();
        assert_eq!(table_names(&mut app), ["refreshed.exe"], "Refresh still reads while paused");
        app.settings.speed = Settings::default().speed;
        feed.send(one(4, "running.exe")).expect("sent");
        app.pull_samples();
        assert_eq!(table_names(&mut app), ["running.exe"], "running again, samples reach the table");
    }

    /// The texts the page shown draws, through the app's dispatch.
    pub(super) fn page_texts(app: &mut TaskApp) -> Vec<String> {
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        crate::test_ui::texts(&crate::test_ui::run(&ctx, (1400.0, 900.0), vec![], |ui| app.draw_page(ui, &mut Vec::new())))
    }

    /// Where the text `label` is drawn, the first time.
    fn text_top(out: &egui::FullOutput, label: &str) -> Option<f32> {
        crate::test_ui::flat_shapes(out).iter().find_map(|s| match s {
            egui::Shape::Text(g) if g.galley.text().trim() == label => Some(g.visual_bounding_rect().top()),
            _ => None,
        })
    }

    #[test]
    fn a_page_taller_than_the_window_scrolls_as_a_whole_header_included() {
        for (core, title) in [(Core::Startup, "Startup apps"), (Core::Services, "Services"), (Core::AppHistory, "App history"), (Core::Users, "Users")] {
            let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
            app.page = Page::Core(core);
            let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
            let mut draw = |events| crate::test_ui::run(&ctx, (1300.0, 260.0), events, |ui| app.draw_page(ui, &mut Vec::new()));
            let before = text_top(&draw(vec![]), title).unwrap_or_else(|| panic!("{title} drawn"));
            let over = egui::pos2(650.0, 130.0);
            let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -2000.0), modifiers: Default::default() };
            draw(vec![egui::Event::PointerMoved(over), wheel]);
            let mut after = Some(before);
            for _ in 0..30 {
                after = text_top(&draw(vec![]), title);
            }
            assert!(after.is_none_or(|y| y < before - 50.0), "{title}: the header scrolls away ({before} -> {after:?})");
        }
    }

    #[test]
    fn settings_is_drawn_for_its_page() {
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        app.page = Page::Core(Core::Settings);
        let words = page_texts(&mut app);
        for w in ["Settings", "Real-time update speed", "Add-ons"] {
            assert!(words.iter().any(|x| x == w), "{w:?} in {words:?}");
        }
    }

    #[test]
    fn settings_changed_by_a_page_reach_the_sampler() {
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        let paused = SPEEDS.len() - 1;
        let mut new = Settings::default();
        new.speed = paused;
        app.adopt_settings(new);
        assert_eq!(app.settings.speed, paused);
        assert_eq!(app.sampler.interval_ms(), 0, "Paused stops the sampler");
        let mut normal = Settings::default();
        normal.speed = 1;
        app.adopt_settings(normal);
        assert_eq!(app.sampler.interval_ms(), SPEEDS[1].1);
    }

    #[test]
    fn system_info_opens_the_report_and_returns_to_the_machine_details() {
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        app.page = Page::Core(Core::SystemInfo);
        click_page(&ctx, &mut app, "Generate report");
        let report = crate::test_ui::texts(&page_frame(&ctx, &mut app, vec![]));
        for label in ["What goes in", "Remove personal data", "Preview", "Save report…", "Copy"] {
            assert!(report.iter().any(|w| w == label), "missing {label}");
        }
        click_page(&ctx, &mut app, "Back to System Info");
        assert!(page_texts(&mut app).iter().any(|w| w == "Architecture"));
        app.addons.set_enabled("system-report", false);
        assert!(!page_texts(&mut app).iter().any(|w| w == "Generate report"));
    }

    #[test]
    fn system_info_is_drawn_for_its_page_under_the_standard_header() {
        let snap = Snapshot { cpu_per_core: vec![0.0; 4], ..Default::default() };
        let mut app = TaskApp::headless(Settings::default(), snap);
        app.page = Page::Core(Core::SystemInfo);
        let texts = page_texts(&mut app);
        assert!(texts.iter().any(|t| t == "System Info"), "its title: {texts:?}");
        assert!(texts.iter().any(|t| t == "Architecture"), "its bands: {texts:?}");
        assert!(texts.iter().any(|t| t.trim() == "Refresh"), "the header's Refresh: {texts:?}");
    }

    #[test]
    fn summary_is_drawn_for_its_page_under_the_standard_header_and_follows_each_new_sample() {
        let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
        app.page = Page::Core(Core::Summary);
        feed.send(Snapshot { seq: 1, cpu_total: 42.0, ..Default::default() }).expect("sent");
        app.pull_samples();
        let texts = page_texts(&mut app);
        assert!(texts.iter().any(|t| t == "Summary"), "its title: {texts:?}");
        assert!(texts.iter().any(|t| t == "42%"), "the new sample is on its cards: {texts:?}");
        assert!(texts.iter().any(|t| t.trim() == "Refresh"), "the header's Refresh: {texts:?}");
    }

    #[test]
    fn users_is_drawn_for_its_page_from_the_latest_snapshot() {
        let mut app = app_with_three_processes();
        app.page = Page::Core(Core::Users);
        let texts = page_texts(&mut app);
        assert!(texts.iter().any(|t| t == "Users"), "its title: {texts:?}");
        assert!(texts.iter().any(|t| t == "Only System is running processes"), "its band: {texts:?}");
    }

    #[test]
    fn refresh_on_a_moved_page_still_asks_the_sampler_for_a_sample() {
        for core in [Core::SystemInfo, Core::Users, Core::Performance, Core::Services, Core::Startup, Core::AppHistory] {
            let mut app = app_with_three_processes();
            app.page = Page::Core(core);
            app.refresh_now();
            assert!(refreshed(&app), "{core:?}");
        }
    }

    #[test]
    fn f5_on_services_rereads_the_list() {
        let fake = std::sync::Arc::new(crate::system_lists::fake::FakeSystem::default());
        let mut app = TaskApp::headless(Settings::default(), Default::default()).on_system(fake.clone());
        app.page = Page::Core(Core::Services);
        page_texts(&mut app);
        app.refresh_now();
        assert_eq!(fake.service_reads(), 2);
    }

    #[test]
    fn f5_on_startup_rereads_the_list() {
        let (mut app, fake) = startup_app(vec![entry("a", "Steam", true)]);
        page_texts(&mut app);
        fake.script_startup(vec![entry("a", "Steam", true), entry("b", "Discord", true)]);
        app.refresh_now();
        assert_eq!(fake.startup_reads(), 2);
        let shown = page_texts(&mut app);
        assert!(shown.iter().any(|w| w == "2 of 2 startup apps are enabled"), "{shown:?}");
    }

    #[test]
    fn app_history_counts_from_the_second_sample_and_not_while_paused() {
        let busy = |name: &str, forced| {
            let p = crate::sampler::ProcRow { name: name.into(), cpu: 100.0, disk_read: 50e6, ..Default::default() };
            Snapshot { procs: vec![p], cpu_per_core: vec![0.0; 2], forced, ..Default::default() }
        };
        let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
        app.page = Page::Core(Core::AppHistory);
        feed.send(busy("first.exe", false)).expect("sent");
        app.pull_samples();
        assert!(!page_texts(&mut app).iter().any(|w| w == "first.exe"), "the first sample counts nothing");
        std::thread::sleep(std::time::Duration::from_millis(60));
        feed.send(busy("first.exe", false)).expect("sent");
        app.pull_samples();
        assert!(page_texts(&mut app).iter().any(|w| w == "first.exe"), "the next one counts the time since it");
        app.settings.speed = SPEEDS.iter().position(|s| s.1 == 0).expect("a Paused speed");
        std::thread::sleep(std::time::Duration::from_millis(60));
        feed.send(busy("late.exe", false)).expect("sent");
        app.pull_samples();
        assert!(!page_texts(&mut app).iter().any(|w| w == "late.exe"), "paused, nothing is counted");
    }

    #[test]
    fn the_latest_snapshot_is_read_on_another_thread_after_each_sample() {
        let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
        let latest = app.latest_snapshot();
        feed.send(Snapshot { seq: 7, ..Default::default() }).expect("sent");
        app.pull_samples();
        let seq = std::thread::spawn(move || latest.get().seq).join().expect("reader thread");
        assert_eq!(seq, 7);
    }

    #[test]
    fn the_ai_clients_switch_answers_from_the_snapshot_the_pages_show_while_on() {
        use crate::mcp::endpoint::{connect, test_address, Switch};
        use std::io::{BufRead, Write};
        let address = test_address();
        let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
        app.mcp = Switch::new(Some(address.clone()));
        app.adopt_settings(app.settings.clone());
        assert!(connect(&address).is_err(), "off by default: nothing listens");
        let mut on = app.settings.clone();
        on.answer_ai_clients = true;
        app.adopt_settings(on);
        feed.send(Snapshot { seq: 1, mem_total: 8 << 30, mem_used: 2 << 30, ..Default::default() }).expect("sent");
        app.pull_samples();
        let mut link = connect(&address).expect("on: the app answers");
        writeln!(link.writer, r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"system_summary"}}}}"#).unwrap();
        link.writer.flush().unwrap();
        let mut line = String::new();
        std::io::BufReader::new(link.reader).read_line(&mut line).expect("a reply");
        let reply: serde_json::Value = serde_json::from_str(&line).expect("JSON");
        assert_eq!(reply["result"]["structuredContent"]["memory"]["total_bytes"], 8u64 << 30, "{reply}");
        let mut off = app.settings.clone();
        off.answer_ai_clients = false;
        app.adopt_settings(off);
        assert!(connect(&address).is_err(), "off again: nothing listens");
        crate::mcp::endpoint::forget_test_address(&address);
    }

    #[test]
    fn the_ai_clients_app_history_is_the_one_the_app_history_page_shows() {
        use crate::mcp::endpoint::{connect, test_address, Switch};
        use std::io::{BufRead, Write};
        let busy = || {
            let p = crate::sampler::ProcRow { name: "first.exe".into(), cpu: 100.0, disk_read: 50e6, ..Default::default() };
            Snapshot { procs: vec![p], cpu_per_core: vec![0.0; 2], ..Default::default() }
        };
        let address = test_address();
        let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
        app.page = Page::Core(Core::AppHistory);
        app.mcp = Switch::new(Some(address.clone()));
        let mut on = app.settings.clone();
        on.answer_ai_clients = true;
        app.adopt_settings(on);
        feed.send(busy()).expect("sent");
        app.pull_samples();
        std::thread::sleep(std::time::Duration::from_millis(60));
        feed.send(busy()).expect("sent");
        app.pull_samples();
        let shown = page_texts(&mut app);
        let mut link = connect(&address).expect("on: the app answers");
        writeln!(link.writer, r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"app_history"}}}}"#).unwrap();
        link.writer.flush().unwrap();
        let mut line = String::new();
        std::io::BufReader::new(link.reader).read_line(&mut line).expect("a reply");
        let reply: serde_json::Value = serde_json::from_str(&line).expect("JSON");
        let program = &reply["result"]["structuredContent"]["programs"][0];
        assert_eq!(program["name"], "first.exe", "{reply}");
        for figure in ["cpu_time", "disk_traffic"] {
            let text = program[figure].as_str().expect("a figure");
            assert!(shown.iter().any(|w| w == text), "{figure} {text:?} is on the page: {shown:?}");
        }
        assert!(shown.iter().any(|w| w == reply["result"]["structuredContent"]["since"].as_str().unwrap()), "{shown:?}");
        crate::mcp::endpoint::forget_test_address(&address);
    }

    #[test]
    fn closing_the_app_with_the_ai_clients_switch_on_ends_promptly_and_removes_the_endpoint() {
        use crate::mcp::endpoint::{connect, test_address, Switch};
        use std::io::{BufRead, Write};
        use std::sync::mpsc::channel;
        let address = test_address();
        let (listening, on_now) = channel();
        let (close, closing) = channel::<()>();
        let (closed, done) = channel();
        // The app lives on a thread of its own, so that a close that never
        // ends fails this test instead of holding it.
        let at = address.clone();
        std::thread::spawn(move || {
            let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
            app.mcp = Switch::new(Some(at));
            let mut on = app.settings.clone();
            on.answer_ai_clients = true;
            app.adopt_settings(on);
            feed.send(Snapshot::default()).expect("sent");
            app.pull_samples();
            let _ = listening.send(());
            let _ = closing.recv();
            drop(app);
            drop(feed);
            let _ = closed.send(());
        });
        on_now.recv_timeout(std::time::Duration::from_secs(10)).expect("the app starts");
        // A client that was answered and stays connected.
        let mut client = connect(&address).expect("on: the app answers");
        writeln!(client.writer, r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"system_summary"}}}}"#).unwrap();
        client.writer.flush().unwrap();
        let mut reader = std::io::BufReader::new(client.reader);
        let mut line = String::new();
        reader.read_line(&mut line).expect("a reply");
        close.send(()).unwrap();
        done.recv_timeout(std::time::Duration::from_secs(10)).expect("the app closes while the switch is on");
        line.clear();
        assert_eq!(reader.read_line(&mut line).ok(), Some(0), "the client's connection is closed: {line:?}");
        assert!(connect(&address).is_err(), "nothing answers once the app is closed");
        #[cfg(unix)]
        assert!(!address.exists(), "{address:?} removed");
        crate::mcp::endpoint::forget_test_address(&address);
    }

    #[test]
    fn settings_shows_the_apps_own_command_line_and_the_endpoints_real_status() {
        use crate::mcp::endpoint::{command_line, connect, test_address, Switch};
        let address = test_address();
        let (mut app, _feed) = TaskApp::fed(Settings::default(), Snapshot::default());
        app.mcp = Switch::new(Some(address.clone()));
        app.page = Page::Core(Core::Settings);
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut words = |app: &mut TaskApp| crate::test_ui::texts(&crate::test_ui::run(&ctx, (1400.0, 2400.0), vec![], |ui| app.draw_page(ui, &mut Vec::new())));
        let exe = std::env::current_exe().expect("the test's own path");
        let shown = words(&mut app);
        assert!(shown.iter().any(|w| *w == command_line(&exe)), "{shown:?}");
        assert!(shown.iter().any(|w| w == "Not answering"), "{shown:?}");
        let mut on = app.settings.clone();
        on.answer_ai_clients = true;
        app.adopt_settings(on);
        let shown = words(&mut app);
        assert!(shown.iter().any(|w| w == "Waiting for an AI client"), "{shown:?}");
        let _client = connect(&address).expect("on");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut shown = words(&mut app);
        while !shown.iter().any(|w| w == "1 AI client connected") && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(10));
            shown = words(&mut app);
        }
        assert!(shown.iter().any(|w| w == "1 AI client connected"), "{shown:?}");
        let mut off = app.settings.clone();
        off.answer_ai_clients = false;
        app.adopt_settings(off);
        crate::mcp::endpoint::forget_test_address(&address);
    }

    #[test]
    fn a_reader_holding_the_latest_snapshot_does_not_hold_up_the_next_sample() {
        let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
        let latest = app.latest_snapshot();
        feed.send(Snapshot { seq: 1, ..Default::default() }).expect("sent");
        app.pull_samples();
        let held = latest.get();
        feed.send(Snapshot { seq: 2, ..Default::default() }).expect("sent");
        app.pull_samples();
        assert_eq!((held.seq, latest.get().seq, app.snap.seq), (1, 2, 2), "the reader keeps its copy, the app moves on");
    }

    #[test]
    fn paused_the_latest_snapshot_stays_what_the_pages_show() {
        let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
        let latest = app.latest_snapshot();
        feed.send(Snapshot { seq: 1, ..Default::default() }).expect("sent");
        app.pull_samples();
        app.settings.speed = SPEEDS.iter().position(|s| s.1 == 0).expect("a Paused speed");
        feed.send(Snapshot { seq: 2, ..Default::default() }).expect("sent");
        app.pull_samples();
        assert_eq!(latest.get().seq, 1, "a sample the pages skip is not the latest either");
        feed.send(Snapshot { seq: 3, forced: true, ..Default::default() }).expect("sent");
        app.pull_samples();
        assert_eq!(latest.get().seq, 3, "Refresh still counts while paused");
    }

    #[test]
    fn the_app_history_totals_the_page_shows_are_read_on_another_thread() {
        let busy = || {
            let p = crate::sampler::ProcRow { name: "busy.exe".into(), cpu: 100.0, ..Default::default() };
            Snapshot { procs: vec![p], cpu_per_core: vec![0.0; 2], ..Default::default() }
        };
        let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
        let history = app.app_history();
        feed.send(busy()).expect("sent");
        app.pull_samples();
        std::thread::sleep(std::time::Duration::from_millis(60));
        feed.send(busy()).expect("sent");
        app.pull_samples();
        let read = std::thread::spawn(move || history.usage()).join().expect("reader thread");
        assert_eq!(read.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["busy.exe"]);
        assert!(read[0].cpu_seconds > 0.0, "{read:?}");
        app.page = Page::Core(Core::AppHistory);
        assert!(page_texts(&mut app).iter().any(|w| w == "busy.exe"), "the page shows the same totals");
    }

    #[test]
    fn performance_is_drawn_for_its_page_with_its_own_header() {
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        app.page = Page::Core(Core::Performance);
        let texts = page_texts(&mut app);
        assert!(texts.iter().any(|t| t == "Performance"), "its title: {texts:?}");
        assert!(texts.iter().any(|t| t == "Memory"), "its device list: {texts:?}");
        assert!(!texts.iter().any(|t| t.contains("Run new task")), "no standard header: {texts:?}");
    }

    #[test]
    fn the_device_chosen_on_performance_is_saved_in_the_settings() {
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        app.run_action(&egui::Context::default(), Action::PerfSetting(crate::page_perf::PerfSetting::Device("memory".into())));
        assert_eq!(app.settings.perf_device, "memory");
    }

    #[test]
    fn the_refresh_button_of_performance_asks_the_sampler_for_a_sample() {
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        app.run_action(&egui::Context::default(), Action::Refresh);
        assert!(refreshed(&app));
    }

    #[test]
    fn pausing_freezes_the_performance_history_and_refresh_still_adds_a_point() {
        let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
        let points = |app: &TaskApp| app.ph.get("cpu").map_or(0, |h| h.len());
        feed.send(Snapshot::default()).expect("sent");
        app.pull_samples();
        let running = points(&app);
        assert!(running > 0, "a running sample adds a point");
        app.settings.speed = SPEEDS.iter().position(|s| s.1 == 0).expect("a Paused speed");
        feed.send(Snapshot::default()).expect("sent");
        app.pull_samples();
        assert_eq!(points(&app), running, "paused, the history stays");
        feed.send(Snapshot { forced: true, ..Default::default() }).expect("sent");
        app.pull_samples();
        assert_eq!(points(&app), running + 1, "Refresh still adds a point");
    }

    /// #146 headless: a Mac-shaped snapshot whose memory, CPU, disk and GPU
    /// providers answered (the Mac has no performance-level or page-file
    /// counter, both optional) draws the Summary band healthy.
    #[test]
    fn with_the_mac_providers_answering_the_band_is_not_unavailable() {
        use crate::perfdata::{counter, DiskLive, GpuLive, PerfLive};
        let perf = PerfLive {
            unanswered: [counter::PERF, counter::PAGEFILE].into_iter().collect(),
            disks: vec![DiskLive { number: 0, active: 12.0, read_bps: 2e6, write_bps: 1e6, ..Default::default() }],
            gpus: vec![GpuLive { util: 18.0, shared: 1 << 30, ..Default::default() }],
            kernel_total: 4.0,
            kernel_per_core: vec![5.0, 3.0],
            ..Default::default()
        };
        let snap = Snapshot { seq: 2, perf, cpu_total: 20.0, cpu_per_core: vec![30.0, 10.0], mem_total: 16 << 30, mem_used: 8 << 30, ..Default::default() };
        let mut app = TaskApp::headless(Settings::default(), snap);
        app.page = Page::Core(Core::Summary);
        let texts = page_texts(&mut app);
        assert!(!texts.iter().any(|t| t.contains("Native providers unavailable")), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("Native providers healthy")), "{texts:?}");
    }

    /// One frame of the whole window at the default size: the menu bar,
    /// the sidebar, the status line and the page, with accessible names on.
    fn shell_frame(ctx: &egui::Context, app: &mut TaskApp, events: Vec<egui::Event>) -> egui::FullOutput {
        ctx.enable_accesskit();
        let screen = egui::Rect::from_min_size(Pos2::ZERO, vec2(1335.0, 812.0));
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let mut actions = Vec::new();
        let out = ctx.run(input, |ctx| {
            app.menu_bar(ctx, &mut actions);
            app.nav_panel(ctx);
            app.status_bar(ctx, &mut actions);
            egui::CentralPanel::default().show(ctx, |ui| app.draw_page(ui, &mut actions));
            app.dialogs(ctx, &mut actions);
        });
        for a in actions {
            app.run_action(ctx, a);
        }
        out
    }

    /// The accessible names of a frame's widgets.
    fn spoken(out: &egui::FullOutput) -> Vec<String> {
        out.platform_output.accesskit_update.iter().flat_map(|u| u.nodes.iter()).filter_map(|(_, n)| n.label().map(str::to_string)).collect()
    }

    /// Clicks the text `word` of the whole window.
    fn click_shell(ctx: &egui::Context, app: &mut TaskApp, word: &str) -> egui::FullOutput {
        let at = crate::core_page::testing::place(&shell_frame(ctx, app, vec![]), word);
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        shell_frame(ctx, app, vec![egui::Event::PointerMoved(at), press(true)]);
        shell_frame(ctx, app, vec![press(false)])
    }

    #[test]
    fn the_sidebar_menus_and_status_line_speak_the_active_language() {
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut italian = Settings::default();
        italian.language = "it".into();
        let mut app = TaskApp::headless(italian, Snapshot::default());
        let out = shell_frame(&ctx, &mut app, vec![]);
        let words = crate::test_ui::texts(&out);
        let names = spoken(&out);
        crate::i18n::apply_choice("");
        for it in ["Riepilogo", "Prestazioni", "Processi", "Servizi", "Impostazioni", "Visualizza", "Guida"] {
            assert!(words.iter().any(|w| w == it), "{it} is drawn: {words:?}");
        }
        assert!(words.iter().any(|w| w.starts_with("Avvio in corso")), "the status line: {words:?}");
        for en in ["Performance", "Services", "View", "Help"] {
            assert!(!words.iter().any(|w| w == en), "{en} is not drawn: {words:?}");
        }
        for it in ["Riepilogo", "Impostazioni", "Aggiorna"] {
            assert!(names.iter().any(|n| n == it), "{it} is the accessible name of what shows it: {names:?}");
        }
        assert!(!names.iter().any(|n| n.trim() == "Refresh" || n == "Settings"), "{names:?}");
    }

    #[test]
    fn long_italian_names_stay_inside_the_sidebar_at_the_default_size() {
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut italian = Settings::default();
        italian.language = "it".into();
        let mut app = TaskApp::headless(italian, Snapshot::default());
        let out = shell_frame(&ctx, &mut app, vec![]);
        crate::i18n::apply_choice("");
        let right_edge = |word: &str| {
            crate::test_ui::flat_shapes(&out)
                .iter()
                .find_map(|s| match s {
                    egui::Shape::Text(t) if t.galley.text() == word => Some(t.pos.x + t.galley.rect.right()),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{word} is drawn"))
        };
        for word in ["Impostazioni", "Componenti aggiuntivi", "Info di sistema", "Cronologia app"] {
            assert!(right_edge(word) <= 210.0 - 14.0, "{word} ends at {}", right_edge(word));
        }
    }

    #[test]
    fn the_update_speed_menu_names_each_speed_not_its_key() {
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut app = TaskApp::headless(Settings::default(), Snapshot::default());
        click_shell(&ctx, &mut app, "View");
        let at = crate::core_page::testing::place(&shell_frame(&ctx, &mut app, vec![]), "Update speed");
        shell_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(at)]);
        let words = crate::test_ui::texts(&shell_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(at)]));
        assert!(words.iter().any(|w| w.ends_with("Normal — 1/sec")), "{words:?}");
        assert!(!words.iter().any(|w| w.contains("settings.general.speeds")), "{words:?}");
    }

    #[test]
    fn the_run_new_task_dialog_speaks_the_active_language() {
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let mut italian = Settings::default();
        italian.language = "it".into();
        let mut app = TaskApp::headless(italian, Snapshot::default());
        app.run_dialog = Some(String::new());
        shell_frame(&ctx, &mut app, vec![]); // a window is sized on its first frame
        let words = crate::test_ui::texts(&shell_frame(&ctx, &mut app, vec![]));
        crate::i18n::apply_choice("");
        assert!(words.iter().any(|w| w == "Esegui nuova attività"), "{words:?}");
        assert!(words.iter().any(|w| w == "Annulla"), "{words:?}");
        assert!(!words.iter().any(|w| w == "Cancel" || w == "Run new task"), "{words:?}");
    }

    #[test]
    fn the_status_line_and_its_notifications_speak_the_active_language() {
        let ctx = egui::Context::default();
        let mut app = app_with_three_processes();
        crate::i18n::apply_choice("it");
        let parts = status_parts(true, ProviderState::Healthy, 1, "10.0.0.1", 3).join(" · ");
        app.run_action(&ctx, Action::Suspend(vec![B]));
        let one = said(&app);
        app.run_action(&ctx, Action::Suspend(vec![A, B, C]));
        let many = said(&app);
        app.run_action(&ctx, Action::Copy("x".into()));
        let copied = said(&app);
        crate::i18n::apply_choice("");
        assert_eq!(parts, "Aggiornamenti in pausa · 1 processo · IP 10.0.0.1 · Generazione 3");
        assert_eq!(one.as_deref(), Some("Sospeso beta.exe"));
        assert_eq!(many.as_deref(), Some("Sospesi 3 processi"));
        assert_eq!(copied.as_deref(), Some("Copiato \"x\""));
    }

    #[test]
    fn one_process_is_counted_in_the_singular() {
        assert_eq!(status_parts(false, ProviderState::Healthy, 1, "ip", 2)[1], "1 process");
        let ctx = egui::Context::default();
        let mut app = app_with_three_processes();
        app.run_action(&ctx, Action::EndMany { pids: vec![A], force: false, tree: false });
        assert_eq!(said(&app).as_deref(), Some("Ended 1 process"));
    }
}
