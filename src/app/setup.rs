//! Building the app: the window's start-up and the headless apps the tests drive.

use super::*;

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
    pub(super) fn build(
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
    pub(super) fn recording_build(settings: Settings, sampler: Sampler, addons: AddonHost) -> Self {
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
}
