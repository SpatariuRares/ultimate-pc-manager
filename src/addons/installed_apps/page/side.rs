//! The side panel: the ticked apps, or the selected app's details and
//! actions.

use super::*;

impl AppsPage {
    pub(super) fn apps_side(&mut self, ui: &mut Ui, list: &[App], checked: bool, t: i64, idle: bool) {
        let ticked: Vec<&App> = list.iter().filter(|a| self.apps_ui.checked.contains(&a.key)).collect();
        let shown = if ticked.len() > 1 {
            Some(None)
        } else {
            self.apps_ui.selected.as_ref().and_then(|k| list.iter().find(|a| &a.key == k)).map(|a| Some(a.clone()))
        };
        parts::SidePanel::new("apps-side").show(ui, shown, |ui, app| match app {
            None => self.side_ticked(ui, &ticked, idle),
            Some(a) => self.side_app(ui, &a, checked, t, idle),
        });
    }

    pub(super) fn side_ticked(&mut self, ui: &mut Ui, ticked: &[&App], idle: bool) {
        let th = theme::of_ui(ui);
        let size: u64 = ticked.iter().map(|a| a.size()).sum();
        ui.label(RichText::new(tn("installedApps.page.ticked.count", ticked.len() as u64, &[])).font(display(17.0)).color(th.text));
        ui.label(RichText::new(tf("installedApps.page.ticked.size", &[("size", &fmt_size(size))])).size(12.0).color(th.label));
        ui.add_space(4.0);
        for a in ticked.iter().take(12) {
            ui.horizontal(|ui| {
                ui.label(RichText::new(display_name(&a.name, &a.version)).color(th.soft));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(fmt_size(a.size())).size(12.0).color(th.faint));
                });
            });
        }
        if ticked.len() > 12 {
            ui.label(RichText::new(tf("installedApps.page.ticked.more", &[("count", &(ticked.len() - 12))])).color(th.faint));
        }
        ui.add_space(6.0);
        separator(ui);
        ui.add_space(6.0);
        let upd: Vec<String> = ticked.iter().filter(|a| a.has_update()).map(|a| a.key.clone()).collect();
        ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
            if !upd.is_empty() && parts::primary_button(ui, &tf("installedApps.page.ticked.update", &[("count", &upd.len())]), idle).clicked() {
                self.apps_ui.confirm_update = Some(upd.clone());
            }
            if self.context.availability().is_available(SystemFacility::UninstallRegistry) && parts::destructive_button(ui, &tf("installedApps.page.ticked.uninstall", &[("count", &ticked.len())]), idle).clicked() {
                self.apps_ui.confirm_uninstall = Some(ticked.iter().map(|a| a.key.clone()).collect());
            }
            if parts::outline_button(ui, tr("installedApps.page.ticked.clear"), true).clicked() {
                self.apps_ui.checked.clear();
            }
        });
    }

    pub(super) fn side_app(&mut self, ui: &mut Ui, a: &App, checked: bool, t: i64, idle: bool) {
        let th = theme::of_ui(ui);
        let name = display_name(&a.name, &a.version);
        ui.add(egui::Label::new(RichText::new(&name).font(display(19.0)).color(th.text)).wrap());
        let mut sub = if a.publisher.is_empty() { kind_words(a).to_string() } else { a.publisher.clone() };
        if !a.installed.is_empty() {
            sub.push_str(&format!(" \u{00b7} {}", tf("installedApps.page.side.installedOn", &[("date", &long_date(&a.installed))])));
        }
        ui.label(RichText::new(sub).size(12.0).color(th.label));
        ui.add_space(6.0);

        // ---- versions
        // Versions such as "N-125365-g9a01c1cb6a-20260630" have no place to
        // wrap: they break anywhere rather than widen the panel.
        let version = |ui: &mut Ui, v: &str, other: &str, col: Color32, size: f32, width: f32| {
            let (head, tail) = split_version(v, other);
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = width;
            job.wrap.break_anywhere = true;
            job.append(&head, 0.0, egui::TextFormat { font_id: display(size), color: th.faint, ..Default::default() });
            job.append(&tail, 0.0, egui::TextFormat { font_id: display(size), color: col, ..Default::default() });
            let galley = ui.painter().layout_job(job);
            ui.label(galley);
        };
        if a.has_update() {
            let half = ((ui.available_width() - 22.0) / 2.0).max(60.0);
            egui::Grid::new("apps-compare").striped(false).num_columns(2).spacing([22.0, 4.0]).min_col_width(half).max_col_width(half).show(ui, |ui| {
                ui.label(RichText::new(tr("installedApps.page.side.installed")).size(12.0).color(th.label));
                let origin = match a.source.catalog() {
                    Some(_) => tf("installedApps.page.side.from", &[("source", &a.source.label())]),
                    None if a.winget_source == "msstore" => tr("installedApps.page.side.onWingetStore").into(),
                    None => tr("installedApps.page.side.onWinget").into(),
                };
                ui.label(RichText::new(origin).size(12.0).color(th.amber));
                ui.end_row();
                version(ui, &a.version, &a.available, th.text, 15.0, half);
                version(ui, &a.available, &a.version, th.amber, 15.0, half);
                ui.end_row();
            });
        } else {
            ui.label(RichText::new(tr("installedApps.page.side.version")).size(12.0).color(th.label));
            let w = ui.available_width();
            version(ui, if a.version.is_empty() { "\u{2014}" } else { &a.version }, "", th.text, 14.0, w);
            if a.source.catalog().is_some() {
                let said = if checked { tf("installedApps.page.side.noNewerFrom", &[("source", &a.source.label())]) } else { tr("installedApps.page.side.sourceCantTell").to_string() };
                ui.label(RichText::new(said).size(12.0).color(th.label));
            } else if checked && !a.winget_id.is_empty() {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    tick(ui.painter(), r.center());
                    ui.label(RichText::new(tr("installedApps.page.side.upToDate")).color(th.green));
                });
            } else if checked {
                ui.label(RichText::new(tr("installedApps.page.side.wingetUnknown")).size(12.0).color(th.label));
            } else {
                ui.label(RichText::new(tr("installedApps.page.side.notChecked")).size(12.0).color(th.label));
            }
        }

        // ---- use
        let (note, warm) = match a.last_used {
            Some(s) if unused(a, t) => {
                let mut note = tf("installedApps.page.side.notOpenedFor", &[("span", &span(s, t)), ("date", &long_date(&apps::ymd(s)))]);
                if a.size() > 0 {
                    note.push(' ');
                    note.push_str(&tf("installedApps.page.side.frees", &[("size", &fmt_size(a.size()))]));
                }
                (note, true)
            }
            Some(s) => (tf("installedApps.page.side.lastOpened", &[("ago", &ago(s, t).to_lowercase()), ("date", &long_date(&apps::ymd(s)))]), false),
            None => (tr("installedApps.page.side.neverSeen").into(), false),
        };
        // Where the system records no use, nothing is said about it.
        if apps::USE_RECORDED {
            if warm {
                parts::warm_note(ui, &note);
            } else {
                parts::neutral_note(ui, &note);
            }
        }

        // ---- facts
        ui.add_space(2.0);
        egui::Grid::new("apps-facts").striped(false).num_columns(2).spacing([14.0, 5.0]).show(ui, |ui| {
            let mut fact = |k: &str, v: String| {
                if !v.is_empty() {
                    ui.label(RichText::new(k).color(th.label));
                    ui.add(egui::Label::new(v).wrap());
                    ui.end_row();
                }
            };
            fact(
                tr("installedApps.page.facts.size"),
                match (a.size_measured, a.size_reported) {
                    (Some(m), _) => tf("installedApps.page.facts.sizeMeasured", &[("size", &fmt_size(m))]),
                    (None, r) if r > 0 => tf("installedApps.page.facts.sizeReported", &[("size", &fmt_size(r))]),
                    _ => tr("installedApps.page.facts.unknown").into(),
                },
            );
            fact(tr("installedApps.page.facts.scope"), a.scope_text());
            fact(tr("installedApps.page.facts.installed"), if a.installed.is_empty() { String::new() } else { long_date(&a.installed) });
            fact(tr("installedApps.page.facts.source"), a.source.label().into());
            // A Linux row's package id (a desktop entry's id is its file, below).
            if a.source.catalog().is_some() && a.source != Source::DesktopEntry {
                fact(tr("installedApps.page.facts.package"), a.package.clone());
            }
            fact(tr("installedApps.page.facts.installation"), a.installation.name().unwrap_or_default().to_string());
            if let Some(held) = WORDS.held_package.filter(|_| a.held) {
                fact(tr("installedApps.page.facts.held"), tr(held).into());
            }
            fact(tr("installedApps.page.facts.desktopEntry"), a.entry.clone());
            fact(tr("installedApps.page.facts.registryKey"), a.registry_key().into());
            fact(tr("installedApps.page.facts.folder"), a.folder().unwrap_or_default());
            fact(tr("installedApps.page.facts.wingetId"), a.winget_id.clone());
        });

        // ---- actions
        ui.add_space(8.0);
        separator(ui);
        ui.add_space(8.0);
        if a.has_update() {
            ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                let to = short_version(&a.available);
                let label = if to.chars().count() > 18 { tr("installedApps.page.side.updateToNewer").to_string() } else { tf("installedApps.page.side.updateTo", &[("version", &to)]) };
                if parts::primary_button(ui, &label, idle).clicked() {
                    self.update_one(a);
                }
            });
            let note = match a.source.catalog() {
                Some(_) => update_note(a.source).to_string(),
                None => tf("installedApps.page.side.installerNote", &[("name", &short_name(&a.name, &a.version))]),
            };
            ui.label(RichText::new(note).size(11.5).color(th.label));
            ui.add_space(4.0);
        }
        // Without the system's uninstall registry the app stays listed but
        // offers no uninstall.
        let can_uninstall = self.context.availability().is_available(SystemFacility::UninstallRegistry);
        let blocker = a.uninstall_blocker().filter(|_| can_uninstall);
        ui.horizontal_wrapped(|ui| {
            if can_uninstall {
                let un = parts::destructive_button(ui, tr("installedApps.page.uninstallMenu"), idle && blocker.is_none());
                if let Some(b) = &blocker {
                    un.on_disabled_hover_text(b);
                } else if un.clicked() {
                    self.apps_ui.confirm_uninstall = Some(vec![a.key.clone()]);
                }
            }
            if a.can_modify() && parts::outline_button(ui, tr("installedApps.page.side.modify"), idle).on_hover_text(tr("installedApps.page.side.modifyHint")).clicked() {
                self.apps.modify(a.key.clone(), false);
            }
            if a.can_repair() && parts::outline_button(ui, tr("installedApps.page.side.repair"), idle).on_hover_text(tr("installedApps.page.side.repairHint")).clicked() {
                self.apps.modify(a.key.clone(), true);
            }
        });
        if let Some(b) = &blocker {
            ui.label(RichText::new(b).size(11.5).color(th.label));
        }
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            if let Some(dir) = a.folder() {
                if ui.link(RichText::new(tr("installedApps.page.openFolder")).size(12.5)).clicked() {
                    self.open_folder(&dir);
                }
            }
            let site = if a.about_url.starts_with("http") { a.about_url.clone() } else { a.help_url.clone() };
            if site.starts_with("http") && ui.link(RichText::new(tr("installedApps.page.side.website")).size(12.5)).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(site));
            }
            if ui.link(RichText::new(tr("installedApps.page.copyDetails")).size(12.5)).clicked() {
                ui.ctx().copy_text(details_text(a));
                self.say(tr("installedApps.page.detailsCopied"));
            }
        });
    }

    /// The side panel's update of app `a`: at once, except a pacman package,
    /// whose update upgrades the whole system and so is confirmed first.
    pub(super) fn update_one(&mut self, a: &App) {
        if a.source == Source::Pacman {
            self.apps_ui.confirm_update = Some(vec![a.key.clone()]);
        } else {
            self.apps.update(vec![a.key.clone()]);
        }
    }

    /// The sources band's "Update all": every listed row with a newer
    /// version, confirmed first (it may ask for permission once per source
    /// and upgrade the whole system for pacman).
    pub(super) fn update_all(&mut self, list: &[App]) {
        self.apps_ui.confirm_update = Some(list.iter().filter(|a| a.has_update()).map(|a| a.key.clone()).collect());
    }
}
