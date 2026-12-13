//! Drawing: the graphs, the heat map's cells, the device tabs, the figure
//! groups and the device glyphs.

use super::*;

pub(super) struct GraphOpts {
    /// Horizontal guides across the graph.
    pub(super) grid: bool,
    /// Pixels per update at the newest end.
    pub(super) ppu: f32,
}

pub(super) fn big() -> GraphOpts {
    GraphOpts { grid: true, ppu: PPU }
}

/// Words on a graph: the dark theme's label grey, as graphs stay dark.
fn graph_label() -> Color32 {
    Theme::of(Mode::Dark).label
}

/// The graph palette, the same in both modes.
fn graph_palette() -> theme::GraphPalette {
    Theme::of(Mode::Dark).graphs
}

pub(super) fn auto_max(h: &VecDeque<f32>, floor: f32) -> f32 {
    (h.iter().copied().fold(0.0f32, f32::max) * 1.15).max(floor)
}

/// Two graphs one above the other; the first takes `share` of the height.
pub(super) fn split(r: Rect, share: f32, gap: f32) -> (Rect, Rect) {
    let h = (r.height() - gap).max(0.0);
    let a = Rect::from_min_size(r.min, vec2(r.width(), h * share));
    let b = Rect::from_min_max(Pos2::new(r.left(), a.bottom() + gap), r.max);
    (a, b)
}

/// Distance from the right edge of a sample `age` updates old. The newest
/// samples get `ppu` pixels each; older ones are squeezed logarithmically so
/// the whole history fits ("compressed graph time").
fn time_map(width: f32, ppu: f32, n: f32) -> impl Fn(f32) -> f32 {
    let linear = width / ppu >= n;
    let mut c = 1.0f32;
    if !linear {
        let (mut lo, mut hi) = (1e-3f32, 1e6f32);
        for _ in 0..60 {
            let mid = (lo * hi).sqrt();
            let slope = width / (mid * (1.0 + n / mid).ln());
            if slope > ppu { lo = mid } else { hi = mid }
        }
        c = (lo * hi).sqrt();
    }
    let denom = (1.0 + n / c).ln();
    move |a: f32| if linear { a * ppu } else { width * (1.0 + a / c).ln() / denom }
}

fn catmull(p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2, t: f32) -> Pos2 {
    let t2 = t * t;
    let t3 = t2 * t;
    let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3);
    Pos2::new(f(p0.x, p1.x, p2.x, p3.x), f(p0.y, p1.y, p2.y, p3.y))
}

/// Line graph on the dark graph surface: optional horizontal guides, then
/// each series as a smooth line over a soft area. Series are drawn in order
/// (last on top).
pub(super) fn plot(p: &Painter, rect: Rect, series: &[(&VecDeque<f32>, Color32)], max: f32, o: &GraphOpts) {
    let g = graph_palette();
    p.rect_filled(rect, CornerRadius::same(10), Theme::of(Mode::Dark).graph_bg);
    let inner = rect.shrink(1.0);
    if o.grid {
        crate::widgets::paint_guides(p, inner, g.grid);
    }
    let n = (PERF_HISTORY - 1) as f32;
    let map = time_map(inner.width(), o.ppu, n);
    let max = max.max(1e-6);
    let clip = p.with_clip_rect(inner);
    for (data, color) in series {
        if data.is_empty() {
            continue;
        }
        let y_of = |v: f32| inner.bottom() - 1.0 - (v / max).clamp(0.0, 1.0) * (inner.height() - 3.0);
        // Newest first, dropping points closer than a pixel to the last kept
        // one; a NaN point (no reading) breaks the line into runs.
        let mut runs: Vec<Vec<Pos2>> = vec![Vec::new()];
        for (age, v) in data.iter().rev().enumerate() {
            let x = inner.right() - map(age as f32);
            if v.is_nan() {
                if runs.last().is_some_and(|r| !r.is_empty()) {
                    runs.push(Vec::new());
                }
            } else {
                let pts = runs.last_mut().expect("a run");
                if let Some(last) = pts.last() {
                    if last.x - x < 1.0 && age + 1 < data.len() {
                        continue;
                    }
                }
                pts.push(Pos2::new(x, y_of(*v)));
            }
            if x < inner.left() {
                break;
            }
        }
        for mut pts in runs {
            if pts.len() < 2 {
                continue;
            }
            pts.reverse();
            let mut line = Vec::with_capacity(pts.len() * 3);
            for i in 0..pts.len() - 1 {
                let (p0, p1, p2, p3) = (pts[i.saturating_sub(1)], pts[i], pts[i + 1], pts[(i + 2).min(pts.len() - 1)]);
                let steps = (((p2.x - p1.x) / 3.0).ceil() as usize).clamp(1, 10);
                for k in 0..steps {
                    let q = catmull(p0, p1, p2, p3, k as f32 / steps as f32);
                    line.push(Pos2::new(q.x, q.y.clamp(inner.top(), inner.bottom() - 1.0)));
                }
            }
            line.push(*pts.last().unwrap());
            crate::widgets::paint_line_and_area(&clip, line, inner.bottom(), *color);
        }
    }
}

/// Name at the top left and value at the top right, inside a graph.
pub(super) fn cell_title(p: &Painter, r: Rect, name: &str, value: &str) {
    let label = graph_label();
    let vw = p.layout_no_wrap(value.into(), text(11.0), label).size().x;
    p.text(r.left_top() + vec2(5.0, 3.0), Align2::LEFT_TOP, fit(p, name, &text(11.0), r.width() - vw - 18.0), text(11.0), label);
    p.text(r.right_top() + vec2(-5.0, 3.0), Align2::RIGHT_TOP, value, text(11.0), label);
}

/// One device's tab: its icon, colour, name and current figures, the whole
/// block one target to click, filled while chosen or under the pointer.
pub(super) fn device_tab(ui: &mut Ui, d: &Dev, selected: bool) -> egui::Response {
    let t = theme::of_ui(ui);
    // The fill goes under the words, drawn once the block's size is known.
    let fill = ui.painter().add(egui::Shape::Noop);
    let block = egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            paint_icon(ui.painter(), r.center(), d.icon);
            // The device's colour, as on its graph.
            let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, d.color);
            ui.label(egui::RichText::new(&d.title).font(text(13.0)).color(t.text));
        });
        ui.label(egui::RichText::new(&d.line2).font(text(11.5)).color(t.soft));
    }));
    let rect = block.response.rect;
    let resp = ui.interact(rect, ui.id().with(("device-tab", d.item.key())), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let bg = if selected {
        Some(t.selected)
    } else if resp.hovered() {
        Some(t.hover)
    } else {
        None
    };
    if let Some(bg) = bg {
        ui.painter().set(fill, egui::epaint::RectShape::filled(rect, CornerRadius::same(8), bg));
    }
    resp
}

/// The samples the heat map of the logical processors shows per row.
pub(super) const HEAT_COLUMNS: usize = 60;

/// The height of one row of the heat map for `n` logical processors.
pub(super) fn heat_row(n: usize) -> f32 {
    match n {
        0..=16 => 16.0,
        17..=32 => 10.0,
        _ => 6.0,
    }
}

/// `a` turning into `b` as `k` goes from 0 to 1.
pub(super) fn lerp_colour(a: Color32, b: Color32, k: f32) -> Color32 {
    let k = k.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

/// The details column: each group of figures under its heading.
pub(super) fn stat_groups(ui: &mut Ui, st: &Stats) {
    let t = theme::of_ui(ui);
    for (name, rows) in st.groups.iter().filter(|(_, rows)| !rows.is_empty()) {
        egui::Frame::new().fill(t.panel).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::symmetric(16, 14)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(*name).font(text(12.0)).strong().color(t.label));
            for (k, v) in rows {
                let width = |s: &str| ui.painter().layout_no_wrap(s.to_string(), text(12.0), t.text).size().x;
                if width(k) + width(v) + 16.0 <= ui.available_width() {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(k).font(text(12.0)).color(t.soft));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(v).font(text(12.0)).color(t.text));
                        });
                    });
                } else {
                    // Too long for one line: the value goes under its label.
                    ui.label(egui::RichText::new(k).font(text(12.0)).color(t.soft));
                    ui.add(egui::Label::new(egui::RichText::new(v).font(text(12.0)).color(t.text)).wrap());
                }
            }
        });
        ui.add_space(10.0);
    }
}

/// Shortens `s` with an ellipsis until it fits `w` pixels.
pub fn fit(p: &Painter, s: &str, font: &FontId, w: f32) -> String {
    let width = |t: &str| p.layout_no_wrap(t.to_string(), font.clone(), Color32::PLACEHOLDER).size().x;
    if width(s) <= w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    for n in (1..chars.len()).rev() {
        let t = format!("{}\u{2026}", chars[..n].iter().collect::<String>().trim_end());
        if width(&t) <= w {
            return t;
        }
    }
    "\u{2026}".into()
}

/// The device's glyph (chip, memory stick, drive, network, graphics card,
/// bolt) in the theme's own colours.
fn paint_icon(p: &Painter, c: Pos2, icon: Icon) {
    let name = match icon {
        Icon::Cpu => "chip",
        Icon::Mem => "memory-stick",
        Icon::Disk => "drive",
        Icon::Net => "network",
        Icon::Gpu => "graphics-card",
        Icon::Power => "bolt",
    };
    crate::widgets::icons::draw_glyph(p, c, 16.0, name, crate::widgets::icons::Ink::Theme);
}
