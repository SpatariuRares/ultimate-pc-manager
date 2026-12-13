//! The page's lists and cards: the group's list and its rows, the File
//! Type legend, the drive cards and the status strip.

use super::*;

/// The list of the group chosen (File Size / File Type / Folder Size).
#[allow(clippy::too_many_arguments)]
pub(super) fn grouped_list(ui: &mut Ui, v: &View, group: Group, n: usize, selected: Option<&nav::Key>, t: &Theme, link: Link, asked: &mut Option<Ask>) {
    let rows = v.rows(group);
    if rows.is_empty() {
        return;
    }
    let title = match group {
        Group::FileSize => tn("diskSpace.page.largestFiles", n as u64, &[]),
        Group::FileType => text::file_types(rows.len() as u64),
        Group::FolderSize => group.label().to_string(),
    };
    ui.add_space(10.0);
    ui.label(RichText::new(title).font(FontId::new(14.0, theme::semibold())).color(t.text));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, t.line));
    ui.spacing_mut().item_spacing.y = 0.0;
    for row in rows {
        let cells = Cells {
            swatch: Some(row.category),
            size: text::size(row.bytes),
            size_width: 64.0,
            text: row.path.as_deref().unwrap_or(&row.label),
            path: row.path.is_some(),
            detail: row.detail.as_deref(),
            ..Cells::default()
        };
        match &row.path {
            Some(path) => {
                let p = PathBuf::from(path);
                let key = if group == Group::FolderSize { nav::Key::Folder(p) } else { nav::Key::File(p) };
                let on = selected == Some(&key);
                item_row(ui, &cells, key, on, t, link, asked);
            }
            None => {
                list_row(ui, &cells, false, false, t);
            }
        }
    }
}

/// The File Type legend: colour, name, files and size of each category
/// (sizes of empty ones dimmed).
pub(super) fn legend(ui: &mut Ui, v: &View, t: &Theme) {
    section_title(ui, tr("diskSpace.group.fileType"));
    // Before a scan every category shows zeros.
    let rows: Vec<(Category, u64, u64)> = if v.types.is_empty() {
        Category::ALL.iter().map(|&c| (c, 0, 0)).collect()
    } else {
        v.types.iter().map(|t| (t.category, t.files, t.bytes)).collect()
    };
    for (category, files, bytes) in rows {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        let p = ui.painter();
        let y = rect.center().y;
        swatch(p, Pos2::new(rect.left() + 5.0, y), Some(category));
        p.text(Pos2::new(rect.left() + 18.0, y), Align2::LEFT_CENTER, category.label(), FontId::proportional(13.0), t.text);
        let size_ink = if bytes == 0 { t.faint } else { t.text };
        p.text(Pos2::new(rect.right(), y), Align2::RIGHT_CENTER, text::size(bytes), FontId::proportional(13.0), size_ink);
        p.text(Pos2::new(rect.right() - 66.0, y), Align2::RIGHT_CENTER, text::files(files), FontId::proportional(12.0), t.faint);
    }
}

/// A small dot in the category's colour (nothing for none): the canvas's
/// colours, the same in both themes.
fn swatch(p: &egui::Painter, centre: Pos2, category: Option<Category>) {
    if let Some((red, green, blue)) = category.map(Category::colour) {
        p.circle_filled(centre, 5.0, Color32::from_rgb(red, green, blue));
    }
}

/// The cells of a list row, left to right.
#[derive(Default)]
pub(super) struct Cells<'a> {
    /// A colour square first (`Some(None)`: an empty slot).
    pub(super) swatch: Option<Option<Category>>,
    /// A label before the size ("Largest folder").
    pub(super) label: Option<&'a str>,
    /// The size, right-aligned in `size_width`.
    pub(super) size: String,
    pub(super) size_width: f32,
    /// The path (cut in the middle) or a name (cut at the end).
    pub(super) text: &'a str,
    pub(super) path: bool,
    /// Grey words on the right.
    pub(super) detail: Option<&'a str>,
}

/// One list row drawn from `cells`; the full text shows on hover when it
/// had to be cut. Selected rows get the selection fill (the shared row).
fn list_row(ui: &mut Ui, cells: &Cells, selected: bool, sense: bool, t: &Theme) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), if sense { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    row_fill(p, rect, selected, sense && resp.hovered());
    let ink = if selected { t.on_selected } else { t.text };
    let quiet = if selected { t.selected_sub } else { t.label };
    let y = rect.center().y;
    let font = FontId::proportional(13.0);
    let mut x = rect.left() + 8.0;
    if let Some(c) = cells.swatch {
        swatch(p, Pos2::new(x + 5.0, y), c);
        x += 20.0;
    }
    if let Some(l) = cells.label {
        p.text(Pos2::new(x, y), Align2::LEFT_CENTER, l, t.fonts.label.clone(), quiet);
        x += 114.0;
    }
    let size_font = FontId::proportional(13.0);
    p.text(Pos2::new(x + cells.size_width, y), Align2::RIGHT_CENTER, &cells.size, size_font.clone(), ink);
    p.text(Pos2::new(x + cells.size_width + 0.5, y), Align2::RIGHT_CENTER, &cells.size, size_font, ink);
    x += cells.size_width + 10.0;
    let mut right = rect.right() - 8.0;
    if let Some(d) = cells.detail {
        let quiet = if selected { t.selected_sub } else { t.faint };
        let g: std::sync::Arc<Galley> = p.layout_no_wrap(d.to_string(), FontId::proportional(12.0), quiet);
        // The detail gives way to the path in a narrow row.
        if right - g.size().x - 12.0 - x > 120.0 {
            right -= g.size().x;
            p.galley(Pos2::new(right, y - g.size().y / 2.0), g, quiet);
            right -= 12.0;
        }
    }
    let (shown, cut) = if cells.path {
        fit_path(ui, cells.text, &font, right - x)
    } else {
        let g = crate::widgets::fitted(ui, cells.text, 13.0, ink, false, right - x);
        let cut = g.size().x + 1.0 < p.layout_no_wrap(cells.text.to_string(), font.clone(), ink).size().x;
        (g.text().to_string(), cut)
    };
    p.text(Pos2::new(x, y), Align2::LEFT_CENTER, shown, font, ink);
    if cut { resp.on_hover_text(cells.text) } else { resp }
}

/// One item row: [`list_row`] with the item's actions in its context
/// menu. True when clicked.
pub(super) fn item_row(ui: &mut Ui, cells: &Cells, key: nav::Key, selected: bool, t: &Theme, link: Link, asked: &mut Option<Ask>) -> bool {
    let path = cells.text.to_string();
    let resp = list_row(ui, cells, selected, true, t);
    resp.context_menu(|ui| {
        let item = link(Path::new(&path));
        if let Some(a) = item_actions(ui, &key, &item) {
            *asked = Some(a);
            ui.close();
        }
    });
    resp.clicked()
}

/// One block per drive: name (Space Grotesk), file system, used / free bar in
/// the disk's colour (red past 90%).
pub(super) fn drive_cards(ui: &mut Ui, disks: &[&DiskRow], color: Color32, t: &Theme) {
    for (i, d) in disks.iter().enumerate() {
        if i > 0 {
            ui.add_space(10.0);
        }
        let used = d.total.saturating_sub(d.free);
        let frac = if d.total > 0 { used as f32 / d.total as f32 } else { 0.0 };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                let label = if d.name.is_empty() { d.mount.clone() } else { format!("{} ({})", d.mount, d.name) };
                let extra = if d.removable { format!(" \u{2022} {}", tr("diskSpace.page.removable")) } else { String::new() };
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(format!("{} \u{2022} {}{}", d.fs, d.kind, extra)).font(t.fonts.label.clone()).color(t.label));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(label).font(t.fonts.figure_small.clone()).color(t.text)).truncate());
                    });
                });
            });
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(3), t.hover);
            let bar = if frac > 0.9 { t.red } else { color };
            ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(r.width() * frac, r.height())), CornerRadius::same(3), bar);
            ui.label(RichText::new(tf("diskSpace.page.driveSpace", &[("free", &fmt_bytes(d.free)), ("total", &fmt_bytes(d.total)), ("used", &format!("{:.0}", frac * 100.0))])).font(t.fonts.label.clone()).color(t.label));
        });
    }
}

/// The status strip (bottom): the LED bar, phase word and last scan, and
/// under them the progress and the note.
pub(super) fn status_strip(ui: &mut Ui, v: &View, t: &Theme) {
    let outer = egui::Frame::NONE.inner_margin(Margin { top: 12, bottom: 2, ..Default::default() });
    egui::TopBottomPanel::bottom("disk-space-strip").frame(outer).show_separator_line(false).show_inside(ui, |ui| {
        egui::Frame::new().fill(t.panel).stroke(Stroke::new(1.0, t.line)).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let fill = v.strip_fill();
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    let last = v.strip_last();
                    if !last.is_empty() {
                        ui.label(RichText::new(last).font(t.fonts.row.clone()).color(t.label));
                    }
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(RichText::new(v.phase.label()).font(t.fonts.row.clone()).color(t.text));
                        if let Some(c) = strip_dot(v.phase, t) {
                            let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                            ui.painter().circle_filled(r.center(), 4.0, c);
                        }
                    });
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        level_bar(ui, ui.available_width(), fill, t.graphs.disk);
                    });
                });
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                if v.running.is_some() {
                    ui.label(RichText::new(text::progress(v.progress, v.files, v.bytes)).font(t.fonts.label.clone()).color(t.label));
                    if let Some(left) = &v.left {
                        ui.label(RichText::new(left).font(t.fonts.label.clone()).color(t.label));
                    }
                    ui.label(RichText::new(tr("diskSpace.strip.keepsRunning")).font(t.fonts.label.clone()).color(t.label));
                } else if let Some(note) = v.history_note() {
                    ui.label(RichText::new(note).font(t.fonts.label.clone()).color(t.label));
                }
            });
        });
    });
}
