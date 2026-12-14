//! Small drawing helpers and number formatting.

pub mod icons;
pub mod parts;

mod addon_page;
mod design;
mod glyphs;
mod rows;
mod tables;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;

use egui::{vec2, Color32, CornerRadius, Mesh, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui};

use crate::theme::{self, Mode, Theme};

pub use addon_page::*;
pub use design::*;
pub use glyphs::*;
pub use rows::*;
pub use tables::*;

/// Samples kept for each graph: 60 points, "over 60 seconds" at Normal speed.
pub const HISTORY: usize = 60;

pub fn push(h: &mut VecDeque<f32>, v: f32) {
    h.push_back(v);
    while h.len() > HISTORY {
        h.pop_front();
    }
}

/// The colour of secondary text: `t`'s label grey.
pub fn sub_text(t: &Theme) -> Color32 {
    t.label
}

pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub fn pct(a: u64, b: u64) -> f64 {
    if b == 0 { 0.0 } else { a as f64 * 100.0 / b as f64 }
}

pub fn auto_max(h: &VecDeque<f32>, floor: f32) -> f32 {
    let m = h.iter().copied().fold(0.0f32, f32::max);
    (m * 1.25).max(floor)
}

/// A size in English figures ("3.0 MB"); see [`crate::locale_format`] for
/// the active language's.
pub fn fmt_bytes(b: u64) -> String {
    crate::locale_format::ENGLISH.bytes(b)
}

/// A rate in bytes per second as Summary and Processes write it: "512 B/s",
/// "440 KB/s", "3.0 MB/s".
pub fn fmt_rate(bytes_per_sec: f64) -> String {
    crate::locale_format::ENGLISH.rate(bytes_per_sec)
}

/// A size in MB with one decimal, in the active language's figures.
pub fn fmt_mb(b: u64) -> String {
    format!("{} MB", crate::locale_format::Format::active().number(b as f64 / 1_048_576.0, 1))
}

pub fn fmt_uptime(s: u64) -> String {
    format!("{}:{:02}:{:02}:{:02}", s / 86400, (s % 86400) / 3600, (s % 3600) / 60, s % 60)
}

/// A process's CPU time as the table shows it: "0:00:03" under a
/// minute, "5:21.01" (minutes, seconds, hundredths) under an hour, and
/// "1:02:03" from an hour on.
pub fn fmt_cpu_time(t: std::time::Duration) -> String {
    let s = t.as_secs();
    if s < 60 {
        format!("0:00:{s:02}")
    } else if s < 3600 {
        format!("{}:{:02}.{:02}", s / 60, s % 60, t.subsec_millis() / 10)
    } else {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    }
}

pub fn shorten(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}\u{2026}", s.chars().take(n - 1).collect::<String>())
    }
}

pub fn first_path(cmd: &str) -> String {
    let c = cmd.trim().trim_start_matches('"');
    if let Some(i) = c.to_lowercase().find(".exe") {
        return c[..i + 4].to_string();
    }
    c.split('"').next().unwrap_or(c).to_string()
}

pub fn cpu_brand() -> String {
    use std::sync::OnceLock;
    static BRAND: OnceLock<String> = OnceLock::new();
    BRAND
        .get_or_init(|| {
            let mut s = sysinfo::System::new();
            s.refresh_cpu_all();
            s.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default()
        })
        .clone()
}

/// A last-minute graph of `data` (0..`max`) in `color`, with its guides, on
/// the always-dark graph surface (dark in both themes).
pub fn graph(ui: &mut Ui, size: egui::Vec2, data: &[f32], max: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    paint_graph(ui.painter(), rect, data, max, color, true);
}

pub fn paint_graph(p: &egui::Painter, rect: Rect, data: &[f32], max: f32, color: Color32, grid: bool) {
    // The same in both modes: graphs stay dark.
    let dark = Theme::of(Mode::Dark);
    p.rect_filled(rect, CornerRadius::same(8), dark.graph_bg);
    if grid {
        paint_guides(p, rect, dark.graphs.grid);
    }
    paint_series(p, rect, data, max, color);
}

/// Three horizontal guides across a graph, at a quarter, half and three
/// quarters of its height; no vertical lines.
pub fn paint_guides(p: &egui::Painter, rect: Rect, color: Color32) {
    for i in 1..4 {
        let y = (rect.top() + rect.height() * i as f32 / 4.0).round() + 0.5;
        p.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], Stroke::new(1.0, color));
    }
}

/// A last-minute line of `data` with its soft area and no surface or
/// guides: the trend of a row.
pub fn trend_line(ui: &mut Ui, size: egui::Vec2, data: &[f32], max: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    paint_series(ui.painter(), rect, data, max, color);
}

/// One series of a last-minute graph (filled under its line) in `rect`,
/// without the surface: a second series drawn over [`paint_graph`]. A NaN
/// point is a sample with no reading: the line breaks there.
pub fn paint_series(p: &egui::Painter, rect: Rect, data: &[f32], max: f32, color: Color32) {
    let max = max.max(0.0001);
    let step = rect.width() / (HISTORY - 1) as f32;
    let start = HISTORY.saturating_sub(data.len());
    let point = |i: usize, v: f32| Pos2::new(rect.left() + (start + i) as f32 * step, rect.bottom() - (v / max).clamp(0.0, 1.0) * rect.height());
    let mut run: Vec<Pos2> = Vec::new();
    for (i, v) in data.iter().enumerate() {
        if v.is_nan() {
            paint_run(p, rect, std::mem::take(&mut run), color);
        } else {
            run.push(point(i, *v));
        }
    }
    paint_run(p, rect, run, color);
}

/// One unbroken stretch of a series: its line and the fill under it.
fn paint_run(p: &egui::Painter, rect: Rect, pts: Vec<Pos2>, color: Color32) {
    paint_line_and_area(p, pts, rect.bottom(), color);
}

/// A graph's line through `pts` (2 px in `color`) over its soft area down to
/// `bottom`: the one look of every line graph (Summary's trends, the
/// Performance graphs). Fewer than two points draw nothing.
pub fn paint_line_and_area(p: &egui::Painter, pts: Vec<Pos2>, bottom: f32, color: Color32) {
    if pts.len() < 2 {
        return;
    }
    let mut mesh = Mesh::default();
    let fill = color.gamma_multiply(AREA);
    for w in pts.windows(2) {
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(w[0], fill);
        mesh.colored_vertex(w[1], fill);
        mesh.colored_vertex(Pos2::new(w[1].x, bottom), fill);
        mesh.colored_vertex(Pos2::new(w[0].x, bottom), fill);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    }
    p.add(Shape::mesh(mesh));
    p.add(Shape::line(pts, Stroke::new(2.0, color)));
}

/// How strongly the area under a graph's line takes the line's colour.
pub const AREA: f32 = 0.16;

/// The outlined "Refresh" button with the refresh glyph, top right of a page.
pub fn refresh_button(ui: &mut Ui) -> egui::Response {
    let resp = ui.add(egui::Button::new(format!("      {}", crate::i18n::t("shell.header.refresh"))).min_size(vec2(90.0, 32.0)));
    let c = Pos2::new(resp.rect.left() + 17.0, resp.rect.center().y);
    icons::draw_glyph(ui.painter(), c, 15.0, "refresh", icons::Ink::Theme);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, crate::i18n::t("shell.header.refresh")));
    resp.on_hover_text(crate::i18n::t("shell.header.refreshTip"))
}

/// The "Run new task" button with the plus glyph, beside Refresh.
pub fn run_task_button(ui: &mut Ui) -> egui::Response {
    let resp = ui.add(egui::Button::new(format!("      {}", crate::i18n::t("shell.run.title"))).min_size(vec2(0.0, 32.0)));
    let c = Pos2::new(resp.rect.left() + 17.0, resp.rect.center().y);
    icons::draw_glyph(ui.painter(), c, 13.0, "plus", icons::Ink::Theme);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, crate::i18n::t("shell.run.title")));
    resp
}

/// The brand's wordmark (the U symbol and "Ultimate PC Manager"), in its
/// version for the dark or the light sidebar.
pub fn logo(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
    let tex = brand_logo(ui.ctx(), ui.visuals().dark_mode);
    let [w, h] = tex.size().map(|v| v as f32);
    // Drawn at half its size (sharp on 2x screens), narrower if the sidebar is.
    let width = (w / 2.0).min(r.width() - 4.0);
    let size = vec2(width, width * h / w);
    let rect = egui::Rect::from_min_size(Pos2::new(r.left() + 2.0, r.center().y - size.y / 2.0), size);
    egui::Image::new((tex.id(), size)).paint_at(ui, rect);
}

/// The wordmark's texture, loaded once per theme and kept in egui's memory.
fn brand_logo(ctx: &egui::Context, dark: bool) -> egui::TextureHandle {
    let id = egui::Id::new(("brand-logo", dark));
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return tex;
    }
    let tex = ctx.load_texture("brand-logo", decode_png(logo_png(dark)), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

fn logo_png(dark: bool) -> &'static [u8] {
    if dark {
        include_bytes!("../assets/brand/sidebar-dark.png")
    } else {
        include_bytes!("../assets/brand/sidebar-light.png")
    }
}

/// A bundled PNG as an egui image.
fn decode_png(bytes: &[u8]) -> egui::ColorImage {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).expect("bundled PNG").to_rgba8();
    egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
}

pub fn local_ip() -> String {
    use std::sync::OnceLock;
    static IP: OnceLock<String> = OnceLock::new();
    IP.get_or_init(|| {
        // Asks the system which address it would use; no data is sent.
        std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|s| {
                s.connect("8.8.8.8:80")?;
                s.local_addr()
            })
            .map(|a| a.ip().to_string())
            .unwrap_or_else(|_| "offline".into())
    })
    .clone()
}

/// The stroke of the sidebar icons.
pub fn icon_stroke(ink: Color32) -> Stroke {
    Stroke::new(1.2, ink)
}

/// The icon of a page that draws none of its own: a rounded square.
pub fn plain_icon(p: &egui::Painter, c: Pos2, ink: Color32) {
    p.rect_stroke(Rect::from_center_size(c, vec2(11.0, 11.0)), CornerRadius::same(2), icon_stroke(ink), StrokeKind::Inside);
}

#[cfg(test)]
mod shell_tests {
    use super::*;

    #[test]
    fn the_recording_timer_reads_hours_minutes_seconds_and_hundredths() {
        assert_eq!(recording_timer_text(0.0), "00:00:00.00");
        assert_eq!(recording_timer_text(3723.45), "01:02:03.45");
        assert_eq!(recording_timer_text(59.999), "00:00:59.99");
    }
}

#[cfg(test)]
mod table_tests {
    use super::*;

    #[test]
    fn table_columns_share_what_the_fixed_ones_leave() {
        let cols = [Col::Px(16.0), Col::Share(2.0), Col::Share(1.0), Col::Px(80.0)];
        // 400 wide: 24 of padding, 36 of gaps, 96 fixed, 244 to share.
        let w = col_widths(400.0, &cols);
        assert_eq!(w[0], 16.0);
        assert!((w[1] - 244.0 * 2.0 / 3.0).abs() < 0.01 && (w[2] - 244.0 / 3.0).abs() < 0.01, "{w:?}");
        assert_eq!(w[3], 80.0);
        assert_eq!(col_widths(50.0, &cols)[1], 0.0, "too narrow: the shares are empty");
    }
}
