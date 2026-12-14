//! The Process Inspector: one window per inspected process, opened by
//! Inspect or a double-click on a Processes row. It holds Refresh, 23
//! properties, the command line, the windows (where the system lists them),
//! the environment (with Filter and Copy) and the open files, registry keys and
//! sockets. Everything but the properties is read off the UI thread.

use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::Duration;

use egui::{vec2, Align, Layout, RichText, TextStyle, Ui};

use crate::app::Action;
use crate::availability::{Availability, SystemFacility};
use crate::page_perf::fmt_bytes_rate;
use crate::i18n::{t as tr, tf, tn};
use crate::proc_info::{self, Missing, ProcessWindows, Resource, ResourceKind};
use crate::sampler::ProcRow;
use crate::theme::{self, Theme};
use crate::widgets::{fmt_bytes, fmt_cpu_time, fmt_mb, refresh_button};

// The texts below are catalog keys, translated where drawn.
/// The window's title, before the process's name and PID.
pub const TITLE: &str = "processes.inspector.title";
/// Said instead of the details when the process is gone.
pub const EXITED: &str = "processes.inspector.exited";
/// A value the process may not be opened for.
pub const DENIED: &str = "processes.inspector.denied";
/// A value Windows did not give.
pub const UNAVAILABLE: &str = "processes.inspector.unavailable";
/// A window without a title, where the system shows titles.
pub const UNTITLED: &str = "processes.inspector.untitled";
/// Said when the process has no window.
pub const NO_WINDOWS: &str = "processes.inspector.noWindows";
/// Said under the window count when macOS hides the titles.
pub const TITLES_NEED_SCREEN_RECORDING: &str = "processes.inspector.titlesHidden";
/// The open resources while they are read.
const RESOURCES_LOADING: &str = "processes.inspector.resourcesLoading";
/// A part still being read.
const LOADING: &str = "processes.inspector.loading";
/// How long one handle's name may take before it is given up (a named
/// pipe can block the query forever).
pub const NAME_TIMEOUT: Duration = Duration::from_millis(100);

/// The egui id of the Inspector window of `pid`.
pub fn window_id(pid: u32) -> egui::Id {
    egui::Id::new(("process-inspector", pid))
}

/// The words for a part that could not be read, in the active language.
pub fn missing_text(m: Missing) -> &'static str {
    tr(match m {
        Missing::Denied => DENIED,
        Missing::Unavailable => UNAVAILABLE,
        Missing::Exited => EXITED,
    })
}

/// How the Inspector types an open resource's row.
pub fn kind_label(kind: ResourceKind) -> &'static str {
    match kind {
        ResourceKind::File => tr("processes.inspector.openFile"),
        ResourceKind::Key => tr("processes.inspector.registryKey"),
        ResourceKind::Socket => tr("processes.inspector.socket"),
    }
}

/// What the Inspector reads from the process itself, off the UI thread.
#[derive(Clone, Debug, PartialEq)]
pub struct Details {
    pub command_line: Result<String, Missing>,
    pub environment: Result<Vec<(String, String)>, Missing>,
    pub resources: Result<Vec<Resource>, Missing>,
    pub private_memory: Option<u64>,
    /// The process's working folder, where the system tells it.
    pub working_folder: Option<String>,
    /// The process's windows, where the system lists them (macOS).
    pub windows: Option<ProcessWindows>,
}

impl Details {
    /// Reads the process's PEB and its handles. Slow (a system-wide handle
    /// list, a name query per file and key): never call it on the UI thread.
    pub fn read(pid: u32) -> Details {
        let (command_line, environment) = proc_info::command_line_and_environment(pid);
        Details {
            command_line,
            environment,
            resources: proc_info::open_resources(pid, NAME_TIMEOUT),
            private_memory: proc_info::private_memory(pid),
            working_folder: proc_info::working_folder(pid),
            windows: proc_info::windows_of(pid),
        }
    }

    /// What shows when the read could not run (its worker did not start
    /// or died): every part "Unavailable".
    fn unavailable() -> Details {
        Details { command_line: Err(Missing::Unavailable), environment: Err(Missing::Unavailable), resources: Err(Missing::Unavailable), private_memory: None, working_folder: None, windows: None }
    }

    /// Whether a read found the process gone.
    fn exited(&self) -> bool {
        [self.command_line.as_ref().err(), self.environment.as_ref().err(), self.resources.as_ref().err()].contains(&Some(&Missing::Exited))
    }
}

/// One Process Inspector window.
pub struct Inspector {
    pub pid: u32,
    /// The process as the last snapshot had it at open or Refresh; `None`
    /// once it is gone.
    row: Option<ProcRow>,
    /// Its parent as the details pane shows it.
    parent: String,
    /// The last read of the process itself; `None` while it is read.
    details: Option<Details>,
    /// The read under way, on its own thread.
    reading: Option<Receiver<Details>>,
    /// The Environment's filter.
    filter: String,
}

impl Inspector {
    /// An Inspector of `pid` from the processes in `procs`; the process
    /// itself is read on a worker thread.
    pub fn open(pid: u32, procs: &[ProcRow]) -> Self {
        let mut inspector = Inspector { pid, row: None, parent: String::new(), details: None, reading: None, filter: String::new() };
        inspector.refresh(procs);
        inspector
    }

    /// An Inspector showing `details` as already read (for tests).
    #[cfg(test)]
    pub fn with_details(pid: u32, procs: &[ProcRow], details: Details) -> Self {
        let mut inspector = Inspector { pid, row: None, parent: String::new(), details: Some(details), reading: None, filter: String::new() };
        inspector.take_row(procs);
        inspector
    }

    fn take_row(&mut self, procs: &[ProcRow]) {
        self.row = procs.iter().find(|p| p.pid == self.pid).cloned();
        self.parent = self.row.as_ref().map(|p| crate::page_processes::parent_text(p, procs).0).unwrap_or_default();
    }

    /// Takes the process again from `procs` and reads it again.
    fn refresh(&mut self, procs: &[ProcRow]) {
        self.refresh_with(procs, Details::read);
    }

    /// [`Inspector::refresh`] reading the process with `read`.
    /// A click while a read is under way is ignored: each read holds a
    /// thread and the system's handle list until it is done.
    fn refresh_with(&mut self, procs: &[ProcRow], read: fn(u32) -> Details) {
        if self.reading.is_some() {
            return;
        }
        self.take_row(procs);
        self.details = None;
        if self.row.is_none() {
            self.reading = None;
            return;
        }
        let (tx, rx) = channel();
        let pid = self.pid;
        let started = std::thread::Builder::new().name("process-inspector".into()).spawn(move || {
            let _ = tx.send(read(pid));
        });
        self.reading = started.is_ok().then_some(rx);
        if started.is_err() {
            self.details = Some(Details::unavailable());
        }
    }

    /// Takes the worker's read when it is done.
    fn poll(&mut self) {
        let Some(rx) = &self.reading else { return };
        match rx.try_recv() {
            Ok(d) => {
                self.details = Some(d);
                self.reading = None;
            }
            // The worker died without a read: say so instead of Loading.
            Err(TryRecvError::Disconnected) => {
                self.reading = None;
                self.details = Some(Details::unavailable());
            }
            Err(TryRecvError::Empty) => {}
        }
    }

    /// Whether the window says the process exited instead of its details.
    pub fn exited(&self) -> bool {
        self.row.is_none() || self.details.as_ref().is_some_and(Details::exited)
    }

    /// The 23 properties the inspector lists, top to bottom.
    pub fn properties(&self) -> Vec<(&'static str, String)> {
        let Some(p) = &self.row else { return Vec::new() };
        let or = |v: &str, missing: &str| if v.is_empty() { missing.to_string() } else { v.to_string() };
        let private = match (&self.details, self.details.as_ref().and_then(|d| d.private_memory)) {
            (_, Some(bytes)) => fmt_mb(bytes),
            (None, None) => tr(LOADING).to_string(),
            (Some(_), None) => tr(UNAVAILABLE).to_string(),
        };
        let (denied, unavailable) = (tr(DENIED), tr(UNAVAILABLE));
        vec![
            (tr("processes.fields.process"), format!("{} ({})", p.name, p.pid)),
            (tr("processes.fields.parent"), self.parent.clone()),
            (tr("processes.fields.session"), p.session.to_string()),
            (tr("processes.fields.user"), or(&p.user, denied)),
            (tr("processes.fields.status"), or(crate::process_view::status_label(&p.status), unavailable)),
            (tr("processes.fields.architecture"), or(p.arch, unavailable)),
            (tr("processes.fields.imagePath"), or(&p.exe, denied)),
            (tr("processes.fields.threads"), p.threads.to_string()),
            (tr("processes.fields.cpuTime"), fmt_cpu_time(p.cpu_time)),
            (tr("processes.fields.kernelTime"), fmt_cpu_time(p.kernel_time)),
            (tr("processes.fields.userTime"), fmt_cpu_time(p.user_time)),
            (tr("processes.fields.workingSet"), fmt_mb(p.working_set)),
            (tr("processes.fields.peakWorkingSet"), fmt_mb(p.peak_mem)),
            (tr("processes.fields.privateMemory"), private),
            (tr("processes.fields.commitSize"), fmt_mb(p.commit)),
            (tr("processes.fields.pageFaults"), p.page_faults.to_string()),
            (tr("processes.fields.handles"), p.handles.to_string()),
            (tr("processes.fields.diskRead"), fmt_bytes_rate(p.disk_read)),
            (tr("processes.fields.diskWrite"), fmt_bytes_rate(p.disk_write)),
            (tr("processes.fields.ioRead"), fmt_bytes(p.io_read)),
            (tr("processes.fields.ioWrite"), fmt_bytes(p.io_write)),
            (tr("processes.fields.priority"), or(crate::process_actions::priority_label(p.priority), unavailable)),
            (tr("processes.fields.basePriority"), p.base_priority.to_string()),
        ]
    }

    /// The variables the filter keeps (by name or value, any case).
    fn shown_environment(&self) -> Vec<(String, String)> {
        let q = self.filter.trim().to_lowercase();
        match self.details.as_ref().map(|d| &d.environment) {
            Some(Ok(vars)) => vars.iter().filter(|(k, v)| q.is_empty() || k.to_lowercase().contains(&q) || v.to_lowercase().contains(&q)).cloned().collect(),
            _ => Vec::new(),
        }
    }

    /// Draws the window; false once the user closed it. Its content width
    /// opens at `width` and a resize is written back to it (saved with the
    /// Processes table's settings).
    pub fn show(&mut self, ctx: &egui::Context, procs: &[ProcRow], availability: Availability, width: &mut f32, actions: &mut Vec<Action>) -> bool {
        self.poll();
        if self.reading.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let mut open = true;
        let name = self.row.as_ref().map_or(String::new(), |p| format!(" \u{b7} {} ({})", p.name, p.pid));
        let mut drawn = None;
        let mut refresh = false;
        egui::Window::new(format!("{}{name}", tr(TITLE)))
            .id(window_id(self.pid))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(*width)
            // As tall as the screen allows; the content scrolls past that.
            .default_height(1000.0)
            .show(ctx, |ui| {
                drawn = Some(ui.max_rect().width());
                refresh = self.body(ui, availability, actions);
            });
        if let Some(w) = drawn {
            if (w - *width).abs() > 0.5 {
                *width = w;
            }
        }
        if refresh {
            self.refresh(procs);
        }
        open
    }

    /// The window's content; true when Refresh was clicked.
    fn body(&mut self, ui: &mut Ui, availability: Availability, actions: &mut Vec<Action>) -> bool {
        let t = theme::of_ui(ui);
        let refresh = ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| refresh_button(ui).clicked()).inner).inner;
        if self.exited() {
            ui.label(RichText::new(tr(EXITED)).font(t.fonts.row.clone()).color(t.text));
            return refresh;
        }
        egui::ScrollArea::vertical().id_salt("inspector-body").auto_shrink([false, false]).show(ui, |ui| {
            let props = self.properties();
            two_columns(ui, &t, "inspector-properties", (tr("processes.inspector.property"), tr("processes.inspector.value")), props.iter().map(|(k, v)| (*k, v.as_str())));
            heading(ui, &t, tr("processes.inspector.commandLine"));
            let command = match self.details.as_ref().map(|d| &d.command_line) {
                None => tr(LOADING).to_string(),
                Some(Ok(c)) => c.clone(),
                Some(Err(m)) => missing_text(*m).to_string(),
            };
            ui.add(egui::TextEdit::multiline(&mut command.as_str()).desired_rows(2).desired_width(f32::INFINITY).font(TextStyle::Monospace));
            if let Some(folder) = self.details.as_ref().and_then(|d| d.working_folder.as_deref()) {
                heading(ui, &t, tr("processes.inspector.workingFolder"));
                ui.add(egui::TextEdit::singleline(&mut &*folder).desired_width(f32::INFINITY).font(TextStyle::Monospace));
            }
            if let Some(windows) = self.details.as_ref().and_then(|d| d.windows.as_ref()) {
                heading(ui, &t, tr("processes.inspector.windows"));
                window_lines(ui, &t, windows);
            }
            heading(ui, &t, tr("processes.inspector.environment"));
            let shown = self.shown_environment();
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text(tr("processes.inspector.filter")).desired_width(220.0));
                if ui.add_enabled(!shown.is_empty(), egui::Button::new(tr("processes.inspector.copy"))).clicked() {
                    let text: Vec<String> = shown.iter().map(|(k, v)| format!("{k}={v}")).collect();
                    ui.ctx().copy_text(text.join(if cfg!(windows) { "\r\n" } else { "\n" }));
                    actions.push(Action::Say(tn("processes.inspector.copied", shown.len() as u64, &[])));
                }
            });
            match self.details.as_ref().map(|d| &d.environment) {
                None => soft(ui, &t, tr(LOADING)),
                Some(Err(m)) => soft(ui, &t, missing_text(*m)),
                Some(Ok(_)) => two_columns(ui, &t, "inspector-environment", (tr("processes.inspector.variable"), tr("processes.inspector.value")), shown.iter().map(|(k, v)| (k.as_str(), v.as_str()))),
            }
            heading(ui, &t, tr("processes.inspector.openResources"));
            if let Some(why) = availability.unavailable_text(SystemFacility::OpenHandles) {
                soft(ui, &t, &why);
            } else {
                match self.details.as_ref().map(|d| &d.resources) {
                    None => soft(ui, &t, tr(RESOURCES_LOADING)),
                    Some(Err(m)) => soft(ui, &t, missing_text(*m)),
                    Some(Ok(list)) => {
                        // Registry keys exist only where the system has a registry.
                        let keys = availability.is_available(SystemFacility::ProcessRegistryKeys);
                        let list: Vec<&Resource> = list.iter().filter(|r| keys || r.kind != ResourceKind::Key).collect();
                        let count = |k| list.iter().filter(|r| r.kind == k).count();
                        let sum = if keys {
                            tf("processes.inspector.resourcesWithKeys", &[("files", &count(ResourceKind::File)), ("keys", &count(ResourceKind::Key)), ("sockets", &count(ResourceKind::Socket))])
                        } else {
                            tf("processes.inspector.resources", &[("files", &count(ResourceKind::File)), ("sockets", &count(ResourceKind::Socket))])
                        };
                        soft(ui, &t, &sum);
                        two_columns(ui, &t, "inspector-resources", (tr("processes.inspector.type"), tr("processes.inspector.name")), list.iter().map(|r| (kind_label(r.kind), r.name.as_str())));
                    }
                }
            }
        });
        refresh
    }
}

/// The Windows part: each window's title, or, while the system hides the
/// titles, how many windows there are and the permission that shows them.
fn window_lines(ui: &mut Ui, t: &Theme, windows: &ProcessWindows) {
    match windows.titles.len() {
        0 => soft(ui, t, tr(NO_WINDOWS)),
        n if windows.titles_hidden => {
            soft(ui, t, &tn("processes.inspector.windowCount", n as u64, &[]));
            soft(ui, t, tr(TITLES_NEED_SCREEN_RECORDING));
        }
        _ => {
            for title in &windows.titles {
                ui.label(RichText::new(title.as_deref().unwrap_or(tr(UNTITLED))).font(t.fonts.row.clone()).color(t.text));
            }
        }
    }
}

/// A part's title, with a little room above it.
fn heading(ui: &mut Ui, t: &Theme, text: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(text).font(t.fonts.panel_heading.clone()).color(t.text));
}

/// A line of quiet text.
fn soft(ui: &mut Ui, t: &Theme, text: &str) {
    ui.label(RichText::new(text).font(t.fonts.row.clone()).color(t.soft));
}

/// A two-column list under its two titles, the values cut to the width.
fn two_columns<'a>(ui: &mut Ui, t: &Theme, id: &str, titles: (&str, &str), rows: impl Iterator<Item = (&'a str, &'a str)>) {
    egui::Grid::new(id).num_columns(2).striped(true).spacing(vec2(12.0, 3.0)).show(ui, |ui| {
        ui.label(RichText::new(titles.0).font(t.fonts.label.clone()).color(t.label));
        ui.label(RichText::new(titles.1).font(t.fonts.label.clone()).color(t.label));
        ui.end_row();
        for (k, v) in rows {
            ui.label(RichText::new(k).font(t.fonts.row.clone()).color(t.label));
            ui.add(egui::Label::new(RichText::new(v).font(t.fonts.row.clone()).color(t.text)).truncate());
            ui.end_row();
        }
    });
}

#[cfg(test)]
mod tests;
