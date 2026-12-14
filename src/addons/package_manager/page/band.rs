//! The status band: what is true now, a job running or winget's readiness
//! with its repair, the catalog update and "Check for updates".

use super::*;

impl PackageManager {
    /// The status band: what is true now. A job running (or the last one,
    /// until the user moves on) takes it; otherwise winget's readiness, its
    /// repair, the catalog update and "Check for updates".
    pub(super) fn draw_band(&mut self, ui: &mut Ui, st: &State, job: Option<Job>) {
        let pal = crate::theme::of_ui(ui);
        let mut asked = Vec::new();
        band(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            match job {
                Some(job) => self.job_band(ui, &pal, st, job, &mut asked),
                None => self.readiness_band(ui, &pal, st, &mut asked),
            }
        });
        self.ask(ui, asked);
    }

    fn readiness_band(&mut self, ui: &mut Ui, pal: &Theme, st: &State, asked: &mut Vec<Command>) {
        match &st.check {
            Check::NotChecked | Check::Checking => {
                busy_headline(ui, pal, &tf("packageManager.band.checking", &[("source", &st.sources.primary().name())]));
                band_line(ui, pal.soft, tr("packageManager.band.checkingNote"));
            }
            Check::Repairing => {
                busy_headline(ui, pal, tr("packageManager.band.registering"));
                band_line(ui, pal.soft, tr("packageManager.band.registeringNote"));
            }
            Check::Known(r) => {
                let ready = r.is_ready();
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    dot(ui, if ready { pal.green } else { pal.amber }, 10.0);
                    headline(ui, pal, &r.headline());
                    if ready {
                        ui.label(RichText::new(r.detail()).size(12.0).color(pal.label));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some((_, label)) = r.repair() {
                            if crate::widgets::parts::outline_button(ui, tr("packageManager.band.checkAgain"), true).clicked() {
                                self.begin_check();
                            }
                            if crate::widgets::parts::primary_button(ui, label, true).clicked() {
                                self.repair();
                            }
                        } else {
                            let reading = st.installed.listing == Listing::Reading;
                            if crate::widgets::parts::outline_button(ui, tr("packageManager.installed.checkUpdates"), !reading).clicked() {
                                asked.push(Command::ListInstalled);
                            }
                        }
                    });
                });
                if !ready {
                    band_line(ui, pal.soft, &r.detail());
                }
                // The other sources beside it: one absent from this PC is
                // explained in plain words, never shown as an error.
                // One that is missing offers its setup, as the first does.
                for (index, other) in st.others.iter().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        dot(ui, if other.is_ready() { pal.green } else { pal.label }, 8.0);
                        ui.label(RichText::new(other.headline()).size(13.0).color(pal.text));
                        ui.label(RichText::new(other.detail()).size(12.0).color(pal.label));
                        if let Some((_, label)) = other.repair() {
                            if crate::widgets::parts::outline_button(ui, label, true).clicked() {
                                self.set_up_other(index);
                            }
                        }
                    });
                }
            }
        }
        if let Some(text) = catalogs_text(&st.catalogs) {
            match &st.catalogs {
                Catalogs::Updating => busy_line(ui, &text),
                Catalogs::Failed(_) => band_line(ui, pal.red, &text),
                _ => band_line(ui, pal.soft, &text),
            }
        }
        if let Some(e) = &st.repair_error {
            band_line(ui, pal.red, e);
        }
    }

    fn job_band(&mut self, ui: &mut Ui, pal: &Theme, st: &State, job: Job, asked: &mut Vec<Command>) {
        match job {
            Job::Series(b) if !b.done => {
                let running = b.items.iter().position(|i| i.status == Status::Running);
                let title = match running {
                    Some(i) => tf("packageManager.series.running", &[("doing", &b.kind.doing()), ("index", &(i + 1)), ("total", &b.items.len()), ("name", &b.items[i].package.name)]),
                    None => st.busy.clone().unwrap_or_else(|| tn("packageManager.busy.doingMany", b.items.len() as u64, &[("doing", &b.kind.doing())])),
                };
                let done = b.items.iter().filter(|i| i.status.finished()).count();
                let waiting = b.items.iter().filter(|i| i.status == Status::Pending).count();
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    ui.spinner();
                    headline(ui, pal, &title);
                    ui.label(RichText::new(tf("packageManager.series.progress", &[("done", &done), ("waiting", &waiting)])).size(12.0).color(pal.label));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if b.stopping {
                            busy_line(ui, tr("packageManager.series.stopping"));
                        } else if ui.add(egui::Button::new(RichText::new(tr("packageManager.series.stopAfter")).size(13.0)).min_size(vec2(0.0, 34.0))).clicked() {
                            asked.push(Command::StopAfterCurrent);
                        }
                    });
                });
                if self.context.is_none() {
                    note_text(ui, Tone::Warm, tr("packageManager.series.turningOff"));
                }
            }
            Job::Series(b) => {
                let retry = !batch::failed(&b.items).is_empty();
                let clean = b.items.iter().all(|i| matches!(i.status, Status::Ok | Status::OkRestart | Status::Skipped(_) | Status::Manual(_)));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    dot(ui, if clean { pal.green } else { pal.amber }, 10.0);
                    headline(ui, pal, &series_headline(b));
                    if retry {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if crate::widgets::parts::primary_button(ui, tr("packageManager.series.retry"), st.busy.is_none()).clicked() {
                                asked.push(Command::RetryFailed);
                            }
                        });
                    }
                });
                if retry {
                    band_line(ui, pal.soft, tr("packageManager.series.retryNote"));
                }
            }
            Job::Single(install) => match &install.outcome {
                None => {
                    busy_headline(ui, pal, st.busy.as_deref().unwrap_or(tr("packageManager.busy.installingAny")));
                    band_line(ui, pal.soft, tr("packageManager.band.installWait"));
                }
                Some(outcome) => {
                    let source = st.sources.serving(&install.package.catalog);
                    let color = match outcome.status(source) {
                        Status::Ok => pal.green,
                        Status::OkRestart | Status::Skipped(_) | Status::Cancelled => pal.amber,
                        _ => pal.red,
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        dot(ui, color, 10.0);
                        ui.add(egui::Label::new(RichText::new(outcome.text(source, &install.package.name)).size(18.0).strong().color(pal.text)).wrap());
                    });
                }
            },
            Job::Waiting(text) => busy_headline(ui, pal, text),
        }
    }
}
