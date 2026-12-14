//! The page's confirmation dialogs: device actions, installs, removals and
//! backups.

use super::*;

impl DriversPage {
    /// No job holds the page: the one check the page makes to enable a
    /// button or show a free page (the Hub refuses a second job all the same).
    pub(super) fn job_free(&self) -> bool {
        self.drv.lock().busy.is_none()
    }

    pub(super) fn drivers_dialogs(&mut self, ui: &mut Ui) {
        let th = theme::of_ui(ui);
        let ctx = ui.ctx().clone();
        let idle = self.job_free();
        if let Some(sha) = self.drv_ui.confirm_virustotal.clone() {
            let spec = ConfirmWindow::new(tr("drivers.actions.virusTotal"), tr("drivers.dialogs.sendSha"));
            let decided = confirm_window(&ctx, spec, |ui| {
                ui.label(tr("drivers.dialogs.sendShaAsk"));
                ui.label(RichText::new(tr("drivers.dialogs.askedOnce")).color(th.label));
            });
            if decided == Some(true) {
                self.virustotal_consent = true;
                self.look_up_on_virustotal(sha);
            }
            if decided.is_some() {
                self.drv_ui.confirm_virustotal = None;
            }
        }
        if let Some(service) = self.drv_ui.confirm_unload.clone() {
            let spec = ConfirmWindow { admin: true, busy: Some((tr(BUSY_TEXT), idle)), ..ConfirmWindow::new(tr("drivers.dialogs.unloadTitle"), tr("drivers.dialogs.unload")) };
            let decided = confirm_window(&ctx, spec, |ui| {
                ui.label(tf(WORDS.unload_asked, &[("service", &service)]));
                ui.label(RichText::new(tf("drivers.dialogs.unloadEffect", &[("restart", &tr(drivers::words().system_restarts))])).color(th.label));
            });
            if decided == Some(true) {
                self.drv.unload(service);
            }
            if decided.is_some() {
                self.drv_ui.confirm_unload = None;
            }
        }
        if let Some(u) = self.drv_ui.confirm_older.clone() {
            let label = tf("drivers.dialogs.installVersion", &[("version", &u.version)]);
            let spec = ConfirmWindow { admin: true, restore_point: Some(&mut self.restore_point), busy: Some((tr(BUSY_TEXT), idle)), ..ConfirmWindow::new(tr("drivers.dialogs.olderTitle"), &label) };
            let decided = confirm_window(&ctx, spec, |ui| {
                ui.label(tf(WORDS.updates.older_confirm, &[("model", &u.model), ("version", &u.version)]));
                ui.label(RichText::new(tr("drivers.dialogs.olderNote")).color(th.label));
            });
            if decided == Some(true) {
                self.drv.install_with(vec![u.id.clone()], self.restore_point);
            }
            if decided.is_some() {
                self.drv_ui.confirm_older = None;
            }
        }
        if let Some(mut confirm) = self.drv_ui.confirm_device.clone() {
            let title = tf(confirm.action.ask_key(), &[("name", &confirm.name)]);
            let spec = ConfirmWindow {
                admin: true,
                restore_point: Some(&mut self.restore_point),
                strong_warning: confirm.warning.as_deref().map(|w| (w, &mut confirm.understood)),
                busy: Some((tr(BUSY_TEXT), idle)),
                ..ConfirmWindow::new(&title, confirm.action.label())
            };
            let consequence = tr(confirm.action.consequence());
            let decided = confirm_window(&ctx, spec, |ui| {
                ui.label(RichText::new(consequence).color(th.soft));
            });
            match decided {
                Some(true) => {
                    self.drv.device_action_with(confirm.action, confirm.instance_id.clone(), self.restore_point);
                    self.drv_ui.confirm_device = None;
                }
                Some(false) => self.drv_ui.confirm_device = None,
                None => self.drv_ui.confirm_device = Some(confirm),
            }
        }
        if let Some(job) = self.drv_ui.confirm_job.clone().filter(|j| !matches!(j, drivers::Redo::Remove { .. })) {
            let (title, what, label) = match &job {
                drivers::Redo::Remove { .. } => ("", String::new(), ""),
                drivers::Redo::Updates(ids) => (tr(WORDS.updates.install_title), tn(WORDS.install_confirm, ids.len() as u64, &[]), tr("drivers.dialogs.install")),
                drivers::Redo::Inf(path) => (tr("drivers.dialogs.infTitle"), tf("drivers.dialogs.infWhat", &[("path", &path)]), tr("drivers.dialogs.install")),
                // Device actions have their own dialog (`confirm_device`).
                drivers::Redo::Device(action, _) => (action.label(), tr(action.consequence()).to_string(), action.label()),
            };
            let installs_updates = matches!(job, drivers::Redo::Updates(_));
            // Only Windows makes a restore point before installing updates
            // (Linux's firmware updates through fwupd keep none).
            let restore_point = (cfg!(windows) || !installs_updates).then_some(&mut self.restore_point);
            let warning = WORDS.updates.install_warning.filter(|_| installs_updates).map(tr);
            let spec = ConfirmWindow { admin: true, restore_point, busy: Some((tr(BUSY_TEXT), idle)), ..ConfirmWindow::new(title, label) };
            let decided = confirm_window(&ctx, spec, |ui| {
                ui.label(what);
                if let Some(warning) = warning {
                    ui.label(RichText::new(warning).color(th.amber));
                }
            });
            if decided == Some(true) {
                match job {
                    drivers::Redo::Updates(ids) => self.drv.install_with(ids, self.restore_point),
                    drivers::Redo::Inf(path) => self.drv.install_inf_with(path, self.restore_point),
                    drivers::Redo::Remove { .. } => {}
                    drivers::Redo::Device(action, id) => self.drv.device_action_with(action, id, self.restore_point),
                }
            }
            if decided.is_some() {
                self.drv_ui.confirm_job = None;
            }
        }
        self.remove_dialog(ui);
        self.backup_dialog(ui);
        // The restore point could not be made, so nothing was changed yet.
        let prompt = self.drv.lock().restore_prompt.clone();
        if let Some(prompt) = prompt {
            let spec = ConfirmWindow { admin: true, ..ConfirmWindow::new(tr("drivers.dialogs.restoreTitle"), tr("drivers.dialogs.continue")) };
            let decided = confirm_window(&ctx, spec, |ui| {
                ui.label(RichText::new(&prompt.reason).color(th.amber));
                ui.label(tr("drivers.dialogs.restoreAsk"));
            });
            match decided {
                Some(true) => self.drv.continue_without_restore(),
                Some(false) => self.drv.cancel_restore(),
                None => {}
            }
        }
    }

    /// The confirmation of a removal: lists the packages, offers the restore
    /// point, and asks for more before a forced removal.
    pub(super) fn remove_dialog(&mut self, ui: &mut Ui) {
        let Some(ask) = self.drv_ui.confirm_remove.clone() else { return };
        let th = theme::of_ui(ui);
        let packages = self.drv.lock().store.clone();
        let lines: Vec<(String, bool)> = ask
            .names
            .iter()
            .map(|n| match packages.iter().find(|p| &p.published == n) {
                Some(p) => (format!("{} \u{2014} {}, {} {}", p.published, p.original, p.provider, p.version), p.in_use()),
                None => (n.clone(), false),
            })
            .collect();
        let title = match (ask.kind, ask.names.as_slice()) {
            (RemoveKind::Old, names) => tn("drivers.dialogs.removeOld", names.len() as u64, &[]),
            (RemoveKind::Forced, [one]) => tf("drivers.dialogs.removeForced", &[("name", &one)]),
            (_, [one]) => tf("drivers.dialogs.removeOne", &[("name", &one)]),
            (_, names) => tn("drivers.dialogs.removePackages", names.len() as u64, &[]),
        };
        let label = match ask.kind {
            RemoveKind::Old => tr(REMOVE_OLD_LABEL),
            RemoveKind::Forced => tr("drivers.dialogs.removeEvenInUse"),
            RemoveKind::Selected => tr("drivers.dialogs.remove"),
        };
        let idle = self.job_free();
        let mut understood = ask.understood;
        let name = ask.names.first().map(String::as_str).unwrap_or_default();
        let users: Vec<&str> = packages.iter().find(|p| p.published == name).map(|p| p.devices.iter().map(|d| d.name.as_str()).collect()).unwrap_or_default();
        let warning = if users.is_empty() { tr("drivers.dialogs.aDeviceStops").to_string() } else { tf("drivers.dialogs.devicesStop", &[("devices", &users.join(", "))]) };
        let spec = ConfirmWindow {
            admin: true,
            restore_point: Some(&mut self.restore_point),
            strong_warning: (ask.kind == RemoveKind::Forced).then_some((warning.as_str(), &mut understood)),
            busy: Some((tr(BUSY_TEXT), idle)),
            ..ConfirmWindow::new(&title, label)
        };
        let decided = confirm_window(&ui.ctx().clone(), spec, |ui| {
            for (line, in_use) in &lines {
                ui.label(line);
                if *in_use && ask.kind == RemoveKind::Selected {
                    ui.label(RichText::new(tr("drivers.dialogs.inUseRefused")).size(12.0).color(th.amber));
                }
            }
            let note = match ask.kind {
                RemoveKind::Selected => tr(REMOVE_SELECTED_NOTE).to_string(),
                RemoveKind::Old => tr(REMOVE_OLD_NOTE).to_string(),
                RemoveKind::Forced => tf("drivers.dialogs.runsPnputil", &[("name", &name)]),
            };
            ui.label(RichText::new(note).size(12.0).color(th.label));
        });
        match decided {
            Some(true) => {
                match ask.kind {
                    RemoveKind::Selected => self.drv.remove_packages(ask.names, self.restore_point),
                    RemoveKind::Old => self.drv.remove_old(self.restore_point),
                    RemoveKind::Forced => {
                        if let Some(name) = ask.names.into_iter().next() {
                            self.drv.remove_forced(name, self.restore_point);
                        }
                    }
                }
                self.drv_ui.ticked.clear();
                self.drv_ui.confirm_remove = None;
            }
            Some(false) => self.drv_ui.confirm_remove = None,
            None => {
                if let Some(open) = &mut self.drv_ui.confirm_remove {
                    open.understood = understood;
                }
            }
        }
    }

    /// The backup's folder and confirmation, with the note on restoring it.
    pub(super) fn backup_dialog(&mut self, ui: &mut Ui) {
        let Some(mut ask) = self.drv_ui.confirm_backup.clone() else { return };
        let th = theme::of_ui(ui);
        let n = match &ask.names {
            Some(names) => names.len(),
            None => store::third_party(&self.drv.lock().store).len(),
        };
        let title = if ask.names.is_none() { tr("drivers.dialogs.backUpAll").to_string() } else { tn("drivers.dialogs.backUpSelected", n as u64, &[]) };
        let dated = store::backup_folder(ask.folder.trim(), today());
        let idle = self.job_free();
        let mut browse = false;
        let label = tn("drivers.dialogs.backUp", n as u64, &[]);
        let spec = ConfirmWindow { admin: true, enabled: !ask.folder.trim().is_empty() && n > 0, busy: Some((tr(BUSY_TEXT), idle)), ..ConfirmWindow::new(&title, &label) };
        let decided = confirm_window(&ui.ctx().clone(), spec, |ui| {
            ui.label(RichText::new(tr("drivers.dialogs.folder")).size(12.0).color(th.label));
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut ask.folder).hint_text(tr("drivers.dialogs.chooseFolder")).desired_width(280.0));
                if ui.button(tr("drivers.dialogs.browse")).clicked() {
                    browse = true;
                }
            });
            let sub = dated.rsplit(std::path::MAIN_SEPARATOR).next().unwrap_or_default();
            ui.label(RichText::new(tf("drivers.dialogs.datedSubfolder", &[("folder", &sub)])).size(12.0).color(th.label));
            ui.label(RichText::new(tr(store::BACKUP_RESTORE_NOTE)).size(12.0).color(th.label));
        });
        if browse {
            let picked = self.context.pick_folder(tr("drivers.dialogs.backUpTo"), tr("drivers.dialogs.choose"));
            if let Some(folder) = self.chosen(picked) {
                ask.folder = folder;
            }
        }
        match decided {
            Some(true) => {
                self.drv_ui.backup_folder = ask.folder.trim().to_string();
                self.drv.back_up(ask.names, dated);
                self.drv_ui.confirm_backup = None;
            }
            Some(false) => self.drv_ui.confirm_backup = None,
            None => self.drv_ui.confirm_backup = Some(ask),
        }
    }
}
