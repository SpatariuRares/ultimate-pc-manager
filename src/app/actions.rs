//! What the app does for an [`Action`]: process actions through the system
//! seam, going to another page, and the services, timers and startup controls.

use super::*;

impl TaskApp {
    /// Restart on the shell's Windows Explorer: the system call (which waits
    /// up to several seconds) runs on a worker thread; the status bar says
    /// how it went on a later frame ([`crate::page_processes::ProcessesPage::watch_restart`]).
    pub(super) fn restart_explorer(&mut self, ctx: &egui::Context, pid: u32) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        let system = self.actions.clone();
        let spawned = std::thread::Builder::new().name("restart-explorer".into()).spawn(move || {
            let _ = tx.send(system.restart_explorer(pid));
            ctx.request_repaint();
        });
        match spawned {
            Ok(_) => self.pages.processes.watch_restart(rx),
            Err(_) => self.say(tr(crate::platform::EXPLORER_NOT_RESTARTED)),
        }
    }

    /// Runs `call` on each of `pids` and says how it went: what was `done`
    /// to the process by name for one, to N processes for several, or the
    /// first failure.
    pub(super) fn each_process(&mut self, pids: &[u32], done: Done, call: impl Fn(u32) -> Result<(), String>) {
        let failed: Vec<String> = pids.iter().filter_map(|&pid| call(pid).err()).collect();
        match failed.into_iter().next() {
            Some(e) => self.say(e),
            None => match pids {
                [pid] => {
                    let name = self.snap.procs.iter().find(|p| p.pid == *pid).map_or_else(|| pid.to_string(), |p| p.name.clone());
                    self.say(done.one(&name))
                }
                _ => self.say(done.many(pids.len() as u64)),
            },
        }
        self.sampler.refresh();
    }

    /// "Turn it off": Hide Microsoft Services and Processes goes off and
    /// Processes shows the process asked for.
    pub fn show_microsoft_and_go(&mut self) {
        if let Some(pid) = self.pages.processes.ask_show_microsoft.take() {
            self.settings.hide_microsoft = false;
            self.go_to_process(pid);
        }
    }

    /// Go to service(s): opens Services filtered to the PID of the host
    /// `pid`, with `service` or the host's first service selected.
    pub(super) fn go_to_services(&mut self, pid: u32, service: Option<String>) {
        let first = || self.snap.services.get(&pid).and_then(|v| v.first()).map(|s| s.name.clone());
        self.pages.services.show(service.or_else(first), pid.to_string());
        self.reload_services();
        self.page = Page::Core(Core::Services);
    }

    /// A Process View item: the saved options toggle here; the page keeps
    /// the open rows and the exited processes.
    pub(crate) fn apply_process_view(&mut self, item: ProcView) {
        match item {
            ProcView::Tree => {
                self.settings.process_tree = !self.settings.process_tree;
                self.settings.save();
            }
            ProcView::Smooth => {
                self.settings.smooth_cpu = !self.settings.smooth_cpu;
                self.settings.save();
            }
            ProcView::ShowExited => {
                self.settings.show_exited = !self.settings.show_exited;
                if !self.settings.show_exited {
                    self.pages.processes.drop_exited();
                }
                self.settings.save();
            }
            ProcView::ExpandAll => self.pages.processes.expand_all(&self.snap.procs, self.snap.services.keys().copied()),
            ProcView::CollapseAll => self.pages.processes.collapse_all(),
        }
    }

    /// What the Processes page asked to change in the settings.
    pub(super) fn apply_processes_change(&mut self, change: ProcessesChange) {
        match change {
            ProcessesChange::Table(layout) => self.settings.process_table = layout,
            ProcessesChange::InspectorWidth(width) => self.settings.process_table.inspector_width = width,
            ProcessesChange::FileActivityWidth(width) => self.settings.process_table.file_activity_width = width,
            ProcessesChange::EfficiencyAskOff => {
                self.settings.ask_efficiency = false;
                self.settings.save();
            }
            ProcessesChange::ShowMicrosoft => {
                self.show_microsoft_and_go();
                self.settings.save();
            }
        }
    }

    /// Opens Processes on `pid`: clears the search so the process is
    /// listed, selects it and scrolls to it.
    pub(super) fn go_to_process(&mut self, pid: u32) {
        self.pages.processes.go_to(pid);
        self.page = Page::Core(Core::Processes);
    }

    /// The processes Settings keeps out of the Processes table now.
    pub fn hide(&self) -> crate::process_view::Hide {
        crate::process_view::Hide::new(&self.settings, std::process::id(), self.signatures.microsoft())
    }

    /// Asks the signature worker about the program files of the latest
    /// snapshot (only while Hide Microsoft Services and Processes needs them).
    pub fn ask_signatures(&self) {
        if self.settings.hide_microsoft {
            self.signatures.ask(self.snap.procs.iter().map(|p| p.exe.as_str()));
        }
    }

    pub(super) fn run_action(&mut self, ctx: &egui::Context, a: Action) {
        match a {
            Action::End { pid, force, tree, name } => match self.actions.end_process(pid, force, tree) {
                Ok(()) => {
                    self.say(tf("shell.notify.ended", &[("name", &name)]));
                    self.sampler.refresh();
                }
                Err(e) => self.say(e),
            },
            Action::EndMany { pids, force, tree } => {
                // Every one is tried; the first failure is said.
                let system = self.actions.clone();
                let failed: Vec<String> = pids.iter().filter_map(|&pid| system.end_process(pid, force, tree).err()).collect();
                match failed.into_iter().next() {
                    None => self.say(tn("shell.notify.endedMany", pids.len() as u64, &[])),
                    Some(e) => self.say(e),
                }
                self.sampler.refresh();
            }
            Action::Priority(pid, p) => match self.actions.set_priority(pid, p) {
                Ok(()) => self.say(tf("shell.notify.priority", &[("priority", &p)])),
                Err(e) => self.say(e),
            },
            Action::OpenLocation(path) => {
                if let Err(e) = self.actions.open_file_location(&path) {
                    self.say(e);
                }
            }
            Action::SearchOnline(name) => {
                let q: String = name
                    .bytes()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == b'.' || c == b'-' {
                            (c as char).to_string()
                        } else {
                            format!("%{c:02X}")
                        }
                    })
                    .collect();
                ctx.open_url(egui::OpenUrl::new_tab(format!("https://www.bing.com/search?q={q}")));
            }
            Action::Say(text) => self.say(text),
            Action::ShowInExplorer(path) => {
                if self.actions.reveal_in_explorer(&path).is_err() {
                    self.say(tr(crate::platform::REVEAL_FAILED));
                }
            }
            Action::ShowIn { addon, path } => {
                if self.addons.reveal(addon, &path) {
                    self.page = Page::of(addon);
                }
            }
            Action::ShowProcessIn { addon, pid } => {
                if self.addons.reveal_process(addon, pid) {
                    self.page = Page::of(addon);
                }
            }
            Action::OpenPage(addon) => {
                if self.addons.is_enabled(addon) {
                    self.page = Page::of(addon);
                }
            }
            Action::ManageAddon(addon) => {
                self.page = Page::Core(Core::Settings);
                self.pages.settings.open_addons(Some(addon));
            }
            Action::RecordSensors(on) => {
                // Another add-on's page asked; the host reaches the add-on
                // that records sensors, whose own Stop may queue actions.
                let mut page = PageContext::new(&self.settings, &self.snap);
                let result = self.addons.record_sensors(on, &mut page);
                let queued = page.actions;
                if let Err(why) = result {
                    self.say(why.to_string());
                }
                for a in queued {
                    self.run_action(ctx, a);
                }
            }
            Action::OpenCore(core) => self.page = Page::Core(core),
            Action::GoToProcess(pid) => {
                // A process Hide Microsoft Services and Processes keeps out
                // of the table: ask whether to turn the option off first.
                let hidden = self.snap.procs.iter().find(|p| p.pid == pid).and_then(|p| self.hide().why(p));
                if hidden == Some(crate::process_view::Hidden::Microsoft) {
                    self.pages.processes.ask_show_microsoft = Some(pid);
                } else {
                    self.go_to_process(pid);
                }
            }
            Action::UpdateSpeed(i) => self.set_speed(i),
            Action::ChangeSettings(change) => self.change_settings(change),
            Action::SetAddon(id, on) => self.set_addon(id, on),
            Action::Refresh => self.refresh_now(),
            Action::PerfSetting(change) => {
                change.apply(&mut self.settings);
                self.settings.save();
            }
            Action::ExportCsv { file_name, text } => {
                let path = match crate::platform::pick_csv(file_name) {
                    Ok(Some(path)) => path,
                    Ok(None) => return,
                    Err(why) => return self.say(crate::platform::not_shown(&why)),
                };
                // With a byte order mark, as the other exports: Excel then
                // reads the names right.
                match std::fs::write(&path, format!("\u{feff}{text}")) {
                    Ok(()) => self.say(tf("shell.notify.saved", &[("path", &path)])),
                    Err(e) => self.say(tf("shell.notify.notSaved", &[("error", &e)])),
                }
            }
            Action::Inspect(pid) => self.pages.processes.inspect(ctx, pid, &self.snap.procs),
            Action::AnalyzeWaitChain(pid) => self.pages.processes.analyze_wait_chain(ctx, pid, &self.snap.procs),
            Action::FileActivity(pid) => {
                // The administrator check runs on the click (the menu item is
                // never greyed).
                let admin = self.actions.is_admin();
                self.pages.processes.open_file_activity(ctx, pid, &self.snap.procs, admin);
            }
            Action::RestartAsAdministrator => match self.actions.restart_elevated(Core::Processes.id()) {
                // The elevated copy takes over; this one closes.
                Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                Err(e) => self.say(e),
            },
            Action::ResourceValues { percents } => {
                self.settings.process_percents = percents;
                self.settings.save();
            }
            Action::Suspend(pids) => {
                let system = self.actions.clone();
                self.each_process(&pids, Done::Suspended, |pid| system.suspend_process(pid))
            }
            Action::Resume(pids) => {
                let system = self.actions.clone();
                self.each_process(&pids, Done::Resumed, |pid| system.resume_process(pid))
            }
            Action::Efficiency(pids) => {
                let system = self.actions.clone();
                self.each_process(&pids, Done::Efficiency, |pid| system.set_efficiency(pid))
            }
            Action::Affinity(pids, mask) => {
                let system = self.actions.clone();
                self.each_process(&pids, Done::Affinity, |pid| system.set_affinity(pid, mask))
            }
            Action::ProcessView(item) => self.apply_process_view(item),
            Action::Processes(change) => self.apply_processes_change(change),
            Action::Dump { pid, name } => {
                // A full dump can take seconds: written off the UI thread,
                // taken by the Processes page.
                let (tx, rx) = std::sync::mpsc::channel();
                let ctx = ctx.clone();
                let system = self.actions.clone();
                let spawned = std::thread::Builder::new().name("memory-dump".into()).spawn(move || {
                    let _ = tx.send(system.write_dump(pid, &name, &std::env::temp_dir()));
                    ctx.request_repaint();
                });
                match spawned {
                    Ok(_) => self.pages.processes.watch_dump(rx),
                    Err(_) => self.say(process_actions::dump_failed()),
                }
            }
            Action::UacVirtualization(pids) => {
                // Every one is tried; the first refusal is said.
                if let Some(e) = pids.iter().find_map(|&pid| self.actions.toggle_uac_virtualization(pid).err()) {
                    self.say(e);
                }
            }
            Action::BringToFront(pid) => {
                if let Err(e) = self.actions.bring_to_front(pid) {
                    self.say(e);
                }
            }
            Action::Follow(pid) => self.pages.processes.follow(pid),
            Action::RestartExplorer(pid) => self.restart_explorer(ctx, pid),
            Action::GoToServices { pid, service } => self.go_to_services(pid, service),
            Action::OpenPowerOptions => {
                if let Err(e) = self.actions.open_power_options() {
                    self.say(e);
                }
            }
            Action::Copy(text) => {
                ctx.copy_text(text.clone());
                self.say(tf("shell.notify.copied", &[("text", &text)]));
            }
            Action::Service(service, what) => {
                let name = &service.name;
                match self.system.control_service(&service, what) {
                    Ok(()) => match what {
                        "start" => self.say(tf("shell.notify.serviceStarted", &[("name", name)])),
                        "stop" => self.say(tf("shell.notify.serviceStopped", &[("name", name)])),
                        "enable" => self.say(tf("shell.notify.serviceAtBoot", &[("name", name)])),
                        "disable" => self.say(tf("shell.notify.serviceNotAtBoot", &[("name", name)])),
                        _ => self.say(tf("shell.notify.serviceRestarted", &[("name", name)])),
                    },
                    Err(e) => self.say(e),
                }
                self.reload_services();
            }
            Action::Startup(id, enable) => {
                // The entry is named by its id, so a reread since the click
                // cannot change the target; a name is only for the message.
                let name = self.pages.startup.name_of(&id);
                match name {
                    Some(name) => match self.system.set_startup_enabled(&id, enable) {
                        Ok(()) => self.say(tf(if enable { "shell.notify.startupEnabled" } else { "shell.notify.startupDisabled" }, &[("name", &name)])),
                        Err(e) => self.say(e),
                    },
                    None => self.say(crate::i18n::t(crate::system_lists::STARTUP_GONE)),
                }
                self.reload_startup();
            }
            Action::ScheduledEnable(id, enable) => {
                // As for Startup: the task is named by its id; its row only
                // gives the message. A refusal leaves the list as it was.
                match self.pages.startup.scheduled_named(&id) {
                    Some(row) => match self.system.set_scheduled_enabled(&id, enable) {
                        Ok(()) => {
                            self.say(tf(if enable { "shell.notify.scheduledOn" } else { "shell.notify.scheduledOff" }, &[("name", &row.name)]));
                            self.reload_scheduled();
                        }
                        Err(e) => self.say(e),
                    },
                    None => self.say(crate::i18n::t(crate::scheduled_tasks::GONE)),
                }
            }
            Action::RunScheduled(id) => match self.pages.startup.scheduled_named(&id) {
                Some(row) => match self.system.run_scheduled(&id) {
                    Ok(()) => {
                        // What it starts, or the task itself when it names nothing.
                        let started = if row.starts.trim().is_empty() { &row.name } else { &row.starts };
                        self.say(tf("shell.notify.scheduledStarted", &[("name", started)]));
                        self.reload_scheduled();
                    }
                    Err(e) => self.say(e),
                },
                None => self.say(crate::i18n::t(crate::scheduled_tasks::GONE)),
            },
        }
    }
}
