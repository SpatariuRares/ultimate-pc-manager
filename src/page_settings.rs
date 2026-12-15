//! Settings and Settings › Add-ons, in Design A (boards P16 and P18).
//! Colours come only from the theme.

use std::collections::HashMap;

use egui::{vec2, Align, Color32, Layout, RichText, Sense, Ui};

use crate::addons::overview::{Act, Detail, Intensity, Overview, Row, Switch};
use crate::addons::{AddonHost, Core, Tier};
use crate::app::{nav_items, page_name, Page};
use crate::core_page::{page_title, CorePage, PageCtx};
use crate::i18n::{t as tr, tf, tn};
use crate::mcp::endpoint::Status;
use crate::platform::{Action, PageContext};
use crate::settings::{GraphColor, Settings, MINIMIZED_PROCESS_RATES, SPEEDS};
use crate::theme::{self, Theme};
use crate::widgets::parts::{
    category_heading, facts, group_heading, link_button, neutral_note, outline_button, panel, primary_button, row_fill, segmented,
    marked_setting_row, set_settings_query, setting_combo, setting_note, setting_row, setting_switch, settings_card, settings_category, settings_searching, sub_colour, switch,
    tag, warm_note, code_well, status_word, BandArea, Mark, SidePanel, StatusBand,
};
use crate::widgets::{graph, need_icon, rgb, tick};

mod addons;
#[cfg(test)]
mod tests;

/// The project's repository, opened by "GitHub" on Settings.
pub const REPOSITORY_URL: &str = "https://github.com/SpatariuRares/ultimate-pc-manager";
/// Where users can support the project, opened by "Buy me a coffee".
pub const DONATE_URL: &str = "https://buymeacoffee.com/spatariurares";

/// "Buy me a coffee" (the main action) and "GitHub", side by side on
/// Settings › About & support. Returns the link of the one clicked.
fn project_links(ui: &mut Ui) -> Option<&'static str> {
    let mut url = None;
    ui.horizontal(|ui| {
        if primary_button(ui, tr("settings.about.donate"), true).on_hover_text(DONATE_URL).clicked() {
            url = Some(DONATE_URL);
        }
        if outline_button(ui, tr("settings.about.github"), true).on_hover_text(REPOSITORY_URL).clicked() {
            url = Some(REPOSITORY_URL);
        }
    });
    url
}

/// About & support: the app's name and version, why it asks for a
/// coffee, and the project's links.
fn about_rows(ui: &mut Ui) {
    let t = theme::of_ui(ui);
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Ultimate").font(t.fonts.figure_small.clone()).color(t.primary));
        ui.label(RichText::new("PC Manager").font(t.fonts.figure_small.clone()).color(t.text));
        ui.label(RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).font(egui::FontId::new(12.0, theme::display())).color(t.label));
    });
    ui.add_space(10.0);
    egui::Frame::new().fill(t.selected).corner_radius(6).inner_margin(egui::Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(tr("settings.about.donateLine")).font(t.fonts.row.clone()).color(t.on_selected));
    });
    ui.add_space(12.0);
    if let Some(url) = project_links(ui) {
        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
    }
    ui.add_space(12.0);
    ui.add(egui::Label::new(RichText::new(tr("settings.about.remembered")).font(t.fonts.label.clone()).color(t.faint)).wrap());
    ui.add_space(8.0);
}

/// Width of the Settings category list.
const CATEGORIES: f32 = 230.0;

/// A part of Settings › General.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SettingsCat {
    #[default]
    General,
    Appearance,
    /// The settings of the add-on with this id.
    Addon(&'static str),
    About,
}

impl SettingsCat {
    /// The key its search count is kept under.
    fn key(self) -> &'static str {
        match self {
            SettingsCat::General => "general",
            SettingsCat::Appearance => "appearance",
            SettingsCat::Addon(id) => id,
            SettingsCat::About => "about",
        }
    }
}

/// Settings: the category, the search, how many rows each card matched
/// last frame (for the category list), and whether Settings › Add-ons is
/// open with which add-on selected.
#[derive(Default)]
pub struct SettingsPage {
    cat: SettingsCat,
    query: String,
    counts: HashMap<&'static str, usize>,
    show_addons: bool,
    addon_selected: Option<&'static str>,
    /// General's AI clients rows.
    pub ai_clients: AiClientRows,
}

/// What General's AI clients rows show, which the app sets each frame, and
/// what they remember between frames.
#[derive(Default)]
pub struct AiClientRows {
    pub shown: AiClients,
    /// When Copy was last clicked (the app's input time).
    copied_at: Option<f64>,
}

/// The endpoint's status and the command line an AI client starts, for
/// Settings › General › AI clients.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AiClients {
    pub status: Status,
    /// The app's own path plus `--mcp`; None when the path is unknown.
    pub command: Option<String>,
}

impl SettingsPage {
    /// Whether Settings › Add-ons is open (the app keeps its status line
    /// in the status bar while it is).
    pub fn showing_addons(&self) -> bool {
        self.show_addons
    }

    /// Opens Settings › Add-ons with `selected` chosen in its list.
    pub fn open_addons(&mut self, selected: Option<&'static str>) {
        self.show_addons = true;
        self.addon_selected = selected;
    }

    /// Shows the settings card of add-on `id` (Settings › its category).
    #[cfg(test)]
    pub fn open_addon_settings(&mut self, id: &'static str) {
        self.show_addons = false;
        self.cat = SettingsCat::Addon(id);
    }
}

impl CorePage for SettingsPage {
    /// Without the add-on host: the app's own categories only.
    fn draw(&mut self, ui: &mut Ui, ctx: &PageCtx, actions: &mut Vec<Action>) {
        self.show(ui, ctx, None, actions);
    }

    fn draw_with_addons(&mut self, ui: &mut Ui, ctx: &PageCtx, host: &mut AddonHost, actions: &mut Vec<Action>) {
        self.show(ui, ctx, Some(host), actions);
    }
}

/// Width of the side panel beside a list.
const PANEL: f32 = 340.0;
/// Room between a list and its side panel.
const GAP: f32 = 16.0;

impl SettingsPage {
    /// Settings, or Settings › Add-ons while it is open (which needs the
    /// add-on host).
    fn show(&mut self, ui: &mut Ui, ctx: &PageCtx, host: Option<&mut AddonHost>, actions: &mut Vec<Action>) {
        let t = theme::of_ui(ui);
        let host = match host {
            Some(host) if self.show_addons => {
            // Settings › Add-ons: "Settings" leads back.
            let mut back = false;
            ui.horizontal(|ui| {
                ui.set_min_height(52.0);
                let (r, _) = ui.allocate_exact_size(vec2(26.0, 40.0), Sense::hover());
                crate::core_page::page_icon(ui.painter(), r.center(), Core::Settings.id(), t.label);
                let link = egui::Label::new(RichText::new(tr("settings.title")).font(t.fonts.row.clone()).color(t.label)).sense(Sense::click());
                back = ui.add(link).on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                crate::widgets::crumb_separator(ui);
                ui.label(RichText::new(tr("settings.addons.title")).font(t.fonts.page_title.clone()).color(t.text));
            });
            if back {
                self.show_addons = false;
            }
            ui.add_space(6.0);
                self.settings_addons(ui, host, actions);
                return;
            }
            host => host,
        };
        ui.horizontal(|ui| {
            ui.set_min_height(52.0);
            page_title(ui, Core::Settings.id(), tr("settings.title"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                crate::widgets::search_field(ui, &mut self.query, tr("settings.search"), 260.0);
            });
        });
        ui.add_space(6.0);
        self.settings_general(ui, ctx, host, actions);
    }
}

impl SettingsPage {
    /// Settings › General: the band, the list of categories (the app's,
    /// then one per add-on that is on, then About & support) and the chosen
    /// category's card; while searching, every card with a matching row.
    /// What the user changed goes to the app as one `ChangeSettings`.
    fn settings_general(&mut self, ui: &mut Ui, ctx: &PageCtx, mut host: Option<&mut AddonHost>, actions: &mut Vec<Action>) {
        let mut s = ctx.settings.clone();
        let mut reset = false;
        StatusBand::new(Mark::None, tr("settings.band.title"))
            .sub(tr("settings.band.sub"))
            .actions_width(170.0)
            .show(ui, |ui, area| {
                if area == BandArea::Actions {
                    reset = outline_button(ui, tr("settings.band.reset"), true).clicked();
                }
            });
        ui.add_space(14.0);
        let addons = host.as_deref_mut().map(|h| h.settings_addons()).unwrap_or_default();
        if let SettingsCat::Addon(id) = self.cat {
            if !addons.iter().any(|a| a.0 == id) {
                self.cat = SettingsCat::General;
            }
        }
        set_settings_query(ui, &self.query);
        let searching = settings_searching(ui);
        let mut manage = false;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(CATEGORIES);
                manage = self.settings_categories(ui, &addons, searching);
            });
            ui.add_space(GAP);
            ui.vertical(|ui| {
                egui::ScrollArea::vertical().id_salt("settings-general").auto_shrink([false, false]).show(ui, |ui| {
                    self.settings_cards(ui, ctx, &mut s, &addons, searching, host.as_deref_mut(), actions);
                });
            });
        });
        if manage {
            self.show_addons = true;
        }
        if reset {
            // Add-on choices have their own page and are kept, as are
            // fields written by a newer version.
            let addons = std::mem::take(&mut s.addons);
            let unknown = std::mem::take(&mut s.unknown);
            s = Settings::default();
            s.addons = addons;
            s.unknown = unknown;
        }
        if s != *ctx.settings {
            actions.push(Action::ChangeSettings(crate::settings::SettingsChange::new(ctx.settings, s)));
            ui.ctx().request_repaint();
        }
    }

    /// The category list; returns whether "Manage" (Settings › Add-ons)
    /// was clicked. While searching each entry shows its matches, and a
    /// click shows that category and ends the search.
    fn settings_categories(&mut self, ui: &mut Ui, addons: &[(&'static str, &'static str, &'static str)], searching: bool) -> bool {
        let t = theme::of_ui(ui);
        let (chosen, counts) = (self.cat, &self.counts);
        let mut picked = None;
        let mut entry = |ui: &mut Ui, cat: SettingsCat, name: &str| {
            let count = searching.then(|| counts.get(cat.key()).copied().unwrap_or(0));
            let dim = count == Some(0);
            if settings_category(ui, name, count.filter(|n| *n > 0), !searching && chosen == cat, dim).clicked() {
                picked = Some(cat);
            }
        };
        ui.spacing_mut().item_spacing.y = 2.0;
        category_heading(ui, tr("settings.categories.app"));
        entry(ui, SettingsCat::General, tr("settings.categories.general"));
        entry(ui, SettingsCat::Appearance, tr("settings.categories.appearance"));
        let mut manage = false;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.label(RichText::new(tr("settings.categories.addons")).font(egui::FontId::proportional(11.5)).color(t.faint));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(12.0);
                manage = link_button(ui, tr("settings.categories.manage")).clicked();
            });
        });
        for (id, name, _) in addons {
            entry(ui, SettingsCat::Addon(id), name);
        }
        ui.add_space(8.0);
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(r.x_range(), r.top(), egui::Stroke::new(1.0, t.line));
        ui.add_space(8.0);
        entry(ui, SettingsCat::About, tr("settings.categories.about"));
        if let Some(cat) = picked {
            self.cat = cat;
            self.query.clear();
        }
        manage
    }

    /// The chosen category's card, or while searching every card with a
    /// matching row (and a note when none matches).
    #[allow(clippy::too_many_arguments)]
    fn settings_cards(
        &mut self,
        ui: &mut Ui,
        ctx: &PageCtx,
        s: &mut Settings,
        addons: &[(&'static str, &'static str, &'static str)],
        searching: bool,
        mut host: Option<&mut AddonHost>,
        actions: &mut Vec<Action>,
    ) {
        let cats: Vec<SettingsCat> = if searching {
            [SettingsCat::General, SettingsCat::Appearance].into_iter().chain(addons.iter().map(|a| SettingsCat::Addon(a.0))).collect()
        } else {
            vec![self.cat]
        };
        let mut counts = HashMap::new();
        for cat in cats {
            let shown = match cat {
                SettingsCat::General => settings_card(ui, tr("settings.categories.general"), tr("settings.cards.general"), None, |ui| general_rows(ui, s, host.as_deref(), ctx.availability, &mut self.ai_clients, actions)),
                SettingsCat::Appearance => settings_card(ui, tr("settings.categories.appearance"), tr("settings.cards.appearance"), None, |ui| appearance_rows(ui, s, &ctx.histories.cpu.iter().copied().collect::<Vec<f32>>())),
                SettingsCat::Addon(id) => {
                    let (_, name, blurb) = addons.iter().copied().find(|a| a.0 == id).unwrap_or((id, id, ""));
                    let open = tf("settings.cards.openAddon", &[("name", &name)]);
                    let mut page = PageContext::new(ctx.settings, ctx.snapshot);
                    let shown = settings_card(ui, name, blurb, Some(&open), |ui| {
                        if let Some(host) = host.as_deref_mut() {
                            host.settings_section(id, ui, &mut page);
                        }
                    });
                    actions.append(&mut page.actions);
                    if shown.open {
                        actions.push(Action::OpenPage(id));
                    }
                    shown
                }
                SettingsCat::About => settings_card(ui, tr("settings.categories.about"), tr("settings.cards.about"), None, about_rows),
            };
            counts.insert(cat.key(), shown.rows);
        }
        if searching {
            if counts.values().all(|n| *n == 0) {
                neutral_note(ui, &tf("settings.noMatch", &[("query", &self.query.trim())]));
            }
            if counts != self.counts {
                // The category list was drawn with last frame's counts.
                ui.ctx().request_repaint();
            }
            self.counts = counts;
        }
    }
}

/// The language choices: following the system (named with the language it
/// gives), then every catalog in its own words.
fn language_choices() -> Vec<(String, String)> {
    let all = crate::i18n::catalogs();
    let system = crate::i18n::resolve("", crate::i18n::system_locale().as_deref(), &all.codes());
    let mut choices = vec![(String::new(), tf("settings.appearance.system", &[("language", &crate::i18n::language_name(system))]))];
    choices.extend(all.codes().into_iter().map(|code| (code.to_owned(), crate::i18n::language_name(code).to_owned())));
    choices
}

/// Appearance: the language, the theme, the temperature and network
/// units, then the graph colours (with the CPU graph drawn from `cpu`).
fn appearance_rows(ui: &mut Ui, s: &mut Settings, cpu: &[f32]) {
    group_heading(ui, tr("settings.appearance.language"));
    let choices = language_choices();
    let current = choices.iter().find(|(code, _)| *code == s.language).map(|c| c.1.clone()).unwrap_or_else(|| choices[0].1.clone());
    let language = &mut s.language;
    setting_combo(ui, "language", tr("settings.appearance.appLanguage"), Some(tr("settings.appearance.appLanguageHint")), &current, |ui| {
        for (code, name) in &choices {
            ui.selectable_value(language, code.clone(), name);
        }
    });
    if crate::cjk_font::needs_cjk(crate::i18n::language()) && crate::cjk_font::status(ui.ctx()) == crate::cjk_font::Status::Missing {
        // In English: without the font, Chinese words would be boxes too.
        setting_note(ui, crate::i18n::english("settings.appearance.cjkFontMissing"));
    }
    group_heading(ui, tr("settings.appearance.look"));
    setting_row(ui, tr("settings.appearance.theme"), None, |ui| {
        if let Some(dark) = segmented(ui, s.dark, &[(false, tr("settings.appearance.light")), (true, tr("settings.appearance.dark"))]).clicked {
            s.set_dark(dark);
        }
    });
    group_heading(ui, tr("settings.appearance.units"));
    setting_row(ui, tr("settings.appearance.temperature"), None, |ui| {
        if let Some(f) = segmented(ui, s.fahrenheit, &[(false, tr("settings.appearance.celsius")), (true, tr("settings.appearance.fahrenheit"))]).clicked {
            s.fahrenheit = f;
        }
    });
    setting_row(ui, tr("settings.appearance.networkSpeed"), Some(tr("settings.appearance.networkSpeedHint")), |ui| {
        if let Some(bits) = segmented(ui, s.bits_per_second, &[(false, tr("settings.appearance.bytes")), (true, tr("settings.appearance.bits"))]).clicked {
            s.bits_per_second = bits;
        }
    });
    graph_colour_rows(ui, s, cpu);
}

/// The graph colours: whether they are the default palette (with "Use the
/// default palette everywhere"), one row per graph (its default, the
/// colour saved here with its picker, and "Use default"), then the CPU
/// graph on `cpu` in the colour saved here.
fn graph_colour_rows(ui: &mut Ui, s: &mut Settings, cpu: &[f32]) {
    let t = theme::of_ui(ui);
    let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    group_heading(ui, tr("settings.appearance.graphColours"));
    let all_original = GraphColor::ALL.iter().all(|c| c.is_original(s));
    let headline = if all_original { tr("colors.band.default") } else { tr("colors.band.differ") };
    let everywhere = setting_row(ui, headline, Some(tr("colors.band.sub")), |ui| primary_button(ui, tr("colors.band.useDefaultEverywhere"), !all_original).clicked()).unwrap_or(false);
    for c in GraphColor::ALL {
        let original = c.original();
        let sub = match c.sub_key() {
            Some(key) => tf("colors.palette.subWithDefault", &[("sub", &tr(key)), ("color", &hex(original))]),
            None => tf("colors.palette.defaultIs", &[("color", &hex(original))]),
        };
        marked_setting_row(ui, rgb(c.get(s)), c.label(), Some(&sub), |ui| {
            let same = c.is_original(s);
            if outline_button(ui, tr("colors.palette.useDefault"), !same).clicked() {
                c.use_original(s);
            }
            let saved = c.get(s);
            if same {
                ui.label(RichText::new(tr("colors.palette.same")).font(egui::FontId::monospace(12.0)).color(t.faint));
            } else {
                ui.label(RichText::new(hex(saved)).font(egui::FontId::monospace(12.0)).color(t.amber));
            }
            ui.color_edit_button_srgb(c.get_mut(s)).on_hover_text(tr("colors.palette.pick"));
        });
    }
    let saved = rgb(GraphColor::Cpu.get(s));
    setting_row(ui, tr("colors.panel.title"), Some(tr("colors.panel.sub")), |ui| {
        // Graphs stay dark in both modes, as on Performance.
        graph(ui, vec2(260.0, 56.0), cpu, 100.0, saved);
    });
    if !settings_searching(ui) {
        ui.add_space(10.0);
        neutral_note(ui, tr("colors.palette.note"));
    }
    if everywhere {
        for c in GraphColor::ALL {
            c.use_original(s);
        }
    }
}

/// General: update speed, the process list's rate while minimized and
/// start page, the Processes switches, then the window. The start page
/// needs the add-on host for the page names.
fn general_rows(ui: &mut Ui, s: &mut Settings, host: Option<&AddonHost>, availability: crate::availability::Availability, ai: &mut AiClientRows, actions: &mut Vec<Action>) {
    group_heading(ui, tr("settings.general.startAndRefresh"));
    let current = SPEEDS.get(s.speed).map(|s| tr(s.0)).unwrap_or("");
    setting_combo(ui, "speed", tr("settings.general.speed"), Some(tr("settings.general.speedHint")), current, |ui| {
        for (i, (key, _)) in SPEEDS.iter().enumerate() {
            ui.selectable_value(&mut s.speed, i, tr(key));
        }
    });
    let current = MINIMIZED_PROCESS_RATES.get(s.minimized_process_list).map(|r| tr(r.0)).unwrap_or("");
    let hint = Some(tr("settings.general.minimizedProcessListHint"));
    setting_combo(ui, "minimized_process_list", tr("settings.general.minimizedProcessList"), hint, current, |ui| {
        for (i, (key, _)) in MINIMIZED_PROCESS_RATES.iter().enumerate() {
            ui.selectable_value(&mut s.minimized_process_list, i, tr(key));
        }
    });
    if let Some(host) = host {
        // Saved by id; older versions saved the shown name.
        let last_used = tr("settings.general.lastUsed");
        let start_text = match s.start_page.as_str() {
            crate::addons::LAST_USED => last_used,
            id => page_name(host, Page::of(host.resolve_page(id))),
        };
        let items = nav_items(host);
        let start = &mut s.start_page;
        setting_combo(ui, "start", tr("settings.general.startPage"), Some(tr("settings.general.startPageHint")), start_text, |ui| {
            ui.selectable_value(start, crate::addons::LAST_USED.to_string(), last_used);
            for item in &items {
                ui.selectable_value(start, item.page.id().to_string(), item.name);
            }
        });
    }
    group_heading(ui, tr("settings.general.processes"));
    setting_switch(ui, tr("settings.general.highlightUpdates"), None, &mut s.highlight_updates);
    setting_switch(ui, tr("settings.general.showSelf"), None, &mut s.show_self_in_reports);
    use crate::availability::SystemFacility;
    if availability.is_available(SystemFacility::MicrosoftSignatures) {
        setting_switch(ui, tr("settings.general.hideMicrosoft"), Some(tr("settings.general.hideMicrosoftNote")), &mut s.hide_microsoft);
    }
    if availability.is_available(SystemFacility::ProcessEfficiency) {
        setting_switch(ui, tr("settings.general.askEfficiency"), None, &mut s.ask_efficiency);
    }
    ai_client_rows(ui, s, ai, actions);
    group_heading(ui, tr("settings.general.window"));
    setting_switch(ui, tr("settings.general.alwaysOnTop"), Some(tr("settings.general.alwaysOnTopHint")), &mut s.always_on_top);
    use crate::settings::CloseButton;
    let current = CloseButton::CHOICES.iter().find(|(c, _)| *c == s.close_button).map_or("", |(_, key)| tr(key));
    setting_combo(ui, "close_button", tr("settings.general.closeButton"), Some(tr("settings.general.closeButtonHint")), current, |ui| {
        for (choice, key) in CloseButton::CHOICES {
            ui.selectable_value(&mut s.close_button, choice, tr(key));
        }
    });
}

/// AI clients: the switch, what the endpoint is doing and the command
/// line to give an AI client, with its copy button. Hidden when the system
/// gives no place for the endpoint.
fn ai_client_rows(ui: &mut Ui, s: &mut Settings, rows: &mut AiClientRows, actions: &mut Vec<Action>) {
    let AiClientRows { shown: ai, copied_at } = rows;
    if ai.status == Status::Unavailable {
        return;
    }
    let t = theme::of_ui(ui);
    group_heading(ui, tr("settings.general.aiClients.title"));
    setting_switch(ui, tr("settings.general.aiClients.answer"), Some(tr("settings.general.aiClients.answerNote")), &mut s.answer_ai_clients);
    let (word, dot, ink) = status_look(&ai.status, &t);
    if setting_row(ui, tr("settings.general.aiClients.status"), None, |ui| status_word(ui, &word, dot, ink)).is_some() {
        if let Status::Failed(why) = &ai.status {
            warm_note(ui, &tf("settings.general.aiClients.failedHint", &[("why", why)]));
            ui.add_space(8.0);
        }
    }
    if let Some(command) = &ai.command {
        let now = ui.input(|i| i.time);
        let label = copy_word(*copied_at, now);
        let shown = setting_row(ui, tr("settings.general.aiClients.commandLine"), Some(tr("settings.general.aiClients.commandNote")), |ui| {
            if outline_button(ui, label, true).clicked() {
                actions.push(Action::Copy(command.clone()));
                *copied_at = Some(now);
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(COPIED_FOR));
            }
        });
        if shown.is_some() {
            code_well(ui, command);
            ui.add_space(8.0);
        }
    }
}

/// How long Copy reads "Copied" after a click, in seconds.
const COPIED_FOR: f64 = 1.6;

/// The Copy button's word: "Copied" for [`COPIED_FOR`] after a click at
/// `copied_at`, else "Copy".
fn copy_word(copied_at: Option<f64>, now: f64) -> &'static str {
    match copied_at {
        Some(at) if now - at < COPIED_FOR => tr("settings.general.aiClients.copied"),
        _ => tr("settings.general.aiClients.copy"),
    }
}

/// What the endpoint is doing: the word, its dot and the word's ink
/// (grey off, amber waiting, green connected, red failed).
fn status_look(status: &Status, t: &Theme) -> (String, Color32, Color32) {
    match status {
        Status::Unavailable | Status::Off => (tr("settings.general.aiClients.notAnswering").into(), t.faint, t.label),
        Status::Listening(0) => (tr("settings.general.aiClients.waiting").into(), t.amber, t.text),
        Status::Listening(n) => (tn("settings.general.aiClients.connected", *n as u64, &[]), t.green, t.text),
        Status::Failed(_) => (tr("settings.general.aiClients.couldNotStart").into(), t.red, t.red),
    }
}
