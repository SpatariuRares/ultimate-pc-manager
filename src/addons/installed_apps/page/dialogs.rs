//! The confirmation dialogs and the CSV export.

use super::*;

impl AppsPage {
    pub(super) fn apps_dialogs(&mut self, ui: &mut Ui, list: &[App]) {
        let th = theme::of_ui(ui);
        if let Some(keys) = self.apps_ui.confirm_update.clone() {
            let targets: Vec<&App> = keys.iter().filter_map(|k| list.iter().find(|a| &a.key == k)).collect();
            let mut close = false;
            let title = if targets.len() == 1 {
                tf("installedApps.page.dialog.updateOne", &[("name", &display_name(&targets[0].name, &targets[0].version))])
            } else {
                tf("installedApps.page.dialog.updateMany", &[("count", &targets.len())])
            };
            egui::Window::new(title)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .show(ui.ctx(), |ui| {
                    ui.set_max_width(480.0);
                    // What each of the targets' sources does, once.
                    let mut notes: Vec<&str> = Vec::new();
                    for a in targets.iter().filter(|a| a.source.catalog().is_some()) {
                        let note = update_note(a.source);
                        if !notes.contains(&note) {
                            notes.push(note);
                        }
                    }
                    if notes.is_empty() {
                        ui.label(tr("installedApps.page.dialog.wingetNote"));
                    }
                    for note in notes {
                        ui.label(note);
                    }
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                        for a in &targets {
                            ui.label(RichText::new(format!("\u{2022} {}  {} \u{2192} {}", display_name(&a.name, &a.version), a.version, a.available)).color(th.soft));
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let label = if targets.len() == 1 { tr("installedApps.page.dialog.update").to_string() } else { tf("installedApps.page.dialog.updateApps", &[("count", &targets.len())]) };
                        if parts::primary_button(ui, &label, true).clicked() {
                            self.apps.update(keys.clone());
                            close = true;
                        }
                        if ui.button(tr("installedApps.page.dialog.cancel")).clicked() {
                            close = true;
                        }
                    });
                });
            if close {
                self.apps_ui.confirm_update = None;
            }
        }
        let Some(keys) = self.apps_ui.confirm_uninstall.clone() else { return };
        let targets: Vec<&App> = keys.iter().filter_map(|k| list.iter().find(|a| &a.key == k)).collect();
        if targets.is_empty() {
            self.apps_ui.confirm_uninstall = None;
            return;
        }
        let mut close = false;
        let title = if targets.len() == 1 {
            tf("installedApps.page.dialog.uninstallOne", &[("name", &display_name(&targets[0].name, &targets[0].version))])
        } else {
            tf("installedApps.page.dialog.uninstallMany", &[("count", &targets.len())])
        };
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ui.ctx(), |ui| {
                ui.set_max_width(460.0);
                if targets.len() == 1 {
                    ui.label(single_uninstall_note(targets[0]));
                } else if targets.iter().all(|a| a.source.catalog().is_some()) {
                    ui.label(tr("installedApps.page.dialog.sourcesNote"));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                        for a in &targets {
                            ui.label(RichText::new(format!("\u{2022} {}  {}", display_name(&a.name, &a.version), a.source.label())).color(th.soft));
                        }
                    });
                } else {
                    ui.label(tr("installedApps.page.dialog.appsNote"));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                        for a in &targets {
                            ui.label(RichText::new(format!("\u{2022} {}  {}", display_name(&a.name, &a.version), fmt_size(a.size()))).color(th.soft));
                        }
                    });
                }
                if let Some(files) = trash_list(&targets) {
                    ui.add_space(4.0);
                    ui.label(RichText::new(files).color(th.soft).size(12.0));
                }
                for b in targets.iter().filter_map(|a| a.uninstall_blocker()) {
                    ui.label(RichText::new(b).color(th.amber).size(12.0));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let label = if targets.len() == 1 { tr("installedApps.page.dialog.uninstall").to_string() } else { tf("installedApps.page.dialog.uninstallApps", &[("count", &targets.len())]) };
                    if parts::destructive_button(ui, &label, true).clicked() {
                        self.apps.uninstall(keys.clone());
                        self.apps_ui.checked.clear();
                        close = true;
                    }
                    if ui.button(tr("installedApps.page.dialog.cancel")).clicked() {
                        close = true;
                    }
                });
            });
        if close {
            self.apps_ui.confirm_uninstall = None;
        }
    }

    pub(super) fn export_apps_csv(&mut self, list: &[App]) {
        let path = match self.context.pick_save_as(&crate::platform::CSV_FILE, "installed-apps.csv") {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(why) => return self.say(crate::platform::not_shown(&why)),
        };
        let out = apps_csv(list);
        match std::fs::write(&path, format!("\u{feff}{out}")) {
            Ok(()) => self.say(tf("installedApps.page.saved", &[("path", &path)])),
            Err(e) => self.say(tf("installedApps.page.notSaved", &[("error", &e)])),
        }
    }
}
