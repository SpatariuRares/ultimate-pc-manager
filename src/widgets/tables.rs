//! Design A notes, row buttons, tables, group titles, output box and key values.

use super::*;

// ------------------------------------------- Design A notes, row buttons and tables

/// What a [`note`] tells: plain information, something to weigh, a problem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Warm,
    Bad,
}

/// The fill and the text colour of a note in `tone`, from the theme's
/// neutral, warm and alert note tokens.
fn note_colors(t: &Theme, tone: Tone) -> (Color32, Color32) {
    match tone {
        Tone::Neutral => (t.neutral_note, t.neutral_note_text),
        Tone::Warm => (t.warm_note, t.warm_note_text),
        Tone::Bad => (t.alert_note, t.alert_note_text),
    }
}

/// Design A's note: a rounded box across the width in `tone`'s fill,
/// holding `add` (its text in the tone's colour). For a note of words
/// only see [`note_text`] (and [`parts::warm_note`], [`parts::neutral_note`]).
pub fn note<R>(ui: &mut Ui, tone: Tone, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (fill, ink) = note_colors(&theme::of_ui(ui), tone);
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.visuals_mut().override_text_color = Some(ink);
            add(ui)
        })
        .inner
}

/// A [`note`] holding only `text`, wrapped.
pub fn note_text(ui: &mut Ui, tone: Tone, text: &str) {
    note(ui, tone, |ui| {
        ui.add(egui::Label::new(RichText::new(text).size(13.0)).wrap());
    });
}

/// A small button of a table row (24 points tall), outlined in the
/// theme's control line.
pub fn row_button(ui: &mut Ui, text: &str, enabled: bool) -> egui::Response {
    let t = theme::of_ui(ui);
    let ink = if enabled { t.text } else { t.faint };
    let b = egui::Button::new(RichText::new(text).size(12.0).color(ink)).fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0, t.control_line)).corner_radius(CornerRadius::same(4)).min_size(vec2(0.0, 24.0));
    ui.add_enabled(enabled, b)
}

/// A destructive [`row_button`]: red words in the destructive outline (the
/// row-sized [`parts::destructive_button`]).
pub fn row_danger_button(ui: &mut Ui, text: &str, enabled: bool) -> egui::Response {
    let t = theme::of_ui(ui);
    let ink = if enabled { t.red } else { t.faint };
    let b = egui::Button::new(RichText::new(text).size(12.0).color(ink)).fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0, t.destructive_line)).corner_radius(CornerRadius::same(4)).min_size(vec2(0.0, 24.0));
    ui.add_enabled(enabled, b)
}

/// The width of a column of a [`table_line`]: points, or a share of what
/// the fixed columns leave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Col {
    Px(f32),
    Share(f32),
}

/// The space between two columns of a [`table_line`].
pub const TABLE_GAP: f32 = 12.0;

/// The space before the first and after the last column.
pub const TABLE_PAD: f32 = 12.0;

/// The widths of `cols` across `width`, [`TABLE_GAP`] apart inside
/// [`TABLE_PAD`] on both sides; shares never go below zero.
pub fn col_widths(width: f32, cols: &[Col]) -> Vec<f32> {
    let fixed: f32 = cols.iter().map(|c| if let Col::Px(w) = c { *w } else { 0.0 }).sum();
    let shares: f32 = cols.iter().map(|c| if let Col::Share(s) = c { *s } else { 0.0 }).sum();
    let gaps = TABLE_GAP * cols.len().saturating_sub(1) as f32;
    let left = (width - 2.0 * TABLE_PAD - fixed - gaps).max(0.0);
    cols.iter()
        .map(|c| match c {
            Col::Px(w) => *w,
            Col::Share(s) if shares > 0.0 => left * s / shares,
            Col::Share(_) => 0.0,
        })
        .collect()
}

/// Design A's table line across the width, `height` tall: a heading
/// (`header`, its rule in the line colour) or a row that can be clicked,
/// filled while `selected` or under the pointer ([`parts::row_fill`]).
/// `cell(i, ui)` draws column `i` (left to right, centred, clipped to the
/// column). Returns the line's response.
pub fn table_line(ui: &mut Ui, cols: &[Col], height: f32, header: bool, selected: bool, mut cell: impl FnMut(usize, &mut Ui)) -> egui::Response {
    let t = theme::of_ui(ui);
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), if header { Sense::hover() } else { Sense::click() });
    if !header {
        parts::row_fill(ui.painter(), rect, selected, resp.hovered());
    }
    let rule = if header { t.line } else { t.hover };
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, rule));
    let mut x = rect.left() + TABLE_PAD;
    for (i, w) in col_widths(width, cols).into_iter().enumerate() {
        let r = Rect::from_min_size(Pos2::new(x, rect.top()), vec2(w, height));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)));
        child.set_clip_rect(r.intersect(ui.clip_rect()));
        if selected {
            child.visuals_mut().override_text_color = Some(t.on_selected);
        }
        cell(i, &mut child);
        x += w + TABLE_GAP;
    }
    resp
}

/// The title of a group of rows: its words, then its count in the label
/// colour.
pub fn group_title(ui: &mut Ui, title: &str, count: &str) {
    let t = theme::of_ui(ui);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(TABLE_PAD);
        ui.label(RichText::new(title).font(t.fonts.group_heading.clone()).color(t.text));
        ui.label(RichText::new(count).size(13.0).color(t.label));
    });
}

/// A program's output: monospaced lines in the theme's well, wrapped.
pub fn output_box(ui: &mut Ui, text: &str) {
    let t = theme::of_ui(ui);
    egui::Frame::new().fill(t.well).stroke(Stroke::new(1.0, t.well_line)).corner_radius(CornerRadius::same(5)).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(text).monospace().size(11.5).color(t.soft)).wrap());
    });
}

/// Pairs of a key (in the label colour) and its value, a line each.
pub fn key_values(ui: &mut Ui, id: &str, rows: Vec<(&str, RichText)>) {
    let t = theme::of_ui(ui);
    egui::Grid::new(id).num_columns(2).min_col_width(96.0).spacing(vec2(12.0, 8.0)).show(ui, |ui| {
        for (key, value) in rows {
            ui.label(RichText::new(key).color(t.label));
            ui.add(egui::Label::new(value).wrap());
            ui.end_row();
        }
    });
}
