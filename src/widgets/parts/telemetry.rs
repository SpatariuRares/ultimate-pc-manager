//! Flight Recorder's parts: the telemetry panel, its line chart and cell grid.

use super::*;

// ---- Design A telemetry (#135) ----
// Flight Recorder's parts (its approved prototype): the marked button, the
// outlined tag and card, the ruled heading, the warm note holding controls,
// and the telemetry panel with its line chart and cell grid, both on the
// always-dark graph surface.

/// A mark drawn before a [`marked_button`]'s words.
#[derive(Clone, Copy, Debug)]
pub enum ButtonMark {
    /// The "record" glyph (a dot in a ring).
    Record,
    /// The "stop" glyph (a square in a frame).
    Stop,
}

/// A main action (38 high, semibold `on_primary` words) with a mark before
/// its words in the same ink: the "record" glyph on the primary green, the
/// "stop" glyph on the recording fill. `line` outlines it when given.
pub fn marked_button(ui: &mut Ui, label: &str, mark: ButtonMark, fill: Color32, line: Option<Color32>, enabled: bool) -> Response {
    let t = theme::of_ui(ui);
    // Room for the mark before the words.
    let text = RichText::new(format!("     {label}")).font(button_font(true)).color(t.on_primary);
    let stroke = line.map_or(Stroke::NONE, |c| Stroke::new(1.0, c));
    let resp = sized_button(ui, text, fill, stroke, PRIMARY_HEIGHT, 16.0, enabled);
    let at = Pos2::new(resp.rect.left() + 20.0, resp.rect.center().y);
    let fade = if enabled { 1.0 } else { 0.45 };
    let name = match mark {
        ButtonMark::Record => "record",
        ButtonMark::Stop => "stop",
    };
    // In the button's ink, like the UAC shield on a filled button.
    let ink = crate::widgets::icons::Ink::On(t.on_primary.gamma_multiply(fade));
    crate::widgets::icons::draw_glyph(ui.painter(), at, 15.0, name, ink);
    resp
}

/// An outlined action in the link colour ("Export as CSV"), 34 high.
pub fn link_outline_button(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    outlined_button(ui, label, Outlined::Link, enabled)
}

/// A small outlined word in `ink` ("LIVE", "RECORDING", "REPLAY"), with a
/// dot before it when `dot` is set.
pub fn outlined_tag(ui: &mut Ui, text: &str, ink: Color32, dot: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::new(11.5, theme::semibold()), ink);
    let lead = if dot { 13.0 } else { 0.0 };
    let size = vec2(galley.size().x + lead + 14.0, galley.size().y + 4.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    let p = ui.painter();
    p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, ink.gamma_multiply(0.45)), egui::StrokeKind::Inside);
    if dot {
        p.circle_filled(Pos2::new(rect.left() + 10.5, rect.center().y), 3.5, ink);
    }
    p.galley(Pos2::new(rect.left() + 7.0 + lead, rect.center().y - galley.size().y / 2.0), galley, ink);
    resp
}

/// A 1 px rule across the width left in `ui` (DESIGN.md: bands and the
/// header at full strength, detail rows at 60 %).
pub fn rule(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, color));
}

/// One detail row across the width left: `label` left in the soft ink,
/// `value` right in `ink`, wrapping, then `after` (a disk's bar) at its
/// right end, 6 px above and below a 60 % rule (System Info's and the
/// Processes details' rows).
pub fn detail_row(ui: &mut Ui, label: &str, value: &str, ink: Color32, after: impl FnOnce(&mut Ui)) {
    let t = theme::of_ui(ui);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        ui.label(RichText::new(label).size(13.0).color(t.soft));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            after(ui);
            ui.add(egui::Label::new(RichText::new(value).size(13.0).color(ink)).wrap());
        });
    });
    ui.add_space(6.0);
    rule(ui, t.line.gamma_multiply(0.6));
    ui.add_space(6.0);
}

/// A box in `fill` outlined in `edge`, holding `add` across the width it
/// is given (the RECORDING and REPLAY cards, an unsaved trace).
pub fn outlined_card<R>(ui: &mut Ui, fill: Color32, edge: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, edge))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A heading for a part of a side panel (semibold 13), under a `line` rule
/// across the panel.
pub fn ruled_heading(ui: &mut Ui, text: &str) {
    let t = theme::of_ui(ui);
    ui.add_space(4.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, t.line));
    ui.add_space(6.0);
    ui.label(RichText::new(text).font(t.fonts.panel_heading.clone()).color(t.text));
}

/// A warm note holding `add` (a reason, a question and its buttons).
pub fn warm_note_with<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = theme::of_ui(ui);
    egui::Frame::new()
        .fill(t.warm_note)
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A telemetry panel, `width` wide: its title (semibold), `sub` beside it
/// (faint) and `value` on the right in the display face, over `add` (a
/// chart, its cells, a note), outlined in a dim `color`. The value is in
/// `color` in dark mode and in `text` in light mode, for contrast.
pub fn telemetry_panel(ui: &mut Ui, title: &str, sub: &str, value: &str, color: Color32, width: f32, add: impl FnOnce(&mut Ui)) {
    let t = theme::of_ui(ui);
    let value_ink = if t.mode == theme::Mode::Dark { color } else { t.text };
    egui::Frame::new()
        .fill(t.panel)
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.45)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(width - 26.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).font(FontId::new(13.0, theme::semibold())).color(t.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(display_job(value, crate::widgets::display_font(ui, 13.0), value_ink));
                        if !sub.is_empty() {
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.add(egui::Label::new(RichText::new(sub).size(11.5).color(t.faint)).truncate());
                            });
                        }
                    });
                });
                add(ui);
            });
        });
}

/// `text` cut into runs: the degree signs (true) apart from the rest.
/// The degree sign is set in the body face: a display face may draw it on
/// the baseline (the earlier one, Michroma, did, so "61.0 °C" read
/// "61.0 oC"), and the body face draws it where every reader expects it.
pub fn display_runs(text: &str) -> Vec<(&str, bool)> {
    let mut runs: Vec<(&str, bool)> = Vec::new();
    let mut start = 0;
    let mut degree = None;
    for (i, c) in text.char_indices() {
        let is = c == '\u{00b0}';
        if degree.is_some_and(|d| d != is) {
            runs.push((&text[start..i], degree.unwrap_or(false)));
            start = i;
        }
        degree = Some(is);
    }
    if let Some(d) = degree {
        runs.push((&text[start..], d));
    }
    runs
}

/// `text` in `font` and `color` with its degree signs in the body face at
/// the same size (see [`display_runs`]).
pub fn display_job(text: &str, font: FontId, color: Color32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    for (run, degree) in display_runs(text) {
        let font_id = if degree { FontId::proportional(font.size) } else { font.clone() };
        job.append(run, 0.0, egui::TextFormat { font_id, color, ..Default::default() });
    }
    job
}

/// How a [`line_chart`] line is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineStyle {
    Solid,
    Dashed,
    Dotted,
}

/// One line of a [`line_chart`]: its values (oldest first) drawn against
/// `max` in `color` and `style`.
#[derive(Clone, Copy, Debug)]
pub struct ChartLine<'a> {
    pub values: &'a [f32],
    pub max: f32,
    pub style: LineStyle,
    pub color: Color32,
}

/// A chart of `lines`, `size` big, on the always-dark graph surface; each
/// line is squeezed into the width (see [`chart_points`]) and drawn against
/// its own maximum.
pub fn line_chart(ui: &mut Ui, size: egui::Vec2, lines: &[ChartLine]) {
    let (t, dark) = (theme::of_ui(ui), Theme::of(theme::Mode::Dark));
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let p = ui.painter();
    p.rect(rect, CornerRadius::same(4), t.graph_bg, Stroke::new(1.0, dark.well_line), egui::StrokeKind::Inside);
    let inner = rect.shrink2(vec2(1.0, 2.0));
    for line in lines {
        let pts = chart_points(inner, line.values, line.max);
        if pts.len() < 2 {
            continue;
        }
        match line.style {
            LineStyle::Solid => {
                p.add(egui::Shape::line(pts, Stroke::new(1.8, line.color)));
            }
            LineStyle::Dashed => {
                p.extend(egui::Shape::dashed_line(&pts, Stroke::new(1.2, line.color), 4.0, 3.0));
            }
            LineStyle::Dotted => {
                p.extend(egui::Shape::dashed_line(&pts, Stroke::new(1.0, line.color), 1.0, 3.0));
            }
        }
    }
}

/// `data` as points across `rect` against `max`, at most one per pixel
/// (the busiest of the samples a pixel covers).
pub fn chart_points(rect: egui::Rect, data: &[f32], max: f32) -> Vec<Pos2> {
    let n = data.len();
    let cols = (rect.width() as usize).max(1).min(n);
    (0..cols)
        .map(|c| {
            let a = c * n / cols;
            let b = ((c + 1) * n / cols).max(a + 1);
            let v = data[a..b].iter().copied().fold(0.0f32, f32::max);
            let x = rect.left() + rect.width() * c as f32 / (cols - 1).max(1) as f32;
            Pos2::new(x, rect.bottom() - (v / max.max(0.0001)).clamp(0.0, 1.0) * rect.height())
        })
        .collect()
}

/// The fill of a cell `level` (0..=100) busy in `color`: the `well` when
/// idle, else `color` more opaque the busier it is.
pub fn cell_fill(level: f32, color: Color32, well: Color32) -> Color32 {
    if level <= 0.0 {
        return well;
    }
    let alpha = (40.0 + level.min(100.0) * 2.1).round() as u8;
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// One small cell per core, engine or sensor on the always-dark well,
/// wrapped across the width, brighter when busier; each says its name under
/// the pointer. The cell `ringed` gives (the hottest sensor) is ringed in
/// its colour.
pub fn cell_grid(ui: &mut Ui, levels: &[f32], names: &[String], color: Color32, ringed: Option<(usize, Color32)>) {
    let dark = Theme::of(theme::Mode::Dark);
    let (w, h, gap) = (16.0, 12.0, 3.0);
    let per_row = ((ui.available_width() + gap) / (w + gap)).floor().max(1.0) as usize;
    let rows = levels.len().div_ceil(per_row);
    if rows == 0 {
        return;
    }
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * (h + gap) - gap), egui::Sense::hover());
    let p = ui.painter();
    let mut hovered = None;
    for (i, &level) in levels.iter().enumerate() {
        let min = Pos2::new(rect.left() + (i % per_row) as f32 * (w + gap), rect.top() + (i / per_row) as f32 * (h + gap));
        let cell = egui::Rect::from_min_size(min, vec2(w, h));
        // The well under the colour, so a cell reads the same on a light panel.
        p.rect_filled(cell, CornerRadius::same(2), dark.well);
        p.rect(cell, CornerRadius::same(2), cell_fill(level, color, dark.well), Stroke::new(1.0, dark.well_line), egui::StrokeKind::Inside);
        if let Some((_, ring)) = ringed.filter(|(at, _)| *at == i) {
            p.rect_stroke(cell, CornerRadius::same(2), Stroke::new(1.5, ring), egui::StrokeKind::Outside);
        }
        if resp.hover_pos().is_some_and(|at| cell.contains(at)) {
            hovered = names.get(i);
        }
    }
    if let Some(name) = hovered {
        resp.on_hover_text(name.as_str());
    }
}
