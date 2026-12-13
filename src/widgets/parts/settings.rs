//! Design A settings parts: the switch, the segmented choice, the Settings search,
//! the setting rows, cards, categories, tags and panels.

use super::*;

// ---- Design A settings parts (#133) ----
//
// The controls of Settings and Settings › Add-ons: the switch, the
// segmented choice, a setting's row, a small tag and a plain panel.

/// Size of a switch.
pub const SWITCH_SIZE: egui::Vec2 = egui::Vec2::new(40.0, 20.0);

/// An on/off switch: the primary blue with a light knob on the right when
/// on, an outline with a grey knob on the left when off. The caller flips
/// its state on `clicked()`; a disabled switch only shows it.
pub fn switch(ui: &mut Ui, on: bool, enabled: bool) -> Response {
    let t = theme::of_ui(ui);
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(SWITCH_SIZE, sense);
    let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.5) };
    let (fill, line, knob) = if on { (t.primary, t.primary, t.on_primary) } else { (Color32::TRANSPARENT, t.label, t.label) };
    let p = ui.painter();
    p.rect(rect, CornerRadius::same(10), fade(fill), Stroke::new(1.0, fade(line)), egui::StrokeKind::Inside);
    let x = if on { rect.right() - 10.0 } else { rect.left() + 10.0 };
    p.circle_filled(Pos2::new(x, rect.center().y), 7.0, fade(knob));
    if resp.has_focus() {
        p.rect_stroke(rect.expand(2.0), CornerRadius::same(12), Stroke::new(1.5, t.link), egui::StrokeKind::Outside);
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, on, crate::i18n::t(if on { "shell.switch.on" } else { "shell.switch.off" })));
    if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }
}

/// A choice between a few options in one framed row ("Dark", "Light"),
/// the chosen one (`selected`) in the selection blue: a
/// [`ScopeGroup::choice`]. The page keeps the choice: it changes it when
/// `clicked` is set.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, selected: T, items: &[(T, &str)]) -> Scopes<T> {
    ScopeGroup::choice(selected, items).show(ui)
}

// ---- The Settings search ----
//
// Settings › General keeps what the user typed in "Find a setting" here, so
// every setting row (the app's and the add-ons') can hide itself when it
// does not match, and a card can tell how many of its rows it showed.

/// The Settings search: the lowercased query, the rows a card showed so
/// far, and whether the last row was shown (its note follows it).
#[derive(Clone, Default)]
struct SettingsFilter {
    query: String,
    shown: usize,
    last_shown: bool,
}

fn filter_id() -> egui::Id {
    egui::Id::new("settings-filter")
}

fn settings_filter(ui: &Ui) -> SettingsFilter {
    ui.ctx().data(|d| d.get_temp::<SettingsFilter>(filter_id())).unwrap_or_default()
}

fn edit_filter(ui: &Ui, edit: impl FnOnce(&mut SettingsFilter)) {
    ui.ctx().data_mut(|d| edit(d.get_temp_mut_or_default::<SettingsFilter>(filter_id())));
}

/// Sets what "Find a setting" holds; an empty `query` shows every row.
/// Settings sets it each frame, before drawing its cards.
pub fn set_settings_query(ui: &Ui, query: &str) {
    let query = query.trim().to_lowercase();
    edit_filter(ui, |f| f.query = query);
}

/// Whether a search is on (rows hide, group headings hide).
pub fn settings_searching(ui: &Ui) -> bool {
    !settings_filter(ui).query.is_empty()
}

/// Whether a setting named `name` (explained by `sub`) matches `query`
/// (lowercase): its name or its explaining line holds it.
pub fn setting_matches(query: &str, name: &str, sub: Option<&str>) -> bool {
    query.is_empty() || name.to_lowercase().contains(query) || sub.is_some_and(|s| s.to_lowercase().contains(query))
}

/// Notes the row `name` and says whether it is shown.
fn note_row(ui: &Ui, name: &str, sub: Option<&str>) -> bool {
    let mut shown = false;
    edit_filter(ui, |f| {
        shown = setting_matches(&f.query, name, sub);
        f.last_shown = shown;
        if shown {
            f.shown += 1;
        }
    });
    shown
}

// ---- Settings rows ----

/// Room left of a row that depends on the one above it.
const SUB_SETTING_INDENT: f32 = 18.0;

/// One setting: a line above it, its name and, under it, its explaining
/// line on the left, its control (`add`, laid out right to left) on the
/// right. `None` when the Settings search hides it.
pub fn setting_row<R>(ui: &mut Ui, name: &str, sub: Option<&str>, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    setting_row_at(ui, 0.0, None, name, sub, add)
}

/// A setting that depends on the one above it (drawn indented).
pub fn sub_setting_row<R>(ui: &mut Ui, name: &str, sub: Option<&str>, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    setting_row_at(ui, SUB_SETTING_INDENT, None, name, sub, add)
}

/// A setting whose words start with a thin bar in `mark` (the colour it
/// sets, e.g. a graph's in Settings › Appearance).
pub fn marked_setting_row<R>(ui: &mut Ui, mark: Color32, name: &str, sub: Option<&str>, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    setting_row_at(ui, 0.0, Some(mark), name, sub, add)
}

/// Width of a marked row's bar, and the room after it.
const ROW_MARK: (f32, f32) = (4.0, 10.0);

fn setting_row_at<R>(ui: &mut Ui, indent: f32, mark: Option<Color32>, name: &str, sub: Option<&str>, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    if !note_row(ui, name, sub) {
        return None;
    }
    let t = theme::of_ui(ui);
    let top = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), top, Stroke::new(1.0, t.hover));
    let inner = egui::Frame::new()
        .inner_margin(egui::Margin { left: indent as i8, right: 0, top: 9, bottom: 9 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_min_height(28.0);
                let control_w = 300.0_f32.min(ui.available_width() * 0.5);
                let mut words_w = (ui.available_width() - control_w - 16.0).max(80.0);
                if let Some(mark) = mark {
                    let (bar, _) = ui.allocate_exact_size(vec2(ROW_MARK.0, 30.0), egui::Sense::hover());
                    ui.painter().rect_filled(bar, 2.0, mark);
                    ui.add_space(ROW_MARK.1 - ui.spacing().item_spacing.x);
                    words_w = (words_w - ROW_MARK.0 - ROW_MARK.1).max(80.0);
                }
                ui.vertical(|ui| {
                    ui.set_width(words_w);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(egui::Label::new(RichText::new(name).font(t.fonts.row.clone()).color(t.text)).wrap());
                    if let Some(sub) = sub {
                        ui.add(egui::Label::new(RichText::new(sub).font(t.fonts.label.clone()).color(t.faint)).wrap());
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add).inner
            })
            .inner
        })
        .inner;
    Some(inner)
}

/// A setting with an on/off switch ("On" or "Off" beside it). Returns
/// whether the user flipped `on`.
pub fn setting_switch(ui: &mut Ui, name: &str, sub: Option<&str>, on: &mut bool) -> bool {
    setting_row(ui, name, sub, |ui| switch_with_state(ui, on)).unwrap_or(false)
}

/// [`setting_switch`] for a setting that depends on the one above it.
pub fn sub_setting_switch(ui: &mut Ui, name: &str, sub: Option<&str>, on: &mut bool) -> bool {
    sub_setting_row(ui, name, sub, |ui| switch_with_state(ui, on)).unwrap_or(false)
}

fn switch_with_state(ui: &mut Ui, on: &mut bool) -> bool {
    let t = theme::of_ui(ui);
    let flipped = switch(ui, *on, ui.is_enabled()).clicked();
    if flipped {
        *on = !*on;
    }
    ui.label(RichText::new(if *on { "On" } else { "Off" }).font(t.fonts.label.clone()).color(t.soft));
    flipped
}

/// A setting with a number: "−", the value (drag or type it), "+" and
/// its unit. Returns whether `value` changed; it stays in `range`.
pub fn setting_number<N: egui::emath::Numeric>(ui: &mut Ui, name: &str, sub: Option<&str>, value: &mut N, range: std::ops::RangeInclusive<N>, unit: &str) -> bool {
    setting_row(ui, name, sub, |ui| number_stepper(ui, value, range, unit)).unwrap_or(false)
}

/// [`setting_number`] for a setting that depends on the one above it.
pub fn sub_setting_number<N: egui::emath::Numeric>(ui: &mut Ui, name: &str, sub: Option<&str>, value: &mut N, range: std::ops::RangeInclusive<N>, unit: &str) -> bool {
    sub_setting_row(ui, name, sub, |ui| number_stepper(ui, value, range, unit)).unwrap_or(false)
}

/// Laid out right to left: the unit, then "+", the value and "−".
fn number_stepper<N: egui::emath::Numeric>(ui: &mut Ui, value: &mut N, range: std::ops::RangeInclusive<N>, unit: &str) -> bool {
    let t = theme::of_ui(ui);
    let (lo, hi) = (range.start().to_f64(), range.end().to_f64());
    let before = value.to_f64();
    ui.add_sized(vec2(44.0, 20.0), egui::Label::new(RichText::new(unit).font(t.fonts.label.clone()).color(t.label)));
    // A square button showing the "plus" or "minus" glyph (faded at a limit).
    let step = |ui: &mut Ui, glyph: &str, hint: &str, enabled: bool| {
        let resp = ui.add_enabled(enabled, egui::Button::new("").min_size(vec2(28.0, 28.0))).on_hover_text(hint);
        let ink = if enabled { crate::widgets::icons::Ink::Theme } else { crate::widgets::icons::Ink::Faded };
        crate::widgets::icons::draw_glyph(ui.painter(), resp.rect.center(), 12.0, glyph, ink);
        resp.clicked()
    };
    let mut now = before;
    ui.spacing_mut().item_spacing.x = 2.0;
    if step(ui, "plus", "More", now < hi) {
        now = (now + 1.0).min(hi);
    }
    let mut shown = N::from_f64(now);
    ui.add_sized(vec2(48.0, 28.0), egui::DragValue::new(&mut shown).range(range.clone()));
    now = shown.to_f64();
    if step(ui, "minus", "Less", now > lo) {
        now = (now - 1.0).max(lo);
    }
    *value = N::from_f64(now);
    now != before
}

/// What the user asked of a folder setting.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FolderAct {
    None,
    Choose,
    Reset,
}

/// A folder setting: "Choose…" and, when given, its reset button
/// (`reset`: its label and whether a folder of the user's is set, else it
/// is greyed), with the folder shown in a box under the row. `enabled`
/// greys both buttons (e.g. while a test runs).
pub fn setting_folder(ui: &mut Ui, name: &str, sub: Option<&str>, folder: &str, reset: Option<(&str, bool)>, enabled: bool) -> FolderAct {
    let Some(act) = setting_row(ui, name, sub, |ui| {
        let mut act = FolderAct::None;
        if let Some((label, custom)) = reset {
            if outline_button(ui, label, enabled && custom).clicked() {
                act = FolderAct::Reset;
            }
        }
        if outline_button(ui, "Choose\u{2026}", enabled).clicked() {
            act = FolderAct::Choose;
        }
        act
    }) else {
        return FolderAct::None;
    };
    let t = theme::of_ui(ui);
    egui::Frame::new()
        .fill(t.page)
        .stroke(Stroke::new(1.0, t.line))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(folder).font(FontId::monospace(12.0)).color(t.soft)).truncate()).on_hover_text(folder);
        });
    ui.add_space(9.0);
    act
}

/// A setting with a drop-down list: `current` shown, `add` fills it.
pub fn setting_combo(ui: &mut Ui, id: &str, name: &str, sub: Option<&str>, current: &str, add: impl FnOnce(&mut Ui)) {
    setting_row(ui, name, sub, |ui| {
        egui::ComboBox::from_id_salt(id).selected_text(current).width(220.0).show_ui(ui, add);
    });
}

/// A warm note under the setting drawn just before it (hidden with it).
pub fn setting_note(ui: &mut Ui, text: &str) {
    if settings_filter(ui).last_shown {
        warm_note(ui, text);
        ui.add_space(9.0);
    }
}

/// A group of settings' heading ("UNITS"), small and in capitals; hidden
/// while searching, where rows show without their groups.
pub fn group_heading(ui: &mut Ui, title: &str) {
    if settings_searching(ui) {
        return;
    }
    let t = theme::of_ui(ui);
    ui.add_space(12.0);
    ui.label(RichText::new(title.to_uppercase()).font(FontId::new(11.5, theme::semibold())).color(t.label).extra_letter_spacing(0.6));
    ui.add_space(2.0);
}

/// What a Settings card reports.
#[derive(Clone, Copy, Default, Debug)]
pub struct CardShown {
    /// The rows it showed (all of them unless a search is on).
    pub rows: usize,
    /// Its "Open …" link was clicked.
    pub open: bool,
}

/// A Settings card: `title` in the display face, `blurb` under it, an
/// "Open …" link (`open`) on the right, then `add`'s rows. While searching
/// the card shows only its title and the rows that match, and nothing at
/// all when none does.
pub fn settings_card(ui: &mut Ui, title: &str, blurb: &str, open: Option<&str>, add: impl FnOnce(&mut Ui)) -> CardShown {
    let t = theme::of_ui(ui);
    let searching = settings_searching(ui);
    edit_filter(ui, |f| {
        f.shown = 0;
        f.last_shown = false;
    });
    let frame = egui::Frame::new()
        .fill(t.panel)
        .stroke(Stroke::new(1.0, t.line))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin { left: 20, right: 20, top: 18, bottom: 10 });
    let mut prepared = frame.begin(ui);
    let mut clicked = false;
    {
        let ui = &mut prepared.content_ui;
        ui.set_width(ui.available_width());
        let face = FontId::new(17.0, theme::display());
        if searching {
            // Painted only when a row matches: a placeholder until then.
            let galley = ui.painter().layout_no_wrap(title.to_string(), face, t.text);
            let (rect, _) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
            let slot = ui.painter().add(egui::Shape::Noop);
            add(ui);
            if settings_filter(ui).shown > 0 {
                ui.painter().set(slot, egui::Shape::galley(rect.min, galley, t.text));
            }
        } else {
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).font(face).color(t.text));
                if let Some(label) = open {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        clicked = link_button(ui, label).clicked();
                    });
                }
            });
            ui.add(egui::Label::new(RichText::new(blurb).font(t.fonts.label.clone()).color(t.label)).wrap());
            add(ui);
        }
    }
    let rows = settings_filter(ui).shown;
    if !searching || rows > 0 {
        prepared.end(ui);
        ui.add_space(14.0);
    }
    CardShown { rows, open: clicked }
}

/// One entry of the Settings category list: its name, a count of matching
/// settings on the right while searching (`count`), in the selection
/// colour when `selected`, faded when `dim`.
pub fn settings_category(ui: &mut Ui, name: &str, count: Option<usize>, selected: bool, dim: bool) -> Response {
    let t = theme::of_ui(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), egui::Sense::click());
    let p = ui.painter();
    let fill = if selected {
        t.selected
    } else if resp.hovered() {
        t.hover
    } else {
        Color32::TRANSPARENT
    };
    p.rect_filled(rect, CornerRadius::same(5), fill);
    let fade = |c: Color32| if dim { c.gamma_multiply(0.45) } else { c };
    let ink = if selected { t.on_selected } else { t.soft };
    p.text(Pos2::new(rect.left() + 12.0, rect.center().y), egui::Align2::LEFT_CENTER, name, t.fonts.row.clone(), fade(ink));
    if let Some(n) = count {
        let ink = if selected { t.selected_sub } else { t.faint };
        p.text(Pos2::new(rect.right() - 12.0, rect.center().y), egui::Align2::RIGHT_CENTER, n.to_string(), t.fonts.label.clone(), fade(ink));
    }
    if resp.has_focus() {
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.5, t.link), egui::StrokeKind::Inside);
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, name));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A small heading of the Settings category list ("App", "Add-ons").
pub fn category_heading(ui: &mut Ui, text: &str) {
    let t = theme::of_ui(ui);
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.label(RichText::new(text).font(FontId::proportional(11.5)).color(t.faint));
    });
}

/// A small rounded tag ("Free", "Paid") in `ink` on `fill`.
pub fn tag(ui: &mut Ui, text: &str, fill: Color32, ink: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(11.5), ink);
    let pad = vec2(8.0, 3.0);
    let (r, resp) = ui.allocate_exact_size(galley.size() + pad * 2.0, egui::Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::same(10), fill);
    ui.painter().galley(r.min + pad, galley, ink);
    resp
}

/// A plain panel (panel fill, line, rounded) around `add`, as wide as the
/// space given.
pub fn panel<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = theme::of_ui(ui);
    egui::Frame::new()
        .fill(t.panel)
        .stroke(Stroke::new(1.0, t.line))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A two-column list of facts: label-coloured names, then their values
/// (`add` draws each value).
pub fn facts(ui: &mut Ui, names: &[&str], mut add: impl FnMut(&mut Ui, usize)) {
    let t = theme::of_ui(ui);
    ui.spacing_mut().item_spacing.y = 7.0;
    for (i, name) in names.iter().enumerate() {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.allocate_ui_with_layout(vec2(100.0, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(100.0);
                ui.label(RichText::new(*name).color(t.label));
            });
            ui.vertical(|ui| {
                ui.horizontal_wrapped(|ui| add(ui, i));
            });
        });
    }
}
