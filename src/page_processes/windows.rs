//! What the Processes page keeps open whichever page is shown (its
//! questions and the Inspector, wait chain and File activity windows),
//! the memory dumps and Explorer restarts it waits for, and the methods
//! the app's handler calls back to answer, select or open a window.

use super::*;

impl ProcessesPage {
    /// What the page keeps open whichever page is shown: the questions and
    /// the Inspector, wait chain and File activity windows.
    pub(super) fn draw_windows(&mut self, egui_ctx: &egui::Context, ctx: &PageCtx, actions: &mut Vec<Action>) {
        self.finished_dumps(actions);
        self.finished_restarts(actions);
        if self.dump_question.is_some() {
            let (mut yes, mut no) = (false, false);
            egui::Modal::new(egui::Id::new("dump-question")).show(egui_ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(tr(DUMP_QUESTION));
                ui.add_space(10.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    use crate::widgets::parts::{outline_button, primary_button};
                    yes = primary_button(ui, tr("processes.questions.yes"), true).clicked();
                    no = outline_button(ui, tr("processes.questions.no"), true).clicked();
                });
            });
            if yes || no {
                self.answer_dump(yes, actions);
            }
        }
        if self.ask_show_microsoft.is_some() {
            let (mut turn_off, mut cancel) = (false, false);
            egui::Modal::new(egui::Id::new("show-microsoft-question")).show(egui_ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(tr(SHOW_MICROSOFT_QUESTION));
                ui.add_space(10.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    use crate::widgets::parts::{outline_button, primary_button};
                    turn_off = primary_button(ui, tr("processes.questions.turnOff"), true).clicked();
                    cancel = outline_button(ui, tr("processes.questions.cancel"), true).clicked();
                });
            });
            if turn_off {
                actions.push(Action::Processes(ProcessesChange::ShowMicrosoft));
            } else if cancel {
                self.ask_show_microsoft = None;
            }
        }
        if let Some(ask) = self.confirm_end.clone() {
            let mut close = false;
            let sub = crate::widgets::sub_text(&Theme::of(theme::Mode::from_dark(ctx.settings.dark)));
            egui::Window::new(ask.title())
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .show(egui_ctx, |ui| {
                    ui.label(ask.question());
                    if !ask.note().is_empty() {
                        ui.label(RichText::new(ask.note()).color(sub));
                    }
                    ui.horizontal(|ui| {
                        if ui.button(ask.title()).clicked() {
                            actions.push(ask.action());
                            close = true;
                        }
                        if ui.button(tr("processes.questions.cancel")).clicked() {
                            close = true;
                        }
                    });
                });
            if close {
                self.confirm_end = None;
            }
        }
        if let Some(mut ask) = self.confirm_efficiency.clone() {
            let (mut go, mut cancel) = (false, false);
            egui::Modal::new(egui::Id::new("efficiency-question")).show(egui_ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(tr(EFFICIENCY_QUESTION));
                ui.add_space(6.0);
                ui.checkbox(&mut ask.dont_ask, tr("processes.questions.dontAsk"));
                ui.add_space(10.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    use crate::widgets::parts::{outline_button, primary_button};
                    go = primary_button(ui, ask.title(), true).clicked();
                    cancel = outline_button(ui, tr("processes.questions.cancel"), true).clicked();
                });
            });
            self.confirm_efficiency = if go || cancel { None } else { Some(ask.clone()) };
            if go {
                Self::answer_efficiency(&ask, actions);
            }
        }
        if let Some(pids) = self.confirm_realtime.clone() {
            let (mut go, mut cancel) = (false, false);
            egui::Modal::new(egui::Id::new("realtime-question")).show(egui_ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(tr(REALTIME_QUESTION));
                ui.add_space(10.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    use crate::widgets::parts::{outline_button, primary_button};
                    go = primary_button(ui, tr("processes.questions.continue"), true).clicked();
                    cancel = outline_button(ui, tr("processes.questions.cancel"), true).clicked();
                });
            });
            if go || cancel {
                self.confirm_realtime = None;
            }
            if go {
                Self::answer_realtime(&pids, actions);
            }
        }
        // The Process Inspectors; a resize is saved with the table's layout.
        let procs = &ctx.snapshot.procs;
        let mut width = ctx.settings.process_table.inspector_width;
        self.inspectors.retain_mut(|inspector| inspector.show(egui_ctx, procs, ctx.availability, &mut width, actions));
        if width != ctx.settings.process_table.inspector_width {
            actions.push(Action::Processes(ProcessesChange::InspectorWidth(width)));
        }
        self.wait_chains.retain_mut(|w| w.show(egui_ctx));
        // The File activity windows; closing one stops its trace.
        let mut width = ctx.settings.process_table.file_activity_width;
        self.file_activity.retain_mut(|window| window.show(egui_ctx, procs, ctx.availability, &mut width, actions));
        if width != ctx.settings.process_table.file_activity_width {
            actions.push(Action::Processes(ProcessesChange::FileActivityWidth(width)));
        }
    }

    /// Efficiency mode agreed to: it runs, and "Don't ask again" turns
    /// "Ask before applying Efficiency mode" off.
    pub fn answer_efficiency(ask: &EfficiencyAsk, actions: &mut Vec<Action>) {
        if ask.dont_ask {
            actions.push(Action::Processes(ProcessesChange::EfficiencyAskOff));
        }
        actions.push(Action::Efficiency(ask.pids.clone()));
    }

    /// Realtime priority agreed to: it is set on each of `pids`.
    pub fn answer_realtime(pids: &[u32], actions: &mut Vec<Action>) {
        actions.extend(pids.iter().map(|&pid| Action::Priority(pid, "Realtime")));
    }

    /// A memory dump is done: once written, [`DUMP_QUESTION`] is asked; a
    /// refusal is said in the status bar.
    pub fn dump_done(&mut self, result: Result<std::path::PathBuf, String>, actions: &mut Vec<Action>) {
        match result {
            Ok(path) => self.dump_question = Some(path),
            Err(e) => actions.push(Action::Say(e)),
        }
    }

    /// The answer to [`DUMP_QUESTION`]: Yes shows the file in File Explorer.
    pub fn answer_dump(&mut self, show: bool, actions: &mut Vec<Action>) {
        if let Some(path) = self.dump_question.take() {
            if show {
                actions.push(Action::ShowInExplorer(path));
            }
        }
    }

    /// Waits for a memory dump being written off the UI thread.
    pub fn watch_dump(&mut self, written: std::sync::mpsc::Receiver<Result<std::path::PathBuf, String>>) {
        self.dumps.push(written);
    }

    /// Waits for a restart of Windows Explorer running off the UI thread.
    pub fn watch_restart(&mut self, restarted: std::sync::mpsc::Receiver<Result<(), String>>) {
        self.explorer_restarts.push(restarted);
    }

    /// Takes the memory dumps whose writing has ended.
    fn finished_dumps(&mut self, actions: &mut Vec<Action>) {
        let mut done = Vec::new();
        self.dumps.retain(|rx| match rx.try_recv() {
            Ok(result) => {
                done.push(result);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                done.push(Err(crate::process_actions::dump_failed().to_string()));
                false
            }
        });
        for result in done {
            self.dump_done(result, actions);
        }
    }

    /// Takes the restarts of Windows Explorer that have ended and says how
    /// each went.
    fn finished_restarts(&mut self, actions: &mut Vec<Action>) {
        let mut done = Vec::new();
        self.explorer_restarts.retain(|rx| match rx.try_recv() {
            Ok(result) => {
                done.push(result);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                done.push(Err(tr(crate::platform::EXPLORER_NOT_RESTARTED).to_string()));
                false
            }
        });
        for result in done {
            match result {
                Ok(()) => {
                    actions.push(Action::Say(tr("processes.said.explorerRestarted").to_string()));
                    actions.push(Action::Refresh);
                }
                Err(e) => actions.push(Action::Say(e)),
            }
        }
    }

    /// Follow process on `pid`, or Stop following (`None`).
    pub fn follow(&mut self, pid: Option<u32>) {
        self.following = pid.map(Follow::new);
        if let Some(pid) = pid {
            self.selected = Selection::only(pid);
        }
    }

    /// Opens on `pid`: clears the search so the process is listed, selects
    /// it and scrolls to it.
    pub fn go_to(&mut self, pid: u32) {
        self.search.clear();
        self.selected = Selection::only(pid);
        self.reveal_selected = true;
    }

    /// One Inspector window per process: inspecting it again brings its
    /// window up.
    pub fn inspect(&mut self, egui_ctx: &egui::Context, pid: u32, procs: &[ProcRow]) {
        if self.inspectors.iter().any(|i| i.pid == pid) {
            egui_ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, crate::inspector::window_id(pid)));
        } else {
            self.inspectors.push(crate::inspector::Inspector::open(pid, procs));
        }
    }

    /// One wait chain window per process: analysing it again runs it again
    /// and brings its window up.
    pub fn analyze_wait_chain(&mut self, egui_ctx: &egui::Context, pid: u32, procs: &[ProcRow]) {
        if let Some(w) = self.wait_chains.iter_mut().find(|w| w.pid == pid) {
            w.rerun(procs);
            egui_ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, crate::wait_chain::window_id(pid)));
        } else {
            self.wait_chains.push(crate::wait_chain::WaitChain::open(pid, procs));
        }
    }

    /// One File activity window per process; the trace starts only when
    /// `admin` (the check runs on the click).
    pub fn open_file_activity(&mut self, egui_ctx: &egui::Context, pid: u32, procs: &[ProcRow], admin: bool) {
        if self.file_activity.iter().any(|w| w.pid == pid) {
            egui_ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, crate::file_activity::window_id(pid)));
        } else {
            self.file_activity.push(crate::file_activity::FileActivity::open(pid, procs, admin));
        }
    }

    /// Closes every File activity window, stopping their traces (on exit).
    pub fn close_file_activity(&mut self) {
        self.file_activity.clear();
    }

    /// "Show exited processes" went off: the ones kept are dropped.
    pub fn drop_exited(&mut self) {
        self.view.drop_exited();
    }

    /// Expand all: every tree row opens, and so does each host of services.
    pub fn expand_all(&mut self, procs: &[ProcRow], hosts: impl Iterator<Item = u32>) {
        self.view.expand_all(procs);
        self.view.expanded.extend(hosts);
    }

    /// Collapse all.
    pub fn collapse_all(&mut self) {
        self.view.collapse_all();
    }
}
