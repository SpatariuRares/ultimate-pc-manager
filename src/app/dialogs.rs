//! The app's own dialogs: the questions before turning off an add-on or closing,
//! Run new task, and the process windows.

use super::*;

impl TaskApp {
    /// The common question before turning off an add-on that holds
    /// unsaved work (see [`AddonHost::off_question`]): Save, Discard or
    /// Cancel; the answer is saved when the add-on turned off.
    pub(super) fn off_question(&mut self, ctx: &egui::Context) {
        let Some(q) = self.addons.off_question() else { return };
        if let Some(answer) = Self::ask_unsaved(ctx, &tf("shell.unsaved.turnOff", &[("name", &q.name)]), q.question) {
            if self.addons.answer_off(answer) {
                self.save_addons();
            }
        }
    }

    /// Closing the window (X, File › Exit, Alt+F4) while an add-on holds
    /// unsaved work: the close is held back and the same question is asked
    /// (see [`AddonHost::request_close`]); the window closes once every
    /// such add-on saved or discarded its work. `quit`: the window asked to
    /// close this frame ([`TaskApp::close_request`]).
    pub(super) fn close_question(&mut self, ctx: &egui::Context, quit: bool) {
        if quit && !self.addons.request_close() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let Some(q) = self.addons.close_save_question() else { return };
        let title = tf("shell.unsaved.title", &[("name", &q.name)]);
        if let Some(answer) = Self::ask_unsaved(ctx, &title, q.question) {
            if self.addons.answer_close(answer) {
                crate::window_state::quit(ctx);
            } else if self.addons.close_save_question().is_none() {
                // Kept open (Cancel, or a Save that failed): X follows the
                // close-button setting again.
                crate::window_state::forget_quit(ctx);
            }
        }
    }

    /// The common Save / Discard / Cancel modal; the button clicked.
    pub(super) fn ask_unsaved(ctx: &egui::Context, title: &str, question: &str) -> Option<crate::addons::OffAnswer> {
        let mut answer = None;
        egui::Modal::new(egui::Id::new("addon-off-question")).show(ctx, |ui| {
            ui.set_max_width(400.0);
            ui.label(RichText::new(title).strong());
            ui.add_space(4.0);
            ui.label(question);
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                use crate::widgets::parts::{outline_button, primary_button};
                for (choice, key) in crate::addons::OFF_ANSWERS.iter().rev() {
                    let word = tr(key);
                    // Save is the main action; Discard and Cancel are outlined.
                    let button = if *choice == crate::addons::OffAnswer::Save { primary_button(ui, word, true) } else { outline_button(ui, word, true) };
                    if button.clicked() {
                        answer = Some(*choice);
                    }
                }
            });
        });
        answer
    }

    pub(super) fn dialogs(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if let Some(rx) = &self.run_admin_pending {
            match rx.try_recv() {
                Ok(Err(e)) => {
                    self.run_admin_pending = None;
                    // The dialog comes back with the typed text and the reason.
                    if let Some(text) = self.run_admin_text.take() {
                        self.run_dialog = Some(text);
                        self.run_dialog_error = Some(e.clone());
                    }
                    self.say(e);
                }
                Ok(Ok(())) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.run_admin_pending = None;
                    self.run_admin_text = None;
                    self.run_dialog_admin = false; // elevation is asked for each task
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        if let Some(mut text) = self.run_dialog.take() {
            let mut open = true;
            let mut done = false;
            egui::Window::new(tr("shell.run.title"))
                .id(egui::Id::new("run-new-task"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.label(tr("shell.run.prompt"));
                    let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(380.0).hint_text("notepad"));
                    if r.changed() {
                        self.run_dialog_error = None;
                    }
                    if let Some(why) = &self.run_dialog_error {
                        ui.colored_label(ui.visuals().error_fg_color, why);
                    }
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if !r.has_focus() && !enter {
                        r.request_focus();
                    }
                    if self.actions.offers_run_as_admin() {
                        ui.checkbox(&mut self.run_dialog_admin, tr("shell.run.admin"));
                    }
                    ui.horizontal(|ui| {
                        if ui.button(tr("shell.run.ok")).clicked() || enter {
                            done = true;
                        }
                        if ui.button(tr("shell.run.cancel")).clicked() {
                            open = false;
                        }
                    });
                });
            if done && self.run_dialog_admin && self.actions.offers_run_as_admin() {
                // The permission prompt waits for the user: off the UI thread.
                let (tx, rx) = std::sync::mpsc::channel();
                let system = self.actions.clone();
                let cmdline = text.clone();
                let ctx = ctx.clone();
                let spawned = std::thread::Builder::new().name("run-as-admin".into()).spawn(move || {
                    let _ = tx.send(system.run_new_task_as_admin(&cmdline));
                    ctx.request_repaint();
                });
                match spawned {
                    Ok(_) => {
                        self.run_admin_pending = Some(rx);
                        self.run_admin_text = Some(text.clone());
                        self.run_dialog_error = None;
                        self.say(tf("shell.run.asking", &[("name", &text.trim())]));
                    }
                    Err(e) => self.say(e.to_string()),
                }
            } else if done {
                match self.actions.run_new_task(&text) {
                    Ok(()) => {
                        self.run_dialog_error = None;
                        self.say(tf("shell.run.started", &[("name", &text.trim())]));
                    }
                    Err(e) => {
                        // The dialog stays open with the reason, to edit and try again.
                        self.run_dialog_error = Some(e.clone());
                        self.run_dialog = Some(text);
                        self.say(e);
                    }
                }
            } else if open {
                self.run_dialog = Some(text);
            }
            if self.run_dialog.is_none() {
                self.run_dialog_error = None;
                if self.run_admin_pending.is_none() {
                    self.run_dialog_admin = false; // elevation is asked for each task
                }
            }
        }
        let processes = ProcessInputs::new(&self.signatures, &*self.actions);
        let histories = Histories { cpu: &self.cpu_hist, mem: &self.mem_hist, perf: &self.ph };
        let page_ctx = PageCtx { settings: &self.settings, snapshot: &self.snap, histories, system: &*self.system, processes, availability: self.availability };
        self.pages.windows(ctx, &page_ctx, actions);
    }

    /// Closes every File activity window, stopping their traces (on exit).
    pub fn close_file_activity(&mut self) {
        self.pages.processes.close_file_activity();
    }
}
