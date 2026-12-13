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
                        .column(Column::initial(220.0).clip(true))
                        .column(Column::initial(140.0))
                        .column(Column::remainder())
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
mod tests {
    use super::*;
    use crate::list_pages::testing::{click, has, texts, Env};
    use crate::theme;
    use crate::widgets::parts::EMPTY_DETAIL;

    fn startup(enabled: bool) -> StartupRow {
        StartupRow { enabled, ..Default::default() }
    }

    fn entry(id: &str, name: &str, enabled: bool) -> StartupRow {
        StartupRow { id: id.into(), name: name.into(), enabled, ..Default::default() }
    }

    fn ui_ctx() -> egui::Context {
        crate::test_ui::context(theme::Mode::Dark)
    }

    fn words(draw: impl FnMut(&mut Ui)) -> Vec<String> {
        crate::test_ui::texts(&crate::test_ui::run(&ui_ctx(), (1300.0, 800.0), vec![], draw))
    }

    /// The names in the order the list shows them.
    fn names_shown(shown: &[String], names: &[&str]) -> Vec<String> {
        shown.iter().filter(|w| names.contains(&w.as_str())).cloned().collect()
    }

    #[test]
    fn a_click_on_a_heading_sorts_by_its_column_and_a_second_click_turns_it_around() {
        let mut env = Env::new();
        env.system.script_startup(vec![entry("b", "Discord", true), entry("a", "steam", false), entry("c", "Alacritty", true)]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        let names = ["Discord", "steam", "Alacritty"];
        assert_eq!(names_shown(&texts(&ui, &mut page, &env.ctx()), &names), names, "the order as read, before any click");
        for (want, descending) in [(["Alacritty", "Discord", "steam"], false), (["steam", "Discord", "Alacritty"], true)] {
            let actions = click(&ui, &mut page, &env.ctx(), "Name");
            let [Action::ChangeSettings(change)] = actions.as_slice() else { panic!("one settings change: {actions:?}") };
            change.apply(&mut env.settings);
            assert_eq!(env.settings.startup_sort, crate::settings::TableSort { column: "Name".into(), descending }, "saved");
            assert_eq!(names_shown(&texts(&ui, &mut page, &env.ctx()), &names), want, "A to Z, ignoring case, then Z to A");
        }
        // The status sorts too, and a choice follows its row, not its place.
        click(&ui, &mut page, &env.ctx(), "Alacritty");
        let actions = click(&ui, &mut page, &env.ctx(), "Status");
        let [Action::ChangeSettings(change)] = actions.as_slice() else { panic!("{actions:?}") };
        change.apply(&mut env.settings);
        let shown = texts(&ui, &mut page, &env.ctx());
        assert_eq!(names_shown(&shown, &names).first().map(String::as_str), Some("steam"), "Disabled before Enabled: {shown:?}");
        assert!(has(&shown, "Disable"), "Alacritty, enabled, is still the chosen one: {shown:?}");
    }

    #[test]
    fn in_italian_the_startup_page_its_band_and_its_actions_are_italian() {
        crate::i18n::apply_choice("it");
        let env = Env::new();
        let steam = StartupRow { location: "Startup folder".into(), ..entry("a", "Steam", true) };
        let notes = StartupRow { location: "Login Item".into(), ..entry("b", "Notes", false) };
        env.system.script_startup(vec![steam, notes, entry("c", "Zoom", true)]);
        env.system.script_startup_notices(vec!["x: boom".into()]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Steam");
        let shown = texts(&ui, &mut page, &env.ctx());
        let sources = crate::startup_entries::sources_note();
        crate::i18n::apply_choice("");
        let band = format!("1 di queste è disattivata. {sources}, lette all'apertura della pagina e con Aggiorna.");
        for w in [
            "App di avvio",
            "2 di 3 app di avvio sono attivate",
            band.as_str(),
            "Impossibile leggere x: boom",
            "Nome",
            "Stato",
            "Posizione",
            "Comando",
            "Attivata",
            "Rimossa",
            "Cartella Esecuzione automatica",
            "Elemento di login",
            "Disattiva",
        ] {
            assert!(has(&shown, w), "{w} in {shown:?}");
        }
        assert!(!sources.starts_with("From"), "the sources in Italian: {sources}");
        for english in ["Startup apps", "Status", "Enabled", "Disable", "Login Item"] {
            assert!(!has(&shown, english), "{english} left in English: {shown:?}");
        }
    }

    #[test]
    fn in_italian_an_empty_or_unavailable_startup_list_says_so_in_italian() {
        crate::i18n::apply_choice("it");
        let env = Env::new();
        env.system.script_startup(vec![]);
        let empty = texts(&ui_ctx(), &mut StartupPage::default(), &env.ctx());
        let mut off = Env::new();
        off.availability = crate::availability::Availability::everything_without(&[SystemFacility::StartupEntries]);
        let unavailable = texts(&ui_ctx(), &mut StartupPage::default(), &off.ctx());
        crate::i18n::apply_choice("");
        assert!(has(&empty, "Nessuna app di avvio trovata"), "{empty:?}");
        assert!(has(&unavailable, "Le app di avvio non sono elencate su questo sistema"), "{unavailable:?}");
    }

    #[test]
    fn the_startup_panel_holds_the_rows_fields() {
        let r = StartupRow { name: "Steam".into(), command: "steam.exe -silent".into(), location: "HKCU Run".into(), enabled: false, ..Default::default() };
        let shown = words(|ui| {
            startup_detail(ui, &r);
        });
        for w in ["Steam", "Status", "Disabled", "Location", "HKCU Run", "Command", "steam.exe -silent", "Enable"] {
            assert!(has(&shown, w), "{w} in {shown:?}");
        }
    }

    #[test]
    fn the_startup_side_panel_shows_the_chosen_app_and_enable_or_disable() {
        let env = Env::new();
        let steam = StartupRow { name: "Steam".into(), command: "steam.exe -silent".into(), location: "HKCU Run".into(), enabled: true, ..Default::default() };
        env.system.script_startup(vec![steam, startup(false)]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        let none = texts(&ui, &mut page, &env.ctx());
        assert!(has(&none, crate::i18n::t(EMPTY_DETAIL)), "{none:?}");
        click(&ui, &mut page, &env.ctx(), "Steam");
        let chosen = texts(&ui, &mut page, &env.ctx());
        assert!(!has(&chosen, crate::i18n::t(EMPTY_DETAIL)));
        assert_eq!(chosen.iter().filter(|w| *w == "HKCU Run").count(), 2, "the location in the list and in the panel");
        assert_eq!(chosen.iter().filter(|w| *w == "Disable").count(), 2, "Disable in the header and in the panel");
    }

    #[test]
    fn a_login_item_is_removed_and_added_back_not_disabled() {
        let env = Env::new();
        let notes = StartupRow { id: "login-items/Notes".into(), name: "Notes".into(), command: "/Applications/Notes.app".into(), location: "Login Item".into(), enabled: true, ..Default::default() };
        let gone = StartupRow { id: "login-items/Spotify".into(), name: "Spotify".into(), command: "/Applications/Spotify.app".into(), location: "Login Item".into(), enabled: false, ..Default::default() };
        env.system.script_startup(vec![notes, gone]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Notes");
        let shown = texts(&ui, &mut page, &env.ctx());
        assert_eq!(shown.iter().filter(|w| *w == "Remove").count(), 2, "Remove in the header and in the panel: {shown:?}");
        assert!(!has(&shown, "Disable") && !has(&shown, "Disabled"), "{shown:?}");
        assert!(has(&shown, "Removed"), "the removed one's status: {shown:?}");
        let actions = click(&ui, &mut page, &env.ctx(), "Remove");
        assert!(actions.iter().any(|a| matches!(a, Action::Startup(id, false) if id == "login-items/Notes")), "{actions:?}");
        click(&ui, &mut page, &env.ctx(), "Spotify");
        let shown = texts(&ui, &mut page, &env.ctx());
        assert_eq!(shown.iter().filter(|w| *w == "Add back").count(), 2, "{shown:?}");
    }

    #[test]
    fn open_file_location_shows_the_entrys_own_file_when_it_has_one_else_the_program() {
        let desktop = StartupRow { command: "notes --background".into(), file: "/home/u/.config/autostart/notes.desktop".into(), ..Default::default() };
        assert_eq!(location_target(&desktop), "/home/u/.config/autostart/notes.desktop");
        let run = StartupRow { command: r#""C:\Tools\tool.exe" -x"#.into(), ..Default::default() };
        assert_eq!(location_target(&run), r"C:\Tools\tool.exe");
    }

    #[test]
    fn an_unavailable_startup_list_shows_the_unavailable_state_and_reads_nothing() {
        let mut env = Env::new();
        env.availability = crate::availability::Availability::everything_without(&[SystemFacility::StartupEntries]);
        env.system.script_startup(vec![entry("a", "Steam", true)]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        let shown = texts(&ui, &mut page, &env.ctx());
        assert!(has(&shown, "Startup apps"), "the page stays: {shown:?}");
        assert!(has(&shown, "Not available on this system."), "{shown:?}");
        assert!(!shown.iter().any(|w| w.contains("could not be read")), "a missing facility is not an error: {shown:?}");
        assert!(!has(&shown, "Steam") && !shown.iter().any(|w| w.contains("startup apps are enabled")), "not an empty or a real list: {shown:?}");
        assert_eq!(env.system.startup_reads(), 0, "nothing is read");
    }

    #[test]
    fn a_startup_source_that_could_not_be_read_is_told_on_the_page_beside_the_others_entries() {
        let env = Env::new();
        env.system.script_startup(vec![entry("a", "Steam", true)]);
        env.system.script_startup_notices(vec!["systemd user services: boom".into()]);
        let shown = texts(&ui_ctx(), &mut StartupPage::default(), &env.ctx());
        assert!(has(&shown, "Steam"), "{shown:?}");
        assert!(has(&shown, "Could not read systemd user services: boom"), "{shown:?}");
        let clean = Env::new();
        clean.system.script_startup(vec![entry("a", "Steam", true)]);
        let shown = texts(&ui_ctx(), &mut StartupPage::default(), &clean.ctx());
        assert!(!shown.iter().any(|w| w.starts_with("Could not read")), "{shown:?}");
    }

    #[test]
    fn the_startup_table_has_no_impact_column() {
        let env = Env::new();
        env.system.script_startup(vec![entry("a", "Steam", true)]);
        let shown = texts(&ui_ctx(), &mut StartupPage::default(), &env.ctx());
        for heading in ["Name", "Status", "Location", "Command"] {
            assert!(has(&shown, heading), "{heading} in {shown:?}");
        }
        assert!(!shown.iter().any(|w| w.to_lowercase().contains("impact")), "no blank or invented impact: {shown:?}");
    }

    #[test]
    fn the_startup_band_names_where_the_list_comes_from() {
        let env = Env::new();
        env.system.script_startup(vec![entry("a", "Steam", true)]);
        let shown = texts(&ui_ctx(), &mut StartupPage::default(), &env.ctx());
        let note = crate::startup_entries::sources_note();
        assert!(shown.iter().any(|w| w.contains(note)), "{note} in {shown:?}");
    }

    #[test]
    fn an_empty_startup_list_says_so_without_zero_counts() {
        let env = Env::new();
        env.system.script_startup(vec![]);
        let shown = texts(&ui_ctx(), &mut StartupPage::default(), &env.ctx());
        assert!(has(&shown, "No startup apps were found"), "{shown:?}");
        assert!(!shown.iter().any(|w| w.contains("0 of")), "{shown:?}");
    }

    #[test]
    fn the_band_tells_how_many_are_off_only_when_some_are() {
        let env = Env::new();
        env.system.script_startup(vec![entry("a", "Steam", true)]);
        let shown = texts(&ui_ctx(), &mut StartupPage::default(), &env.ctx());
        assert!(!shown.iter().any(|w| w.contains("turned off")), "{shown:?}");
        env.system.script_startup(vec![entry("a", "Steam", true), entry("b", "Zoom", false)]);
        let shown = texts(&ui_ctx(), &mut StartupPage::default(), &env.ctx());
        assert!(shown.iter().any(|w| w.starts_with("1 of them is turned off.")), "{shown:?}");
    }

    #[test]
    fn the_startup_panel_leaves_out_an_empty_field() {
        let r = StartupRow { name: "Notes".into(), enabled: true, location: "Autostart".into(), ..Default::default() };
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let out = crate::test_ui::run(&ctx, (400.0, 400.0), vec![], |ui| {
            startup_detail(ui, &r);
        });
        let shown = crate::test_ui::texts(&out);
        assert!(has(&shown, "Location") && has(&shown, "Autostart"), "{shown:?}");
        assert!(!has(&shown, "Command"), "no command, no row: {shown:?}");
    }

    #[test]
    fn the_startup_band_counts_the_enabled_apps() {
        assert_eq!(startup_headline(&[startup(true), startup(false), startup(true)]), "2 of 3 startup apps are enabled");
        assert_eq!(startup_headline(&[startup(true), startup(false)]), "1 of 2 startup apps is enabled");
    }

    #[test]
    fn the_first_draw_of_startup_reads_the_list_once_and_keeps_the_headline() {
        let env = Env::new();
        env.system.script_startup(vec![entry("a", "Steam", true), entry("b", "Discord", false), entry("c", "Zoom", true)]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        let first = texts(&ui, &mut page, &env.ctx());
        let second = texts(&ui, &mut page, &env.ctx());
        assert_eq!(env.system.startup_reads(), 1, "drawn twice, read once");
        assert!(has(&first, "2 of 3 startup apps are enabled"), "{first:?}");
        assert!(has(&second, "Discord"), "{second:?}");
    }

    #[test]
    fn a_refresh_asked_of_the_page_rereads_the_list() {
        let env = Env::new();
        env.system.script_startup(vec![entry("a", "Steam", true)]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        texts(&ui, &mut page, &env.ctx());
        env.system.script_startup(vec![entry("a", "Steam", true), entry("b", "Discord", true)]);
        page.refresh(&env.ctx());
        assert_eq!(env.system.startup_reads(), 2);
        let shown = texts(&ui, &mut page, &env.ctx());
        assert!(has(&shown, "2 of 2 startup apps are enabled"), "{shown:?}");
    }

    #[test]
    fn refresh_on_startup_rereads_the_list() {
        let env = Env::new();
        env.system.script_startup(vec![entry("a", "Steam", true)]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        texts(&ui, &mut page, &env.ctx());
        click(&ui, &mut page, &env.ctx(), "Refresh");
        assert_eq!(env.system.startup_reads(), 2, "the first draw and the click");
    }

    #[test]
    fn the_startup_header_action_names_the_chosen_entry_not_its_position() {
        let env = Env::new();
        env.system.script_startup(vec![entry("a", "Steam", true), entry("b", "Discord", true)]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Discord");
        let actions = click(&ui, &mut page, &env.ctx(), "Disable");
        assert_eq!(actions, vec![Action::Startup("b".into(), false)]);
    }

    #[test]
    fn the_chosen_entry_stays_chosen_while_the_page_is_hidden() {
        let env = Env::new();
        env.system.script_startup(vec![entry("a", "Steam", true), entry("b", "Discord", false)]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Discord");
        // Another page is shown for a while: this one is not drawn.
        let back = texts(&ui, &mut page, &env.ctx());
        assert!(!has(&back, crate::i18n::t(EMPTY_DETAIL)), "{back:?}");
        assert_eq!(back.iter().filter(|w| *w == "Enable").count(), 2, "the actions of the chosen entry");
    }

    fn timer(name: &str, last_run: &str, next_run: &str, enabled: Option<bool>) -> ScheduledRow {
        let starts = name.replace(".timer", ".service");
        let id = format!("timers|{name}");
        ScheduledRow { id, name: name.into(), starts, last_run: last_run.into(), next_run: next_run.into(), enabled, can_change: true, can_run: true, ..Default::default() }
    }

    #[test]
    fn a_chosen_timer_offers_turn_off_or_on_and_run_now_naming_it_by_its_id() {
        let env = Env::new();
        env.system.script_scheduled(two_timers());
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Scheduled");
        let none = texts(&ui, &mut page, &env.ctx());
        assert!(!has(&none, "Run now") && !has(&none, "Turn off"), "nothing chosen, no action: {none:?}");
        click(&ui, &mut page, &env.ctx(), "backup.timer");
        let shown = texts(&ui, &mut page, &env.ctx());
        assert_eq!(shown.iter().filter(|w| *w == "Turn off").count(), 2, "in the header and in the panel: {shown:?}");
        assert_eq!(shown.iter().filter(|w| *w == "Run now").count(), 2, "in the header and in the panel: {shown:?}");
        assert_eq!(click(&ui, &mut page, &env.ctx(), "Turn off"), vec![Action::ScheduledEnable("timers|backup.timer".into(), false)]);
        assert_eq!(click(&ui, &mut page, &env.ctx(), "Run now"), vec![Action::RunScheduled("timers|backup.timer".into())]);
        click(&ui, &mut page, &env.ctx(), "mail-sync.timer");
        assert_eq!(click(&ui, &mut page, &env.ctx(), "Turn on"), vec![Action::ScheduledEnable("timers|mail-sync.timer".into(), true)]);
    }

    #[test]
    fn a_task_its_source_cannot_change_or_run_offers_neither() {
        let env = Env::new();
        let fixed = ScheduledRow { can_change: false, can_run: false, ..timer("backup.timer", "", "", Some(true)) };
        env.system.script_scheduled(vec![fixed]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Scheduled");
        click(&ui, &mut page, &env.ctx(), "backup.timer");
        let shown = texts(&ui, &mut page, &env.ctx());
        assert!(!["Turn off", "Turn on", "Run now"].iter().any(|w| has(&shown, w)), "{shown:?}");
    }

    /// A Task Scheduler task: a system one when under `\Microsoft\`.
    fn task(path: &str, file: &str) -> ScheduledRow {
        let system = path.starts_with(r"\Microsoft\");
        ScheduledRow { id: format!("task-scheduler|{path}"), name: path.into(), starts: file.into(), program_file: file.into(), system, enabled: Some(true), can_change: true, can_run: true, ..Default::default() }
    }

    const DEFRAG: &str = r"\Microsoft\Windows\Defrag\ScheduledDefrag";

    #[test]
    fn system_tasks_are_hidden_until_the_switch_shows_them() {
        let env = Env::new();
        env.system.script_scheduled(vec![task(r"\Updater", r"C:\u.exe"), task(DEFRAG, r"C:\Windows\system32\defrag.exe")]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Scheduled");
        let shown = texts(&ui, &mut page, &env.ctx());
        assert!(has(&shown, r"\Updater") && !has(&shown, DEFRAG), "hidden by default: {shown:?}");
        click(&ui, &mut page, &env.ctx(), tr(SHOW_SYSTEM));
        let shown = texts(&ui, &mut page, &env.ctx());
        assert!(has(&shown, r"\Updater") && has(&shown, DEFRAG), "shown with the switch on: {shown:?}");
        click(&ui, &mut page, &env.ctx(), tr(SHOW_SYSTEM));
        assert!(!has(&texts(&ui, &mut page, &env.ctx()), DEFRAG), "hidden again");
    }

    #[test]
    fn the_tasks_the_account_cannot_read_are_counted_as_not_shown_on_the_tab() {
        let env = Env::new();
        env.system.script_scheduled(vec![task(r"\Updater", "")]);
        env.system.script_scheduled_not_shown(3);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Scheduled");
        assert!(has(&texts(&ui, &mut page, &env.ctx()), "3 tasks are not shown: this account cannot read them"));
        env.system.script_scheduled_not_shown(1);
        click(&ui, &mut page, &env.ctx(), "Refresh");
        assert!(has(&texts(&ui, &mut page, &env.ctx()), "1 task is not shown: this account cannot read it"));
        env.system.script_scheduled_not_shown(0);
        click(&ui, &mut page, &env.ctx(), "Refresh");
        assert!(!texts(&ui, &mut page, &env.ctx()).iter().any(|w| w.contains("not shown")));
    }

    #[test]
    fn a_chosen_task_shows_its_trigger_last_result_and_the_publisher_of_its_program() {
        let mut env = Env::new();
        let file = r"C:\Windows\system32\defrag.exe";
        env.know_signatures(&[file]);
        let row = ScheduledRow { trigger: "Weekly".into(), last_result: "Success (0x0)".into(), ..task(r"\Defrag", file) };
        env.system.script_scheduled(vec![row]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Scheduled");
        click(&ui, &mut page, &env.ctx(), r"\Defrag");
        let shown = texts(&ui, &mut page, &env.ctx());
        for w in ["Trigger", "Weekly", "Last result", "Success (0x0)", "Publisher", "Microsoft Windows"] {
            assert!(has(&shown, w), "{w} in {shown:?}");
        }
    }

    #[test]
    fn the_headline_counts_only_the_tasks_that_have_an_on_or_off_state() {
        let cron = ScheduledRow { id: "cron|crontab".into(), name: "crontab".into(), ..Default::default() };
        let rows = [timer("a.timer", "", "", Some(true)), timer("b.timer", "", "", Some(false)), timer("c.timer", "", "", None), cron.clone()];
        assert_eq!(scheduled_headline(&rows), "1 of 2 tasks is on", "a task with no state is neither on nor off");
        assert_eq!(scheduled_headline(&[cron.clone(), cron]), "2 tasks are listed");
        assert_eq!(scheduled_headline(&[timer("c.timer", "", "", None)]), "1 task is listed");
        assert_eq!(scheduled_headline(&[]), "No scheduled tasks were found");
    }

    fn two_timers() -> Vec<ScheduledRow> {
        vec![timer("backup.timer", "2026-12-13 00:00", "2026-12-14 00:00", Some(true)), timer("mail-sync.timer", "", "2026-12-14 08:00", Some(false))]
    }

    /// Where `word` first shows in `shown`.
    fn place(shown: &[String], word: &str) -> usize {
        shown.iter().position(|w| w.trim() == word).unwrap_or_else(|| panic!("{word} in {shown:?}"))
    }

    #[test]
    fn startup_apps_shows_the_current_list_first_and_the_scheduled_tab_second() {
        let env = Env::new();
        env.system.script_startup(vec![entry("a", "Steam", true)]);
        let shown = texts(&ui_ctx(), &mut StartupPage::default(), &env.ctx());
        assert!(place(&shown, "Apps") < place(&shown, "Scheduled"), "{shown:?}");
        assert!(has(&shown, "Steam"), "the current list is the first tab, shown first: {shown:?}");
        assert_eq!(env.system.scheduled_reads(), 0, "the Scheduled tab is read when it is opened");
    }

    #[test]
    fn a_scheduled_row_shows_its_name_the_unit_it_starts_and_its_last_and_next_run() {
        let env = Env::new();
        env.system.script_scheduled(two_timers());
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Scheduled");
        let shown = texts(&ui, &mut page, &env.ctx());
        for w in ["Name", tr(crate::scheduled_tasks::PROGRAM_LABEL), "Last run", "Next run", "backup.timer", "backup.service", "2026-12-13 00:00", "2026-12-14 00:00", "mail-sync.timer", "2026-12-14 08:00"] {
            assert!(has(&shown, w), "{w} in {shown:?}");
        }
        assert!(!["n/a", "-", "Never"].iter().any(|w| has(&shown, w)), "a missing time stays empty: {shown:?}");
        assert_eq!(env.system.scheduled_reads(), 1);
    }

    #[test]
    fn the_scheduled_band_names_where_the_list_comes_from_and_how_many_timers_are_on() {
        let env = Env::new();
        env.system.script_scheduled(two_timers());
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Scheduled");
        let shown = texts(&ui, &mut page, &env.ctx());
        assert!(has(&shown, "1 of 2 tasks is on"), "{shown:?}");
        let note = crate::scheduled_tasks::sources_note();
        assert!(shown.iter().any(|w| w.contains(note)), "{note} in {shown:?}");
        env.system.script_scheduled(vec![]);
        click(&ui, &mut page, &env.ctx(), "Refresh");
        let shown = texts(&ui, &mut page, &env.ctx());
        assert!(has(&shown, "No scheduled tasks were found"), "{shown:?}");
    }

    #[test]
    fn a_failing_timer_source_is_named_on_the_scheduled_tab() {
        let env = Env::new();
        env.system.script_scheduled(two_timers());
        env.system.script_scheduled_notices(vec!["systemd user timers: boom".into()]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        let apps = texts(&ui, &mut page, &env.ctx());
        assert!(!apps.iter().any(|w| w.starts_with("Could not read")), "the Apps tab has its own notices: {apps:?}");
        click(&ui, &mut page, &env.ctx(), "Scheduled");
        let shown = texts(&ui, &mut page, &env.ctx());
        assert!(has(&shown, "Could not read systemd user timers: boom"), "{shown:?}");
        assert!(has(&shown, "backup.timer"), "the others still list: {shown:?}");
    }

    #[test]
    fn refresh_on_the_scheduled_tab_rereads_the_tab() {
        let env = Env::new();
        env.system.script_scheduled(two_timers());
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Scheduled");
        let startup_reads = env.system.startup_reads();
        click(&ui, &mut page, &env.ctx(), "Refresh");
        assert_eq!(env.system.scheduled_reads(), 2, "the opening and the click");
        page.refresh(&env.ctx());
        assert_eq!(env.system.scheduled_reads(), 3, "a refresh asked of the page rereads the tab shown");
        assert_eq!(env.system.startup_reads(), startup_reads, "the Apps tab is not reread");
    }

    #[test]
    fn switching_tabs_keeps_each_tabs_selection() {
        let env = Env::new();
        env.system.script_startup(vec![entry("a", "Steam", true), entry("b", "Discord", false)]);
        env.system.script_scheduled(two_timers());
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Discord");
        click(&ui, &mut page, &env.ctx(), "Scheduled");
        let scheduled = texts(&ui, &mut page, &env.ctx());
        assert!(has(&scheduled, crate::i18n::t(EMPTY_DETAIL)), "nothing chosen yet on this tab: {scheduled:?}");
        click(&ui, &mut page, &env.ctx(), "mail-sync.timer");
        click(&ui, &mut page, &env.ctx(), "Apps");
        let apps = texts(&ui, &mut page, &env.ctx());
        assert_eq!(apps.iter().filter(|w| *w == "Enable").count(), 2, "Discord is still chosen: {apps:?}");
        click(&ui, &mut page, &env.ctx(), "Scheduled");
        let back = texts(&ui, &mut page, &env.ctx());
        assert_eq!(back.iter().filter(|w| *w == "mail-sync.timer").count(), 2, "in the list and in the panel: {back:?}");
        assert!(!has(&back, "Enable"), "no Apps action on the Scheduled tab: {back:?}");
    }

    #[test]
    fn a_cron_job_shows_its_schedule_and_command_and_its_panel_says_it_can_only_be_viewed_here() {
        let env = Env::new();
        let why = "Cron jobs can only be viewed here: the app never changes a crontab.";
        let job = ScheduledRow { name: "crontab".into(), starts: "backup-notes --quiet".into(), trigger: "0 9 * * *".into(), view_only: why.into(), ..Default::default() };
        env.system.script_scheduled(vec![job]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Scheduled");
        click(&ui, &mut page, &env.ctx(), "crontab");
        let shown = texts(&ui, &mut page, &env.ctx());
        for w in ["Trigger", "0 9 * * *", "backup-notes --quiet", why] {
            assert!(has(&shown, w), "{w} in {shown:?}");
        }
        assert!(!["Run now", "Turn off", "Turn on", "Enable", "Disable"].iter().any(|w| has(&shown, w)), "no switch and no Run now: {shown:?}");
    }

    #[test]
    fn an_unavailable_scheduled_tab_shows_the_unavailable_state_and_reads_nothing() {
        let mut env = Env::new();
        env.availability = crate::availability::Availability::everything_without(&[SystemFacility::ScheduledTasks]);
        env.system.script_scheduled(two_timers());
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Scheduled");
        click(&ui, &mut page, &env.ctx(), "Refresh");
        page.refresh(&env.ctx());
        let shown = texts(&ui, &mut page, &env.ctx());
        assert!(has(&shown, "Not available on this system."), "{shown:?}");
        assert!(!has(&shown, "backup.timer") && !shown.iter().any(|w| w.contains("tasks are on") || w.contains("tasks is on") || w.contains("were found")), "not an empty or a real list: {shown:?}");
        assert_eq!(env.system.scheduled_reads(), 0, "nothing is read");
    }

    /// One frame of `page` with accessible names on and `events`: the names
    /// spoken and the name of the widget with the keyboard focus.
    fn spoken_frame(ui: &egui::Context, page: &mut StartupPage, env: &Env, events: Vec<egui::Event>) -> (Vec<String>, Option<String>) {
        ui.enable_accesskit();
        let out = crate::test_ui::run(ui, crate::list_pages::testing::SIZE, events, |u| page.draw(u, &env.ctx(), &mut Vec::new()));
        let update = out.platform_output.accesskit_update.expect("accesskit is on");
        let names = update.nodes.iter().filter_map(|(_, n)| n.label().map(str::to_string)).collect();
        let focus = update.nodes.iter().find(|(id, _)| *id == update.focus).and_then(|(_, n)| n.label().map(str::to_string));
        (names, focus)
    }

    fn key(key: egui::Key) -> Vec<egui::Event> {
        vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]
    }

    #[test]
    fn the_scheduled_tabs_rows_switch_and_actions_are_named_for_screen_readers() {
        let env = Env::new();
        env.system.script_scheduled(vec![timer("backup.timer", "", "", Some(true)), task(DEFRAG, ""), ScheduledRow { id: "cron|crontab".into(), name: "crontab".into(), ..Default::default() }]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Scheduled");
        click(&ui, &mut page, &env.ctx(), tr(SHOW_SYSTEM));
        click(&ui, &mut page, &env.ctx(), "backup.timer");
        let (names, _) = spoken_frame(&ui, &mut page, &env, vec![]);
        for name in ["Apps", "Scheduled", "backup.timer, On", "crontab, —", "Show system tasks", "Turn off", "Run now"] {
            assert!(names.iter().any(|n| n == name), "{name} in {names:?}");
        }
    }

    #[test]
    fn the_keyboard_reaches_a_scheduled_row_and_picks_it_then_its_actions() {
        let env = Env::new();
        env.system.script_scheduled(two_timers());
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Scheduled");
        let mut reached = Vec::new();
        // Tab moves the focus from widget to widget until the second row.
        for _ in 0..20 {
            let (_, focus) = spoken_frame(&ui, &mut page, &env, key(egui::Key::Tab));
            reached.extend(focus.clone());
            if focus.as_deref() == Some("mail-sync.timer, Off") {
                break;
            }
        }
        assert!(reached.iter().any(|n| n == "Scheduled"), "the tabs are reached: {reached:?}");
        assert_eq!(reached.last().map(String::as_str), Some("mail-sync.timer, Off"), "{reached:?}");
        spoken_frame(&ui, &mut page, &env, key(egui::Key::Space));
        let shown = texts(&ui, &mut page, &env.ctx());
        assert!(has(&shown, "Turn on") && has(&shown, "Run now"), "Space picks the focused row: {shown:?}");
        let mut actions_reached = Vec::new();
        for _ in 0..20 {
            let (_, focus) = spoken_frame(&ui, &mut page, &env, key(egui::Key::Tab));
            actions_reached.extend(focus);
        }
        assert!(actions_reached.iter().any(|n| n == "Turn on") && actions_reached.iter().any(|n| n == "Run now"), "{actions_reached:?}");
    }

    #[test]
    fn the_startup_tab_flag_opens_the_scheduled_tab_and_refuses_another_name() {
        let env = Env::new();
        env.system.script_scheduled(two_timers());
        let mut page = StartupPage::default();
        assert!(!page.open_tab("timers"), "an unknown tab");
        assert!(page.open_tab("Scheduled"));
        assert!(has(&texts(&ui_ctx(), &mut page, &env.ctx()), "backup.timer"), "the Scheduled tab is shown");
    }

    #[test]
    fn a_scheduled_row_shows_its_state_with_a_dash_for_a_task_without_one() {
        let env = Env::new();
        let cron = ScheduledRow { id: "cron|crontab".into(), name: "crontab".into(), ..Default::default() };
        env.system.script_scheduled(vec![timer("backup.timer", "", "", Some(true)), timer("mail-sync.timer", "", "", Some(false)), cron]);
        let mut page = StartupPage::default();
        let ui = ui_ctx();
        click(&ui, &mut page, &env.ctx(), "Scheduled");
        let shown = texts(&ui, &mut page, &env.ctx());
        for w in ["Status", "On", "Off", "—"] {
            assert!(has(&shown, w), "{w} in {shown:?}");
        }
        assert!(has(&shown, "1 of 2 tasks is on"), "the cron job is not counted: {shown:?}");
    }

    #[test]
    fn the_page_names_an_entry_by_its_id_from_the_list_it_last_read() {
        let env = Env::new();
        env.system.script_startup(vec![entry("run|Steam", "Steam", true)]);
        let mut page = StartupPage::default();
        assert_eq!(page.name_of("run|Steam"), None, "nothing is read yet");
        texts(&ui_ctx(), &mut page, &env.ctx());
        assert_eq!(page.name_of("run|Steam").as_deref(), Some("Steam"));
        assert_eq!(page.name_of("run|Gone"), None);
    }
}
