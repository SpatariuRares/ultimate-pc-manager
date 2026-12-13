//! The side panel: a job's packages, output and summary, or the entry
//! picked in the scope (ticked results, a result, an installed package).

use super::*;

impl PackageManager {
    /// The panel while a job runs (or ended): a series' packages with their
    /// status, the output of the one running and the summary; or the single
    /// install, its output and its log.
    pub(super) fn draw_job_panel(&mut self, ui: &mut Ui, st: &State, job: Job) {
        let pal = crate::theme::of_ui(ui);
        let mut asked = Vec::new();
        match job {
            Job::Series(b) => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if b.done { tr("packageManager.series.thisRun") } else { tr("packageManager.series.thisSeries") }).size(14.0).strong().color(pal.text));
                    ui.label(RichText::new(tn("packageManager.series.packages", b.items.len() as u64, &[])).size(14.0).color(pal.label));
                });
                for (i, item) in b.items.iter().enumerate() {
                    let status = item.status.text(b.kind);
                    let (word, why) = status_parts(&status);
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(16.0, 18.0), egui::Sense::hover());
                        if item.admin {
                            crate::widgets::parts::shield(ui.painter(), r.center(), crate::widgets::icons::Ink::Theme);
                        }
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.horizontal(|ui| {
                                ui.add(egui::Label::new(RichText::new(&item.package.name).color(pal.text)).truncate());
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if b.done && item.log.is_some() && matches!(item.status, Status::Failed(_) | Status::Cancelled) && ui.link(RichText::new(tr("packageManager.openLog")).size(12.0)).clicked() {
                                        asked.push(Command::OpenItemLog(i));
                                    }
                                    if matches!(item.status, Status::Manual(_)) && ui.link(RichText::new(tr("packageManager.series.openSite")).size(12.0)).clicked() {
                                        asked.push(Command::OpenItemSite(i));
                                    }
                                    ui.label(RichText::new(word).size(12.0).color(status_color(&item.status, &pal)));
                                    if item.status == Status::Running {
                                        ui.spinner();
                                    }
                                });
                            });
                            if !why.is_empty() {
                                ui.add(egui::Label::new(RichText::new(why).size(12.0).color(pal.label)).wrap());
                            }
                            if item.admin {
                                ui.label(RichText::new(tr("packageManager.series.needsAdmin")).size(12.0).color(pal.label));
                            }
                            // A series never builds an AUR package: each one
                            // waiting for review is confirmed on its own.
                            if let (true, Status::NotStarted(why)) = (b.done, &item.status) {
                                if let Some(review) = review_offer(&item.package, why) {
                                    review_confirmation(ui, &pal, &item.package, &review, st.busy.is_none(), &mut asked);
                                }
                            }
                        });
                    });
                    crate::widgets::separator(ui);
                }
                if !b.done {
                    let running = b.items.iter().find(|i| i.status == Status::Running);
                    let lines = running.map_or_else(|| st.sources.primary(), |i| st.sources.serving(&i.package.catalog)).last_lines(&b.lines.join("\n"), 5);
                    if !lines.is_empty() {
                        let name = b.items.iter().find(|i| i.status == Status::Running).map(|i| i.package.name.as_str()).unwrap_or(tr("packageManager.series.thePackage"));
                        ui.label(RichText::new(tf("packageManager.lastLinesFrom", &[("name", &name)])).size(12.0).color(pal.label));
                        output_box(ui, &lines);
                    }
                } else {
                    for line in b.summary(st.sources) {
                        ui.add(egui::Label::new(RichText::new(line).color(pal.text)).wrap());
                    }
                    crate::widgets::separator(ui);
                    if ui.link(RichText::new(tr("packageManager.series.openLogs")).size(12.5)).clicked() {
                        asked.push(Command::OpenLogs);
                    }
                }
            }
            Job::Single(install) => {
                ui.add(egui::Label::new(RichText::new(&install.package.name).font(display_font(ui, 20.0)).color(pal.text)).wrap());
                ui.label(RichText::new(format!("{} \u{b7} {}", install.package.id, install.package.catalog)).size(12.0).color(pal.label));
                let lines = install.last_lines(st.sources);
                if !lines.is_empty() {
                    ui.label(RichText::new(tr("packageManager.lastLines")).size(12.0).color(pal.label));
                    output_box(ui, &lines);
                }
                if let Some(super::super::Outcome::NotStarted(why)) = &install.outcome {
                    if let Some(review) = review_offer(&install.package, why) {
                        crate::widgets::separator(ui);
                        review_confirmation(ui, &pal, &install.package, &review, st.busy.is_none(), &mut asked);
                    }
                }
                if install.outcome.is_some() {
                    crate::widgets::separator(ui);
                    if ui.link(RichText::new(tr("packageManager.openLog")).size(12.5)).clicked() {
                        asked.push(Command::OpenLog);
                    }
                }
            }
            Job::Waiting(_) => self.draw_pick_panel(ui, st),
        }
        self.ask(ui, asked);
    }

    /// The panel of the scope: the ticked results, the selected result or
    /// installed package, or the bundle shown.
    pub(super) fn draw_pick_panel(&mut self, ui: &mut Ui, st: &State) {
        let pal = crate::theme::of_ui(ui);
        let idle = st.busy.is_none();
        let mut asked = Vec::new();
        let placeholder = |ui: &mut Ui| {
            ui.label(RichText::new(tr("packageManager.panel.placeholder")).color(pal.label));
        };
        match self.view.scope {
            Scope::Results => {
                let Search::Found { packages, .. } = &st.search else { return placeholder(ui) };
                let ticked: Vec<_> = packages.iter().filter(|p| self.selected.iter().any(|(c, id)| &p.catalog == c && &p.id == id)).cloned().collect();
                if ticked.len() > 1 {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(ticked.len().to_string()).font(display_font(ui, 20.0)).color(pal.text));
                        ui.label(RichText::new(tr("packageManager.panel.ticked")).size(14.0).strong().color(pal.text));
                    });
                    for p in &ticked {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("\u{2022} {}", p.name)).color(pal.soft));
                            ui.label(RichText::new(&p.version).color(pal.label));
                        });
                    }
                    ui.add(egui::Label::new(RichText::new(tr("packageManager.panel.tickedNote")).size(12.0).color(pal.label)).wrap());
                    crate::widgets::separator(ui);
                    ui.horizontal_wrapped(|ui| {
                        if crate::widgets::parts::primary_button(ui, &tf("packageManager.installSelected", &[("count", &ticked.len())]), idle).clicked() {
                            asked.push(Command::InstallAll(ticked.clone()));
                            self.selected.clear();
                        }
                        if crate::widgets::parts::outline_button(ui, tr("packageManager.panel.clearTicks"), true).clicked() {
                            self.selected.clear();
                        }
                    });
                } else {
                    let found = match &self.view.pick {
                        Some(Pick::Result(c, id)) => packages.iter().find(|p| &p.catalog == c && &p.id == id),
                        _ => None,
                    };
                    let Some(p) = found else { return placeholder(ui) };
                    ui.add(egui::Label::new(RichText::new(&p.name).font(display_font(ui, 20.0)).color(pal.text)).wrap());
                    ui.label(RichText::new(tf("packageManager.panel.fromCatalog", &[("catalog", &p.catalog)])).color(pal.label));
                    ui.label(RichText::new(tr("packageManager.columns.version")).size(12.0).color(pal.label));
                    ui.label(RichText::new(&p.version).font(display_font(ui, 20.0)).color(pal.text));
                    let on_pc = if p.installed { RichText::new(tr("packageManager.result.installed")).color(pal.green) } else { RichText::new(tr("packageManager.panel.notInstalled")).color(pal.text) };
                    key_values(ui, "package-manager-result", vec![(tr("packageManager.columns.id"), RichText::new(&p.id).monospace()), (tr("packageManager.columns.catalog"), RichText::new(p.origin())), (tr("packageManager.panel.onThisPc"), on_pc)]);
                    crate::widgets::separator(ui);
                    if p.installed {
                        ui.label(RichText::new(tr("packageManager.panel.alreadyInstalled")).color(pal.green));
                    } else if crate::widgets::parts::primary_button(ui, &tf("packageManager.panel.install", &[("name", &p.name)]), idle).clicked() {
                        asked.push(Command::Install(p.clone()));
                    }
                }
            }
            Scope::Installed => {
                let Listing::Read { packages, .. } = &st.installed.listing else { return placeholder(ui) };
                let found = match &self.view.pick {
                    Some(Pick::Installed(id)) => packages.iter().find(|p| &p.id == id),
                    _ => None,
                };
                let Some(p) = found else { return placeholder(ui) };
                ui.add(egui::Label::new(RichText::new(&p.name).font(display_font(ui, 20.0)).color(pal.text)).wrap());
                ui.label(RichText::new(&p.id).monospace().color(pal.label));
                egui::Grid::new("package-manager-installed-versions").num_columns(2).spacing(vec2(18.0, 4.0)).show(ui, |ui| {
                    ui.label(RichText::new(tr("packageManager.result.installed")).size(12.0).color(pal.label));
                    ui.label(RichText::new(if p.has_update() { tr("packageManager.columns.available") } else { "" }).size(12.0).color(pal.amber));
                    ui.end_row();
                    ui.label(RichText::new(&p.version).font(display_font(ui, 18.0)).color(pal.text));
                    ui.label(RichText::new(if p.has_update() { p.available.as_str() } else { "" }).font(display_font(ui, 18.0)).color(pal.amber));
                    ui.end_row();
                });
                crate::widgets::separator(ui);
                ui.horizontal_wrapped(|ui| {
                    if p.has_update() && crate::widgets::parts::primary_button(ui, &tf("packageManager.panel.updateTo", &[("version", &p.available)]), idle).clicked() {
                        asked.push(Command::Update(p.update()));
                    }
                    if crate::widgets::parts::destructive_button(ui, tr("packageManager.installed.uninstall"), idle).clicked() {
                        asked.push(Command::Uninstall(p.clone()));
                    }
                });
            }
            Scope::Bundles => {
                let Some(BundleView::Draft { rows, .. } | BundleView::Opened { rows, .. }) = &st.bundle else { return placeholder(ui) };
                let ticked = rows.iter().filter(|r| r.ticked).count();
                let manual = rows.iter().filter(|r| matches!(r.entry, super::super::bundle::Entry::Manual { .. })).count();
                let problems = rows.iter().filter(|r| r.entry.problem(st.sources, &st.inactive_catalogs).is_some()).count();
                ui.label(RichText::new(tr("packageManager.panel.aboutBundle")).size(14.0).strong().color(pal.text));
                let mut lines = vec![
                    (tr("packageManager.panel.entries"), RichText::new(tf("packageManager.panel.entriesValue", &[("count", &rows.len()), ("ticked", &ticked)]))),
                    (tr("packageManager.panel.byHand"), RichText::new(tf("packageManager.panel.byHandValue", &[("count", &manual)]))),
                ];
                if problems > 0 {
                    lines.push((tr("packageManager.panel.problems"), RichText::new(tf("packageManager.panel.problemsValue", &[("count", &problems)])).color(pal.amber)));
                }
                lines.push((tr("packageManager.panel.folder"), RichText::new(self.bundle_folder().display().to_string()).size(12.0)));
                key_values(ui, "package-manager-bundle-about", lines);
                ui.add(egui::Label::new(RichText::new(tr("packageManager.panel.bundleNote")).size(12.0).color(pal.label)).wrap());
            }
        }
        self.ask(ui, asked);
    }
}
