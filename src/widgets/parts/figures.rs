//! Benchmarks' parts: figure cards, the accent rail and the alert banner.

use super::*;

// ---- Design A figure cards and accent rail (#136) ----
// Benchmarks' parts (board P15): the secondary button, the progress line,
// the bullet bar and its legend, the run sparkline, the figure card, the
// accent rail and the alert banner.

/// A secondary action: strong words on the control fill in a control-line
/// outline, 34 high ("Run All Benchmarks", "Cancel").
pub fn secondary_button(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    outlined_button(ui, label, Outlined::Secondary, enabled)
}

/// A thin (4 px) progress line across the width: the `hover` track, filled
/// to `fraction` in `color`.
pub fn progress_line(ui: &mut Ui, fraction: f32, color: Color32) {
    let t = theme::of_ui(ui);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(2), t.hover);
    let fill = egui::Rect::from_min_max(r.min, Pos2::new(r.left() + r.width() * fraction.clamp(0.0, 1.0), r.bottom()));
    p.rect_filled(fill, CornerRadius::same(2), color);
}

/// A bullet bar: a 10 px `hover` track filled to `fill` (0..1) in `color`,
/// a solid `text` tick at `reference` and a dashed `soft` one at `best`
/// (both 0..1).
pub fn bullet_bar(ui: &mut Ui, width: f32, fill: f32, color: Color32, reference: Option<f32>, best: Option<f32>) {
    let t = theme::of_ui(ui);
    let (r, _) = ui.allocate_exact_size(vec2(width, 18.0), egui::Sense::hover());
    let track = egui::Rect::from_center_size(r.center(), vec2(width, 10.0));
    let p = ui.painter();
    p.rect_filled(track, CornerRadius::same(2), t.hover);
    let bar = egui::Rect::from_min_max(track.min, Pos2::new(track.left() + track.width() * fill.clamp(0.0, 1.0), track.bottom()));
    p.rect_filled(bar, CornerRadius::same(2), color);
    let x = |f: f32| track.left() + track.width() * f.clamp(0.0, 1.0);
    if let Some(b) = best {
        let mut y = track.top() - 3.0;
        while y < track.bottom() + 3.0 {
            let dash = egui::Rect::from_min_max(Pos2::new(x(b) - 1.0, y), Pos2::new(x(b) + 1.0, (y + 3.0).min(track.bottom() + 3.0)));
            p.rect_filled(dash, CornerRadius::ZERO, t.soft);
            y += 5.0;
        }
    }
    if let Some(m) = reference {
        p.rect_filled(egui::Rect::from_min_max(Pos2::new(x(m) - 1.0, r.top()), Pos2::new(x(m) + 1.0, r.bottom())), CornerRadius::ZERO, t.text);
    }
}

/// One entry of a bar's legend: a short swatch in `color`, then `text` in
/// the label grey.
pub fn legend_item(ui: &mut Ui, text: &str, color: Color32) {
    let t = theme::of_ui(ui);
    let (r, _) = ui.allocate_exact_size(vec2(8.0, 12.0), egui::Sense::hover());
    ui.painter().rect_filled(egui::Rect::from_center_size(r.center(), vec2(8.0, 2.0)), CornerRadius::ZERO, color);
    ui.label(RichText::new(text).size(11.5).color(t.label));
}

/// Where a run sparkline's points sit in `rect` (4 px inset): oldest on the
/// left, the lowest value at the bottom and the highest at the top; a flat
/// run sits in the middle; fewer than two values draw nothing.
pub fn spark_points(values: &[f64], rect: egui::Rect) -> Vec<Pos2> {
    if values.len() < 2 {
        return Vec::new();
    }
    let inner = rect.shrink(4.0);
    let (lo, hi) = values.iter().fold((f64::MAX, f64::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    let step = inner.width() / (values.len() - 1) as f32;
    values
        .iter()
        .enumerate()
        .map(|(k, &v)| {
            let f = if hi > lo { ((v - lo) / (hi - lo)) as f32 } else { 0.5 };
            Pos2::new(inner.left() + k as f32 * step, inner.bottom() - f * inner.height())
        })
        .collect()
}

/// A small line of the last runs (`values`, oldest first) with a dot on the newest.
pub fn run_sparkline(ui: &mut Ui, size: egui::Vec2, values: &[f64], color: Color32) {
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let pts = spark_points(values, rect);
    let Some(&last) = pts.last() else { return };
    let p = ui.painter();
    p.add(egui::Shape::line(pts, Stroke::new(1.6, color)));
    p.circle_filled(last, 2.8, color);
}

/// What a [`figure_card`] shows at its top.
pub struct FigureCard<'a> {
    /// "Single core", after a dot in `color`.
    pub label: &'a str,
    pub color: Color32,
    /// "Score 102" (and its colour) on the right.
    pub score: Option<(String, Color32)>,
    /// The big number, in the display face, and its unit after it.
    pub value: String,
    pub unit: &'a str,
    pub value_color: Color32,
}

/// Design A's big-number card (panel fill, line border): the label in
/// `soft` with a coloured dot and the score on the right, the value large
/// in the display face with its unit in `label` grey, then `add` (bar,
/// legend, sparkline).
pub fn figure_card(ui: &mut Ui, width: f32, card: &FigureCard, add: impl FnOnce(&mut Ui)) {
    let t = theme::of_ui(ui);
    egui::Frame::new()
        .fill(t.panel)
        .stroke(Stroke::new(1.0, t.line))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin { left: 20, right: 20, top: 18, bottom: 16 })
        .show(ui, |ui| {
            ui.set_width(width - 42.0);
            ui.vertical(|ui| figure_card_body(ui, &t, card, add));
        });
}

/// The inside of a [`figure_card`], top to bottom.
fn figure_card_body(ui: &mut Ui, t: &Theme, card: &FigureCard, add: impl FnOnce(&mut Ui)) {
    ui.spacing_mut().item_spacing.y = 10.0;
    ui.horizontal(|ui| {
        crate::widgets::dot(ui, card.color);
        ui.label(RichText::new(card.label).size(13.0).color(t.soft));
        if let Some((text, color)) = &card.score {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(text).size(12.0).color(*color));
            });
        }
    });
    // The value and its unit on one baseline; a missing value ("—") in the
    // body face, which draws the dash stronger than the display face.
    let font = if card.value.chars().any(|c| c.is_ascii_digit()) { crate::widgets::display_font(ui, 38.0) } else { FontId::proportional(38.0) };
    let value = ui.painter().layout_no_wrap(card.value.clone(), font, card.value_color);
    let unit = ui.painter().layout_no_wrap(card.unit.to_string(), FontId::proportional(14.0), t.label);
    let baseline = |g: &egui::Galley| g.rows.first().and_then(|r| r.glyphs.first()).map_or(g.size().y, |gl| gl.pos.y);
    let drop = baseline(&value) - baseline(&unit);
    let (rect, _) = ui.allocate_exact_size(vec2(value.size().x + 8.0 + unit.size().x, value.size().y.max(drop + unit.size().y)), egui::Sense::hover());
    let unit_at = Pos2::new(rect.left() + value.size().x + 8.0, rect.top() + drop);
    ui.painter().galley(rect.min, value, card.value_color);
    ui.painter().galley(unit_at, unit, t.label);
    add(ui);
}

/// One entry of Design A's accent rail: its name (and a small `tag`), a
/// score on the right in the display face, and a status line under them;
/// the selected one has the [`rail_fill`] and a 3 px `link` bar on its left.
pub struct RailItem<'a> {
    pub name: &'a str,
    pub tag: Option<&'a str>,
    pub score: Option<(String, Color32)>,
    pub status: &'a str,
    pub status_color: Color32,
}

/// The fill of the selected rail entry: the selection colour, a quiet mint
/// in both modes.
pub fn rail_fill(t: &Theme) -> Color32 {
    t.selected
}

/// Draws a [`RailItem`] across the width; click or keyboard selects it.
pub fn rail_item(ui: &mut Ui, item: &RailItem, selected: bool) -> Response {
    let t = theme::of_ui(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, item.name));
    let p = ui.painter();
    let fill = if selected {
        rail_fill(&t)
    } else if resp.hovered() {
        t.hover
    } else {
        Color32::TRANSPARENT
    };
    p.rect_filled(rect, CornerRadius::same(6), fill);
    if selected {
        let bar = egui::Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 10.0), Pos2::new(rect.left() + 3.0, rect.bottom() - 10.0));
        p.rect_filled(bar, CornerRadius::same(2), t.link);
    }
    if resp.has_focus() {
        p.rect_stroke(rect.shrink(1.0), CornerRadius::same(6), Stroke::new(2.0, t.link), egui::StrokeKind::Inside);
    }
    let left = rect.left() + 16.0;
    let name = p.layout_no_wrap(item.name.to_string(), FontId::proportional(13.5), t.text);
    let name_w = name.size().x;
    p.galley(Pos2::new(left, rect.top() + 9.0), name, t.text);
    if let Some(tag) = item.tag {
        p.text(Pos2::new(left + name_w + 6.0, rect.top() + 11.0), egui::Align2::LEFT_TOP, tag, FontId::proportional(11.0), t.label);
    }
    if let Some((score, color)) = &item.score {
        p.text(Pos2::new(rect.right() - 14.0, rect.top() + 10.0), egui::Align2::RIGHT_TOP, score, crate::widgets::display_font(ui, 14.0), *color);
    }
    let status = crate::widgets::fitted(ui, item.status, 12.0, item.status_color, false, rect.width() - 30.0);
    ui.painter().galley(Pos2::new(left, rect.top() + 31.0), status, item.status_color);
    resp
}

/// The alert banner across the page: something is wrong with every result
/// ("!" and the words in `alert_note_text` on the `alert_note`, a
/// `destructive_line` border).
pub fn alert_banner(ui: &mut Ui, text: &str) {
    let t = theme::of_ui(ui);
    egui::Frame::new()
        .fill(t.alert_note)
        .stroke(Stroke::new(1.0, t.destructive_line))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(14, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                crate::widgets::icons::draw_glyph(ui.painter(), r.center(), 15.0, "warning", crate::widgets::icons::Ink::Theme);
                ui.add(egui::Label::new(RichText::new(text).color(t.alert_note_text)).wrap());
            });
        });
}
