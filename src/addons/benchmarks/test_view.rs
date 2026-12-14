//! The rail, the status band and the selected test's view.

use super::*;

impl Benchmarks {
    /// The short state under a rail entry: "Not available yet", "Not run
    /// yet", "Running · 40%", "1234 Mops/sec · today at 21:30", "Cancelled"
    /// or "Failed · last result kept". `now` is the local time (seconds since 1970).
    pub(super) fn rail_status(&self, view: View, st: &engine::EngineState, now: i64) -> String {
        if view == View::Score {
            return self.overall_score().map_or_else(|| tr(NOT_RUN).to_string(), |(s, _)| score::text(s));
        }
        let Some(test) = view.test() else { return tr(page::NOT_AVAILABLE).to_string() };
        if st.running == Some(test.name()) {
            return tf("benchmarks.rail.running", &[("percent", &format!("{:.0}", st.progress * 100.0))]);
        }
        if st.running.is_some() && self.watching.contains(&test) && !st.ended.iter().any(|(n, _)| *n == test.name()) {
            return tr(WAITING).to_string();
        }
        match self.ended.get(test.name()) {
            None => match self.last_saved(test) {
                Some((Some(figure), at)) => format!("{figure} \u{b7} {}", page::when(at, now)),
                Some((None, at)) => page::when(at, now),
                None => tr(NOT_RUN).to_string(),
            },
            Some(RunEnd::Cancelled) => tr("benchmarks.status.cancelled").to_string(),
            Some(RunEnd::Failed) => tr(FAILED_KEPT).to_string(),
            Some(RunEnd::Complete { at }) => match st.results(test.name()).first() {
                Some(f) => format!("{} \u{b7} {}", f.text(), page::when(*at, now)),
                None => page::when(*at, now),
            },
        }
    }

    /// The tested-hardware line of `view` and when it last ran.
    pub(super) fn hardware_line(&mut self, view: View, now: i64) -> Option<String> {
        let test = view.test()?;
        let hardware = match test {
            // The card the last saved run tested (also after a restart), else
            // the one it would test.
            Test::Gpu => match self.history.runs(gpu::NAME).first() {
                Some(run) => tf("benchmarks.view.testedOn", &[("hardware", &run.hardware)]),
                None => self.card_name(),
            },
            _ => self.hardware(test),
        };
        let ran = match self.last_saved(test) {
            Some((_, at)) => tf("benchmarks.view.lastRun", &[("when", &page::when(at, now))]),
            None => tr(NOT_RUN).to_string(),
        };
        Some(format!("{hardware} \u{b7} {ran}"))
    }

    /// The rail: CPU, GPU, Disk | Internet | Score, then Memory (added),
    /// each with its state.
    pub(super) fn rail(&mut self, ui: &mut Ui, st: &engine::EngineState, now: i64) {
        #[cfg(test)]
        self.drawn.rail.clear();
        let t = theme::of_ui(ui);
        ui.spacing_mut().item_spacing.y = 2.0;
        for view in View::RAIL {
            if view.added() {
                ui.add_space(24.0);
            } else if view.separated() {
                ui.add_space(6.0);
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
                ui.painter().rect_filled(r.shrink2(egui::vec2(10.0, 0.0)), 0.0, t.line);
                ui.add_space(6.0);
            }
            let (score, status) = match view.test() {
                None => (self.overall_score().map(|(s, _)| (score::text(s), t.amber)), tr(SCORE_RAIL).to_string()),
                Some(test) => (self.last_scored(test).and_then(|r| r.score).map(|s| (score::text(s), t.text)), self.rail_status(view, st, now)),
            };
            let running = view.test().is_some_and(|test| st.running == Some(test.name()));
            let status_color = if running {
                t.link
            } else if status == tr(FAILED_KEPT) {
                t.red
            } else {
                t.label
            };
            let item = parts::RailItem { name: view.label(), tag: view.added().then(|| tr("benchmarks.rail.added")), score, status: &status, status_color };
            let r = parts::rail_item(ui, &item, self.selected == view);
            if r.clicked() {
                self.selected = view;
            }
            #[cfg(test)]
            self.drawn.rail.push(r.id);
        }
    }

    /// The status band: a dot, how the run is going or how it ended and a
    /// line under it; Run All Benchmarks on the right (Cancel during Run All).
    pub(super) fn band(&mut self, ui: &mut Ui, st: &engine::EngineState) {
        let t = theme::of_ui(ui);
        let run_all = self.run_all_line(st);
        let (dot, head, head_color, sub) = if let Some(line) = &run_all {
            (t.link, line.clone(), t.text, tr(RUN_ALL_LINE).to_string())
        } else if let Some(name) = st.running {
            let test = RUN_ALL.into_iter().chain([Test::Memory]).find(|t| t.name() == name);
            let shown = shown_test(name);
            let title = test.map_or(shown, |t| View::RAIL.into_iter().find(|v| v.test() == Some(t)).map_or(shown, View::title));
            let head = match (st.status(), st.phase) {
                (Some(s), _) => s,
                (None, Some(phase)) => tf("benchmarks.band.running", &[("test", &title), ("phase", &lowercase_first(tr(phase)))]),
                (None, None) => title.to_string(),
            };
            (t.link, head, t.text, test.map(|t| self.hardware(t)).unwrap_or_default())
        } else {
            match (&st.outcome, st.status()) {
                (Some(engine::Outcome::Failed { .. }), Some(s)) => (t.red, s, t.red, tr("benchmarks.band.failedLine").to_string()),
                (Some(engine::Outcome::Cancelled), Some(s)) => (t.label, s, t.text, tr("benchmarks.band.cancelledLine").to_string()),
                (_, Some(s)) => (t.green, s, t.text, tr(READY_LINE).to_string()),
                (_, None) => (t.green, tr("benchmarks.band.ready").to_string(), t.text, tr(READY_LINE).to_string()),
            }
        };
        let mut clicked = false;
        egui::Frame::new()
            .fill(t.band)
            .stroke(egui::Stroke::new(1.0, t.line))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(18, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 5.0, dot);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(RichText::new(head).size(15.0).strong().color(head_color));
                        if !sub.is_empty() {
                            ui.label(RichText::new(sub).color(t.label));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if run_all.is_some() {
                            let label = if st.cancelling { tr("benchmarks.view.cancelling") } else { tr("benchmarks.view.cancel") };
                            if parts::secondary_button(ui, label, !st.cancelling).clicked() {
                                self.cancel();
                            }
                        } else {
                            let b = parts::secondary_button(ui, tr("benchmarks.runAll.button"), self.can_start());
                            clicked = b.on_hover_text(tr("benchmarks.runAll.tooltip")).clicked();
                        }
                    });
                });
            });
        if clicked {
            self.run_all();
        }
    }

    /// The "Video card" choice of the GPU view (when wgpu lists more than
    /// one card it matters which one is tested).
    pub(super) fn card_choice(&mut self, ui: &mut Ui, enabled: bool) {
        let cards = self.adapters().to_vec();
        let Some(current) = self.gpu_card() else { return };
        let mut choice = current.id;
        ui.add_enabled_ui(enabled, |ui| {
            parts::setting_combo(ui, "benchmarks-card", tr("benchmarks.card.label"), Some(tr("benchmarks.card.hint")), current.name.as_str(), |ui| {
                for card in &cards {
                    ui.selectable_value(&mut choice, card.id, card.name.as_str());
                }
            });
        });
        if let Some(card) = cards.iter().find(|c| c.id == choice && choice != current.id) {
            self.choose_card(card);
        }
    }

    /// The selected test: title, hardware line, gauges, progress, Start.
    pub(super) fn view(&mut self, ui: &mut Ui, st: &engine::EngineState, now: i64, actions: &mut Vec<Action>) {
        let t = theme::of_ui(ui);
        let view = self.selected;
        let test = view.test();
        let running = test.is_some_and(|t| st.running == Some(t.name()));
        ui.spacing_mut().item_spacing.y = 8.0;
        // Header: title and hardware on the left, Start (or Cancel) on the right.
        let hardware = match view {
            View::Score => Some(tr(SCORE_HARDWARE).to_string()),
            _ => self.hardware_line(view, now),
        };
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label(RichText::new(view.title()).font(widgets::display_font(ui, 20.0)).color(t.text));
                if let Some(line) = hardware {
                    ui.label(RichText::new(line).color(t.label));
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let size = egui::vec2(120.0, 38.0);
                match test {
                    Some(_) if running => {
                        let label = if st.cancelling { tr("benchmarks.view.cancelling") } else { tr("benchmarks.view.cancel") };
                        if sized(ui, size, |ui| parts::secondary_button(ui, label, !st.cancelling)).clicked() {
                            self.cancel();
                        }
                    }
                    Some(test) => {
                        let enabled = self.can_start();
                        let r = sized(ui, size, |ui| parts::primary_button(ui, tr("benchmarks.view.start"), enabled));
                        #[cfg(test)]
                        {
                            self.drawn.start = Some(r.id);
                        }
                        if r.clicked() {
                            self.run(test);
                        }
                    }
                    None => {
                        sized(ui, size, |ui| parts::primary_button(ui, tr("benchmarks.view.start"), false));
                    }
                }
            });
        });
        let Some(test) = test else {
            if view == View::Score {
                self.score_view(ui);
            } else {
                ui.label(tr(page::NOT_AVAILABLE));
            }
            return;
        };
        if view == View::Disk {
            self.disk_folder_row(ui, st, actions);
        }
        ui.label(RichText::new(test.about()).color(t.label));
        if view == View::Gpu {
            self.card_choice(ui, !self.engine.busy());
        }
        if view == View::Internet {
            ui.label(RichText::new(tf("benchmarks.view.uses", &[("host", &internet::HOST)])).color(t.label));
        }
        if running {
            let phase = st.status().or(st.phase.map(|p| tr(p).to_string())).unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label(RichText::new(phase).size(12.0).color(t.soft));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(crate::locale_format::Format::active().percent(st.progress as f64 * 100.0, 0)).size(12.0).color(t.soft));
                });
            });
            parts::progress_line(ui, st.progress, test_color(&t, test));
        }
        ui.add_space(4.0);
        let shown = if running { &st.partial[..] } else { st.results(test.name()) };
        self.figure_cards(ui, test, shown, running);
    }

    /// One card per figure of `test`: the value `shown` (else the last saved
    /// run's, unless `live`), its score, a bar against the reference machine
    /// and the best run, and a line of the last runs.
    fn figure_cards(&self, ui: &mut Ui, test: Test, shown: &[engine::Figure], live: bool) {
        let t = theme::of_ui(ui);
        let runs = self.history.runs(test.name());
        let figures = self.selected.gauges();
        let gap = 16.0;
        let avail = ui.available_width();
        let columns = if figures.len() > 1 && avail >= 2.0 * 300.0 + gap { 2 } else { 1 };
        let width = (avail - gap * (columns - 1) as f32) / columns as f32;
        for row in figures.chunks(columns) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for &(name, unit) in row {
                    let saved = |run: &history::Run| run.figures.iter().find(|f| f.name == name).map(|f| f.value);
                    let value = shown.iter().find(|f| f.name == name).map(|f| f.value).or_else(|| if live { None } else { runs.first().and_then(|r| saved(r)) });
                    let mut past: Vec<f64> = runs.iter().take(SPARK_RUNS).filter_map(|r| saved(r)).collect();
                    past.reverse();
                    let best = past.iter().copied().reduce(f64::max);
                    let reference = score::reference_figure(test, name);
                    let scale = page::card_scale(&[value, best, reference]);
                    let at = |v: f64| (v / scale) as f32;
                    let text = |v: f64| crate::locale_format::Format::active().number(v, unit.decimals);
                    let card_score = match (reference, value) {
                        (None, _) => Some((tr(NO_FIGURE_SCORE).to_string(), t.label)),
                        (Some(_), Some(v)) => score::figure_score(test, name, v).map(|s| {
                            (tf("benchmarks.score.figure", &[("score", &score::text(s))]), if score::meets_reference(s) { t.green } else { t.amber })
                        }),
                        (Some(_), None) => None,
                    };
                    let card = parts::FigureCard {
                        label: shown_figure(name),
                        color: test_color(&t, test),
                        score: card_score,
                        value: value.map_or_else(|| "\u{2014}".to_string(), text),
                        unit: unit.label,
                        value_color: match value {
                            None => t.faint,
                            Some(_) if live => t.soft,
                            Some(_) => t.text,
                        },
                    };
                    parts::figure_card(ui, width, &card, |ui| {
                        ui.spacing_mut().item_spacing.y = 5.0;
                        let bar = ui.available_width();
                        parts::bullet_bar(ui, bar, value.map_or(0.0, at), test_color(&t, test), reference.map(at), best.map(at));
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            if let Some(r) = reference {
                                parts::legend_item(ui, &tf("benchmarks.view.referencePc", &[("value", &text(r))]), t.text);
                                ui.add_space(9.0);
                            }
                            if let Some(b) = best {
                                parts::legend_item(ui, &tf("benchmarks.view.yourBest", &[("value", &text(b))]), t.soft);
                            }
                        });
                        if past.len() > 1 {
                            ui.add_space(5.0);
                            ui.separator();
                            ui.horizontal(|ui| {
                                parts::run_sparkline(ui, egui::vec2(160.0, 30.0), &past, test_color(&t, test));
                                let lo = past.iter().copied().fold(f64::MAX, f64::min);
                                let line = tn("benchmarks.view.lastRuns", past.len() as u64, &[("low", &text(lo)), ("high", &text(best.unwrap_or(lo)))]);
                                ui.label(RichText::new(line).size(11.5).color(t.label));
                            });
                        }
                    });
                }
            });
        }
    }
}

impl Benchmarks {
    /// Under the test folder: its free space, "Choose…", and the refusal
    /// when the test file would not fit.
    fn disk_folder_row(&mut self, ui: &mut Ui, st: &engine::EngineState, actions: &mut Vec<Action>) {
        let sub = theme::of_ui(ui).label;
        let free = self.test_folder().ok().and_then(|f| disk::free_space(&f));
        ui.horizontal(|ui| {
            if let Some(free) = free {
                ui.label(RichText::new(tf("benchmarks.view.free", &[("size", &crate::locale_format::Format::active().bytes(free))])).color(sub));
            }
            self.choose_folder(ui, st.running.is_none(), actions);
        });
        if free.is_some_and(|f| f < (disk::CHUNK * disk::CHUNKS) as u64) {
            ui.colored_label(theme::of_ui(ui).red, tr(disk::NOT_ENOUGH_SPACE));
        }
    }

    /// "Choose…" (enabled when `enabled` and the platform can pick): sets
    /// the disk test's folder to the one picked.
    fn choose_folder(&mut self, ui: &mut Ui, enabled: bool, actions: &mut Vec<Action>) {
        if ui.add_enabled(enabled && self.context.is_some(), egui::Button::new(tr("benchmarks.view.chooseFolder"))).clicked() {
            if let Some(dir) = self.context.as_ref().and_then(|c| crate::platform::chosen(c.pick_folder(tr(CHOOSE_FOLDER), tr(CHOOSE)), actions)) {
                self.disk_folder = Some(dir);
            }
        }
    }
}
