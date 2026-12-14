//! The Score view and the history side panel, with Clear History.

use super::*;

impl Benchmarks {
    /// The Score view: the overall score, each scored test's score with a
    /// bar that marks 100, the reference machine and the version note.
    pub(super) fn score_view(&self, ui: &mut Ui) {
        let t = theme::of_ui(ui);
        let overall = self.overall_score();
        let card = egui::Frame::new()
            .fill(t.panel)
            .stroke(egui::Stroke::new(1.0, t.line))
            .corner_radius(egui::CornerRadius::same(6))
            .inner_margin(egui::Margin::same(20));
        card.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 14.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                match &overall {
                    Some((s, _)) => ui.label(RichText::new(score::text(*s)).font(widgets::display_font(ui, 52.0)).color(t.amber)),
                    None => ui.label(RichText::new(tr(NOT_RUN)).size(20.0).color(t.label)),
                };
                ui.label(RichText::new(tr(SCORE_HOW)).color(t.soft));
            });
            if let Some((_, date)) = &overall {
                ui.label(RichText::new(tf("benchmarks.score.lastRun", &[("date", &short_date(date))])).color(t.label));
            }
            let bar_width = (ui.available_width() - 56.0 - 90.0 - 28.0).max(80.0);
            egui::Grid::new("bench-scores").num_columns(3).min_col_width(56.0).spacing([14.0, 12.0]).show(ui, |ui| {
                for test in score::SCORED {
                    ui.label(RichText::new(test.label()).color(t.soft));
                    let s = self.last_scored(test).and_then(|r| r.score);
                    let (fill, mark) = score::bar(s.unwrap_or(0.0));
                    parts::bullet_bar(ui, bar_width, fill, test_color(&t, test), Some(mark), None);
                    match s {
                        Some(s) => ui.label(RichText::new(score::text(s)).font(widgets::display_font(ui, 14.0)).color(t.text)),
                        None => ui.label(RichText::new(tr(NOT_RUN)).color(t.label)),
                    };
                    ui.end_row();
                }
            });
            ui.separator();
            ui.spacing_mut().item_spacing.y = 4.0;
            let note = format!("{} {} {}", tr(score::REFERENCE), tr(score::NOTE), tr(NO_SCORE_TESTS));
            ui.add(egui::Label::new(RichText::new(note).size(12.0).color(t.label)).wrap());
        });
    }

    /// Clear History… is offered: the selected test has runs and no test
    /// is running.
    pub(super) fn can_clear(&self) -> bool {
        self.selected.test().is_some_and(|t| !self.history.runs(t.name()).is_empty()) && !self.engine.busy()
    }

    /// Clear History…: asks first (nothing to ask while the selected test
    /// has no runs).
    pub fn ask_clear(&mut self) {
        self.clear_asked = self.selected.test().is_some_and(|t| !self.history.runs(t.name()).is_empty());
    }

    /// The open Clear History question: "Clear CPU benchmark history?".
    pub fn clear_question(&self) -> Option<String> {
        let test = self.selected.test()?;
        self.clear_asked.then(|| tf("benchmarks.history.clearQuestion", &[("test", &test.label())]))
    }

    /// The answer to Clear History: removes the selected test's runs when
    /// `clear`.
    pub fn answer_clear(&mut self, clear: bool) {
        if !std::mem::take(&mut self.clear_asked) || !clear {
            return;
        }
        let Some(test) = self.selected.test() else { return };
        if let Err(e) = self.history.clear(test.name()) {
            self.history_warning = Some(e);
        }
    }

    /// The side panel: the selected test's history and Clear History….
    pub(super) fn history_panel(&mut self, ui: &mut Ui) {
        let Some(test) = self.selected.test() else { return };
        let t = theme::of_ui(ui);
        let count = self.history.runs(test.name()).len();
        let can_clear = self.can_clear() && !self.clear_asked;
        let mut ask = false;
        egui::Frame::new()
            .fill(t.panel)
            .stroke(egui::Stroke::new(1.0, t.line))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(18, 14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(history_title(test)).size(14.0).strong().color(t.text));
                    if count > 0 {
                        ui.label(RichText::new(tn("benchmarks.history.runs", count as u64, &[])).size(12.0).color(t.label));
                    }
                    if can_clear {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ask = ui.add(egui::Button::new(RichText::new(tr("benchmarks.history.clear")).color(t.red)).frame(false)).clicked();
                        });
                    }
                });
                self.clear_confirm(ui);
                let runs = self.history.runs(test.name());
                if runs.is_empty() {
                    ui.label(RichText::new(tr(history::EMPTY)).color(t.label));
                } else {
                    egui::ScrollArea::vertical().id_salt("bench-history").max_height(220.0).show(ui, |ui| {
                        let columns = history_columns(test);
                        let width = ((ui.available_width() - 10.0 * columns.len() as f32) / columns.len() as f32).max(60.0);
                        egui::Grid::new("bench-history-grid").num_columns(columns.len()).min_col_width(width).spacing([10.0, 8.0]).show(ui, |ui| {
                            for column in &columns {
                                ui.label(RichText::new(column).size(11.5).color(t.label));
                            }
                            ui.end_row();
                            for (i, run) in runs.iter().enumerate() {
                                let ink = if i == 0 { t.text } else { t.soft };
                                ui.label(RichText::new(short_date(&run.date)).color(ink));
                                for &(name, unit) in test.figures() {
                                    let text = run.figures.iter().find(|f| f.name == *name).map(|f| crate::locale_format::Format::active().number(f.value, unit.decimals));
                                    ui.label(RichText::new(text.unwrap_or_else(|| "\u{2014}".into())).color(ink));
                                }
                                if score::SCORED.contains(&test) {
                                    ui.label(RichText::new(run.score.map_or_else(|| "\u{2014}".to_string(), score::text)).color(ink));
                                }
                                ui.label(RichText::new(&run.version).color(t.label));
                                ui.end_row();
                            }
                        });
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(RichText::new(tr(IF_A_TEST_FAILS)).size(12.0).color(t.label));
                    ui.label(RichText::new(failure_tip(test)).size(12.0).color(t.label));
                });
            });
        if ask {
            self.ask_clear();
        }
    }

    /// The Clear History confirmation, inline in the history, while it is open.
    fn clear_confirm(&mut self, ui: &mut Ui) {
        let Some(question) = self.clear_question() else { return };
        let t = theme::of_ui(ui);
        let mut decided = None;
        egui::Frame::new().fill(t.warm_note).corner_radius(egui::CornerRadius::same(5)).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(question).color(t.text));
                ui.label(RichText::new(tr(CANT_BE_UNDONE)).color(t.soft));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if parts::outline_button(ui, tr("benchmarks.history.keep"), true).clicked() {
                        decided = Some(false);
                    }
                    if parts::destructive_button(ui, tr("benchmarks.history.clearButton"), true).clicked() {
                        decided = Some(true);
                    }
                });
            });
        });
        if let Some(clear) = decided {
            self.answer_clear(clear);
        }
    }
}
