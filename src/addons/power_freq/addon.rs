//! The [`Addon`] implementation of Power & Freq.

use super::*;

impl Addon for PowerFreq {
    fn id(&self) -> &'static str {
        "power-freq"
    }
    fn aliases(&self) -> &'static [&'static str] {
        // A longer page id.
        &["power-and-freq"]
    }
    fn description(&self) -> &'static str {
        crate::i18n::t("powerFreq.description")
    }
    fn requirements(&self) -> Requirements {
        words::requirements()
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: Declared::LOW, network: Declared::NONE, disk: Declared::NONE, when: "powerFreq.use.when" }
    }

    fn start(&mut self, context: &AddonContext) {
        self.context = Some(context.clone());
        self.share_probe_consent();
        self.on = true;
        self.sync_alerts();
    }

    fn stop(&mut self) {
        self.on = false;
        self.watcher = None;
        self.drawing = None;
        (self.page_on, self.tile_on) = (false, false);
        self.stats = Default::default();
    }

    fn page_hidden(&mut self) {
        // The host drops the page's sensors itself.
        self.page_on = false;
        if !self.tile_on {
            // The service keeps them while anyone else holds interest; the
            // next frame brings them back.
            self.stats = Default::default();
        }
    }

    fn summary_hidden(&mut self) {
        self.tile_on = false;
        if !self.page_on {
            self.stats = Default::default();
        }
    }

    /// The values of the whole PC this PC reads ([`tile_lines`]).
    fn summary(&mut self, ui: &mut Ui, page: &mut PageContext) {
        self.tile_on = self.prefs.summary_tile;
        if !self.tile_on {
            return;
        }
        self.drawing = page.sensors();
        let frame = self.frame(page.settings.interval_ms());
        // Between frames the host alone holds the interest.
        self.drawing = None;
        let Some(frame) = frame else {
            crate::addons::summary_tile(ui, page, self.name(), vec![tr(WAITING).to_string()]);
            return;
        };
        crate::addons::summary_tile(ui, page, self.name(), tile_lines(&frame, page.settings.fahrenheit));
        self.power_mode_control(ui, "tile");
        self.pinned_rows(ui, &frame, page);
    }

    fn settings_section(&mut self, ui: &mut Ui, page: &mut PageContext) {
        use crate::widgets::parts::{group_heading, setting_note, setting_switch};
        let _ = page;
        group_heading(ui, tr("powerFreq.settings.readings"));
        setting_switch(ui, tr("powerFreq.settings.showUnavailable"), None, &mut self.prefs.show_unavailable);
        if setting_switch(ui, tr("powerFreq.settings.allowProbe"), None, &mut self.prefs.smart_probe) {
            self.share_probe_consent();
        }
        setting_note(ui, tr(SMART_PROBE_WARNING));
        group_heading(ui, tr("powerFreq.settings.summary"));
        setting_switch(ui, tr("powerFreq.settings.summaryTile"), Some(tr("powerFreq.settings.summaryTileNote")), &mut self.prefs.summary_tile);
        group_heading(ui, tr("powerFreq.settings.graph"));
        ui.horizontal(|ui| {
            ui.label(tr("powerFreq.settings.graphShows"));
            let shown = |s: u64| crate::sensors::service::History::new(std::time::Duration::from_secs(s)).caption("").to_lowercase();
            egui::ComboBox::from_id_salt("power_history_window").selected_text(shown(self.prefs.history_window_s)).show_ui(ui, |ui| {
                for s in HISTORY_WINDOWS_S {
                    ui.selectable_value(&mut self.prefs.history_window_s, s, shown(s));
                }
            });
        });
        if self.alerts_here() {
            self.alerts_section(ui, page);
        }
    }

    /// Its choices (selected sensor, closed rows, Settings), with the
    /// other fields it was given; `Null` while nothing was chosen or saved.
    fn settings(&self) -> serde_json::Value {
        let untouched = self.selected.is_none() && self.view.collapsed.is_empty() && self.prefs == Prefs::default() && self.alerts.is_empty() && self.pinned.is_empty();
        if self.saved.is_null() && untouched {
            return serde_json::Value::Null;
        }
        let mut settings = if self.saved.is_object() { self.saved.clone() } else { serde_json::json!({}) };
        let mine = Saved { selected: self.selected.clone(), collapsed: self.view.collapsed.clone(), prefs: self.prefs, alerts: self.alerts.clone(), pinned: self.pinned.clone() };
        if let (Some(all), Ok(serde_json::Value::Object(fields))) = (settings.as_object_mut(), serde_json::to_value(mine)) {
            all.extend(fields);
            if self.prefs.history_window_s == DEFAULT_HISTORY_WINDOW_S {
                // The default is not written, as before the setting existed.
                all.remove("history_window_s");
            }
            if self.alerts.is_empty() {
                // The last alert was deleted: no key, as before alerts existed.
                all.remove("alerts");
            }
            if self.pinned.is_empty() {
                // The last pin was removed: no key, as before pins existed.
                all.remove("pinned");
            }
        }
        settings
    }

    /// Reads its choices; settings it cannot read give the defaults.
    fn load_settings(&mut self, settings: &serde_json::Value) {
        let Saved { selected, collapsed, prefs, alerts, pinned } = read_settings::<Saved>(settings);
        (self.selected, self.view.collapsed, self.prefs, self.alerts, self.pinned) = (selected, collapsed, prefs, alerts, pinned);
        self.saved = settings.clone();
        self.share_probe_consent();
        self.sync_alerts();
    }

    /// The alerts' watcher, while it runs.
    fn threads(&self) -> usize {
        self.watcher.as_ref().map_or(0, |w| usize::from(w.running()))
    }

    /// Drawn on every page: keeps the alerts' unit in step with the app's
    /// and names the triggered alerts in red.
    fn status_bar(&mut self, ui: &mut Ui, page: &mut PageContext) {
        self.fahrenheit = page.settings.fahrenheit;
        self.sync_alerts();
        let triggered = self.watcher.as_ref().map(|w| w.tracked()).unwrap_or_default().into_iter().filter(|t| t.status.active).count();
        if triggered > 0 {
            let words = tn("powerFreq.alerts.active", triggered as u64, &[]);
            ui.label(RichText::new(words).color(theme::of_ui(ui).red));
        }
    }

    fn ui(&mut self, ui: &mut Ui, page: &mut PageContext) {
        self.page_on = true;
        self.drawing = page.sensors();
        let frame = self.frame(page.settings.interval_ms());
        let user = page.settings.theme();
        let accent = user.graphs.value;
        (self.view.now, self.view.interval_ms, self.view.fahrenheit) = (Some(Instant::now()), page.settings.interval_ms(), page.settings.fahrenheit);
        self.fahrenheit = page.settings.fahrenheit;
        self.view.hide_unavailable = !self.prefs.show_unavailable;
        let rows = tree_view(frame.as_deref(), &self.stats, &self.view);
        let top = frame.as_deref().map(|f| status(f, page.settings.fahrenheit));
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let width = ui.available_width() - 4.0;
            ui.spacing_mut().item_spacing.y = 12.0;
            let offer = ui.scope(|ui| {
                ui.set_width(width);
                self.status_band(ui, frame.as_deref().zip(top.as_ref()), accent)
            });
            if let Some(offer) = offer.inner {
                self.take_offer(ui, offer, page);
            }
            self.record_row(ui, page);
            self.power_mode_control(ui, "page");
            if let (Some(f), Some(s)) = (frame.as_deref(), &top) {
                self.tiles(ui, f, s, width);
            }
            const PANEL: f32 = 300.0;
            const GAP: f32 = 18.0;
            if width >= 760.0 {
                ui.horizontal_top(|ui| {
                    let tree_w = width - PANEL - GAP;
                    ui.vertical(|ui| {
                        ui.set_width(tree_w);
                        self.tree_box(ui, rows.as_deref(), frame.as_deref(), tree_w, &user);
                    });
                    ui.add_space(GAP - ui.spacing().item_spacing.x * 2.0);
                    ui.vertical(|ui| {
                        ui.set_width(PANEL);
                        self.side_panel(ui, frame.as_deref(), page);
                    });
                });
            } else {
                self.tree_box(ui, rows.as_deref(), frame.as_deref(), width, &user);
                self.side_panel(ui, frame.as_deref(), page);
            }
        });
        // Between frames the host alone holds the interest.
        self.drawing = None;
    }
}
