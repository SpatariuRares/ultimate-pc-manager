//! The Connections add-on: open network connections (TCP and UDP, IPv4 and
//! IPv6) and the programs that own them. A worker thread reads the tables,
//! at the app's update speed and on Refresh, only while its page is open, its
//! Summary tile is shown or its Processes column is; turning it off stops the worker and drops the
//! inventory, so turning it on again shows a fresh one. Its settings (default scope, grouping by
//! exposure, sort, System traffic, Summary tile) stay saved while it is off.

/// The four connection tables read into an inventory, and the rules over a row.
pub mod inventory;
/// The thread that reads the inventory off the drawing thread.
pub mod worker;
/// The page: the inventory line and the table.
pub mod page;
/// How long each connection has been seen.
pub mod observed;
/// The side panel: the selected row's details and the exposure notes.
pub mod panel;
/// The "Global connections" globe at the top of the side panel.
pub mod globe;
/// The table's rows grouped by exposure and sorted.
pub mod groups;
/// Scope membership and counts, and the Find box.
pub mod scope;
/// The status band: the sentence, its subtitle and the five tiles.
pub mod band;
/// The screen-reader texts of the summary, the scope control and the rows.
pub mod a11y;
/// The actions on a connection, in the panel and the row's menu.
pub mod actions;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use egui::{RichText, Ui};

use crate::addons::{is_default, is_true, read_settings, write_settings, Addon, Consumption, Declared, Asked, Capability, ProcessColumn, ProcessColumnProvider, Requirements};
use crate::platform::{lock_state, Action, AddonContext, PageContext};
use crate::i18n::{t as tr, tf, tn};
use crate::widgets::parts;

use inventory::{GrantedOwners, Inventory, Row, Status};
use worker::{Reader, Worker};

/// The add-on's id, and its page's.
pub const ID: &str = "connections";

/// Which rows the page lists.
#[derive(serde::Deserialize, serde::Serialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Every row.
    #[default]
    All,
    /// TCP connections with a remote end.
    Connected,
    /// TCP sockets listening.
    Listening,
    /// TCP listeners on all interfaces.
    Public,
    /// UDP endpoints.
    Udp,
    /// Local inter-process sockets (Unix-domain), where the system reads
    /// them ([`Scope::offered`]); none of the network rows.
    #[serde(rename = "localIpc")]
    LocalIpc,
}

impl Scope {
    /// Every scope that can be chosen, in the page's order.
    pub const ALL: [Scope; 5] = [Scope::All, Scope::Connected, Scope::Listening, Scope::Public, Scope::Udp];

    /// The scopes this system offers, in the page's order: [`Scope::ALL`],
    /// and Local IPC where the local sockets are read.
    pub fn offered() -> Vec<Scope> {
        let ipc = inventory::LOCAL_IPC_GAP.is_none().then_some(Scope::LocalIpc);
        Scope::ALL.into_iter().chain(ipc).collect()
    }

    /// The shown name.
    pub fn label(self) -> &'static str {
        match self {
            Scope::All => tr("connections.scopes.all"),
            Scope::Connected => tr("connections.scopes.connected"),
            Scope::Listening => tr("connections.scopes.listening"),
            Scope::Public => tr("connections.scopes.public"),
            Scope::Udp => tr("connections.scopes.udp"),
            Scope::LocalIpc => tr(scope::LOCAL_IPC),
        }
    }
}

/// The column the table is sorted by.
#[derive(serde::Deserialize, serde::Serialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum SortColumn {
    #[default]
    Application,
    Protocol,
    State,
    Local,
    Remote,
    Exposure,
}

impl SortColumn {
    /// Every column, in the table's order.
    pub const ALL: [SortColumn; 6] =
        [SortColumn::Application, SortColumn::Protocol, SortColumn::State, SortColumn::Local, SortColumn::Remote, SortColumn::Exposure];

    /// The column's header.
    pub fn label(self) -> &'static str {
        match self {
            SortColumn::Application => tr("connections.columns.application"),
            SortColumn::Protocol => tr("connections.columns.protocol"),
            SortColumn::State => tr("connections.columns.state"),
            SortColumn::Local => tr("connections.columns.local"),
            SortColumn::Remote => tr("connections.columns.remote"),
            SortColumn::Exposure => tr("connections.columns.exposure"),
        }
    }
}

/// Connections' own settings, as saved under its id (kept while it is
/// off): a default value is left out, and the fields it does not know are
/// kept as they were.
#[derive(serde::Deserialize, serde::Serialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Prefs {
    /// The scope the page opens on.
    #[serde(skip_serializing_if = "is_default")]
    pub scope: Scope,
    /// Rows grouped by exposure (on by default).
    #[serde(rename = "groupByExposure", skip_serializing_if = "is_true")]
    pub group_by_exposure: bool,
    /// The column the table is sorted by.
    #[serde(rename = "sortBy", skip_serializing_if = "is_default")]
    pub sort_by: SortColumn,
    /// Sorted from the last value to the first.
    #[serde(rename = "sortDescending", skip_serializing_if = "is_default")]
    pub sort_descending: bool,
    /// The System traffic tile (on by default).
    #[serde(rename = "showSystemTraffic", skip_serializing_if = "is_true")]
    pub show_system_traffic: bool,
    /// The Summary tile is on (off by default).
    #[serde(rename = "summaryTile", skip_serializing_if = "is_default")]
    pub summary_tile: bool,
    /// The fields of newer versions, written back untouched.
    #[serde(flatten)]
    rest: serde_json::Map<String, serde_json::Value>,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            scope: Scope::All,
            group_by_exposure: true,
            sort_by: SortColumn::Application,
            sort_descending: false,
            show_system_traffic: true,
            summary_tile: false,
            rest: serde_json::Map::new(),
        }
    }
}

impl Prefs {
    /// A click on `column`'s header: sort by it, or reverse it when the
    /// table is already sorted by it.
    pub fn sort_on(&mut self, column: SortColumn) {
        if self.sort_by == column {
            self.sort_descending = !self.sort_descending;
        } else {
            self.sort_by = column;
            self.sort_descending = false;
        }
    }
}

/// The TCP listeners on all interfaces (`0.0.0.0` or `[::]`): what could
/// be reachable from outside. UDP wildcards do not count.
pub fn public_listeners(rows: &[Row]) -> usize {
    rows.iter().filter(|r| r.is_public_listener()).count()
}

/// The Summary tile's lines for `inventory` (None: still collecting).
pub fn summary_lines_of(inventory: Option<&Inventory>) -> Vec<String> {
    match inventory {
        Some(inv) if inv.status != Status::Unavailable => {
            vec![
                tn("connections.summary.publicListeners", public_listeners(&inv.rows) as u64, &[]),
                tn("connections.summary.connections", inv.rows.len() as u64, &[]),
            ]
        }
        _ => vec![inventory::status_line(inventory)],
    }
}

/// The button that asks for permission to read every socket's owner (a
/// catalog key).
pub const OFFER_BUTTON: &str = "connections.grant.offer";

/// Where asking for permission to read other users' socket owners stands.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Grant {
    /// Nothing asked, or the last answer was used.
    #[default]
    Idle,
    /// The system's prompt is open (or the read is running).
    Asking,
    /// The owners were read: the next reading uses them.
    Granted,
    /// Nothing was read; why.
    Failed(String),
}

/// What the page says of the sockets whose owner was not read (`unowned`)
/// and of asking for permission; None when there is nothing to say.
pub fn grant_text(unowned: usize, grant: &Grant) -> Option<String> {
    match grant {
        Grant::Asking => Some(tr("connections.grant.asking").into()),
        Grant::Failed(why) => Some(tf("connections.grant.failed", &[("why", why)])),
        _ if unowned > 0 => Some(tn("connections.grant.unowned", unowned as u64, &[])),
        _ => None,
    }
}

/// The add-on: the connection inventory, read by its worker at the app's
/// update speed while its page is open or its Summary tile is shown.
pub struct Connections {
    /// Reads the inventory (the system's, or a test's).
    reader: Reader,
    /// The thread reading it, while the page or the tile is shown.
    worker: Option<Worker>,
    /// The last inventory read; dropped when nothing shows it any more.
    inventory: Option<Arc<Inventory>>,
    /// The page was drawn and has not been hidden since.
    page_shown: bool,
    /// The Summary tile was drawn and has not been hidden since.
    tile_shown: bool,
    /// Its Processes column was drawn and has not been hidden since.
    column_shown: bool,
    /// The connections of each process (by PID) in `inventory`, counted
    /// once per reading for the Processes column.
    counts: Option<(Arc<Inventory>, HashMap<u32, usize>)>,
    /// The table's selection and expanded groups.
    table: page::TableState,
    /// The page's Find text (not saved).
    find: String,
    /// How long each connection has been seen (the panel's Observed).
    observed: observed::Observed,
    /// Its settings.
    prefs: Prefs,
    /// The context it was started with: the elevated read runs through it.
    context: Option<AddonContext>,
    /// The owners read with administrator permission, used by every
    /// reading until the inventory is dropped.
    granted: Arc<Mutex<GrantedOwners>>,
    /// Where asking for that permission stands.
    grant: Arc<Mutex<Grant>>,
    /// Counts the times the inventory was dropped: an answer to a prompt
    /// opened before the last drop is not used.
    dropped: Arc<AtomicU64>,
}

impl Default for Connections {
    /// Reads the system's tables.
    fn default() -> Self {
        Self::reading(inventory::read_granted)
    }
}

impl Connections {
    /// Connections reading its inventory through `reader` (on its worker).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn with_reader(reader: impl Fn() -> Inventory + Send + Sync + 'static) -> Self {
        Self::reading(move |_| reader())
    }

    /// Connections reading its inventory through `reader`, given the owners
    /// read with administrator permission so far.
    pub fn reading(reader: impl Fn(&GrantedOwners) -> Inventory + Send + Sync + 'static) -> Self {
        let granted = Arc::new(Mutex::new(GrantedOwners::new()));
        let shared = granted.clone();
        Connections {
            reader: Arc::new(move || {
                let owners = lock_state(&shared).clone();
                reader(&owners)
            }),
            context: None,
            granted,
            grant: Arc::default(),
            dropped: Arc::default(),
            worker: None,
            inventory: None,
            page_shown: false,
            tile_shown: false,
            column_shown: false,
            counts: None,
            table: page::TableState::default(),
            find: String::new(),
            observed: observed::Observed::default(),
            prefs: Prefs::default(),
        }
    }

    /// Its settings (the page's default scope, grouping, sort and tiles).
    #[cfg_attr(not(test), allow(dead_code))] // the page's scope will read it
    pub fn prefs(&self) -> &Prefs {
        &self.prefs
    }

    /// Asks for administrator permission and reads every socket's owner
    /// with it, off the drawing thread (the system's prompt waits for the
    /// user). Once read, the next reading shows them; a dismissed or failed
    /// prompt changes nothing and the page says why.
    fn grant_permission(&mut self) {
        let Some(ctx) = self.context.clone() else { return };
        if *lock_state(&self.grant) == Grant::Asking {
            return;
        }
        *lock_state(&self.grant) = Grant::Asking;
        let (granted, grant, dropped) = (self.granted.clone(), self.grant.clone(), self.dropped.clone());
        let asked_in = dropped.load(Ordering::SeqCst);
        let asked = std::thread::Builder::new().name("connection owners".into()).spawn(move || {
            let read = inventory::read_owners_elevated(&ctx);
            // Checked while holding the owners: a drop counts first, then
            // clears them, so a late answer is either cleared or not kept.
            let mut kept = lock_state(&granted);
            let answer = match read {
                // The page stopped (or closed) while the prompt was open:
                // the answer is for a reading that is gone.
                _ if dropped.load(Ordering::SeqCst) != asked_in => Grant::Idle,
                Ok(owners) => {
                    *kept = owners;
                    Grant::Granted
                }
                Err(why) => Grant::Failed(why),
            };
            drop(kept);
            *lock_state(&grant) = answer;
        });
        if let Err(e) = asked {
            *lock_state(&self.grant) = Grant::Failed(e.to_string());
        }
    }

    /// The last inventory, after starting the worker if needed and making
    /// it follow the app's update speed `interval_ms`. Never reads here.
    fn current(&mut self, interval_ms: u64) -> Option<Arc<Inventory>> {
        let granted_now = {
            let mut grant = lock_state(&self.grant);
            let now = *grant == Grant::Granted;
            if now {
                *grant = Grant::Idle;
            }
            now
        };
        if let (true, Some(w)) = (granted_now, &self.worker) {
            // Read again with the owners just granted.
            w.refresh();
        }
        match &self.worker {
            Some(w) => w.set_interval(interval_ms),
            None => self.worker = Some(Worker::start(self.reader.clone(), interval_ms, true)),
        }
        if let Some(latest) = self.worker.as_ref().and_then(Worker::latest) {
            if !self.inventory.as_ref().is_some_and(|known| Arc::ptr_eq(known, &latest)) {
                // A new reading: note the connections it has.
                self.observed.take(&latest);
            }
            self.inventory = Some(latest);
        }
        self.inventory.clone()
    }

    /// Stops the worker (waiting for it) and drops what it read. Observed
    /// is kept: leaving the page does not restart it (only `stop` does).
    fn drop_inventory(&mut self) {
        self.worker = None;
        self.inventory = None;
        self.counts = None;
        self.table = page::TableState::default();
        self.dropped.fetch_add(1, Ordering::SeqCst);
        lock_state(&self.granted).clear();
        let mut grant = lock_state(&self.grant);
        if *grant != Grant::Asking {
            *grant = Grant::Idle;
        }
    }

    /// Nothing shows the inventory any more: stop reading it.
    fn hidden(&mut self) {
        if !self.page_shown && !self.tile_shown && !self.column_shown {
            self.drop_inventory();
        }
    }
}

impl ProcessColumnProvider for Connections {
    /// The column "Connections" (an addition): how many rows of the
    /// inventory each process owns.
    fn process_column(&self) -> ProcessColumn {
        ProcessColumn { title: tr("connections.processColumn.title"), menu_item: tr("connections.processColumn.menuItem") }
    }

    fn process_figures(&mut self, settings: &crate::settings::Settings) -> Option<HashMap<u32, usize>> {
        self.column_shown = true;
        let inventory = self.current(settings.interval_ms())?;
        if !self.counts.as_ref().is_some_and(|(of, _)| Arc::ptr_eq(of, &inventory)) {
            let mut by_pid = HashMap::new();
            for r in &inventory.rows {
                *by_pid.entry(r.pid).or_insert(0) += 1;
            }
            self.counts = Some((inventory, by_pid));
        }
        self.counts.as_ref().map(|(_, by_pid)| by_pid.clone())
    }

    /// A hidden column keeps no inventory either.
    fn process_column_hidden(&mut self) {
        self.column_shown = false;
        self.hidden();
    }

    /// Go to connections: the page lists that process's rows, in every
    /// scope (Find "PID n").
    fn reveal_process(&mut self, pid: u32) {
        self.find = format!("PID {pid}");
        self.prefs.scope = Scope::All;
        self.table.selected = None;
    }
}

impl Addon for Connections {
    fn id(&self) -> &'static str {
        ID
    }
    /// The add-on's one-line pitch.
    fn description(&self) -> &'static str {
        crate::i18n::t("connections.description")
    }
    fn requirements(&self) -> Requirements {
        Requirements::default()
    }
    /// Keeps the context: reading other users' socket owners runs through it.
    fn start(&mut self, context: &AddonContext) {
        self.context = Some(context.clone());
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: Declared::LOW, network: Declared::NONE, disk: Declared::NONE, when: "connections.use.when" }
    }
    /// The page's alternative id.
    fn aliases(&self) -> &'static [&'static str] {
        &["network-connections"]
    }

    /// Its settings ([`Prefs`]); `Null` while nothing was chosen nor saved.
    fn settings(&self) -> serde_json::Value {
        write_settings(&self.prefs)
    }

    fn load_settings(&mut self, settings: &serde_json::Value) {
        self.prefs = read_settings(settings);
        // A scope saved on a system that offers more (Local IPC) opens on All.
        if !Scope::offered().contains(&self.prefs.scope) {
            self.prefs.scope = Scope::All;
        }
    }

    /// Stops the worker (and waits for it) and drops the inventory read
    /// so far and Observed: turned on again, it reads a fresh one.
    fn stop(&mut self) {
        self.page_shown = false;
        self.tile_shown = false;
        self.column_shown = false;
        self.drop_inventory();
        self.observed = observed::Observed::default();
    }

    /// Reads again now (also while updates are paused).
    fn refresh(&mut self) {
        if let Some(w) = &self.worker {
            w.refresh();
        }
    }

    /// A closed page keeps no inventory: nothing is read until it opens
    /// again (unless the Summary tile still shows it).
    /// The page's subtitle, "Connection Management".
    fn subtitle(&self) -> Option<&'static str> {
        Some(tr(page::SUBTITLE))
    }

    /// The inventory line, next to Refresh.
    fn header_status(&mut self, ui: &mut Ui, page: &mut PageContext) {
        let inventory = self.current(page.settings.interval_ms());
        ui.label(RichText::new(inventory::status_line(inventory.as_deref())).color(crate::theme::of_ui(ui).label));
    }

    fn page_hidden(&mut self) {
        self.page_shown = false;
        self.hidden();
    }

    /// A hidden tile keeps no inventory either.
    fn summary_hidden(&mut self) {
        self.tile_shown = false;
        self.hidden();
    }

    fn offers(&mut self, asked: Asked) -> Option<Capability<'_>> {
        match asked {
            Asked::ProcessColumn => Some(Capability::ProcessColumn(self)),
            _ => None,
        }
    }

    /// The default scope, grouping, sort, the System traffic tile and the
    /// Summary tile.
    fn settings_section(&mut self, ui: &mut Ui, _page: &mut PageContext) {
        use parts::{group_heading, setting_combo, setting_switch, sub_setting_switch};
        group_heading(ui, tr("connections.settings.whenOpens"));
        let prefs = &mut self.prefs;
        setting_combo(ui, "connections-scope", tr("connections.settings.scope"), None, prefs.scope.label(), |ui| {
            for s in Scope::offered() {
                ui.selectable_value(&mut prefs.scope, s, s.label());
            }
        });
        setting_switch(ui, tr("connections.settings.group"), None, &mut prefs.group_by_exposure);
        setting_combo(ui, "connections-sort", tr("connections.settings.sortBy"), None, prefs.sort_by.label(), |ui| {
            for c in SortColumn::ALL {
                ui.selectable_value(&mut prefs.sort_by, c, c.label());
            }
        });
        sub_setting_switch(ui, tr("connections.settings.descending"), Some(tr("connections.settings.descendingHint")), &mut prefs.sort_descending);
        setting_switch(ui, tr("connections.settings.traffic"), None, &mut prefs.show_system_traffic);
        group_heading(ui, tr("connections.settings.summary"));
        setting_switch(ui, tr("connections.settings.tile"), Some(tr("connections.settings.tileHint")), &mut prefs.summary_tile);
    }

    /// Public listeners and connections, with a link to the page.
    fn summary(&mut self, ui: &mut Ui, page: &mut PageContext) {
        if !self.prefs.summary_tile {
            return;
        }
        self.tile_shown = true;
        let inventory = self.current(page.settings.interval_ms());
        crate::addons::summary_tile(ui, page, self.name(), summary_lines_of(inventory.as_deref()));
        if ui.link(tr("connections.summary.open")).clicked() {
            page.actions.push(Action::OpenPage(ID));
        }
    }

    fn ui(&mut self, ui: &mut Ui, page: &mut PageContext) {
        self.page_shown = true;
        let inventory = self.current(page.settings.interval_ms());
        if inventory.is_none() {
            // Show the first reading as soon as the worker has it.
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        // The band runs across the page; the panel sits right of the table.
        egui::TopBottomPanel::top("connections-band").frame(egui::Frame::NONE).show_separator_line(false).show_inside(ui, |ui| {
            band::draw(ui, page, inventory.as_deref(), &mut self.prefs.scope, self.prefs.show_system_traffic);
            // The scopes and Find run across the page, above the table and the panel.
            if let Some(inv) = inventory.as_deref() {
                page::draw_scopes(ui, inv, &mut self.prefs.scope, &mut self.find);
                ui.add_space(4.0);
                let grant = lock_state(&self.grant).clone();
                if let Some(text) = grant_text(inv.unowned, &grant) {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(text).color(crate::theme::of_ui(ui).label));
                        if inv.unowned > 0 && grant != Grant::Asking && parts::admin_button(ui, tr(OFFER_BUTTON), false, self.context.is_some()).clicked() {
                            self.grant_permission();
                        }
                    });
                    ui.add_space(4.0);
                }
            }
        });
        let selected = inventory.as_deref().zip(self.table.selected.as_ref()).and_then(|(inv, key)| groups::find(&inv.rows, key));
        let side = egui::Frame::NONE.inner_margin(egui::Margin { left: 16, ..Default::default() });
        egui::SidePanel::right("connections-details").frame(side).show_separator_line(false).resizable(false).exact_width(356.0).show_inside(ui, |ui| {
            // The globe shows with or without a chosen row; the panel says
            // itself what it shows while none is chosen.
            parts::SidePanel::new("connections-details-scroll")
                .show(ui, Some(()), |ui, ()| panel::draw(ui, page, inventory.as_deref(), selected, &self.observed, &mut self.table));
        });
        egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| {
            // The scope and sort chosen on the page are the saved ones: they are remembered.
            page::draw(ui, page, inventory.as_deref(), &mut self.table, &mut self.prefs, &mut self.find);
        });
        // End process… from the panel or a row's menu asks here first.
        actions::confirm(ui.ctx(), &mut self.table.ending, &mut page.actions);
    }
}

#[cfg(test)]
mod tests;
