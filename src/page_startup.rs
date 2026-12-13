//! Startup apps: the entries that start with Windows, with Enable / Disable.
//! The page owns its list and its selection.

use egui::{Align, Layout, Sense, Ui};
use egui_extras::{Column, TableBuilder};

use crate::addons::Core;
use crate::i18n::{t as tr, tf, tn};
use crate::availability::{Availability, SystemFacility};
use crate::core_page::{page_title, CorePage, PageCtx};
use crate::list_pages::{by_words, fact_values, panel_title, summary_band, GAP};
use crate::platform::Action;
use crate::settings::SettingsChange;
use crate::theme;
use crate::system_lists::{StartupRow, SystemLists};
use crate::widgets::parts::{
    self, cell_text, design_table, facts, list_with_panel, CellInk, Mark, SidePanel, TABLE_HEADER_HEIGHT, TABLE_ROW_HEIGHT,
};
use crate::widgets::{first_path, refresh_button};

#[derive(Default)]
pub struct StartupPage {
    /// The list as last read; `None` until the page is first shown.
    list: Option<Vec<StartupRow>>,
    /// The sources that could not be read at the last read, and why.
    notices: Vec<String>,
    /// The chosen entry, by position in the list.
    selected: Option<usize>,
}

impl StartupPage {
    /// The one place the startup list is read: every reader (first draw,
    /// Refresh, F5, the sidebar, an Enable or Disable) comes here.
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
}

impl CorePage for StartupPage {
    fn refresh(&mut self, ctx: &PageCtx) {
        self.reload(ctx.system, ctx.availability);
    }

    fn draw(&mut self, ui: &mut Ui, ctx: &PageCtx, actions: &mut Vec<Action>) {
        if self.list.is_none() {
            self.reload(ctx.system, ctx.availability);
        }
        let list = self.list.clone().unwrap_or_default();
        ui.horizontal(|ui| {
            page_title(ui, Core::Startup.id(), tr("startup.title"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if refresh_button(ui).clicked() {
                    self.reload(ctx.system, ctx.availability);
                }
                if let Some(i) = self.selected.filter(|i| *i < list.len()) {
                    if parts::header_button(ui, toggle_word(&list[i]), true).clicked() {
                        actions.push(Action::Startup(list[i].id.clone(), !list[i].enabled));
                    }
                }
            });
        });
        ui.add_space(GAP);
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
