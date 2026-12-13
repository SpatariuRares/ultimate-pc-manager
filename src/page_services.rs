//! Services: the list of Windows services with Start / Stop / Restart. The
//! page owns its list, its selection and its filter.

use egui::{Align, Layout, Sense, Ui};
use egui_extras::{Column, TableBuilder};

use crate::addons::Core;
use crate::i18n::{t as tr, tf, tn};
use crate::availability::{Availability, SystemFacility};
use crate::core_page::{page_title, CorePage, PageCtx};
use crate::list_pages::{by_words, fact_values, panel_title, summary_band, GAP};
use crate::platform::Action;
use crate::settings::SettingsChange;
use crate::services::shown_value;
use crate::system_lists::{ServiceKey, ServiceRow, SystemLists};
use crate::theme;
use crate::widgets::parts::{
    self, cell_text, design_table, facts, list_with_panel, CellInk, Mark, SidePanel, TABLE_HEADER_HEIGHT, TABLE_ROW_HEIGHT,
};
use crate::widgets::refresh_button;

/// What Services can do to a service: the button's words (a catalog key)
/// and the action.
const SERVICE_ACTIONS: [(&str, &str); 3] = [("services.actions.start", "start"), ("services.actions.stop", "stop"), ("services.actions.restart", "restart")];

/// Turning a service on or off at boot, offered for the services of the
/// system's service managers (not the Windows ones) by their start type:
/// the one that changes it.
fn boot_action(s: &ServiceRow) -> Option<(&'static str, &'static str)> {
    if s.source.is_empty() {
        return None;
    }
    // launchd's jobs load at boot (the system's) or at login (the user's).
    let offered = match s.start_type.as_str() {
        "Enabled" | "At boot" => ("services.actions.disableAtBoot", "disable"),
        "At login" => ("services.actions.disableAtLogin", "disable"),
        "Disabled" | "Disabled at boot" => ("services.actions.enableAtBoot", "enable"),
        "Disabled at login" => ("services.actions.enableAtLogin", "enable"),
        _ => return None,
    };
    // Hidden, not shown and failing, where the row's manager cannot do it.
    s.can(offered.1).then_some(offered)
}

/// The buttons (catalog keys) of Start, Stop and Restart the row's
/// manager supports.
fn offered_actions(s: Option<&ServiceRow>) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
    SERVICE_ACTIONS.into_iter().filter(move |(_, what)| s.is_none_or(|s| s.can(what)))
}

/// Is `row` the service `key` names? A key made of a name alone (from Go to
/// service(s)) names the rows of that name, whatever their manager and scope.
fn names(key: &ServiceKey, row: &ServiceRow) -> bool {
    key.name == row.name && (key.source.is_empty() || key.source == row.source) && (key.scope.is_empty() || key.scope == row.scope)
}

#[derive(Default)]
pub struct ServicesPage {
    /// The list as last read; `None` until the page is first shown.
    list: Option<Result<Vec<ServiceRow>, String>>,
    /// The sources that could not be read at the last read, and why.
    notices: Vec<String>,
    /// The chosen service.
    selected: Option<ServiceKey>,
    /// The filter text.
    search: String,
}

impl ServicesPage {
    /// The one place the services list is read: every reader (first draw,
    /// Refresh, F5, the sidebar, Go to services, a control) comes here.
    pub fn reload(&mut self, system: &dyn SystemLists, availability: Availability) {
        // A system that cannot list its services has nothing to read; the page says so.
        let read = match availability.unavailable_text(SystemFacility::ServiceListing) {
            Some(why) => Err(why),
            None => system.list_services(),
        };
        self.notices = read.as_ref().map(|r| r.notices.clone()).unwrap_or_default();
        self.list = Some(read.map(|r| r.rows));
    }

    /// Whether the list has been read yet.
    pub fn is_loaded(&self) -> bool {
        self.list.is_some()
    }

    /// Go to service(s): the page filtered to `search` with `selected`
    /// chosen.
    pub fn show(&mut self, selected: Option<String>, search: String) {
        self.selected = selected.map(|name| ServiceKey::from(name.as_str()));
        self.search = search;
    }
}

impl CorePage for ServicesPage {
    fn refresh(&mut self, ctx: &PageCtx) {
        self.reload(ctx.system, ctx.availability);
    }

    fn draw(&mut self, ui: &mut Ui, ctx: &PageCtx, actions: &mut Vec<Action>) {
        if self.list.is_none() {
            self.reload(ctx.system, ctx.availability);
        }
        ui.horizontal(|ui| {
            page_title(ui, Core::Services.id(), tr("services.title"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if refresh_button(ui).clicked() {
                    self.reload(ctx.system, ctx.availability);
                }
                // The chosen row's own key, so a system and a user service of
                // one name are told apart.
                let sel = self.selected.as_ref().map(|k| match self.list.as_ref() {
                    Some(Ok(list)) => list.iter().find(|s| names(k, s)).map(ServiceRow::key).unwrap_or_else(|| k.clone()),
                    _ => k.clone(),
                });
                // Control is hidden, not disabled, where the system has none.
                if ctx.availability.is_available(SystemFacility::ServiceControl) {
                    let chosen = match (&sel, self.list.as_ref()) {
                        (Some(k), Some(Ok(list))) => list.iter().find(|s| names(k, s)),
                        _ => None,
                    };
                    let shown: Vec<_> = offered_actions(chosen).collect();
                    for (label, what) in shown.into_iter().rev() {
                        if parts::header_button(ui, tr(label), sel.is_some()).clicked() {
                            if let Some(n) = &sel {
                                actions.push(Action::Service(n.clone(), what));
                            }
                        }
                    }
                }
                crate::widgets::search_field(ui, &mut self.search, tr("services.filter"), 260.0);
            });
        });
        ui.add_space(GAP);
        let list = match self.list.as_ref() {
            Some(Ok(l)) => l.clone(),
            Some(Err(e)) => {
                let t = theme::of_ui(ui);
                summary_band(ui, Mark::Dot(t.red), tr("services.readFailed"), e);
                return;
            }
            None => Vec::new(),
        };
        let scoped = list.iter().any(|s| !s.scope.is_empty());
        summary_band(ui, Mark::None, &services_headline(&list), tr(crate::services::SOURCE_NOTE));
        for notice in &self.notices {
            let t = theme::of_ui(ui);
            ui.label(egui::RichText::new(tf("services.couldNotRead", &[("notice", notice)])).color(t.red).font(t.fonts.label.clone()));
        }
        let q = self.search.trim().to_lowercase();
        // By name or display name, or by the PID of the host (Go to
        // service(s) from Processes filters by it).
        let mut rows: Vec<&ServiceRow> = list
            .iter()
            .filter(|s| q.is_empty() || s.name.to_lowercase().contains(&q) || s.display.to_lowercase().contains(&q) || (s.pid > 0 && s.pid.to_string() == q))
            .collect();
        // By the column last clicked.
        let sort = &ctx.settings.services_sort;
        rows.sort_by(|a, b| sort.directed(service_order(a, b, &sort.column)));
        let mut new_sort = None;
        let selected = self.selected.clone();
        let mut panel_action = None;
        let new_sel = list_with_panel(
            ui,
            |ui, _| {
                let mut new_sel = None;
                design_table(ui, |ui| {
                    let mut table = TableBuilder::new(ui)
                        .resizable(true)
                        .sense(Sense::click())
                        .cell_layout(Layout::left_to_right(Align::Center))
                        .column(Column::initial(160.0).clip(true))
                        .column(Column::initial(60.0))
                        .column(Column::remainder().at_least(100.0).clip(true))
                        .column(Column::initial(90.0))
                        .column(Column::initial(90.0).clip(true));
                    // The column (the name the saved sort keeps) and its words.
                    let mut headings = vec![
                        ("Name", tr("services.columns.name")),
                        ("PID", tr("services.columns.pid")),
                        ("Description", tr("services.columns.description")),
                        ("Status", tr("services.columns.status")),
                        ("Start type", tr("services.columns.startType")),
                    ];
                    if scoped {
                        table = table.column(Column::initial(70.0)).column(Column::initial(70.0));
                        headings.push(("Scope", tr("services.columns.scope")));
                        headings.push(("Source", tr("services.columns.source")));
                    }
                    table
                        .header(TABLE_HEADER_HEIGHT, |mut h| {
                            for (column, label) in headings {
                                h.col(|ui| {
                                    if parts::sortable_heading_of(ui, column, label, sort) {
                                        new_sort = Some(sort.clicked(column));
                                    }
                                });
                            }
                        })
                        .body(|body| {
                            body.rows(TABLE_ROW_HEIGHT, rows.len(), |mut row| {
                                let s = rows[row.index()];
                                let on = selected.as_ref().is_some_and(|k| names(k, s));
                                row.set_selected(on);
                                row.col(|ui| {
                                    cell_text(ui, &s.name, CellInk::Main, on);
                                });
                                row.col(|ui| {
                                    cell_text(ui, &if s.pid > 0 { s.pid.to_string() } else { String::new() }, CellInk::Main, on);
                                });
                                row.col(|ui| {
                                    cell_text(ui, &s.display, CellInk::Soft, on);
                                });
                                row.col(|ui| {
                                    cell_text(ui, shown_value(&s.status), status_ink(&s.status), on);
                                });
                                row.col(|ui| {
                                    cell_text(ui, shown_value(&s.start_type), CellInk::Soft, on);
                                });
                                if scoped {
                                    row.col(|ui| {
                                        cell_text(ui, shown_value(&s.scope), CellInk::Soft, on);
                                    });
                                    row.col(|ui| {
                                        cell_text(ui, &s.source, CellInk::Soft, on);
                                    });
                                }
                                let r = row.response();
                                if r.clicked() || r.secondary_clicked() {
                                    new_sel = Some(s.key());
                                }
                                r.context_menu(|ui| {
                                    if ctx.availability.is_available(SystemFacility::ServiceControl) {
                                        let mut any = false;
                                        for (label, what) in offered_actions(Some(s)).chain(boot_action(s)) {
                                            any = true;
                                            if ui.button(tr(label)).clicked() {
                                                actions.push(Action::Service(s.key(), what));
                                                ui.close();
                                            }
                                        }
                                        if any {
                                            ui.separator();
                                        }
                                    }
                                    if has_process_jump(s) && ui.button(tr(GO_TO_PROCESS)).clicked() {
                                        actions.push(Action::GoToProcess(s.pid));
                                        ui.close();
                                    }
                                    if ui.button(tr("services.actions.copyName")).clicked() {
                                        actions.push(Action::Copy(s.name.clone()));
                                        ui.close();
                                    }
                                    if ui.button(tr("services.actions.searchOnline")).clicked() {
                                        actions.push(Action::SearchOnline(s.name.clone()));
                                        ui.close();
                                    }
                                });
                            });
                        });
                });
                new_sel
            },
            |ui, new_sel| {
                let key = new_sel.as_ref().or(selected.as_ref());
                let chosen = key.and_then(|k| list.iter().find(|s| names(k, s)));
                SidePanel::new("svc-detail").show(ui, chosen, |ui, s| {
                    panel_action = service_detail(ui, s, ctx.availability).map(|what| if what == GO_TO_PROCESS_ACTION { Action::GoToProcess(s.pid) } else { Action::Service(s.key(), what) });
                });
            },
        );
        actions.extend(panel_action);
        if let Some(sort) = new_sort {
            let mut after = ctx.settings.clone();
            after.services_sort = sort;
            actions.push(Action::ChangeSettings(SettingsChange::new(ctx.settings, after)));
        }
        if new_sel.is_some() {
            self.selected = new_sel;
        }
    }
}

/// Two services in the order of the column headed `column`, A to Z and
/// PIDs smallest first; equal for a column the list is not sorted by.
fn service_order(a: &ServiceRow, b: &ServiceRow, column: &str) -> std::cmp::Ordering {
    match column {
        "Name" => by_words(&a.name, &b.name),
        "PID" => a.pid.cmp(&b.pid),
        "Description" => by_words(&a.display, &b.display),
        "Status" => by_words(shown_value(&a.status), shown_value(&b.status)),
        "Start type" => by_words(shown_value(&a.start_type), shown_value(&b.start_type)),
        "Scope" => by_words(shown_value(&a.scope), shown_value(&b.scope)),
        "Source" => by_words(&a.source, &b.source),
        _ => std::cmp::Ordering::Equal,
    }
}

/// Services' side panel: the chosen service's fields (as the list shows
/// them) and Start / Stop / Restart. The action clicked.
fn service_detail(ui: &mut Ui, s: &ServiceRow, availability: Availability) -> Option<&'static str> {
    panel_title(ui, &s.name);
    let pid = if s.pid > 0 { s.pid.to_string() } else { String::new() };
    // A field the service has not is left out, not shown empty.
    let (labels, values): (Vec<&str>, Vec<&str>) = [
        ("services.columns.description", s.display.as_str()),
        ("services.columns.pid", pid.as_str()),
        ("services.columns.status", s.status.as_str()),
        ("services.columns.startType", s.start_type.as_str()),
        ("services.columns.scope", s.scope.as_str()),
        ("services.columns.source", s.source.as_str()),
    ]
    .into_iter()
    .filter(|(_, v)| !v.is_empty())
    .unzip();
    let names: Vec<&str> = labels.iter().map(|key| tr(key)).collect();
    let shown: Vec<&str> = values.iter().map(|v| shown_value(v)).collect();
    facts(ui, &names, |ui, i| {
        if labels[i] == "services.columns.status" {
            cell_text(ui, shown[i], status_ink(values[i]), false);
        } else {
            fact_values(ui, &shown, i);
        }
    });
    if !s.read_only.is_empty() {
        ui.add_space(4.0);
        ui.label(egui::RichText::new(tr(s.read_only)).color(theme::of_ui(ui).soft));
    }
    ui.add_space(8.0);
    let mut clicked = None;
    let control = availability.is_available(SystemFacility::ServiceControl);
    // Two lines: five buttons (and their longer words in another language)
    // do not fit on one line of the panel. Start, Stop and Restart first,
    // then the change at boot and the jump to the process.
    let first: Vec<_> = if control { offered_actions(Some(s)).collect() } else { Vec::new() };
    let mut second: Vec<_> = if control { boot_action(s).into_iter().collect() } else { Vec::new() };
    if has_process_jump(s) {
        second.push((GO_TO_PROCESS, GO_TO_PROCESS_ACTION));
    }
    for line in [first, second].into_iter().filter(|line| !line.is_empty()) {
        ui.horizontal(|ui| {
            for (label, what) in line {
                if parts::outline_button(ui, tr(label), true).clicked() {
                    clicked = Some(what);
                }
            }
        });
    }
    clicked
}

/// The jump to Processes: its words (a catalog key) and the panel's answer
/// for it.
const GO_TO_PROCESS: &str = "services.actions.goToProcess";
const GO_TO_PROCESS_ACTION: &str = "go-to-process";

/// A service that runs shows the jump to its process when its manager says
/// which one (rows with a source; the Windows list keeps its look).
fn has_process_jump(s: &ServiceRow) -> bool {
    s.pid > 0 && !s.source.is_empty()
}

/// The colour a service's status is read in: running is fine, failed is
/// a problem, a state on its way (starting, stopping, paused) waits.
fn status_ink(status: &str) -> CellInk {
    match status {
        "Running" => CellInk::Good,
        "Failed" => CellInk::Bad,
        "Starting" | "Stopping" | "Pausing" | "Paused" => CellInk::Warn,
        _ => CellInk::Soft,
    }
}

/// "339 services (152 running, 187 stopped, 2 failed)"; a part with
/// nothing in it is left out.
fn services_headline(rows: &[ServiceRow]) -> String {
    let services = tn("services.headline.count", rows.len() as u64, &[]);
    let count = |status: &str| rows.iter().filter(|s| s.status == status).count() as u64;
    let (running, stopped, failed) = (count("Running"), count("Stopped"), count("Failed"));
    let parts: Vec<String> = [
        (running, tn("services.headline.running", running, &[])),
        (stopped, tn("services.headline.stopped", stopped, &[])),
        (failed, tn("services.headline.failed", failed, &[])),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(_, text)| text)
    .collect();
    if parts.is_empty() {
        services
    } else {
        tf("services.headline.withParts", &[("services", &services), ("parts", &parts.join(", "))])
    }
}

#[cfg(test)]
mod tests;
