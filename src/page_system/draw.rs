//! Drawing a band: its figure column with its measure, its details in
//! ruled columns and Storage's disks with how full each is.

use super::*;

/// A band's ink: the part's own colour, as on Performance's graphs, kept
/// dark enough to read in the light mode; the board's in the text colour.
fn part_ink(t: &theme::Theme, part: Part) -> Color32 {
    match part {
        Part::Processor => t.cpu_ink,
        Part::Memory => t.memory_ink,
        Part::Graphics => t.gpu_ink,
        Part::Storage => t.disk_ink,
        Part::System => t.primary,
        Part::Board => t.text,
        Part::Security => t.green,
    }
}

/// The width of a band's figure column.
const FIGURE_W: f32 = 300.0;

/// One band: the figure column, then the details, then a rule unless `last`.
pub(super) fn band(ui: &mut Ui, b: &Band, last: bool) {
    let t = theme::of_ui(ui);
    let colour = part_ink(&t, b.part);
    let wide = ui.available_width() >= 760.0;
    ui.add_space(16.0);
    let figure_column = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(RichText::new(&b.title).size(12.0).color(t.label));
        if !b.figure.is_empty() {
            // The four parts that make the PC lead; the board and the system
            // follow a step smaller.
            let size = if matches!(b.part, Part::Processor | Part::Memory | Part::Graphics | Part::Storage) { 30.0 } else { 22.0 };
            ui.add(egui::Label::new(RichText::new(&b.figure).font(display_font(ui, size)).color(colour)).wrap());
        }
        if !b.sub.is_empty() {
            ui.add(egui::Label::new(RichText::new(&b.sub).size(13.0).color(t.soft)).wrap());
        }
        if let Some(m) = b.measure {
            ui.add_space(8.0);
            measure(ui, m, colour, FIGURE_W.min(ui.available_width()));
        }
    };
    if wide {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(FIGURE_W);
                figure_column(ui);
            });
            ui.add_space(32.0);
            ui.vertical(|ui| {
                details(ui, &b.rows);
                disk_rows(ui, &b.disks, colour);
            });
        });
    } else {
        ui.vertical(|ui| {
            figure_column(ui);
            ui.add_space(10.0);
            details(ui, &b.rows);
            disk_rows(ui, &b.disks, colour);
        });
    }
    ui.add_space(16.0);
    if !last {
        parts::rule(ui, t.line);
    }
}

/// A measure under a figure, `width` wide.
fn measure(ui: &mut Ui, m: Measure, colour: Color32, width: f32) {
    match m {
        Measure::Ticks { lit, total } => cells(ui, width, 8.0, total, |p, r, i| {
            p.rect_filled(r, 2, if i < lit { colour } else { colour.gamma_multiply(0.3) });
        }),
        Measure::Slots { used, total } => cells(ui, width.min(total as f32 * 40.0), 14.0, total as usize, |p, r, i| {
            if i < used as usize {
                p.rect_filled(r, 2, colour);
            } else {
                // An empty slot: a dashed outline.
                let r = r.shrink(0.5);
                let stroke = Stroke::new(1.0, colour.gamma_multiply(0.5));
                for (a, b) in [(r.left_top(), r.right_top()), (r.right_top(), r.right_bottom()), (r.right_bottom(), r.left_bottom()), (r.left_bottom(), r.left_top())] {
                    p.extend(egui::Shape::dashed_line(&[a, b], stroke, 3.0, 2.0));
                }
            }
        }),
    }
}

/// `n` cells across `width`, `height` tall, 3 px apart, each drawn by `paint`.
fn cells(ui: &mut Ui, width: f32, height: f32, n: usize, paint: impl Fn(&egui::Painter, Rect, usize)) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    if n == 0 {
        return;
    }
    let gap = if n > 32 { 1.0 } else { 3.0 };
    let w = ((width - gap * (n - 1) as f32) / n as f32).max(1.0);
    let p = ui.painter();
    for i in 0..n {
        let x = rect.left() + i as f32 * (w + gap);
        paint(p, Rect::from_min_size(Pos2::new(x, rect.top()), vec2(w, height)), i);
    }
}

/// A band's details: label left, value right, a faint rule under each, in
/// two columns where there is room, the first half of the rows on the left.
/// Each column is laid out on its own, so a value that wraps moves only the
/// rows under it.
fn details(ui: &mut Ui, rows: &[(String, String)]) {
    let width = ui.available_width();
    // A lone row keeps one column's width, its value near its label.
    let columns = if width >= 560.0 { 2 } else { 1 };
    let gap = 40.0;
    let col_w = (width - gap * (columns - 1) as f32) / columns as f32;
    let per = rows.len().div_ceil(columns);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (i, chunk) in rows.chunks(per.max(1)).enumerate() {
            if i > 0 {
                ui.add_space(gap);
            }
            ui.vertical(|ui| {
                ui.set_width(col_w);
                ui.spacing_mut().item_spacing.y = 0.0;
                for (k, v) in chunk {
                    parts::detail_row(ui, k, v, theme::of_ui(ui).text, |_| {});
                }
            });
        }
    });
}

/// Storage's disks, across the whole width: "Samsung SSD 980 PRO 2TB" left,
/// "NVMe · 2.0 TB · system disk" and a bar of how full it is right.
fn disk_rows(ui: &mut Ui, disks: &[(String, Option<f32>)], colour: Color32) {
    ui.spacing_mut().item_spacing.y = 0.0;
    for (line, fill) in disks {
        let (model, rest) = line.split_once(" \u{b7} ").unwrap_or((line.as_str(), ""));
        parts::detail_row(ui, model, rest, theme::of_ui(ui).text, |ui| {
            if let Some(f) = fill {
                ui.add_space(4.0);
                ui.allocate_ui(vec2(120.0, 16.0), |ui| {
                    ui.add_space(4.0);
                    level_bar(ui, 120.0, *f, colour);
                });
                ui.add_space(12.0);
            }
        });
    }
}
