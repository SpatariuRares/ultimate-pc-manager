//! Design A tables: their look, sorting, load and the field cards.

use super::*;

// ---- Design A tables (#132) ----
//
// The look of Design A's lists for an `egui_extras::TableBuilder`: no
// stripes, the hover tone under the pointer, the selection blue with light
// words, headings in the label colour over a line.

/// Height of a table row and of its heading row.
pub const TABLE_ROW_HEIGHT: f32 = 28.0;
pub const TABLE_HEADER_HEIGHT: f32 = 26.0;

/// Runs `add`, which builds a `TableBuilder` on the `Ui` it is given, with
/// Design A's list look. Leave the builder's `striped` unset.
pub fn design_table<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = theme::of_ui(ui);
    ui.scope(|ui| {
        let v = &mut ui.style_mut().visuals;
        v.striped = false;
        v.widgets.hovered.bg_fill = t.hover;
        v.selection.bg_fill = t.selected;
        v.selection.stroke.color = t.on_selected;
        // A click on a cell's words picks the row, as in the other lists
        // (selectable words would take the click for text selection).
        ui.style_mut().interaction.selectable_labels = false;
        add(ui)
    })
    .inner
}

/// A column's heading: label-coloured words over the line that closes the
/// heading row.
pub fn column_heading(ui: &mut Ui, text: &str) {
    let t = theme::of_ui(ui);
    let cell = ui.max_rect();
    let half_gap = ui.spacing().item_spacing.x / 2.0;
    ui.painter().hline((cell.left() - half_gap)..=(cell.right() + half_gap), cell.bottom() - 0.5, Stroke::new(1.0, t.line));
    ui.label(RichText::new(text).font(t.fonts.label.clone()).color(t.label));
}

/// The role of a cell's words, which sets their colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CellInk {
    /// The row's name and main values.
    Main,
    /// Secondary words (descriptions, command lines), a size smaller.
    Soft,
    /// Words that matter little (an empty or "off" state), a size smaller.
    Faint,
    /// A good state ("Running").
    Good,
    /// A state on its way somewhere ("Starting", "Paused").
    Warn,
    /// A problem ("Failed").
    Bad,
}

/// A cell's words in the colour of their `ink`; in the `selected` row,
/// light on the selection blue.
pub fn cell_text(ui: &mut Ui, text: &str, ink: CellInk, selected: bool) -> Response {
    let t = theme::of_ui(ui);
    let (font, colour) = match ink {
        CellInk::Main => (t.fonts.row.clone(), if selected { t.on_selected } else { t.text }),
        CellInk::Good => (t.fonts.row.clone(), if selected { t.on_selected } else { t.green }),
        CellInk::Warn => (t.fonts.row.clone(), if selected { t.on_selected } else { t.amber }),
        CellInk::Bad => (t.fonts.row.clone(), if selected { t.on_selected } else { t.red }),
        CellInk::Soft => (t.fonts.label.clone(), if selected { t.selected_sub } else { t.soft }),
        CellInk::Faint => (t.fonts.label.clone(), sub_colour(&t, selected)),
    };
    ui.add(egui::Label::new(RichText::new(text).font(font).color(colour)).truncate())
}

// ---- Design A tables, sorting and load (#131) ----
//
// Extensions of the #132 tables for a list sorted by its columns and
// lit by load (Processes), and the field cards of System Info.

/// A column's heading that sorts the list when clicked: like
/// [`column_heading`], but the sorted column (`sort` = Some(descending))
/// stands out in the text colour, semibold, with an arrow for its
/// direction. The page sorts when the response is clicked.
pub fn sort_heading(ui: &mut Ui, text: &str, sort: Option<bool>) -> Response {
    sort_heading_total(ui, None, text, sort)
}

/// [`sort_heading`] with the machine's `total` before the title, "43% CPU",
/// the total in semibold in its part's colour.
pub fn sort_heading_total(ui: &mut Ui, total: Option<(&str, Color32)>, text: &str, sort: Option<bool>) -> Response {
    let t = theme::of_ui(ui);
    let cell = ui.max_rect();
    let half_gap = ui.spacing().item_spacing.x / 2.0;
    ui.painter().hline((cell.left() - half_gap)..=(cell.right() + half_gap), cell.bottom() - 0.5, Stroke::new(1.0, t.line));
    let (font, color) = match sort {
        Some(_) => (FontId::new(12.0, theme::semibold()), t.text),
        None => (t.fonts.label.clone(), t.label),
    };
    // Laid out here, not as a label: a table cell truncates a label to one
    // row, which cut "52% CPU" to "52%…". A heading stays on one line where
    // the column has room, wraps between its words to a second row where it
    // has not, and is cut only where two rows do not fit, leaving room for
    // the sort mark.
    let room = (cell.width() - if sort.is_some() { 18.0 } else { 0.0 }).max(8.0);
    let mut job = egui::text::LayoutJob::default();
    if let Some((value, ink)) = total {
        job.append(&format!("{value} "), 0.0, egui::TextFormat::simple(FontId::new(12.0, theme::semibold()), ink));
    }
    job.append(text, 0.0, egui::TextFormat::simple(font, color));
    job.wrap = egui::text::TextWrapping { max_width: room, max_rows: 2, break_anywhere: false, overflow_character: Some('\u{2026}') };
    let galley = ui.painter().layout_job(job);
    let (rect, r) = ui.allocate_exact_size(galley.size(), egui::Sense::click());
    // Like a label, drawn only where it can be seen (a column scrolled out
    // of view draws nothing).
    if ui.is_rect_visible(rect) {
        ui.painter().galley(rect.min, galley, color);
    }
    if let Some(desc) = sort {
        sort_mark(ui.painter(), Pos2::new(r.rect.right() + 8.0, r.rect.center().y), desc);
    }
    r
}

/// The heading of a column that sorts its table, its whole cell the
/// target, showing `sort`'s arrow while the table is sorted by it. True on
/// a click. It shows `label` (the column's words in the active language)
/// for the column `column` (the name the saved sort keeps, the same in
/// every language).
pub fn sortable_heading_of(ui: &mut Ui, column: &str, label: &str, sort: &crate::settings::TableSort) -> bool {
    let cell = ui.interact(ui.max_rect(), ui.id().with(("sortable-heading", column)), egui::Sense::click());
    let heading = sort_heading(ui, label, sort.shown(column));
    let both = cell.union(heading).on_hover_cursor(egui::CursorIcon::PointingHand);
    both.clicked()
}

/// The sort direction mark (the "sort-down" or "sort-up" glyph), the one
/// every sortable column heading uses.
pub fn sort_mark(p: &Painter, c: Pos2, descending: bool) {
    let name = if descending { "sort-down" } else { "sort-up" };
    crate::widgets::icons::draw_glyph(p, c, 11.0, name, crate::widgets::icons::Ink::Theme);
}

/// A dropdown's chevron (the "chevron-down" glyph), after a menu button's words.
pub fn chevron_down(p: &Painter, c: Pos2) {
    crate::widgets::icons::draw_glyph(p, c, 11.0, "chevron-down", crate::widgets::icons::Ink::Theme);
}

/// The tint of a busy cell: its part's `ink` (the processor's for CPU, the
/// memory's for Memory…), stronger as `level` (0..=1) rises; `None` while
/// it is idle. Load is the part's colour, not a warning's.
pub fn heat_fill(level: f32, ink: Color32) -> Option<Color32> {
    let level = level.clamp(0.0, 1.0);
    (level >= 0.02).then(|| ink.gamma_multiply(0.07 + 0.2 * level))
}

/// The tint of a process's CPU cell while its figures have just changed
/// (Highlight Process Updates).
pub fn lit_fill(t: &Theme) -> Color32 {
    t.green.gamma_multiply(0.22)
}

/// Lights the cell being drawn green: its row's figures just changed
/// (see [`lit_fill`]).
pub fn lit_cell(ui: &mut Ui) {
    let r = ui.max_rect().expand2(vec2(4.0, 1.0));
    ui.painter().rect_filled(r, CornerRadius::same(3), lit_fill(&theme::of_ui(ui)));
}

/// Lights the cell being drawn in its part's `ink` by how busy its figure
/// is (see [`heat_fill`]).
pub fn heat_cell(ui: &mut Ui, level: f32, ink: Color32) {
    if let Some(fill) = heat_fill(level, ink) {
        let r = ui.max_rect().expand2(vec2(4.0, 1.0));
        ui.painter().rect_filled(r, CornerRadius::same(3), fill);
    }
}

/// The width a tree chevron takes in a table cell.
pub const CHEVRON_WIDTH: f32 = 14.0;

/// A tree chevron in a table cell: pointing down while `open`, right
/// otherwise. A click on it opens or closes the row.
pub fn tree_chevron(ui: &mut Ui, open: bool, selected: bool) -> Response {
    let t = theme::of_ui(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(CHEVRON_WIDTH, CHEVRON_WIDTH), egui::Sense::click());
    let c = rect.center();
    let pts = if open {
        vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)]
    } else {
        vec![c + vec2(-2.0, -4.0), c + vec2(3.0, 0.0), c + vec2(-2.0, 4.0)]
    };
    ui.painter().add(egui::Shape::convex_polygon(pts, sub_colour(&t, selected), Stroke::NONE));
    resp
}

/// A card of named values (System Info's sections): its group in faint
/// words, its title, then each field's label over its value, in as many
/// columns of at least 190 as fit.
pub fn field_card(ui: &mut Ui, group: &str, title: &str, fields: &[(&str, String)]) {
    let t = theme::of_ui(ui);
    egui::Frame::new()
        .fill(t.panel)
        .stroke(Stroke::new(1.0, t.line))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(group).size(11.0).color(t.faint));
                ui.add_space(4.0);
                ui.label(RichText::new(title).font(FontId::new(15.0, theme::semibold())).color(t.text));
            });
            ui.add_space(4.0);
            let columns = ((ui.available_width() + 18.0) / (190.0 + 18.0)).floor().max(1.0) as usize;
            let width = (ui.available_width() - 18.0 * (columns - 1) as f32) / columns as f32;
            for chunk in fields.chunks(columns) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 18.0;
                    for (label, value) in chunk {
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(RichText::new(*label).font(t.fonts.label.clone()).color(t.label));
                            ui.add(egui::Label::new(RichText::new(value.as_str()).font(t.fonts.row.clone()).color(t.text)).wrap());
                        });
                    }
                });
                ui.add_space(6.0);
            }
        });
}
