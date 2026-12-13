//! The [`Addon`] implementation of the Benchmarks add-on.

use super::*;

impl Addon for Benchmarks {
    fn id(&self) -> &'static str {
        "benchmarks"
    }
    fn description(&self) -> &'static str {
        crate::i18n::t("benchmarks.description")
    }
    /// The internet for the Internet test only; free space for the disk
    /// test; no administrator rights and no external program.
    fn requirements(&self) -> Requirements {
        Requirements { admin: false, network: true, programs: &[], note: Some(crate::i18n::t("benchmarks.note")), ..Requirements::default() }
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: Declared::HIGH_WHILE_RUNNING, network: Declared::new(Intensity::Low, "benchmarks.use.network"), disk: Declared::HIGH_WHILE_RUNNING, when: "benchmarks.use.when" }
    }

    fn menu_title(&self) -> Option<&'static str> {
        Some(self.name())
    }

    fn menu_in_menu_bar(&self) -> bool {
        true
    }

    /// The "Benchmarks" menu: Run All, Start the selected test, Cancel.
    fn header_menu(&mut self, ui: &mut Ui, _page: &mut PageContext) {
        if ui.add_enabled(self.can_start(), egui::Button::new(tr("benchmarks.runAll.button"))).clicked() {
            self.run_all();
            ui.close();
        }
        let test = self.selected.test();
        if ui.add_enabled(test.is_some() && self.can_start(), egui::Button::new(tr("benchmarks.view.start"))).clicked() {
            if let Some(test) = test {
                self.run(test);
            }
            ui.close();
        }
        if ui.add_enabled(self.engine.busy(), egui::Button::new(tr("benchmarks.view.cancel"))).clicked() {
            self.cancel();
            ui.close();
        }
        if ui.add_enabled(self.can_clear(), egui::Button::new(tr("benchmarks.history.clear"))).clicked() {
            self.ask_clear();
            ui.close();
        }
    }

    /// Reads the history (and its warning, if the file could not be read).
    fn start(&mut self, context: &AddonContext) {
        self.context = Some(context.clone());
        self.debug_build = debug_build_warning().is_some();
        self.read_history();
    }

    /// Its settings ([`Prefs`]); `Null` while nothing was chosen nor saved.
    fn settings(&self) -> serde_json::Value {
        let prefs = Prefs {
            disk_folder: self.disk_folder.clone(),
            gpu_adapter: self.gpu_name.clone(),
            selected_test: (self.selected != View::default()).then(|| self.selected.key().to_string()),
            summary_tile: self.summary_tile,
            rest: crate::addons::read_settings::<Prefs>(&self.saved).rest,
        };
        match crate::addons::write_settings(&prefs) {
            serde_json::Value::Null if !self.saved.is_object() => self.saved.clone(),
            v => v,
        }
    }

    fn load_settings(&mut self, settings: &serde_json::Value) {
        let prefs = crate::addons::read_settings::<Prefs>(settings);
        self.disk_folder = prefs.disk_folder.filter(|d| !d.is_empty());
        self.gpu_name = prefs.gpu_adapter.filter(|n| !n.is_empty());
        self.gpu_choice = None;
        self.selected = prefs.selected_test.as_deref().and_then(View::from_key).unwrap_or_default();
        self.summary_tile = prefs.summary_tile;
        self.saved = settings.clone();
    }

    /// The test folder, the video card the GPU test runs on, and the
    /// Summary tile.
    fn settings_section(&mut self, ui: &mut Ui, page: &mut PageContext) {
        let idle = !self.engine.busy();
        parts::group_heading(ui, tr("benchmarks.settings.tests"));
        let folder = self.test_folder().map_or_else(|e| tr(e).to_string(), |f| f.display().to_string());
        let (label, hint) = (tr("benchmarks.settings.testFolder"), tr("benchmarks.settings.testFolderHint"));
        if parts::setting_folder(ui, label, Some(hint), &folder, None, idle && self.context.is_some()) == parts::FolderAct::Choose {
            if let Some(dir) = self.context.as_ref().and_then(|c| crate::platform::chosen(c.pick_folder(tr(CHOOSE_FOLDER), tr(CHOOSE)), &mut page.actions)) {
                self.disk_folder = Some(dir);
            }
        }
        self.card_choice(ui, idle);
        parts::group_heading(ui, tr("benchmarks.settings.summary"));
        parts::setting_switch(ui, tr("benchmarks.settings.tile"), Some(tr("benchmarks.settings.tileHint")), &mut self.summary_tile);
    }

    /// The last overall score and its date, when the tile is on.
    fn summary(&mut self, ui: &mut Ui, page: &mut PageContext) {
        if let Some(lines) = self.summary_lines() {
            crate::addons::summary_tile(ui, page, self.name(), lines);
        }
    }

    /// Reads the history and the hardware lines again.
    fn refresh(&mut self) {
        self.read_history();
        self.cpu_line = Some(cpu_line());
        self.mem_total = Some(total_ram());
        self.adapters = Some(gpu::adapters());
    }

    fn ui(&mut self, ui: &mut Ui, page: &mut PageContext) {
        self.settle();
        let st = self.engine.state();
        let t = theme::of_ui(ui);
        let now = crate::platform::local_secs();
        if st.running.is_some() || !self.watching.is_empty() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        ui.spacing_mut().item_spacing.y = 12.0;
        // Red banners above the band: the debug build, an unreadable history.
        if let Some(warning) = debug_build_warning() {
            parts::alert_banner(ui, &format!("{warning}. {}", tr(NOT_SAVED)));
        }
        if let Some(warning) = self.history_warning.clone() {
            parts::alert_banner(ui, &warning);
        }
        if let Some(notice) = &self.history_notice {
            ui.label(RichText::new(notice).size(12.0).color(t.label));
        }
        self.band(ui, &st);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 20.0;
            ui.vertical(|ui| {
                ui.set_width(RAIL_WIDTH);
                self.rail(ui, &st, now);
            });
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                self.view(ui, &st, now, &mut page.actions);
                if self.selected.test().is_some() {
                    let cpu = format!("{:.0}", page.sample.cpu_total);
                    ui.label(RichText::new(tf("benchmarks.view.closeApps", &[("percent", &cpu)])).size(12.0).color(t.label));
                    ui.add_space(6.0);
                    self.history_panel(ui);
                }
            });
        });
    }

    /// Cancels the running test (its test file is deleted), waits for its
    /// thread to end and forgets every result; the selected test and the
    /// settings stay, and the history stays in its file for the next start.
    fn stop(&mut self) {
        self.engine.shutdown();
        *self = Benchmarks {
            selected: self.selected,
            history_file: self.history_file.take(),
            disk_folder: self.disk_folder.take(),
            gpu_choice: self.gpu_choice,
            gpu_name: self.gpu_name.take(),
            summary_tile: self.summary_tile,
            saved: std::mem::take(&mut self.saved),
            ..Benchmarks::default()
        };
    }
}
