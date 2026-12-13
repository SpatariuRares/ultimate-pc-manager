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

    /// Settings › Add-ons: the band, the always-on core, the list with one
    /// switch per add-on, and the selected add-on in a side panel. Its
    /// status line goes to the app's status bar.
    fn settings_addons(&mut self, ui: &mut Ui, host: &mut AddonHost, actions: &mut Vec<Action>) {
        let view = Overview::of(host, self.addon_selected);
        let t = theme::of_ui(ui);
        let mut input = AddonInput::default();
        let stopping = view.rows.iter().any(|r| r.switch == Switch::Stopping);
        let headline = view.banner();
        let note = view.note();
        StatusBand::new(Mark::Dot(if stopping { t.amber } else { t.green }), &headline).sub(&note).actions_width(0.0).show(ui, |_, _| {});
        ui.add_space(14.0);
        let height = ui.available_height();
        ui.horizontal_top(|ui| {
            let list_w = (ui.available_width() - PANEL - GAP).max(360.0);
            ui.vertical(|ui| {
                ui.set_width(list_w);
                ui.set_height(height);
                egui::ScrollArea::vertical().id_salt("settings-addons").auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_width(list_w - 12.0);
                    core_block(ui, &view.core);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(RichText::new(tr("settings.addons.title")).font(t.fonts.group_heading.clone()).color(t.text));
                        ui.label(RichText::new(view.rows.len().to_string()).color(t.faint));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(20.0);
                            ui.label(RichText::new(tr("settings.addons.on")).font(t.fonts.label.clone()).color(t.faint));
                        });
                    });
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for row in &view.rows {
                        addon_row(ui, row, &mut input);
                    }
                });
            });
            ui.add_space(GAP);
            ui.vertical(|ui| {
                ui.set_width(PANEL);
                ui.set_height(height);
                SidePanel::new("addon-panel").show(ui, view.detail.as_ref(), |ui, d| addon_panel(ui, d, &mut input));
            });
        });
        if input.picked.is_some() {
            self.addon_selected = input.picked;
        }
        actions.extend(input.toggles.into_iter().map(|(id, on)| Action::SetAddon(id, on)));
        if let Some(id) = input.open {
            actions.push(Action::OpenPage(id));
        }
    }
}

/// What the user did on Settings › Add-ons this frame, applied after drawing.
#[derive(Default)]
struct AddonInput {
    toggles: Vec<(&'static str, bool)>,
    picked: Option<&'static str>,
    open: Option<&'static str>,
}

/// The tag of a tier: "Free" in green, "Paid" on the warm note.
fn tier_tag(ui: &mut Ui, tier: Tier) -> egui::Response {
    let t = theme::of_ui(ui);
    match tier {
        Tier::Free => tag(ui, tier.label(), t.green.gamma_multiply(0.16), t.green),
        Tier::Paid => tag(ui, tier.label(), t.warm_note, t.warm_note_text),
    }
}

/// The dot's colour for a declared use: faint none, green low, amber
/// medium, red high.
fn intensity_colour(t: &Theme, i: Intensity) -> Color32 {
    match i {
        Intensity::None => t.faint,
        Intensity::Low => t.green,
        Intensity::Medium => t.amber,
        Intensity::High => t.red,
    }
}

/// One add-on in the list: its name with its requirement icons, what it
/// does, its tier and its switch. Click the row to show it in the side
/// panel.
fn addon_row(ui: &mut Ui, row: &Row, input: &mut AddonInput) {
    let t = theme::of_ui(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
    row_fill(ui.painter(), rect, row.selected, resp.hovered());
    if resp.clicked() {
        input.picked = Some(row.id);
    }
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(12.0, 0.0))).layout(Layout::right_to_left(Align::Center)));
    ui.style_mut().interaction.selectable_labels = false;
    ui.spacing_mut().item_spacing.x = 14.0;
    let stopping = row.switch == Switch::Stopping;
    let on = row.switch != Switch::Off;
    let sw = switch(&mut ui, on, !stopping);
    if let Some(why) = row.switch.hint() {
        sw.on_hover_text(why);
    } else if sw.clicked() {
        input.toggles.push((row.id, !on));
    }
    if let Some(badge) = row.switch.badge() {
        tag(&mut ui, badge, t.warm_note, t.warm_note_text).on_hover_text(row.switch.label());
    }
    tier_tag(&mut ui, row.tier);
    let words = ui.available_rect_before_wrap();
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(words).layout(Layout::top_down(Align::Min)));
    ui.spacing_mut().item_spacing = vec2(8.0, 2.0);
    // An add-on that is off is drawn fainter.
    let fade = |c: Color32| if on { c } else { c.gamma_multiply(0.6) };
    let name_ink = fade(if row.selected { t.on_selected } else { t.text });
    let sub_ink = sub_colour(&t, row.selected);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add(egui::Label::new(RichText::new(row.name).font(egui::FontId::new(13.0, theme::semibold())).color(name_ink)).truncate());
        for (need, hint) in row.marks() {
            let (r, resp) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            need_icon(ui.painter(), r.center(), need);
            resp.on_hover_text(hint);
        }
    });
    ui.add(egui::Label::new(RichText::new(row.description).size(12.0).color(sub_ink)).truncate());
}

/// The core pages in one block, always on.
fn core_block(ui: &mut Ui, core: &[&str]) {
    let t = theme::of_ui(ui);
    panel(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("settings.addons.core")).font(t.fonts.group_heading.clone()).color(t.text));
            ui.label(RichText::new(core.len().to_string()).color(t.faint));
        });
        ui.add(egui::Label::new(RichText::new(core.join(", ")).size(12.5).color(t.label)).wrap());
    });
}

/// The side panel: the selected add-on in full, with what it needs, what it
/// uses and what can be done with it.
fn addon_panel(ui: &mut Ui, d: &Detail, input: &mut AddonInput) {
    let t = theme::of_ui(ui);
    ui.spacing_mut().item_spacing.y = 8.0;
    ui.label(RichText::new(d.name).font(egui::FontId::new(19.0, theme::display())).color(t.text));
    ui.horizontal(|ui| {
        tier_tag(ui, d.tier);
        let state = d.switch.label().to_lowercase();
        ui.label(RichText::new(tf("settings.addons.state", &[("state", &state)])).font(t.fonts.label.clone()).color(t.label));
    });
    ui.add(egui::Label::new(RichText::new(d.description).color(t.soft)).wrap());
    if let Some(note) = d.note {
        warm_note(ui, note);
    }
    let mut names = vec![tr("settings.addons.needs")];
    names.extend(d.consumption.iter().map(|u| u.what));
    facts(ui, &names, |ui, i| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        if i == 0 {
            ui.vertical(|ui| {
                for (k, text) in d.requirements.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        match d.needs.get(k) {
                            Some(need) => need_icon(ui.painter(), r.center(), *need),
                            None => tick(ui.painter(), r.center()),
                        }
                        ui.add(egui::Label::new(RichText::new(text).color(t.text)).wrap());
                    });
                }
            });
            return;
        }
        let used = d.consumption[i - 1];
        if let Some(level) = used.intensity {
            let (r, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 4.0, intensity_colour(&t, level));
        }
        ui.add(egui::Label::new(RichText::new(used.value).color(t.text)).wrap());
    });
    ui.add_space(6.0);
    match d.switch.hint() {
        Some(why) => warm_note(ui, &format!("{} {why}", d.switch.label())),
        None => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for &act in &d.actions {
                    let clicked = match act {
                        Act::TurnOn => primary_button(ui, act.label(), true).clicked(),
                        Act::TurnOff => outline_button(ui, act.label(), true).clicked(),
                        Act::OpenPage => ui.link(RichText::new(act.label()).color(t.link)).clicked(),
                    };
                    if clicked {
                        match act {
                            Act::TurnOn => input.toggles.push((d.id, true)),
                            Act::TurnOff => input.toggles.push((d.id, false)),
                            Act::OpenPage => input.open = Some(d.id),
                        }
                    }
                }
            });
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    use crate::core_page::testing::{self, place};
    use crate::sampler::Snapshot;
    use crate::test_ui::{context, run, texts};
    use crate::theme::Mode;
    use egui::{Event, PointerButton};

    #[test]
    fn both_hiding_settings_are_on_the_settings_page_not_in_process_view() {
        const LABELS: [&str; 2] = ["Show Task Manager in Reports", "Hide Microsoft Services and Processes"];
        let ctx = context(Mode::Dark);
        let mut app = crate::app::TaskApp::headless(Settings::default(), Snapshot::default());
        app.page = crate::app::Page::Core(crate::addons::Core::Settings);
        let texts = texts(&run(&ctx, (1400.0, 2400.0), vec![], |ui| app.draw_page(ui, &mut Vec::new())));
        for label in LABELS {
            assert!(texts.iter().any(|t| t == label), "Settings shows {label}: {texts:?}");
        }
        assert!(texts.iter().any(|t| t.starts_with("Hides services and processes whose program file carries a verified Microsoft Windows signature")));
        let menu: Vec<&str> = crate::page_processes::process_view_items(&app.settings)
            .iter()
            .filter_map(|i| match i {
                crate::widgets::parts::DropItem::Item { label, .. } => Some(*label),
                crate::widgets::parts::DropItem::Separator => None,
            })
            .collect();
        assert!(LABELS.iter().all(|l| !menu.contains(l)), "Process View lists {menu:?}");
    }

    /// Clicks the button showing `word` and returns the link it asked for.
    fn click(word: &str) -> Option<&'static str> {
        let ctx = context(Mode::Dark);
        let size = (1200.0, 200.0);
        let out = run(&ctx, size, vec![], |ui| {
            project_links(ui);
        });
        let at = place(&out, word);
        let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        run(&ctx, size, vec![Event::PointerMoved(at), press(true)], |ui| {
            project_links(ui);
        });
        let mut got = None;
        run(&ctx, size, vec![press(false)], |ui| got = project_links(ui));
        got
    }

    /// A Settings page over a host with every add-on on, drawn as the app
    /// draws it.
    struct Bench {
        page: SettingsPage,
        host: AddonHost,
        settings: Settings,
        availability: crate::availability::Availability,
        /// The CPU history lent to the page (the colour preview draws it).
        cpu: std::collections::VecDeque<f32>,
        ctx: egui::Context,
    }

    impl Bench {
        fn new() -> Self {
            Bench { page: SettingsPage::default(), host: AddonHost::from_section(&serde_json::json!({}), crate::availability::Availability::this_system()), settings: Settings::default(), availability: crate::availability::Availability::everything(), cpu: Default::default(), ctx: context(Mode::Dark) }
        }

        fn frame(&mut self, events: Vec<Event>) -> (egui::FullOutput, Vec<Action>) {
            let snapshot = Snapshot::default();
            let lent = testing::Lent { availability: self.availability, cpu: self.cpu.clone(), ..Default::default() };
            let page_ctx = lent.ctx(&self.settings, &snapshot);
            let mut actions = Vec::new();
            let (page, host) = (&mut self.page, &mut self.host);
            let out = run(&self.ctx, (1335.0, 1400.0), events, |ui| page.draw_with_addons(ui, &page_ctx, host, &mut actions));
            (out, actions)
        }

        /// The words Settings draws. Twice: the category list shows last
        /// frame's search counts.
        fn words(&mut self) -> Vec<String> {
            self.frame(vec![]);
            texts(&self.frame(vec![]).0)
        }

        /// Clicks the text `word`; what the frame of the release queued.
        fn click(&mut self, word: &str) -> Vec<Action> {
            self.words();
            let at = place(&self.frame(vec![]).0, word);
            let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(vec![Event::PointerMoved(at), press(true)]);
            self.frame(vec![press(false)]).1
        }
    }

    #[test]
    fn settings_shows_the_chosen_category_and_every_add_on_that_is_on_in_the_list() {
        let mut b = Bench::new();
        let words = b.words();
        for w in ["App", "General", "Appearance", "Add-ons", "Manage", "About & support", "Real-time update speed", "Always on top"] {
            assert!(words.iter().any(|x| x == w), "{w:?} in {words:?}");
        }
        for (_, name, _) in b.host.settings_addons() {
            assert!(words.iter().any(|x| x == name), "{name} is listed");
        }
        assert!(!words.iter().any(|w| w == "App theme"), "Appearance is not shown with General");
        b.page.cat = SettingsCat::Addon("disk-space");
        let words = b.words();
        assert!(words.iter().any(|w| w == "Open Disk Space") && words.iter().any(|w| w == "History folder"), "{words:?}");
        assert!(!words.iter().any(|w| w == "Real-time update speed"));
    }

    #[test]
    fn general_shows_the_process_list_rate_while_minimized_at_5_s() {
        let mut b = Bench::new();
        let words = b.words();
        for w in ["Process list while minimized", "Every 5 s"] {
            assert!(words.iter().any(|x| x == w), "{w:?} in {words:?}");
        }
    }

    #[test]
    fn a_search_shows_every_matching_setting_across_categories_or_says_none_matches() {
        let mut b = Bench::new();
        b.page.query = "summary".into();
        let words = b.words();
        let tiles = words.iter().filter(|w| *w == "Show a tile on Summary").count();
        assert!(tiles >= 2, "tiles of several add-ons: {words:?}");
        assert!(!words.iter().any(|w| w == "Always on top"));
        assert_eq!(b.page.counts.get("general"), Some(&0));
        b.page.query = "no such setting".into();
        let words = b.words();
        assert!(words.iter().any(|w| w == "No setting matches \u{201c}no such setting\u{201d}."), "{words:?}");
    }

    #[test]
    fn settings_offers_the_repository_and_a_donation_link() {
        let ctx = context(Mode::Light);
        let out = run(&ctx, (1200.0, 200.0), vec![], |ui| {
            project_links(ui);
        });
        let words = texts(&out);
        assert!(words.iter().any(|w| w == "GitHub"), "{words:?}");
        assert!(words.iter().any(|w| w == "Buy me a coffee"), "{words:?}");
        assert_eq!(click("GitHub"), Some("https://github.com/SpatariuRares/ultimate-pc-manager"));
        assert_eq!(click("Buy me a coffee"), Some("https://buymeacoffee.com/spatariurares"));
    }

    #[test]
    fn settings_general_has_the_switches_of_processes() {
        let words = Bench::new().words();
        for w in ["Highlight Process Updates", "Show Task Manager in Reports", "Hide Microsoft Services and Processes", "Ask before applying Efficiency mode"] {
            assert!(words.iter().any(|x| x == w), "{w:?} in {words:?}");
        }
    }

    #[test]
    fn settings_general_has_the_ai_clients_switch_off() {
        let words = Bench::new().words();
        let at = words.iter().position(|x| x == "Answer AI clients (MCP)").unwrap_or_else(|| panic!("the switch in {words:?}"));
        assert!(words.iter().any(|x| x == tr("settings.general.aiClients.answerNote")), "{words:?}");
        assert_eq!(words[at..].iter().find(|x| *x == "On" || *x == "Off").map(String::as_str), Some("Off"), "{words:?}");
    }

    const COMMAND: &str = "/opt/upm/ultimate-pc-manager --mcp";

    fn ai_bench(status: Status) -> Bench {
        let mut b = Bench::new();
        b.page.ai_clients.shown = AiClients { status, command: Some(COMMAND.into()) };
        b
    }

    #[test]
    fn settings_general_shows_the_command_line_for_an_ai_client_and_copies_it() {
        let mut b = ai_bench(Status::Off);
        let words = b.words();
        assert!(words.iter().any(|w| w == COMMAND), "{words:?}");
        assert_eq!(b.click("Copy"), [Action::Copy(COMMAND.into())]);
        let words = b.words();
        assert!(words.iter().any(|w| w == "Copied") && !words.iter().any(|w| w == "Copy"), "the button says it copied: {words:?}");
    }

    #[test]
    fn the_copy_button_says_copied_for_a_moment_after_a_click() {
        assert_eq!(copy_word(None, 5.0), "Copy");
        assert_eq!(copy_word(Some(5.0), 5.0), "Copied");
        assert_eq!(copy_word(Some(5.0), 5.0 + COPIED_FOR - 0.01), "Copied");
        assert_eq!(copy_word(Some(5.0), 5.0 + COPIED_FOR + 0.01), "Copy");
    }

    #[test]
    fn settings_general_says_what_the_endpoint_is_doing_with_a_coloured_dot() {
        let t = Theme::of(Mode::Dark);
        for (status, said, dot) in [
            (Status::Off, "Not answering", t.faint),
            (Status::Listening(0), "Waiting for an AI client", t.amber),
            (Status::Listening(1), "1 AI client connected", t.green),
            (Status::Listening(3), "3 AI clients connected", t.green),
            (Status::Failed("AI clients (MCP) could not be answered: busy".into()), "Could not start", t.red),
        ] {
            assert_eq!(status_look(&status, &t).1, dot, "{status:?}");
            let words = ai_bench(status.clone()).words();
            assert!(words.iter().any(|w| w == said), "{status:?} says {said:?}: {words:?}");
        }
    }

    #[test]
    fn a_start_failure_is_explained_in_a_warm_note() {
        let mut b = ai_bench(Status::Failed("AI clients (MCP) could not be answered: busy".into()));
        b.words();
        let out = b.frame(vec![]).0;
        let note = texts(&out).into_iter().find(|w| w.starts_with("AI clients (MCP) could not be answered: busy")).expect("the reason is shown");
        assert!(note.ends_with("Turn the switch off and on to try again."), "{note:?}");
        let warm = Theme::of(Mode::Dark).warm_note;
        let fills = crate::test_ui::flat_shapes(&out).into_iter().filter_map(|s| match s {
            egui::Shape::Rect(r) => Some(r.fill),
            _ => None,
        });
        assert!(fills.into_iter().any(|f| f == warm), "on the warm note's fill");
    }

    #[test]
    fn the_command_line_sits_in_the_text_well() {
        let mut b = ai_bench(Status::Off);
        b.words();
        let well = Theme::of(Mode::Dark).well;
        let fills: Vec<_> = crate::test_ui::flat_shapes(&b.frame(vec![]).0).into_iter().filter_map(|s| match s {
            egui::Shape::Rect(r) => Some(r.fill),
            _ => None,
        }).collect();
        assert!(fills.contains(&well), "{fills:?}");
    }

    #[test]
    fn without_a_place_for_the_endpoint_the_ai_clients_feature_is_hidden() {
        let words = ai_bench(Status::Unavailable).words();
        for w in ["AI clients", "Answer AI clients (MCP)", COMMAND, "Copy"] {
            assert!(!words.iter().any(|x| x == w), "{w:?} hidden: {words:?}");
        }
        assert!(words.iter().any(|x| x == "Always on top"), "the rest stays: {words:?}");
    }

    #[test]
    fn without_the_apps_path_the_command_line_is_not_shown() {
        let mut b = ai_bench(Status::Off);
        b.page.ai_clients.shown.command = None;
        let words = b.words();
        assert!(words.iter().any(|x| x == "Answer AI clients (MCP)"), "{words:?}");
        assert!(!words.iter().any(|x| x == "Copy"), "{words:?}");
    }

    #[test]
    fn on_this_system_the_hide_microsoft_switch_shows_only_on_windows() {
        let mut bench = Bench::new();
        bench.availability = crate::availability::Availability::this_system();
        let words = bench.words();
        assert_eq!(words.iter().any(|x| x == "Hide Microsoft Services and Processes"), cfg!(windows), "{words:?}");
    }

    #[test]
    fn the_switches_of_a_missing_facility_are_hidden() {
        use crate::availability::{Availability, SystemFacility};
        let mut bench = Bench::new();
        bench.availability = Availability::everything_without(&[SystemFacility::MicrosoftSignatures, SystemFacility::ProcessEfficiency]);
        let words = bench.words();
        for w in ["Hide Microsoft Services and Processes", "Ask before applying Efficiency mode"] {
            assert!(!words.iter().any(|x| x == w), "{w:?} hidden: {words:?}");
        }
        assert!(words.iter().any(|x| x == "Highlight Process Updates"), "the others stay: {words:?}");
    }
    #[test]
    fn a_setting_changed_is_asked_of_the_app_as_a_change_from_the_settings_drawn() {
        let mut b = Bench::new();
        b.settings.dark = true;
        b.click("Appearance");
        let before = b.settings.clone();
        let mut expected = before.clone();
        expected.set_dark(false);
        assert_eq!(b.click("Light"), [Action::ChangeSettings(crate::settings::SettingsChange::new(&before, expected))]);
    }

    #[test]
    fn with_chinese_and_no_chinese_font_the_language_picker_says_so_in_english() {
        use crate::cjk_font::{set_status, Status};
        let missing = |words: &[String]| words.iter().any(|w| w.contains("No Chinese font was found on this system"));
        let mut b = Bench::new();
        b.click("Appearance");
        set_status(&b.ctx, Status::Missing);
        assert!(!missing(&b.words()), "English draws fine: no notice");
        crate::i18n::apply_choice("zh");
        let words = b.words();
        set_status(&b.ctx, Status::Loaded);
        let loaded = b.words();
        crate::i18n::apply_choice("");
        assert!(missing(&words), "{words:?}");
        assert!(!missing(&loaded), "a Chinese font found: no notice");
    }

    #[test]
    fn a_frame_with_nothing_changed_asks_nothing() {
        let mut b = Bench::new();
        b.words();
        assert!(b.frame(vec![]).1.is_empty());
    }

    #[test]
    fn reset_to_defaults_asks_for_the_defaults_and_keeps_the_add_on_choices() {
        let mut b = Bench::new();
        b.settings.fahrenheit = true;
        b.settings.addons = serde_json::json!({"disk-space": {"on": false}});
        let mut expected = Settings::default();
        expected.addons = b.settings.addons.clone();
        let before = b.settings.clone();
        assert_eq!(b.click("Reset to defaults"), [Action::ChangeSettings(crate::settings::SettingsChange::new(&before, expected))]);
    }

    #[test]
    fn manage_opens_add_ons_and_the_settings_crumb_leads_back() {
        let mut b = Bench::new();
        assert!(!b.page.showing_addons());
        b.click("Manage");
        assert!(b.page.showing_addons());
        let words = b.words();
        assert!(words.iter().any(|w| w == "Core, always on"), "{words:?}");
        assert!(!words.iter().any(|w| w == "Real-time update speed"));
        b.click("Settings");
        assert!(!b.page.showing_addons());
    }

    #[test]
    fn a_page_opened_on_add_ons_draws_them_without_a_click() {
        let mut b = Bench::new();
        b.page.open_addons(Some("disk-space"));
        let words = b.words();
        assert!(words.iter().any(|w| w == "Core, always on"), "{words:?}");
    }

    #[test]
    fn without_the_add_on_host_settings_draws_the_apps_own_categories() {
        let drawn = testing::draw(&mut SettingsPage::default(), &Settings::default(), &Snapshot::default());
        for w in ["General", "Appearance", "About & support", "Real-time update speed"] {
            assert!(drawn.texts.iter().any(|t| t == w), "{w:?} in {:?}", drawn.texts);
        }
        assert!(drawn.actions.is_empty());
    }

    /// The points of every polyline drawn, with its colour.
    fn lines(out: &egui::FullOutput) -> Vec<(usize, egui::Color32)> {
        crate::test_ui::flat_shapes(out)
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Path(p) => match p.stroke.color {
                    egui::epaint::ColorMode::Solid(c) => Some((p.points.len(), c)),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    #[test]
    fn appearance_shows_the_graph_colours_and_says_when_they_are_the_default() {
        use crate::settings::GraphColor;
        let mut b = Bench::new();
        b.click("Appearance");
        let words = b.words();
        for w in ["GRAPH COLOURS", "Your graph colours are the default palette", "CPU", "Memory", "Disk", "Network", "Figures and values", "CPU graph", "In the colour saved here"] {
            assert!(words.iter().any(|x| x == w), "{w:?} in {words:?}");
        }
        GraphColor::Cpu.get_mut(&mut b.settings)[0] ^= 0x40;
        let words = b.words();
        assert!(words.iter().any(|x| x == "Your graph colours differ from the default palette"), "{words:?}");
    }

    #[test]
    fn use_the_default_palette_everywhere_asks_the_app_for_the_original_colours() {
        use crate::settings::GraphColor;
        let mut b = Bench::new();
        *GraphColor::Cpu.get_mut(&mut b.settings) = [1, 2, 3];
        *GraphColor::Disk.get_mut(&mut b.settings) = [4, 5, 6];
        b.click("Appearance");
        let mut expected = b.settings.clone();
        for c in GraphColor::ALL {
            c.use_original(&mut expected);
        }
        let before = b.settings.clone();
        assert_eq!(b.click("Use the default palette everywhere"), [Action::ChangeSettings(crate::settings::SettingsChange::new(&before, expected))]);
    }

    #[test]
    fn use_default_on_one_graph_puts_back_only_its_colour() {
        use crate::settings::GraphColor;
        let mut b = Bench::new();
        *GraphColor::Cpu.get_mut(&mut b.settings) = [1, 2, 3];
        b.click("Appearance");
        let mut expected = b.settings.clone();
        GraphColor::Cpu.use_original(&mut expected);
        let before = b.settings.clone();
        assert_eq!(b.click("Use default"), [Action::ChangeSettings(crate::settings::SettingsChange::new(&before, expected))]);
    }

    #[test]
    fn the_cpu_preview_draws_the_cpu_history_in_the_colour_saved_here() {
        use crate::settings::GraphColor;
        let mut b = Bench::new();
        b.click("Appearance");
        *GraphColor::Cpu.get_mut(&mut b.settings) = [10, 20, 30];
        b.cpu = [10.0, 50.0, 90.0].into();
        assert!(lines(&b.frame(vec![]).0).contains(&(3, egui::Color32::from_rgb(10, 20, 30))), "three samples in the saved colour");
        b.cpu.clear();
        assert!(!lines(&b.frame(vec![]).0).iter().any(|l| l.1 == egui::Color32::from_rgb(10, 20, 30)), "no history, no line");
    }

    #[test]
    fn find_a_setting_finds_a_graph_colour() {
        let mut b = Bench::new();
        b.page.query = "memory".into();
        let words = b.words();
        assert!(words.iter().any(|x| x == "Memory"), "{words:?}");
        assert!(!words.iter().any(|x| x == "GRAPH COLOURS"), "group headings hide while searching: {words:?}");
    }

    #[test]
    fn each_graph_colour_row_is_marked_with_the_colour_saved_here() {
        use crate::settings::GraphColor;
        let mut b = Bench::new();
        b.click("Appearance");
        *GraphColor::Memory.get_mut(&mut b.settings) = [11, 22, 33];
        let out = b.frame(vec![]).0;
        let marks: Vec<egui::Rect> = crate::test_ui::flat_shapes(&out)
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Rect(r) if r.fill == egui::Color32::from_rgb(11, 22, 33) => Some(r.rect),
                _ => None,
            })
            .collect();
        assert!(marks.iter().any(|r| r.width() <= 4.5 && r.height() >= 20.0), "a thin bar in the saved colour: {marks:?}");
    }
}
