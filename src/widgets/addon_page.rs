//! Helpers shared by the add-on pages: line icons, dates, versions, separators,
//! tick boxes, the requirement icons and the strip.

use super::*;

// ------------------------------------------- shared by the add-on pages

/// "yyyy-mm-dd" → (year, month, day).
pub fn parse_date(s: &str) -> Option<(i64, u32, u32)> {
    let mut it = s.split('-');
    Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?))
}

/// "2026-07-22" → "22 July 2026".
pub fn long_date(s: &str) -> String {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    match parse_date(s) {
        Some((y, m, d)) if (1..=12).contains(&m) => format!("{d} {} {y}", MONTHS[m as usize - 1]),
        _ => s.to_string(),
    }
}

/// "17:52:36" → "17:52".
pub fn short_time(t: &str) -> String {
    t.rsplit_once(':').filter(|(h, _)| h.contains(':')).map(|(h, _)| h.to_string()).unwrap_or_else(|| t.to_string())
}

/// Version text split at the first part that differs from `other`:
/// (same start, changed rest).
pub fn split_version(v: &str, other: &str) -> (String, String) {
    let a: Vec<&str> = v.split('.').collect();
    let b: Vec<&str> = other.split('.').collect();
    let same = a.iter().zip(b.iter()).take_while(|(x, y)| x == y).count();
    if same == 0 {
        return (String::new(), v.to_string());
    }
    let head = a[..same].join(".") + ".";
    let tail = a[same..].join(".");
    if tail.is_empty() { (String::new(), v.to_string()) } else { (head, tail) }
}

/// A thin full-width rule.
pub fn separator(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.0, theme::of_ui(ui).line), StrokeKind::Inside);
}

/// The open / closed mark of a row that expands: the "chevron-down" glyph
/// when `open`, else "chevron-right" (trees, accounts).
pub fn disclosure(p: &egui::Painter, c: Pos2, open: bool) {
    let name = if open { "chevron-down" } else { "chevron-right" };
    icons::draw_glyph(p, c, 11.0, name, icons::Ink::Theme);
}

/// The separator between the parts of a path ("Settings › Add-ons"): the
/// "chevron-right" glyph, small.
pub fn crumb_separator(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
    icons::draw_glyph(ui.painter(), r.center(), 9.0, "chevron-right", icons::Ink::Theme);
}

/// A check mark (the "done" glyph) centred on `c`.
pub fn tick(p: &egui::Painter, c: Pos2) {
    icons::draw_glyph(p, c, 14.0, "done", icons::Ink::Theme);
}

/// A tick box drawn at `rect` inside a list row, clickable on its own (the
/// row under it keeps the rest of the click). `on` is the current state.
pub fn tick_box(ui: &mut Ui, rect: Rect, id: egui::Id, on: bool) -> egui::Response {
    let t = theme::of_ui(ui);
    let resp = ui.interact(rect, id, Sense::click());
    let side = Rect::from_center_size(rect.center(), vec2(16.0, 16.0));
    let (fill, line) = if on { (t.primary, t.primary) } else { (Color32::TRANSPARENT, t.control_line) };
    ui.painter().rect(side, CornerRadius::same(3), fill, Stroke::new(1.0, line), StrokeKind::Inside);
    if on {
        icons::draw_glyph(ui.painter(), side.center(), 14.0, "done", icons::Ink::On(t.on_primary));
    }
    resp
}

// ------------------------------------------- requirement icons

/// The icon of a requirement: the UAC shield (administrator rights), a
/// globe (internet) or a terminal (an external program).
pub fn need_icon(p: &egui::Painter, c: Pos2, need: crate::addons::overview::Need) {
    use crate::addons::overview::Need;
    let name = match need {
        Need::Admin => "admin-shield",
        Need::Internet => "internet",
        Need::Program => "program",
    };
    icons::draw_glyph(p, c, 14.0, name, icons::Ink::Theme);
}

/// A small coloured dot inline with text.
pub fn dot(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, color);
}

/// A compact bordered strip (panel fill, 1 px rule, 6 radius) that lays its
/// contents out in a wrapping row (a read-only summary band).
pub fn strip(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let t = theme::of_ui(ui);
    egui::Frame::new().fill(t.panel).stroke(Stroke::new(1.0, t.line)).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(14.0, 6.0);
            add(ui);
        });
    });
}
