//! The app's state from frame to frame: the page drawn, the samples taken in, the
//! settings applied, and the frame loop eframe runs.

use super::*;

impl TaskApp {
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
    pub(super) fn apply_theme(&mut self, ctx: &egui::Context) {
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
    pub(super) fn page_body(ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
        let size = vec2(ui.available_width(), ui.available_height().max(MIN_PAGE_BODY));
        ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
            ui.set_min_height(size.y);
            draw(ui);
        });
    }

    /// A core page behind the shared interface: the standard header when
    /// the page asks for one, then the page.
    pub(super) fn draw_core_page(&mut self, core: Core, ui: &mut Ui, actions: &mut Vec<Action>) {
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
    pub(super) fn theme(&self) -> crate::theme::Theme {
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
    pub(super) fn save_addons(&mut self) {
        self.addons.write_section(&mut self.settings.addons);
        self.settings.save();
        self.page = Page::of(self.addons.resolve_page(self.page.id()));
    }

    /// Completes the stops that waited for an operation to end (see
    /// [`AddonHost::settle`]) and saves them.
    pub(super) fn settle_addons(&mut self) {
        if !self.addons.settle().is_empty() {
            self.save_addons();
        }
    }

    /// Saves the settings the add-ons changed on their pages (not while
    /// taking a screenshot, which must leave the user's settings alone).
    pub(super) fn save_addon_settings(&mut self) {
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
    pub(super) fn sample_pages(&mut self, slot: SampleSlot, s: &Snapshot) {
        let histories = Histories { cpu: &self.cpu_hist, mem: &self.mem_hist, perf: &self.ph };
        let processes = ProcessInputs::new(&self.signatures, &*self.actions);
        self.pages.on_sample(slot, &PageCtx { settings: &self.settings, snapshot: s, histories, system: &*self.system, processes, availability: self.availability });
    }

    /// Keeps the settings a page changed: the sampler runs at the speed
    /// they name, Hide Microsoft Services and Processes asks for the
    /// signatures when it was just turned on, and they are saved. Summary
    /// notices what it shows changed when it is next drawn.
    pub(super) fn change_settings(&mut self, change: crate::settings::SettingsChange) {
        let mut new = self.settings.clone();
        change.apply(&mut new);
        self.adopt_settings(new);
        self.settings.save();
    }

    /// [`Self::change_settings`] without the saving.
    pub(super) fn adopt_settings(&mut self, new: Settings) {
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
    pub(super) fn answers_ai_clients(&self) -> bool {
        self.settings.answer_ai_clients && self.screenshot.is_none()
    }

    /// Opens the MCP endpoint while "Answer AI clients (MCP)" is on (not
    /// while taking a screenshot) and closes it while it is off; tells in
    /// the status line why it could not open.
    pub(super) fn follow_mcp_switch(&mut self) {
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
    pub(super) fn ai_clients(&self) -> crate::page_settings::AiClients {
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
    pub(super) fn sample_readers(&mut self, hidden: bool) -> SampleReaders {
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

    pub(super) fn handle_screenshot(&mut self, ctx: &egui::Context) {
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
            crate::window_state::quit(ctx);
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
        // What quitting would ask first, as `guard_close` and
        // `close_question` do: the system's quit (macOS) then asks too.
        let must_ask = self.closing || self.addons.holds_unsaved_work() || !self.addons.close_questions().is_empty();
        crate::window_state::follow_system_quit(ctx, must_ask);
        let quit = self.close_request(ctx);
        self.guard_close(ctx, quit);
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
        self.close_question(ctx, quit);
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
