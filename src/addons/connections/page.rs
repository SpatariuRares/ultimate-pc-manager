//! The Connections page: the inventory line and the flat table
//! (Application, Protocol, State, Local endpoint, Remote, Exposure).

use std::collections::{HashMap, HashSet};

use egui::{Align, Color32, Layout, RichText, Sense, Ui, WidgetInfo, WidgetType};
use egui_extras::{Column, TableBuilder};

use super::groups::{self, Item, Key};
use super::a11y;
use super::actions;
use super::inventory::{self, Exposure, Inventory, IpcSocket, Row, SYSTEM_IDLE_PID, SYSTEM_PID};
use super::scope::{self, LOCAL_IPC, NO_MATCH};
use super::{Prefs, Scope, SortColumn};
use crate::i18n::t as tr;
use crate::platform::PageContext;
use crate::sampler::ProcRow;
use crate::theme::{self, Theme};
use crate::widgets::parts::{self, cell_text, design_table, sort_heading, CellInk, ScopeGroup, TABLE_HEADER_HEIGHT};
use crate::widgets::search_field;

/// The line under the page title "Connections" (a catalog key).
pub const SUBTITLE: &str = "connections.page.subtitle";

/// Shown where Windows does not tell a process's name or user (a catalog
/// key).
pub const UNKNOWN: &str = "connections.page.unknown";

/// The faint word beside what this page adds to the design (a catalog key).
pub const ADDITION: &str = "connections.page.addition";

/// The process that owns a row, from the sampler's samples.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Owner {
    /// Process name ("unknown" when Windows does not tell it).
    pub name: String,
    /// Full path of the executable ("" when not known).
    pub exe: String,
    /// Account running it ("unknown" when Windows does not tell it).
    pub user: String,
}

/// The owner of `pid`: PID 0 and 4 are Windows itself.
pub fn owner(pid: u32, procs: &HashMap<u32, &ProcRow>) -> Owner {
    let known = |s: &str| if s.is_empty() { tr(UNKNOWN).to_string() } else { s.to_string() };
    match procs.get(&pid) {
        Some(p) => Owner { name: known(&p.name), exe: p.exe.clone(), user: known(&p.user) },
        None => {
            let name = match pid {
                SYSTEM_IDLE_PID => "System Idle Process",
                SYSTEM_PID => "System",
                _ => tr(UNKNOWN),
            };
            Owner { name: name.into(), exe: String::new(), user: tr(UNKNOWN).into() }
        }
    }
}

/// Reads an executable's FileDescription ("Microsoft Edge"), if any.
type Describe = Box<dyn Fn(&str) -> Option<String>>;

/// Friendly application names, read once per executable path.
pub struct AppNames {
    describe: Describe,
    /// The description of each path read so far (None: it has none).
    cache: HashMap<String, Option<String>>,
}

impl Default for AppNames {
    /// Names from the files' version resources.
    fn default() -> Self {
        Self::new(crate::file_description::file_description)
    }
}

impl AppNames {
    /// Names read by `describe` (the system's, or a test's).
    pub fn new(describe: impl Fn(&str) -> Option<String> + 'static) -> Self {
        Self { describe: Box::new(describe), cache: HashMap::new() }
    }

    /// The friendly name of `owner`: its executable's description, else
    /// the executable's name.
    pub fn name(&mut self, owner: &Owner) -> String {
        if owner.exe.is_empty() {
            return owner.name.clone();
        }
        let describe = &self.describe;
        let description = self
            .cache
            .entry(owner.exe.clone())
            .or_insert_with(|| describe(&owner.exe).map(|d| d.trim().to_string()).filter(|d| !d.is_empty()));
        description.clone().unwrap_or_else(|| owner.name.clone())
    }
}

/// The Application column: the friendly name, followed by the services the
/// process runs: on Windows for a Service Host (svchost.exe) only, on Linux
/// for every process in a systemd service unit.
pub fn application(friendly: &str, owner: &Owner, services: Option<&Vec<String>>) -> String {
    application_text(friendly, owner, services, inventory::SERVICES_OF_HOSTS_ONLY)
}

/// [`application`] with the system's rule: `hosts_only` names the services
/// of a Service Host alone, otherwise of any process that runs one.
fn application_text(friendly: &str, owner: &Owner, services: Option<&Vec<String>>, hosts_only: bool) -> String {
    match services {
        Some(list) if !list.is_empty() && (!hosts_only || owner.name.eq_ignore_ascii_case("svchost.exe")) => {
            format!("{friendly} ({})", list.join(", "))
        }
        _ => friendly.to_string(),
    }
}

/// The texts of one table row.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Cells {
    pub application: String,
    /// The line under the application: executable and "PID n".
    pub detail: String,
    pub protocol: &'static str,
    pub state: &'static str,
    pub local: String,
    pub remote: String,
    pub exposure: &'static str,
}

/// The cells of `row`, owned by `owner` and shown as `application`.
pub fn cells(row: &Row, owner: &Owner, application: &str) -> Cells {
    let pid = format!("PID {}", row.pid);
    let detail = match (owner.exe.is_empty(), row.pid == inventory::UNKNOWN_PID) {
        (true, true) => String::new(),
        (false, true) => owner.exe.clone(),
        (true, false) => pid,
        (false, false) => format!("{} \u{b7} {pid}", owner.exe),
    };
    Cells {
        application: application.to_string(),
        detail,
        protocol: inventory::protocol_text(row),
        state: inventory::state_text(row),
        local: inventory::endpoint_text(&row.local),
        remote: inventory::remote_service_text(row),
        exposure: inventory::exposure(row).label(),
    }
}

/// The table's headers, in order (catalog keys).
pub const COLUMNS: [&str; 6] = [
    "connections.columns.application",
    "connections.columns.protocol",
    "connections.columns.state",
    "connections.columns.local",
    "connections.columns.remote",
    "connections.columns.exposure",
];

/// The room kept for the last column, Exposure ("All interfaces").
const EXPOSURE_WIDTH: f32 = 110.0;

/// The starting widths of the first five columns for a table `width` wide,
/// leaving `EXPOSURE_WIDTH` and the spacing for Exposure: Protocol and
/// State fixed, the rest shared out, Application the widest.
fn column_widths(width: f32) -> [f32; 5] {
    // Protocol leaves room for its header in longer languages ("Protocollo").
    let (proto, state, spacing) = (72.0, 95.0, 6.0 * 8.0);
    let shared = (width - EXPOSURE_WIDTH - proto - state - spacing).max(330.0);
    [shared * 0.36, proto, state, shared * 0.30, shared * 0.34]
}

/// The cells of the local socket `socket`, owned by `owner` and shown as
/// `application`: its type (Protocol), state, and name (Local endpoint);
/// no remote end; the exposure is Local IPC.
pub fn ipc_cells(socket: &IpcSocket, owner: &Owner, application: &str) -> Cells {
    let pid = format!("PID {}", socket.pid);
    let detail = match (owner.exe.is_empty(), socket.pid == inventory::UNKNOWN_PID) {
        (true, true) => String::new(),
        (false, true) => owner.exe.clone(),
        (true, false) => pid,
        (false, false) => format!("{} \u{b7} {pid}", owner.exe),
    };
    Cells {
        application: application.to_string(),
        detail,
        protocol: socket.kind.label(),
        state: socket.state.label(),
        local: inventory::ipc_name_text(&socket.name),
        remote: "\u{2014}".into(),
        exposure: tr(LOCAL_IPC),
    }
}

/// The Local IPC table's headers, in order (catalog keys).
pub const IPC_COLUMNS: [&str; 4] =
    ["connections.columns.application", "connections.columns.type", "connections.columns.state", "connections.columns.pathOrName"];

/// Draws the scopes with their counts (Local IPC disabled with its note
/// where the system cannot fill it), and on the right Find (an addition).
pub fn draw_scopes(ui: &mut Ui, inv: &Inventory, chosen: &mut Scope, find: &mut String) {
    let t = theme::of_ui(ui);
    ui.horizontal_wrapped(|ui| {
        let count = |s: Scope| if s == Scope::LocalIpc { inv.ipc.len() } else { scope::count(s, &inv.rows) };
        let items: Vec<(Scope, &str, usize)> = Scope::offered().into_iter().map(|s| (s, s.label(), count(s))).collect();
        let mut group = ScopeGroup::new(*chosen, &items).alert(Scope::Public);
        if let Some(gap) = inventory::LOCAL_IPC_GAP {
            group = group.unavailable(tr(LOCAL_IPC), tr(gap.note), tr(gap.note));
        }
        let scopes = group.show(ui);
        if let Some(s) = scopes.clicked {
            *chosen = s;
        }
        let spoken = a11y::scope_text(*chosen);
        scopes.group.widget_info(|| WidgetInfo::labeled(WidgetType::RadioGroup, true, &spoken));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(tr(ADDITION)).small().color(t.faint));
            let field = search_field(ui, find, tr("connections.page.findHint"), 300.0);
            ui.label(RichText::new(tr("connections.page.find")).font(t.fonts.label.clone()).color(t.label)).labelled_by(field.id);
        });
    });
}

/// The colour of `exposure` in the table and the panel: amber for all
/// interfaces, red for the Internet, blue for the local network, green for
/// loopback, grey when unknown.
pub fn exposure_color(exposure: Exposure, t: &Theme) -> Color32 {
    match exposure {
        Exposure::AllInterfaces => t.amber,
        Exposure::Internet => t.red,
        Exposure::LocalNetwork => t.link,
        Exposure::Loopback => t.green,
        _ => t.label,
    }
}

/// The ink of a row's state: green while established, the text colour
/// while listening, faint otherwise.
fn state_ink(state: &str) -> CellInk {
    if state == tr("connections.states.established") {
        CellInk::Good
    } else if state == tr("connections.states.listening") {
        CellInk::Main
    } else {
        CellInk::Faint
    }
}

/// The table's own state: the selected connection (kept across readings
/// while it exists), the groups expanded past their first rows and the
/// friendly application names read so far.
#[derive(Default)]
pub struct TableState {
    pub selected: Option<Key>,
    pub expanded: HashSet<Exposure>,
    pub names: AppNames,
    /// The process End process… asked to end, until the user confirms.
    pub ending: Option<actions::Ending>,
}

/// Draws the rows in the chosen scope (`prefs.scope`) that match Find
/// (the scopes and Find are drawn above, by [`draw_scopes`]), grouped and
/// sorted as `prefs` say; a header click sorts by that column (saved in
/// `prefs`).
pub fn draw(
    ui: &mut Ui,
    page: &mut PageContext,
    inventory: Option<&Inventory>,
    state: &mut TableState,
    prefs: &mut Prefs,
    find: &mut String,
) {
    let t = theme::of_ui(ui);
    let Some(inv) = inventory else {
        // Until the first reading, the area says what the header says.
        ui.label(RichText::new(inventory::status_line(inventory)).color(t.label));
        return;
    };
    let procs: HashMap<u32, &ProcRow> = page.sample.procs.iter().map(|p| (p.pid, p)).collect();
    if prefs.scope == Scope::LocalIpc {
        draw_ipc(ui, &inv.ipc, &inv.services, &procs, &mut state.names, find);
        return;
    }
    // The selection follows its connection; it ends when the connection does.
    let current = state.selected.as_ref().and_then(|k| groups::find(&inv.rows, k));
    if current.is_none() {
        state.selected = None;
    }
    // The Application text of each process, for the cells, Find and the sort.
    let mut apps: HashMap<u32, String> = HashMap::new();
    for r in &inv.rows {
        apps.entry(r.pid).or_insert_with(|| {
            let own = owner(r.pid, &procs);
            application(&state.names.name(&own), &own, inv.services.get(&r.pid))
        });
    }
    let shown = scope::shown(&inv.rows, prefs.scope, find, |r| cells(r, &owner(r.pid, &procs), &apps[&r.pid]));
    if shown.is_empty() {
        ui.label(RichText::new(tr(NO_MATCH)).color(t.label));
        return;
    }
    let sub = t.faint;
    if prefs.group_by_exposure {
        // The note sits under the table.
        egui::TopBottomPanel::bottom("connections-grouping-note").frame(egui::Frame::NONE).show_separator_line(false).show_inside(ui, |ui| {
            ui.add_space(6.0);
            ui.label(RichText::new(tr("connections.page.groupingNote")).small().color(sub));
        });
    }
    let arranged = groups::arrange(&inv.rows, shown, prefs.sort_by, prefs.sort_descending, prefs.group_by_exposure, |r| {
        apps[&r.pid].clone()
    });
    let items = groups::lines(&arranged, &state.expanded);
    let heights = items.iter().map(|i| match i {
        Item::Title(_) => 30.0,
        Item::Row(_) => 36.0,
        Item::More(..) => 22.0,
    });
    let table_clip = ui.clip_rect();
    let mut clicked = None;
    let mut sort_on = None;
    let mut expand = None;
    let (sort_by, descending) = (prefs.sort_by, prefs.sort_descending);
    let page_actions = &mut page.actions;
    let ending = &mut state.ending;
    // The widths fit the space left by the side panel, so that all six
    // columns, Exposure last, are visible without scrolling sideways.
    let [app_w, proto_w, state_w, local_w, remote_w] = column_widths(ui.available_width());
    design_table(ui, |ui| TableBuilder::new(ui)
        .id_salt("connections-table")
        .resizable(true)
        .sense(Sense::click())
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::initial(app_w).at_least(120.0).clip(true))
        .column(Column::initial(proto_w).at_least(50.0))
        .column(Column::initial(state_w).at_least(70.0).clip(true))
        .column(Column::initial(local_w).at_least(100.0).clip(true))
        .column(Column::initial(remote_w).at_least(100.0).clip(true))
        .column(Column::remainder().at_least(EXPOSURE_WIDTH).clip(true))
        .header(TABLE_HEADER_HEIGHT, |mut h| {
            for (column, name) in SortColumn::ALL.into_iter().zip(COLUMNS) {
                h.col(|ui| {
                    let sort = (sort_by == column).then_some(descending);
                    if sort_heading(ui, tr(name), sort).on_hover_text(tr("connections.page.sortHint")).clicked() {
                        sort_on = Some(column);
                    }
                });
            }
        })
        .body(|body| {
            body.heterogeneous_rows(heights, |mut table_row| match items[table_row.index()] {
                Item::Title(g) => {
                    let group = &arranged[g];
                    let Some(exp) = group.exposure else { return };
                    table_row.col(|ui| {
                        // The title line runs across the row's cells.
                        let cell = ui.max_rect();
                        let mut painter = ui.painter().clone();
                        painter.set_clip_rect(egui::Rect::from_x_y_ranges(table_clip.x_range(), ui.clip_rect().y_range()));
                        let font = |s: egui::TextStyle| s.resolve(ui.style());
                        let fmt = |font_id, color| egui::TextFormat { font_id, color, ..Default::default() };
                        let mut job = egui::text::LayoutJob::default();
                        job.append(exp.label(), 0.0, fmt(egui::FontId::new(13.0, theme::semibold()), t.text));
                        job.append(&crate::locale_format::Format::active().number(group.rows.len() as f64, 0), 8.0, fmt(font(egui::TextStyle::Body), sub));
                        job.append(&groups::hint(exp, &inv.rows, &group.rows), 8.0, fmt(font(egui::TextStyle::Small), sub));
                        let galley = ui.fonts_mut(|f| f.layout_job(job));
                        let pos = egui::pos2(cell.left(), cell.center().y - galley.size().y / 2.0);
                        painter.galley(pos, galley, sub);
                    });
                }
                Item::More(g, hidden) => {
                    let group = &arranged[g];
                    table_row.col(|ui| {
                        if parts::link_button(ui, &groups::more_text(hidden, group.rows.len())).clicked() {
                            expand = group.exposure;
                        }
                    });
                }
                Item::Row(i) => {
                    let row = &inv.rows[i];
                    let own = &owner(row.pid, &procs);
                    let c = cells(row, own, &apps[&row.pid]);
                    let on = current == Some(i);
                    table_row.set_selected(on);
                    table_row.col(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            cell_text(ui, &c.application, CellInk::Main, on);
                            ui.add(egui::Label::new(RichText::new(&c.detail).size(11.5).color(parts::sub_colour(&t, on))).truncate());
                        });
                    });
                    table_row.col(|ui| {
                        cell_text(ui, c.protocol, CellInk::Soft, on);
                    });
                    table_row.col(|ui| {
                        cell_text(ui, c.state, state_ink(c.state), on);
                    });
                    for text in [&c.local, &c.remote] {
                        table_row.col(|ui| {
                            cell_text(ui, text, CellInk::Main, on);
                        });
                    }
                    table_row.col(|ui| {
                        // The exposure keeps its colour on the selection too.
                        let ink = exposure_color(inventory::exposure(row), &t);
                        ui.add(egui::Label::new(RichText::new(c.exposure).font(t.fonts.row.clone()).color(ink)).truncate());
                    });
                    let r = table_row.response();
                    let spoken = a11y::row_text(row, &c, own);
                    r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, current == Some(i), &spoken));
                    if r.clicked() || r.secondary_clicked() {
                        clicked = Some(groups::key(row));
                    }
                    r.context_menu(|ui| {
                        ui.label(RichText::new(tr(ADDITION)).small().color(sub));
                        actions::draw(ui, &actions::target(row, &c, own), true, page_actions, ending);
                    });
                }
            });
        }));
    if clicked.is_some() {
        state.selected = clicked;
    }
    if let Some(column) = sort_on {
        prefs.sort_on(column);
    }
    if let Some(e) = expand {
        state.expanded.insert(e);
    }
}

/// Draws the local sockets in `ipc` that match Find, by application then
/// name: Application, Type, State, Path or name. Their names are the
/// kernel's, untrusted: shown escaped and cut ([`inventory::ipc_name_text`]).
fn draw_ipc(
    ui: &mut Ui,
    ipc: &[IpcSocket],
    services: &HashMap<u32, Vec<String>>,
    procs: &HashMap<u32, &ProcRow>,
    names: &mut AppNames,
    find: &str,
) {
    let t = theme::of_ui(ui);
    let mut apps: HashMap<u32, (Owner, String)> = HashMap::new();
    for s in ipc {
        apps.entry(s.pid).or_insert_with(|| {
            let own = owner(s.pid, procs);
            let app = application(&names.name(&own), &own, services.get(&s.pid));
            (own, app)
        });
    }
    let all: Vec<Cells> = ipc.iter().map(|s| ipc_cells(s, &apps[&s.pid].0, &apps[&s.pid].1)).collect();
    let shown = scope::shown_ipc(&all, find);
    if shown.is_empty() {
        ui.label(RichText::new(tr(NO_MATCH)).color(t.label));
        return;
    }
    let [app_w, kind_w, state_w, ..] = column_widths(ui.available_width());
    design_table(ui, |ui| TableBuilder::new(ui)
        .id_salt("connections-ipc-table")
        .resizable(true)
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::initial(app_w).at_least(120.0).clip(true))
        .column(Column::initial(kind_w + 20.0).at_least(60.0))
        .column(Column::initial(state_w).at_least(70.0).clip(true))
        .column(Column::remainder().at_least(160.0).clip(true))
        .header(TABLE_HEADER_HEIGHT, |mut h| {
            for name in IPC_COLUMNS {
                h.col(|ui| {
                    ui.label(RichText::new(tr(name)).font(t.fonts.label.clone()).color(t.label));
                });
            }
        })
        .body(|body| {
            body.rows(36.0, shown.len(), |mut table_row| {
                let i = shown[table_row.index()];
                let (c, own) = (&all[i], &apps[&ipc[i].pid].0);
                table_row.col(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        cell_text(ui, &c.application, CellInk::Main, false);
                        ui.add(egui::Label::new(RichText::new(&c.detail).size(11.5).color(parts::sub_colour(&t, false))).truncate());
                    });
                });
                table_row.col(|ui| {
                    cell_text(ui, c.protocol, CellInk::Soft, false);
                });
                table_row.col(|ui| {
                    cell_text(ui, c.state, state_ink(c.state), false);
                });
                table_row.col(|ui| {
                    cell_text(ui, &c.local, CellInk::Main, false);
                });
                let spoken = a11y::ipc_row_text(ipc[i].pid, c, own);
                table_row.response().widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &spoken));
            });
        }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::connections::inventory::{Proto, TcpState};

    #[test]
    fn the_page_subtitle_is_connection_management() {
        assert_eq!(tr(SUBTITLE), "Connection Management");
    }

    fn procs() -> Vec<ProcRow> {
        vec![
            ProcRow { pid: 1868, name: "svchost.exe".into(), exe: r"C:\Windows\System32\svchost.exe".into(), user: "NETWORK SERVICE".into(), ..Default::default() },
            ProcRow { pid: 777, name: "locked.exe".into(), ..Default::default() },
        ]
    }

    fn by_pid(p: &[ProcRow]) -> HashMap<u32, &ProcRow> {
        p.iter().map(|r| (r.pid, r)).collect()
    }

    #[test]
    fn the_owner_comes_from_the_samples_and_unknown_fills_the_gaps() {
        let p = procs();
        let m = by_pid(&p);
        assert_eq!(
            owner(1868, &m),
            Owner { name: "svchost.exe".into(), exe: r"C:\Windows\System32\svchost.exe".into(), user: "NETWORK SERVICE".into() }
        );
        assert_eq!(owner(777, &m), Owner { name: "locked.exe".into(), exe: String::new(), user: tr(UNKNOWN).into() });
        assert_eq!(owner(4242, &m), Owner { name: tr(UNKNOWN).into(), exe: String::new(), user: tr(UNKNOWN).into() });
        assert_eq!(owner(4, &m).name, "System");
        assert_eq!(owner(0, &m).name, "System Idle Process");
    }

    fn local_sockets() -> Vec<IpcSocket> {
        use crate::addons::connections::inventory::{IpcKind, IpcName, IpcState};
        vec![
            IpcSocket { kind: IpcKind::Stream, state: IpcState::Listening, name: IpcName::Path(b"/run/dbus/system_bus_socket".to_vec()), pid: 640 },
            IpcSocket { kind: IpcKind::Datagram, state: IpcState::Unconnected, name: IpcName::Abstract(b"evil\nname\xff".to_vec()), pid: inventory::UNKNOWN_PID },
            IpcSocket { kind: IpcKind::SeqPacket, state: IpcState::Connected, name: IpcName::Unnamed, pid: 1868 },
        ]
    }

    #[test]
    fn a_local_socket_fills_application_type_state_and_its_escaped_name() {
        let p = procs();
        let [dbus, odd, unnamed] = <[IpcSocket; 3]>::try_from(local_sockets()).unwrap();
        let c = ipc_cells(&dbus, &owner(640, &by_pid(&p)), "dbus-daemon (dbus.service)");
        assert_eq!(
            c,
            Cells {
                application: "dbus-daemon (dbus.service)".into(),
                detail: "PID 640".into(),
                protocol: "Stream",
                state: "Listening",
                local: "/run/dbus/system_bus_socket".into(),
                remote: "\u{2014}".into(),
                exposure: "Local IPC",
            }
        );
        let c = ipc_cells(&odd, &owner(odd.pid, &by_pid(&p)), tr(UNKNOWN));
        assert_eq!((c.protocol, c.state, c.local.as_str(), c.detail.as_str()), ("Datagram", "Unconnected", "@evil\\nname\\xff", ""));
        let c = ipc_cells(&unnamed, &owner(1868, &by_pid(&p)), "Service Host");
        assert_eq!((c.protocol, c.state, c.local.as_str()), ("Seq packet", "Connected", "(unnamed)"));
    }

    #[test]
    fn find_looks_through_the_local_sockets_by_application_then_name() {
        let p = procs();
        let all: Vec<Cells> = local_sockets()
            .iter()
            .map(|s| ipc_cells(s, &owner(s.pid, &by_pid(&p)), if s.pid == 640 { "dbus-daemon" } else { "svchost.exe" }))
            .collect();
        assert_eq!(scope::shown_ipc(&all, ""), [0, 2, 1], "dbus-daemon, then svchost.exe by name: (unnamed) before @evil");
        assert_eq!(scope::shown_ipc(&all, "system_bus"), [0]);
        assert_eq!(scope::shown_ipc(&all, "pid 1868"), [2]);
        assert!(scope::shown_ipc(&all, "nothing").is_empty());
    }

    #[test]
    fn the_local_ipc_scope_draws_the_local_sockets_not_the_connections() {
        let conn = Row { proto: Proto::Tcp, local: "0.0.0.0:22".parse().unwrap(), remote: None, state: Some(TcpState::Listening), pid: 700 };
        let mut inv = inventory::assemble([Ok(vec![conn.clone()]), Ok(vec![]), Ok(vec![]), Ok(vec![])]);
        inv.ipc = local_sockets();
        let (settings, sample) = (crate::settings::Settings::default(), crate::sampler::Snapshot::default());
        let mut prefs = Prefs { scope: Scope::LocalIpc, ..Prefs::default() };
        let mut state = TableState { selected: Some(groups::key(&conn)), ..Default::default() };
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        for find in ["", "dbus", "no such socket"] {
            let mut find = find.to_string();
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    draw_scopes(ui, &inv, &mut prefs.scope, &mut find);
                    draw(ui, &mut PageContext::new(&settings, &sample), Some(&inv), &mut state, &mut prefs, &mut find)
                });
            });
        }
        assert_eq!(prefs.scope, Scope::LocalIpc);
    }

    /// Draws the page once over `rows`.
    fn draw_over(rows: Vec<Row>, state: &mut TableState) {
        let inv = inventory::assemble([Ok(rows), Ok(vec![]), Ok(vec![]), Ok(vec![])]);
        let (settings, sample) = (crate::settings::Settings::default(), crate::sampler::Snapshot::default());
        let (mut prefs, mut find) = (Prefs::default(), String::new());
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                draw(ui, &mut PageContext::new(&settings, &sample), Some(&inv), state, &mut prefs, &mut find)
            });
        });
    }

    #[test]
    fn the_selected_connection_stays_selected_while_it_exists() {
        let conn = Row {
            proto: Proto::Tcp,
            local: "192.168.1.5:50000".parse().unwrap(),
            remote: Some("160.79.104.10:443".parse().unwrap()),
            state: Some(TcpState::Established),
            pid: 20,
        };
        let other = Row { proto: Proto::Udp, local: "0.0.0.0:5353".parse().unwrap(), remote: None, state: None, pid: 4 };
        let mut state = TableState { selected: Some(groups::key(&conn)), ..Default::default() };
        // A new reading: another row first, the connection now closing.
        draw_over(vec![other.clone(), Row { state: Some(TcpState::CloseWait), ..conn.clone() }], &mut state);
        assert_eq!(state.selected, Some(groups::key(&conn)));
        // The connection is gone.
        draw_over(vec![other], &mut state);
        assert_eq!(state.selected, None);
    }

    /// Names read from a fixed set of descriptions, counting the reads.
    fn names_from(descriptions: &[(&'static str, &'static str)]) -> (AppNames, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = reads.clone();
        let table: HashMap<&str, &str> = descriptions.iter().copied().collect();
        let names = AppNames::new(move |exe| {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            table.get(exe).map(|d| d.to_string())
        });
        (names, reads)
    }

    #[test]
    fn the_application_is_the_file_description_read_once_per_path() {
        let (mut names, reads) = names_from(&[(r"C:\Windows\System32\svchost.exe", "Host Process for Windows Services")]);
        let p = procs();
        let svchost = owner(1868, &by_pid(&p));
        assert_eq!(names.name(&svchost), "Host Process for Windows Services");
        assert_eq!(names.name(&svchost), "Host Process for Windows Services");
        assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn the_executable_name_stands_in_for_a_missing_description() {
        let (mut names, reads) = names_from(&[(r"C:\Tools\blank.exe", "  ")]);
        let blank = Owner { name: "blank.exe".into(), exe: r"C:\Tools\blank.exe".into(), user: tr(UNKNOWN).into() };
        let pathless = Owner { name: "locked.exe".into(), exe: String::new(), user: tr(UNKNOWN).into() };
        assert_eq!(names.name(&blank), "blank.exe");
        assert_eq!(names.name(&blank), "blank.exe");
        assert_eq!(names.name(&pathless), "locked.exe");
        assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 1, "a path is read once, an empty one never");
    }

    #[test]
    fn a_service_host_names_the_services_it_runs() {
        let svchost = Owner { name: "svchost.exe".into(), exe: r"C:\Windows\System32\svchost.exe".into(), user: tr(UNKNOWN).into() };
        let services = vec!["RpcEptMapper".to_string(), "RpcSs".to_string()];
        assert_eq!(application_text("Service Host", &svchost, Some(&services), true), "Service Host (RpcEptMapper, RpcSs)");
        assert_eq!(application_text("Service Host", &svchost, None, true), "Service Host");
        let vmms = Owner { name: "vmms.exe".into(), exe: r"C:\Windows\System32\vmms.exe".into(), user: tr(UNKNOWN).into() };
        assert_eq!(
            application_text("Virtual Machine Management Service", &vmms, Some(&vec!["vmms".to_string()]), true),
            "Virtual Machine Management Service"
        );
    }

    #[test]
    fn a_process_in_a_systemd_unit_is_named_with_and_grouped_by_its_unit() {
        use super::super::groups::arrange;
        use super::super::inventory::{Proto, Row, TcpState};
        let sshd = Owner { name: "sshd".into(), exe: "/usr/bin/sshd".into(), user: tr(UNKNOWN).into() };
        let unit = vec!["sshd.service".to_string()];
        assert_eq!(application_text("sshd", &sshd, Some(&unit), false), "sshd (sshd.service)");
        assert_eq!(application_text("sshd", &sshd, None, false), "sshd", "outside a unit: the program alone");
        // Rows of the unit's processes sort together under its text; a
        // session process of the same program stands apart.
        let row = |port: u16, pid: u32| Row {
            proto: Proto::Tcp,
            local: format!("0.0.0.0:{port}").parse().unwrap(),
            remote: None,
            state: Some(TcpState::Listening),
            pid,
        };
        let rows = [row(22, 700), row(2222, 5000), row(23, 701)];
        let services: std::collections::HashMap<u32, Vec<String>> = [(700, unit.clone()), (701, unit.clone())].into();
        let groups = arrange(&rows, 0..3, SortColumn::Application, false, false, |r| {
            application_text("sshd", &sshd, services.get(&r.pid), false)
        });
        assert_eq!(groups[0].rows, [1, 0, 2]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_every_process_is_named_with_its_unit() {
        let sshd = Owner { name: "sshd".into(), exe: "/usr/bin/sshd".into(), user: tr(UNKNOWN).into() };
        assert_eq!(application("sshd", &sshd, Some(&vec!["sshd.service".to_string()])), "sshd (sshd.service)");
    }

    #[test]
    fn the_columns_leave_room_for_exposure() {
        for width in [700.0, 760.0, 1200.0] {
            let w = column_widths(width);
            let used: f32 = w.iter().sum::<f32>() + 6.0 * 8.0;
            assert!(used + EXPOSURE_WIDTH <= width + 0.5, "width {width}: {used} used");
        }
    }

    #[test]
    fn a_tcp_row_fills_the_six_columns() {
        let p = procs();
        let row = Row {
            proto: Proto::Tcp,
            local: "[2a02::5]:50123".parse().unwrap(),
            remote: Some("[2a00:1450::200e]:443".parse().unwrap()),
            state: Some(TcpState::Established),
            pid: 1868,
        };
        let c = cells(&row, &owner(1868, &by_pid(&p)), "Service Host (CryptSvc)");
        assert_eq!(
            c,
            Cells {
                application: "Service Host (CryptSvc)".into(),
                detail: "C:\\Windows\\System32\\svchost.exe \u{b7} PID 1868".into(),
                protocol: "TCP6",
                state: "Established",
                local: "[2a02::5]:50123".into(),
                remote: "[2a00:1450::200e]:443 \u{b7} HTTPS".into(),
                exposure: "Internet",
            }
        );
    }

    #[test]
    fn a_listener_row_shows_its_port_and_service() {
        let p = procs();
        let row = Row { proto: Proto::Tcp, local: "[::]:445".parse().unwrap(), remote: None, state: Some(TcpState::Listening), pid: 4 };
        assert_eq!(cells(&row, &owner(4, &by_pid(&p)), "System").remote, "445 \u{b7} SMB");
    }

    #[test]
    fn a_udp_row_is_a_datagram_with_a_dash_for_remote() {
        let p = procs();
        let row = Row { proto: Proto::Udp, local: "0.0.0.0:5353".parse().unwrap(), remote: None, state: None, pid: 4242 };
        let c = cells(&row, &owner(4242, &by_pid(&p)), tr(UNKNOWN));
        assert_eq!((c.protocol, c.state, c.remote.as_str()), ("UDP4", "Datagram", "\u{2014}"));
        assert_eq!((c.application.as_str(), c.detail.as_str()), (tr(UNKNOWN), "PID 4242"));
        assert_eq!(c.exposure, "All interfaces");
    }

    #[test]
    fn a_row_whose_owner_the_system_does_not_tell_shows_unknown_and_no_pid() {
        let row = Row { proto: Proto::Tcp, local: "10.0.0.2:22".parse().unwrap(), remote: None, state: Some(TcpState::Listening), pid: inventory::UNKNOWN_PID };
        let own = owner(row.pid, &HashMap::new());
        let c = cells(&row, &own, &own.name);
        assert_eq!((c.application.as_str(), c.detail.as_str(), own.user.as_str()), (tr(UNKNOWN), "", tr(UNKNOWN)));
    }
}
