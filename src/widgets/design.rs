//! Design A colours and parts (level bar, shaded ball, dashed outlines, path
//! fitting) and the shell helpers (recording timer, sidebar navigation).

use super::*;

// ------------------------------------------- Design A colours and parts


/// A thin rounded bar filled for its first `fraction` in `color`, on a
/// track: the graphs' guide colour in the dark mode, the line colour in the
/// light one.
pub fn level_bar(ui: &mut Ui, width: f32, fraction: f32, color: Color32) -> egui::Response {
    let t = theme::of_ui(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(width.max(40.0), 6.0), Sense::hover());
    let p = ui.painter();
    let track = if t.mode == Mode::Dark { t.graphs.grid } else { t.line };
    p.rect_filled(rect, CornerRadius::same(3), track);
    let f = fraction.clamp(0.0, 1.0);
    if f > 0.0 {
        let lit = Rect::from_min_size(rect.min, vec2((rect.width() * f).max(6.0), rect.height()));
        p.rect_filled(lit, CornerRadius::same(3), color);
    }
    resp
}

/// A ball in `fill` with a soft highlight up-left and a darker rim, so it
/// reads as a sphere, outlined by `outline`.
pub fn shaded_ball(p: &egui::Painter, centre: Pos2, r: f32, fill: Color32, outline: Stroke) {
    p.circle_filled(centre, r, fill);
    // A radial gradient as a mesh: light at the highlight, clear halfway,
    // dark at the rim.
    let (light, dark) = (theme::SHADING.highlight, theme::SHADING.rim_shadow);
    let spot = centre + vec2(-0.12 * r, -0.18 * r);
    let steps = (r * 0.8).clamp(24.0, 72.0) as usize;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(spot, light);
    for i in 0..steps {
        let a = i as f32 / steps as f32 * std::f32::consts::TAU;
        let rim = centre + vec2(a.cos(), a.sin()) * r;
        mesh.colored_vertex(spot + (rim - spot) * 0.55, Color32::TRANSPARENT);
        mesh.colored_vertex(rim, dark);
    }
    for i in 0..steps as u32 {
        let (m0, r0) = (1 + 2 * i, 2 + 2 * i);
        let j = (i + 1) % steps as u32;
        let (m1, r1) = (1 + 2 * j, 2 + 2 * j);
        mesh.add_triangle(0, m0, m1);
        mesh.add_triangle(m0, r0, r1);
        mesh.add_triangle(m0, r1, m1);
    }
    p.add(Shape::mesh(mesh));
    if outline.width > 0.0 {
        p.circle_stroke(centre, r, outline);
    }
}

/// A dashed outline around `rect`.
pub fn dashed_rect(p: &egui::Painter, rect: Rect, stroke: Stroke) {
    let pts = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom(), rect.left_top()];
    p.extend(Shape::dashed_line(&pts, stroke, 6.0, 4.0));
}

/// A dashed circle (the Balls view's "small items"), dashes like
/// [`dashed_rect`]'s, starting `turn` radians round (a rim that turns).
pub fn dashed_circle(p: &egui::Painter, centre: Pos2, r: f32, stroke: Stroke, turn: f32) {
    let steps = (r * 0.8).clamp(16.0, 120.0) as usize;
    let pts: Vec<Pos2> = (0..=steps).map(|i| turn + i as f32 / steps as f32 * std::f32::consts::TAU).map(|a| centre + vec2(a.cos(), a.sin()) * r).collect();
    p.extend(Shape::dashed_line(&pts, stroke, 5.0, 4.0));
}

/// A path cut in the middle to at most `max` characters, keeping the
/// drive and first folder and as many of the last parts as fit:
/// `C:\Users\…\Desktop\progetti`. A path too short to cut is cut at the end.
pub fn mid_truncate(path: &str, max: usize) -> String {
    if path.chars().count() <= max {
        return path.to_string();
    }
    // Paths given on the command line may use '/'.
    let sep = if path.contains('\\') { '\\' } else { '/' };
    let parts: Vec<&str> = path.split(sep).filter(|s| !s.is_empty()).collect();
    if parts.len() >= 3 {
        let head = format!("{}{sep}{}", parts[0], parts[1]);
        let mut tail = parts[parts.len() - 1].to_string();
        for i in (2..parts.len() - 1).rev() {
            let t = format!("{}{sep}{}", parts[i], tail);
            if head.chars().count() + 3 + t.chars().count() > max {
                break;
            }
            tail = t;
        }
        let cut = format!("{head}{sep}\u{2026}{sep}{tail}");
        if cut.chars().count() <= max {
            return cut;
        }
    }
    let mut s: String = path.chars().take(max.saturating_sub(1)).collect();
    s.push('\u{2026}');
    s
}

/// `path` cut in the middle to fit `width` points in `font`; true when cut.
pub fn fit_path(ui: &Ui, path: &str, font: &egui::FontId, width: f32) -> (String, bool) {
    let measure = |s: &str| ui.painter().layout_no_wrap(s.to_string(), font.clone(), Color32::PLACEHOLDER).size().x;
    let full = measure(path);
    if full <= width {
        return (path.to_string(), false);
    }
    let mut n = path.chars().count();
    let mut out = path.to_string();
    for _ in 0..8 {
        let next = ((n as f32 * width / measure(&out).max(1.0)).floor() as usize).min(n.saturating_sub(1)).max(4);
        n = next;
        out = mid_truncate(path, n);
        if measure(&out) <= width || n <= 4 {
            break;
        }
    }
    (out, true)
}

// ------------------------------------------- Design A shell (#126): sidebar, header, status bar

/// The recording timer's text: hours, minutes, seconds and hundredths
/// ("01:02:03.45"). Hundredths are cut, not rounded.
pub fn recording_timer_text(seconds: f64) -> String {
    // The small nudge keeps 3723.45 (stored as 3723.4499…) at .45.
    let cs = (seconds.max(0.0) * 100.0 + 1e-6).floor() as u64;
    format!("{:02}:{:02}:{:02}.{:02}", cs / 360_000, (cs / 6_000) % 60, (cs / 100) % 60, cs % 100)
}

/// The status bar's recording timer: the display face in the value colour
/// (the graphs' mint) on the always-dark timer box, so it reads the same in
/// both themes.
pub fn recording_timer(ui: &mut Ui, seconds: f64) -> egui::Response {
    let t = crate::theme::of_ui(ui);
    let face = t.fonts.figure_small.clone();
    // A bare context (as in tests) has no Space Grotesk: use the body face there.
    let face = if ui.fonts(|f| f.definitions().families.contains_key(&face.family)) { face } else { egui::FontId::proportional(face.size) };
    let mut job = egui::text::LayoutJob::default();
    job.append(&recording_timer_text(seconds), 0.0, egui::TextFormat { font_id: face, color: t.graphs.value, extra_letter_spacing: 1.0, ..Default::default() });
    let galley = ui.painter().layout_job(job);
    // A box just around the digits, not the whole height of the bar.
    let (rect, resp) = ui.allocate_exact_size(galley.size() + vec2(16.0, 8.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(4), t.timer_bg);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, t.graphs.value);
    resp
}

/// A sidebar heading ("Add-ons"): small faint words, then a thin rule to
/// the edge.
pub fn nav_heading(ui: &mut Ui, text: &str) {
    let t = crate::theme::of_ui(ui);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    let y = r.top() + 16.0;
    let words = ui.painter().text(Pos2::new(r.left() + 12.0, y), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(11.0), t.faint);
    ui.painter().line_segment([Pos2::new(words.right() + 8.0, y), Pos2::new(r.right() - 4.0, y)], Stroke::new(1.0, t.line));
}

/// The back of a sidebar entry: the selected fill for the open page, the
/// hover fill under the pointer. Returns the ink for its icon and name.
pub fn nav_entry_back(ui: &Ui, rect: Rect, selected: bool, hovered: bool) -> Color32 {
    let t = crate::theme::of_ui(ui);
    if selected {
        ui.painter().rect_filled(rect, CornerRadius::same(5), t.selected);
        t.on_selected
    } else {
        if hovered {
            ui.painter().rect_filled(rect, CornerRadius::same(5), t.hover);
        }
        t.text
    }
}
