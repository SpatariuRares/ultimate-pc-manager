//! The drawn line icons (glyphs), the reading hues, the display font, fitted text,
//! icon buttons, the meter and the sparkline.

use super::*;

// ------------------------------------------- drawn line icons and tree rows

/// A line icon drawn on a 24-unit grid (the prototypes' SVG icons).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Thermometer,
    Gauge,
    Clock,
    Bolt,
    Wave,
    Sliders,
    ShieldCheck,
    Trend,
    Info,
    Fan,
    Monitor,
    Chip,
    GraphicsCard,
    Hexagon,
    Board,
    MemoryStick,
    Drive,
    Battery,
    Search,
    /// An arrow pointing up ("Parent").
    Up,
}

/// Draws `g` centred on `c`, `size` points wide, in `ink` (its own
/// colours, faded, or tinted for a filled background).
pub fn glyph(p: &egui::Painter, c: Pos2, size: f32, g: Glyph, ink: icons::Ink) {
    icons::draw_glyph(p, c, size, g.file(), ink);
}

impl Glyph {
    /// Its file in `assets/glyphs`.
    pub fn file(self) -> &'static str {
        match self {
            Glyph::Thermometer => "thermometer",
            Glyph::Gauge => "gauge",
            Glyph::Clock => "clock",
            Glyph::Bolt => "bolt",
            Glyph::Wave => "wave",
            Glyph::Sliders => "sliders",
            Glyph::ShieldCheck => "shield-check",
            Glyph::Trend => "trend",
            Glyph::Info => "info",
            Glyph::Fan => "fan",
            Glyph::Monitor => "monitor",
            Glyph::Chip => "chip",
            Glyph::GraphicsCard => "graphics-card",
            Glyph::Hexagon => "hexagon",
            Glyph::Board => "motherboard",
            Glyph::MemoryStick => "memory-stick",
            Glyph::Drive => "drive",
            Glyph::Battery => "battery",
            Glyph::Search => "search",
            Glyph::Up => "up",
        }
    }
}

/// The colours that tell kinds of readings apart (temperature orange,
/// load green, clocks red, power yellow, ...), in the dark or light theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hue {
    Orange,
    Green,
    Red,
    Yellow,
    Violet,
    Teal,
    Blue,
    Grey,
}

/// The colour of `h` in `t`'s graph palette (the user's saved colours
/// with `Settings::theme`, as on Summary and Performance); grey is the
/// theme's label grey.
pub fn hue(h: Hue, t: &Theme) -> Color32 {
    // Each hue is the graph colour that has it.
    let g = t.graphs;
    match h {
        Hue::Orange => g.thermal,
        Hue::Green => g.calm,
        Hue::Red => g.saturated,
        Hue::Yellow => g.gpu,
        Hue::Violet => g.network,
        Hue::Teal => g.disk,
        Hue::Blue => g.cpu,
        Hue::Grey => t.label,
    }
}

/// The wide display face at `size`, or the body face where it is not
/// loaded (a bare context, as in tests).
pub fn display_font(ui: &Ui, size: f32) -> egui::FontId {
    let family = egui::FontFamily::Name("display".into());
    if ui.fonts(|f| f.definitions().families.contains_key(&family)) { egui::FontId::new(size, family) } else { egui::FontId::proportional(size) }
}

/// One line of text laid out to fit `width` (cut with "…").
pub fn fitted(ui: &Ui, text: &str, size: f32, color: Color32, italics: bool, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::TextFormat { font_id: egui::FontId::proportional(size), color, italics, ..Default::default() },
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    ui.painter().layout_job(job)
}

/// A button with a drawn icon before its words; `primary` fills it with
/// that colour and writes in the theme's `on_primary`.
pub fn icon_button(ui: &mut Ui, g: Glyph, text: &str, primary: Option<Color32>) -> egui::Response {
    let ink = if primary.is_some() { theme::of_ui(ui).on_primary } else { ui.visuals().text_color() };
    let mut b = egui::Button::new(RichText::new(format!("      {text}")).size(13.0).color(ink)).min_size(vec2(0.0, 28.0));
    if let Some(fill) = primary {
        b = b.fill(fill).stroke(Stroke::new(1.0, fill));
    }
    let resp = ui.add(b);
    let look = if primary.is_some() { icons::Ink::On(ink) } else { icons::Ink::Theme };
    glyph(ui.painter(), Pos2::new(resp.rect.left() + 16.0, resp.rect.center().y), 15.0, g, look);
    resp
}

/// A horizontal meter: a track filled to `value` (0..1) with a tick at
/// `mark` (0..1).
pub fn meter_with_tick(ui: &mut Ui, width: f32, value: f32, mark: Option<f32>, color: Color32) {
    let t = crate::theme::of_ui(ui);
    let (r, _) = ui.allocate_exact_size(vec2(width, 16.0), Sense::hover());
    let track = Rect::from_center_size(r.center(), vec2(width, 8.0));
    let p = ui.painter();
    p.rect_filled(track, CornerRadius::same(4), t.hover);
    let fill = Rect::from_min_max(track.min, Pos2::new(track.left() + track.width() * value.clamp(0.0, 1.0), track.bottom()));
    p.rect_filled(fill, CornerRadius::same(4), color);
    if let Some(m) = mark {
        let x = track.left() + track.width() * m.clamp(0.0, 1.0);
        p.rect_filled(Rect::from_min_max(Pos2::new(x - 1.0, r.top()), Pos2::new(x + 1.0, r.bottom())), CornerRadius::same(1), t.text);
    }
}

/// A last-minute line on a soft rounded field, scaled to its own range,
/// with a dashed line at `base` and a dot on the latest value.
pub fn sparkline(ui: &mut Ui, size: egui::Vec2, data: &[f32], base: Option<f32>, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    let sub = sub_text(&theme::of_ui(ui));
    p.rect_filled(rect, CornerRadius::same(4), ui.visuals().faint_bg_color);
    let guide = ui.visuals().widgets.noninteractive.bg_stroke.color.gamma_multiply(0.7);
    for f in [0.25, 0.5, 0.75] {
        let y = rect.top() + rect.height() * f;
        p.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], Stroke::new(1.0, guide));
    }
    if data.len() < 2 {
        p.text(rect.center(), egui::Align2::CENTER_CENTER, "No readings to draw", egui::FontId::proportional(11.0), sub);
        return;
    }
    let (mut lo, mut hi) = data.iter().copied().chain(base).fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
    if hi - lo < 1e-6 {
        hi += 1.0;
        lo = (lo - 1.0).max(0.0);
    }
    let span = hi - lo;
    let (lo, hi) = (lo - span * 0.1, hi + span * 0.1);
    let inner = rect.shrink(4.0);
    let step = inner.width() / (HISTORY - 1) as f32;
    let start = HISTORY.saturating_sub(data.len());
    let y = |v: f32| inner.bottom() - (v - lo) / (hi - lo) * inner.height();
    let pts: Vec<Pos2> = data.iter().enumerate().map(|(i, v)| Pos2::new(inner.left() + (start + i) as f32 * step, y(*v))).collect();
    let mut mesh = Mesh::default();
    let fill = color.gamma_multiply(0.14);
    for w in pts.windows(2) {
        let b = mesh.vertices.len() as u32;
        mesh.colored_vertex(w[0], fill);
        mesh.colored_vertex(w[1], fill);
        mesh.colored_vertex(Pos2::new(w[1].x, rect.bottom()), fill);
        mesh.colored_vertex(Pos2::new(w[0].x, rect.bottom()), fill);
        mesh.add_triangle(b, b + 1, b + 2);
        mesh.add_triangle(b, b + 2, b + 3);
    }
    p.add(Shape::mesh(mesh));
    let last = *pts.last().unwrap_or(&rect.center());
    p.add(Shape::line(pts, Stroke::new(1.6, color)));
    if let Some(b) = base {
        let yb = y(b);
        p.extend(Shape::dashed_line(&[Pos2::new(rect.left(), yb), Pos2::new(rect.right(), yb)], Stroke::new(1.0, sub), 4.0, 3.0));
    }
    p.circle_filled(last, 3.0, color);
}
