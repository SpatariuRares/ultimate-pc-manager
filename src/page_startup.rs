//! Startup apps: the entries that start with the system, with Enable /
//! Disable (the Apps tab), and the tasks it runs on a schedule, with Turn
//! off / Turn on and Run now where their source allows (the Scheduled tab). The page owns both lists and one selection per tab.

use egui::{Align, Layout, Sense, Ui};
use egui_extras::{Column, TableBuilder};

use crate::addons::Core;
use crate::i18n::{t as tr, tf, tn};
use crate::availability::{Availability, SystemFacility};
use crate::core_page::{page_title, CorePage, PageCtx};
use crate::list_pages::{by_words, fact_values, panel_title, summary_band, GAP};
use crate::widgets::Tone;
use crate::platform::Action;
use crate::settings::SettingsChange;
use crate::theme;
use crate::system_lists::{ScheduledRow, StartupRow, SystemLists};
use crate::widgets::parts::{
    self, cell_text, design_table, facts, list_with_panel, BandArea, CellInk, Mark, SidePanel, StatusBand, TABLE_HEADER_HEIGHT, TABLE_ROW_HEIGHT,
};
use crate::widgets::{first_path, refresh_button};

/// The page's tabs: the startup entries first, the scheduled tasks second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Tab {
    #[default]
    Apps,
    Scheduled,
}

#[derive(Default)]
pub struct StartupPage {
    /// The tab shown.
    tab: Tab,
    /// The list as last read; `None` until the page is first shown.
    list: Option<Vec<StartupRow>>,
    /// The sources that could not be read at the last read, and why.
    notices: Vec<String>,
    /// The chosen entry, by position in the list.
    selected: Option<usize>,
    /// The scheduled tasks as last read; `None` until the tab is first shown.
    scheduled: Option<Vec<ScheduledRow>>,
    /// The scheduled sources that could not be read at the last read, and why.
    scheduled_notices: Vec<String>,
    /// The chosen scheduled task, by position in the list shown.
    scheduled_selected: Option<usize>,
    /// How many tasks the last read could not read with this account's rights.
    scheduled_not_shown: usize,
    /// Whether the Scheduled tab shows the system tasks (off by default).
    show_system: bool,
}

impl StartupPage {
    /// Reads the scheduled tasks again; nothing on a system without them.
    pub fn reload_scheduled(&mut self, system: &dyn SystemLists, availability: Availability) {
        let read = if availability.is_available(SystemFacility::ScheduledTasks) { system.list_scheduled() } else { Default::default() };
        self.scheduled = Some(read.rows);
        self.scheduled_notices = read.notices;
        self.scheduled_not_shown = read.not_shown;
    }

    /// The scheduled tasks the tab shows: the system ones only when asked.
    fn scheduled_shown(&self) -> Vec<ScheduledRow> {
        self.scheduled.iter().flatten().filter(|r| self.show_system || !r.system).cloned().collect()
    }

    /// Reads the tab shown again.
    fn reload_tab(&mut self, ctx: &PageCtx) {
        match self.tab {
            Tab::Apps => self.reload(ctx.system, ctx.availability),
            Tab::Scheduled => self.reload_scheduled(ctx.system, ctx.availability),
        }
    }

    /// The one place the Apps tab's startup list is read: its first draw, an
    /// Enable or Disable and, while the Apps tab is shown, Refresh, F5 and the
    /// sidebar (through [`StartupPage::reload_tab`], which reads whichever
    /// tab is shown) come here. The Scheduled tab is read by
    /// [`StartupPage::reload_scheduled`].
    pub fn reload(&mut self, system: &dyn SystemLists, availability: Availability) {
        // A system without startup entries has nothing to read; the page says so.
        let read = if availability.is_available(SystemFacility::StartupEntries) { system.list_startup() } else { Default::default() };
        self.list = Some(read.rows);
        self.notices = read.notices;
    }

    /// Whether the list has been read yet.
    pub fn is_loaded(&self) -> bool {
        self.list.is_some()
    }

    /// The name of the entry `id` in the list as last read.
    pub fn name_of(&self, id: &str) -> Option<String> {
        self.list.as_ref()?.iter().find(|r| r.id == id).map(|r| r.name.clone())
    }

    /// Shows the tab named `name` (`apps` or `scheduled`, in any case), as
    /// `--startup-tab` asks; false, and nothing changes, for another name.
    pub fn open_tab(&mut self, name: &str) -> bool {
        match name.to_ascii_lowercase().as_str() {
            "apps" => self.tab = Tab::Apps,
            "scheduled" => self.tab = Tab::Scheduled,
            _ => return false,
        }
        true
    }

    /// The scheduled task `id` in the list as last read.
    pub fn scheduled_named(&self, id: &str) -> Option<ScheduledRow> {
        self.scheduled.as_ref()?.iter().find(|r| r.id == id).cloned()
    }
}

impl CorePage for StartupPage {
    fn refresh(&mut self, ctx: &PageCtx) {
        self.reload_tab(ctx);
    }

    fn draw(&mut self, ui: &mut Ui, ctx: &PageCtx, actions: &mut Vec<Action>) {
        match self.tab {
            Tab::Apps if self.list.is_none() => self.reload(ctx.system, ctx.availability),
            Tab::Scheduled if self.scheduled.is_none() => self.reload_scheduled(ctx.system, ctx.availability),
            _ => {}
        }
        let list = self.list.clone().unwrap_or_default();
        ui.horizontal(|ui| {
            page_title(ui, Core::Startup.id(), tr("startup.title"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if refresh_button(ui).clicked() {
                    self.reload_tab(ctx);
                }
                if let Some(i) = self.selected.filter(|i| *i < list.len() && self.tab == Tab::Apps) {
                    if parts::header_button(ui, toggle_word(&list[i]), true).clicked() {
                        actions.push(Action::Startup(list[i].id.clone(), !list[i].enabled));
                    }
                }
                let tasks = self.scheduled_shown();
                if let Some(r) = self.scheduled_selected.and_then(|i| tasks.get(i)).filter(|_| self.tab == Tab::Scheduled) {
                    for (word, action) in scheduled_actions(r) {
                        if parts::header_button(ui, word, true).clicked() {
                            actions.push(action);
                        }
                    }
                }
            });
        });
        ui.add_space(GAP);
        if let Some(tab) = parts::segmented(ui, self.tab, &[(Tab::Apps, tr("startup.tabs.apps")), (Tab::Scheduled, tr("startup.tabs.scheduled"))]).clicked {
            self.tab = tab;
        }
        ui.add_space(GAP);
        match self.tab {
            Tab::Apps => self.draw_apps(ui, ctx, actions),
            Tab::Scheduled => self.draw_scheduled(ui, ctx, actions),
        }
    }
}

impl StartupPage {
    /// The Scheduled tab: every scheduled task with its side panel, where a
    /// task its source can change or run offers that.
    fn draw_scheduled(&mut self, ui: &mut Ui, ctx: &PageCtx, actions: &mut Vec<Action>) {
        // A tab opened this frame is read before it is drawn.
        if self.scheduled.is_none() {
            self.reload_scheduled(ctx.system, ctx.availability);
        }
        // A system without scheduled tasks: one card stands in for the band,
        // the switch, the list and the panel.
        if let Some(why) = ctx.availability.unavailable_text(SystemFacility::ScheduledTasks) {
            parts::unavailable_card(ui, tr("startup.scheduled.unavailable"), &why);
            return;
        }
        let list = self.scheduled_shown();
        let sub = tf("startup.scheduled.bandSub", &[("sources", &crate::scheduled_tasks::sources_note())]);
        let t = theme::of_ui(ui);
        // Green while every source was read; amber when one could not be,
        // red when that left nothing to list.
        let mark = match (self.scheduled_notices.is_empty(), list.is_empty()) {
            (true, _) => t.green,
            (false, false) => t.amber,
            (false, true) => t.red,
        };
        let failures: Vec<String> = self.scheduled_notices.iter().map(|n| tf("startup.couldNotRead", &[("notice", n)])).collect();
        let not_shown = not_shown_line(self.scheduled_not_shown);
        StatusBand::new(Mark::Dot(mark), &scheduled_headline(&list)).sub(&sub).actions_width(0.0).show(ui, |ui, area| {
            if area != BandArea::Body {
                return;
            }
            for line in &failures {
                parts::band_notice(ui, Tone::Bad, line);
            }
            if let Some(line) = &not_shown {
                parts::band_notice(ui, Tone::Warm, line);
            }
        });
        ui.add_space(GAP);
        if self.scheduled.iter().flatten().any(|r| r.system) {
            if parts::labeled_switch(ui, &mut self.show_system, tr(SHOW_SYSTEM)) {
                // The positions change with the list shown: nothing stays chosen.
                self.scheduled_selected = None;
            }
            ui.add_space(GAP);
        }
        let list = self.scheduled_shown();
        // The publishers of the programs, checked on the signature worker.
        let signatures = ctx.processes.signatures;
        signatures.ask(list.iter().map(|r| r.program_file.as_str()).filter(|f| !f.is_empty()));
        let publishers: Vec<String> =
            list.iter().map(|r| if r.program_file.is_empty() { String::new() } else { signatures.of(&r.program_file).map(crate::signature::publisher).unwrap_or_default() }).collect();
        let selected = self.scheduled_selected;
        let new_sel = list_with_panel(
            ui,
            |ui, _| {
                let mut new_sel = None;
                let th = theme::of_ui(ui);
                design_table(ui, |ui| {
                    TableBuilder::new(ui)
                        .resizable(true)
                        .sense(Sense::click())
                        .cell_layout(Layout::left_to_right(Align::Center))
                        .column(Column::initial(220.0).clip(true))
                        .column(Column::initial(80.0))
                        // Takes what is left so the times stay in view (re-sized each frame only when not resizable).
                        .column(Column::remainder().resizable(false).clip(true))
                        .column(Column::initial(120.0))
                        .column(Column::initial(120.0))
                        .header(TABLE_HEADER_HEIGHT, |mut h| {
                            for t in SCHEDULED_HEADINGS {
                                h.col(|ui| parts::column_heading(ui, tr(t)));
                            }
                        })
                        .body(|body| {
                            body.rows(TABLE_ROW_HEIGHT, list.len(), |mut row| {
                                let i = row.index();
                                let r = &list[i];
                                let on = selected == Some(i);
                                row.set_selected(on);
                                let (state, dot, state_ink) = scheduled_state(&th, r);
                                row.col(|ui| {
                                    cell_text(ui, &r.name, CellInk::Main, on);
                                });
                                row.col(|ui| {
                                    parts::dot_cell(ui, state, dot, state_ink, on);
                                });
                                for text in [&r.starts, &r.last_run, &r.next_run] {
                                    row.col(|ui| {
                                        cell_text(ui, text, CellInk::Soft, on);
                                    });
                                }
                                let resp = row.response();
                                // Screen readers hear the row by its task and its state.
                                let spoken = tf("startup.scheduled.rowSpoken", &[("name", &r.name), ("status", &state)]);
                                resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, &spoken));
                                if resp.clicked() || resp.secondary_clicked() {
                                    new_sel = Some(i);
                                }
                            });
                        });
                });
                new_sel
            },
            |ui, new_sel| {
                let i = new_sel.or(selected).filter(|i| *i < list.len());
                SidePanel::new("scheduled-detail").show(ui, i.map(|i| (i, &list[i])), |ui, (i, r)| {
                    actions.extend(scheduled_detail(ui, r, &publishers[i]));
                });
            },
        );
        if new_sel.is_some() {
            self.scheduled_selected = new_sel;
        }
    }

    /// The Apps tab: the startup entries, as before the tabs.
    fn draw_apps(&mut self, ui: &mut Ui, ctx: &PageCtx, actions: &mut Vec<Action>) {
        // A tab opened this frame is read before it is drawn.
        if self.list.is_none() {
            self.reload(ctx.system, ctx.availability);
        }
        let list = self.list.clone().unwrap_or_default();
        // A system without startup apps is not an error: no red mark.
        if let Some(why) = ctx.availability.unavailable_text(SystemFacility::StartupEntries) {
            summary_band(ui, Mark::None, tr("startup.unavailable"), &why);
            return;
        }
        let off = list.iter().filter(|r| !r.enabled).count();
        let sources = crate::startup_entries::sources_note();
        let sub = match off {
            0 => tf("startup.band.sub", &[("sources", &sources)]),
            n => tn("startup.band.subWithOff", n as u64, &[("sources", &sources)]),
        };
        summary_band(ui, Mark::None, &startup_headline(&list), &sub);
        for notice in &self.notices {
            let t = theme::of_ui(ui);
            ui.label(egui::RichText::new(tf("startup.couldNotRead", &[("notice", notice)])).color(t.red).font(t.fonts.label.clone()));
        }
        let selected = self.selected;
        // The rows by the column last clicked; a row keeps its place in
        // `list`, so the choice follows it.
        let sort = &ctx.settings.startup_sort;
        let mut order: Vec<usize> = (0..list.len()).collect();
        order.sort_by(|&a, &b| sort.directed(startup_order(&list[a], &list[b], &sort.column)));
        let mut new_sort = None;
        let mut panel_action = None;
        let new_sel = list_with_panel(
            ui,
            |ui, _| {
                let mut new_sel = None;
                design_table(ui, |ui| {
                    TableBuilder::new(ui)
                        .resizable(true)
                        .sense(Sense::click())
                        .cell_layout(Layout::left_to_right(Align::Center))
                        .column(Column::initial(220.0).clip(true))
                        .column(Column::initial(90.0))
                        .column(Column::initial(170.0).clip(true))
                        .column(Column::remainder().clip(true))
                        .header(TABLE_HEADER_HEIGHT, |mut h| {
                            // The column (the name the saved sort keeps) and its words.
                            for (column, label) in [
                                ("Name", tr("startup.columns.name")),
                                ("Status", tr("startup.columns.status")),
                                ("Location", tr("startup.columns.location")),
                                ("Command", tr("startup.columns.command")),
                            ] {
                                h.col(|ui| {
                                    if parts::sortable_heading_of(ui, column, label, sort) {
                                        new_sort = Some(sort.clicked(column));
                                    }
                                });
                            }
                        })
                        .body(|body| {
                            body.rows(TABLE_ROW_HEIGHT, list.len(), |mut row| {
                                let i = order[row.index()];
                                let r = &list[i];
                                let on = selected == Some(i);
                                row.set_selected(on);
                                row.col(|ui| {
                                    cell_text(ui, &r.name, CellInk::Main, on);
                                });
                                row.col(|ui| {
                                    let ink = if r.enabled { CellInk::Main } else { CellInk::Faint };
                                    cell_text(ui, status_word(r), ink, on);
                                });
                                row.col(|ui| {
                                    cell_text(ui, location_word(&r.location), CellInk::Soft, on);
                                });
                                row.col(|ui| {
                                    cell_text(ui, &r.command, CellInk::Soft, on);
                                });
                                let resp = row.response();
                                if resp.clicked() || resp.secondary_clicked() {
                                    new_sel = Some(i);
                                }
                                resp.context_menu(|ui| {
                                    if ui.button(toggle_word(r)).clicked() {
                                        actions.push(Action::Startup(r.id.clone(), !r.enabled));
                                        ui.close();
                                    }
                                    if ui.button(tr("startup.actions.openLocation")).clicked() {
                                        actions.push(Action::OpenLocation(location_target(r)));
                                        ui.close();
                                    }
                                    if ui.button(tr("startup.actions.searchOnline")).clicked() {
                                        actions.push(Action::SearchOnline(r.name.clone()));
                                        ui.close();
                                    }
                                });
                            });
                        });
                });
                new_sel
            },
            |ui, new_sel| {
                let i = new_sel.or(selected).filter(|i| *i < list.len());
                SidePanel::new("startup-detail").show(ui, i.map(|i| (i, &list[i])), |ui, (_, r)| {
                    if startup_detail(ui, r) {
                        panel_action = Some(Action::Startup(r.id.clone(), !r.enabled));
                    }
                });
            },
        );
        actions.extend(panel_action);
        if let Some(sort) = new_sort {
            let mut after = ctx.settings.clone();
            after.startup_sort = sort;
            actions.push(Action::ChangeSettings(SettingsChange::new(ctx.settings, after)));
        }
        if new_sel.is_some() {
            self.selected = new_sel;
        }
    }
}

/// Two entries in the order of the column headed `column`, A to Z; equal
/// for a column the list is not sorted by.
fn startup_order(a: &StartupRow, b: &StartupRow, column: &str) -> std::cmp::Ordering {
    match column {
        "Name" => by_words(&a.name, &b.name),
        "Status" => by_words(status_word(a), status_word(b)),
        "Location" => by_words(location_word(&a.location), location_word(&b.location)),
        "Command" => by_words(&a.command, &b.command),
        _ => std::cmp::Ordering::Equal,
    }
}

/// The location of a macOS Login Item (see `startup_entries::login_items`).
const LOGIN_ITEM: &str = "Login Item";

/// The action that turns `r` on or off: a Login Item has no off switch, it
/// is removed and added back; any other entry is disabled and enabled.
fn toggle_word(r: &StartupRow) -> &'static str {
    match (r.location == LOGIN_ITEM, r.enabled) {
        (true, true) => tr("startup.actions.remove"),
        (true, false) => tr("startup.actions.addBack"),
        (false, true) => tr("startup.actions.disable"),
        (false, false) => tr("startup.actions.enable"),
    }
}

/// The status of `r`: a Login Item turned off is removed, not disabled.
fn status_word(r: &StartupRow) -> &'static str {
    match (r.location == LOGIN_ITEM, r.enabled) {
        (_, true) => tr("startup.status.enabled"),
        (true, false) => tr("startup.status.removed"),
        (false, false) => tr("startup.status.disabled"),
    }
}

/// An entry's location (the sources fill it in English, the words they and
/// the page reason about) in the active language; a location no key knows
/// (a folder) is shown as it is.
fn location_word(location: &str) -> &str {
    match location {
        LOGIN_ITEM => tr("startup.location.loginItem"),
        "User LaunchAgent" => tr("startup.location.userLaunchAgent"),
        "Mac-wide LaunchAgent" => tr("startup.location.macLaunchAgent"),
        "LaunchDaemon" => tr("startup.location.launchDaemon"),
        "Registry (current user)" => tr("startup.location.registryUser"),
        "Registry (all users)" => tr("startup.location.registryAll"),
        "Startup folder" => tr("startup.location.startupFolder"),
        "User service" => tr("startup.location.userService"),
        "User autostart" => tr("startup.location.userAutostart"),
        "System autostart" => tr("startup.location.systemAutostart"),
        other => other,
    }
}

/// Startup apps' side panel: the chosen app's fields (as the list shows
/// them) and its toggle ([`toggle_word`]). True when that was clicked.
fn startup_detail(ui: &mut Ui, r: &StartupRow) -> bool {
    panel_title(ui, &r.name);
    // A field the entry has not is left out, not shown empty.
    let (labels, values): (Vec<&str>, Vec<&str>) = [
        (tr("startup.columns.status"), status_word(r)),
        (tr("startup.columns.location"), location_word(&r.location)),
        (tr("startup.columns.command"), r.command.as_str()),
    ]
    .into_iter()
    .filter(|(_, v)| !v.is_empty())
    .unzip();
    facts(ui, &labels, |ui, i| fact_values(ui, &values, i));
    ui.add_space(8.0);
    parts::outline_button(ui, toggle_word(r), true).clicked()
}

/// What "Open file location" shows for a row: the file the entry lives in
/// when its source has one, else the program its command starts.
fn location_target(r: &StartupRow) -> String {
    if r.file.is_empty() {
        first_path(&r.command)
    } else {
        r.file.clone()
    }
}

/// The Scheduled tab's switch that shows the system tasks.
const SHOW_SYSTEM: &str = "startup.scheduled.showSystem";

/// The Scheduled tab's columns.
const SCHEDULED_HEADINGS: [&str; 5] = ["startup.scheduled.columns.name", "startup.scheduled.columns.status", crate::scheduled_tasks::PROGRAM_LABEL, "startup.scheduled.columns.lastRun", "startup.scheduled.columns.nextRun"];

/// What the chosen task offers, with the action each asks for: Turn off or
/// Turn on when its source can change it and says whether it is on, Run now
/// when its source can run it.
fn scheduled_actions(r: &ScheduledRow) -> Vec<(&'static str, Action)> {
    let mut offered = Vec::new();
    if let Some(on) = r.enabled.filter(|_| r.can_change) {
        offered.push((tr(if on { "startup.scheduled.actions.turnOff" } else { "startup.scheduled.actions.turnOn" }), Action::ScheduledEnable(r.id.clone(), !on)));
    }
    if r.can_run {
        offered.push((tr("startup.scheduled.actions.runNow"), Action::RunScheduled(r.id.clone())));
    }
    offered
}

/// A task's state as the list and the panel show it: its word, the colour
/// of its dot and its ink. A task with no on/off state (a cron job) shows
/// "—" without a dot.
fn scheduled_state(t: &theme::Theme, r: &ScheduledRow) -> (&'static str, Option<egui::Color32>, CellInk) {
    match r.enabled {
        Some(true) => (tr("startup.scheduled.status.on"), Some(t.green), CellInk::Main),
        Some(false) => (tr("startup.scheduled.status.off"), Some(t.faint), CellInk::Faint),
        None => (tr("startup.scheduled.status.none"), None, CellInk::Faint),
    }
}

/// The Scheduled tab's side panel: the chosen task's name, its state and
/// last result (or next run) as figures, why it can only be viewed when it
/// can, its other fields, those it has, and what it offers
/// ([`scheduled_actions`]) under a rule. The action clicked, if any.
fn scheduled_detail(ui: &mut Ui, r: &ScheduledRow, publisher: &str) -> Option<Action> {
    let t = theme::of_ui(ui);
    panel_title(ui, &r.name);
    let (status, _, _) = scheduled_state(&t, r);
    let status_ink = if r.enabled == Some(true) { t.green } else { t.label };
    // The second figure: what the last run returned when the source says
    // (Task Scheduler), else when it runs next.
    let (second, value) = if r.last_result.is_empty() {
        ("startup.scheduled.columns.nextRun", r.next_run.as_str())
    } else {
        ("startup.scheduled.columns.lastResult", r.last_result.as_str())
    };
    let none = tr("startup.scheduled.status.none");
    let value = if value.is_empty() { none } else { value };
    parts::panel_figures(ui, &[(tr("startup.scheduled.columns.status"), status, status_ink), (tr(second), value, t.text)]);
    // A view-only task (a cron job) says why it has no switch and no Run now.
    if !r.view_only.is_empty() {
        parts::neutral_note(ui, &r.view_only);
    }
    // The fields the figures do not show; one the task has not is left out.
    let (labels, values): (Vec<&str>, Vec<&str>) = [
        (crate::scheduled_tasks::PROGRAM_LABEL, r.starts.as_str()),
        ("startup.scheduled.columns.trigger", r.trigger.as_str()),
        ("startup.scheduled.columns.lastRun", r.last_run.as_str()),
        ("startup.scheduled.columns.nextRun", r.next_run.as_str()),
        ("startup.scheduled.columns.lastResult", r.last_result.as_str()),
        ("startup.scheduled.columns.publisher", publisher),
    ]
    .into_iter()
    .filter(|(key, v)| !v.is_empty() && *key != second)
    .map(|(key, v)| (tr(key), v))
    .unzip();
    facts(ui, &labels, |ui, i| fact_values(ui, &values, i));
    let offered = scheduled_actions(r);
    if offered.is_empty() {
        return None;
    }
    // The switch first, as the main action; Run now outlined beside it.
    let can_switch = r.can_change && r.enabled.is_some();
    parts::panel_actions(ui, |ui| {
        let mut clicked = None;
        for (i, (word, action)) in offered.into_iter().enumerate() {
            let b = if i == 0 && can_switch { parts::primary_button(ui, word, true) } else { parts::outline_button(ui, word, true) };
            if b.clicked() {
                clicked = Some(action);
            }
        }
        clicked
    })
}

/// "3 tasks are not shown: this account cannot read them"; nothing when
/// every task could be read.
fn not_shown_line(count: usize) -> Option<String> {
    match count {
        0 => None,
        n => Some(tn("startup.scheduled.notShown", n as u64, &[])),
    }
}

/// "3 of 5 tasks are on", out of the tasks that are on or off (a cron job
/// or a static timer is neither); "4 tasks are listed" when none is either;
/// "No scheduled tasks were found" for an empty list.
fn scheduled_headline(rows: &[ScheduledRow]) -> String {
    if rows.is_empty() {
        return tr("startup.scheduled.headline.none").to_string();
    }
    let stated = rows.iter().filter(|r| r.enabled.is_some()).count();
    if stated == 0 {
        return tn("startup.scheduled.headline.listed", rows.len() as u64, &[]);
    }
    let on = rows.iter().filter(|r| r.enabled == Some(true)).count();
    tn("startup.scheduled.headline.on", on as u64, &[("total", &stated)])
}

/// "9 of 32 startup apps are enabled"; "No startup apps were found" for
/// an empty list.
fn startup_headline(rows: &[StartupRow]) -> String {
    if rows.is_empty() {
        return tr("startup.headline.none").to_string();
    }
    let on = rows.iter().filter(|r| r.enabled).count();
    tn("startup.headline.enabled", on as u64, &[("total", &rows.len())])
}

#[cfg(test)]
mod tests;
