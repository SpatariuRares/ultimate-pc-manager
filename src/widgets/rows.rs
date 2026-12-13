//! Tree rows and their header, the confirm window, the busy note, the admin menu
//! item and the search field.

use super::*;

/// What comes before a tree row's name.
#[derive(Clone, Copy, Debug)]
pub enum RowLead {
    /// An arrow (open or closed) and an optional icon: a row that opens.
    Caret { open: bool, icon: Option<Glyph> },
    /// An icon in the arrow's place's neighbour: a heading that does not open.
    Icon(Glyph),
    /// A small dot of the group's colour: a leaf.
    Dot(Color32),
}

/// One row of a Sensor / Value / Min / Avg / Max tree.
pub struct TreeRow<'a> {
    pub depth: u8,
    pub lead: RowLead,
    pub name: &'a str,
    /// Headings of devices: semibold.
    pub strong: bool,
    /// Faint name: nothing to read.
    pub grey: bool,
    /// Small faint words after the name (a GPU's clock and power).
    pub note: &'a str,
    pub value: &'a str,
    /// The value is why it is missing: faint italics.
    pub missing: bool,
    /// The value is old: an amber "(stale)" after it.
    pub stale: bool,
    pub min: &'a str,
    pub avg: &'a str,
    pub max: &'a str,
    pub selected: bool,
}

/// Widths of the Value, Min, Avg and Max columns of [`tree_row`].
pub const TREE_COLUMNS: [f32; 4] = [210.0, 92.0, 92.0, 92.0];
/// Height of a [`tree_row`].
pub const TREE_ROW_HEIGHT: f32 = 28.0;

/// Right-aligns `g` in the column ending at `right`.
fn cell(p: &egui::Painter, g: std::sync::Arc<egui::Galley>, right: f32, cy: f32) {
    let pos = Pos2::new(right - 10.0 - g.size().x, cy - g.size().y / 2.0);
    p.galley(pos, g, Color32::PLACEHOLDER);
}

/// The header of a tree (Design A): Sensor on the left, the value columns
/// right-aligned, in the label grey over a rule.
pub fn tree_header(ui: &mut Ui, width: f32, labels: [&str; 5]) {
    let t = crate::theme::of_ui(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
    let p = ui.painter();
    p.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, t.line));
    let cy = rect.center().y;
    p.text(Pos2::new(rect.left() + 10.0, cy), egui::Align2::LEFT_CENTER, labels[0], t.fonts.label.clone(), t.label);
    let mut right = rect.right();
    for (i, w) in TREE_COLUMNS.iter().enumerate().rev() {
        p.text(Pos2::new(right - 10.0, cy), egui::Align2::RIGHT_CENTER, labels[i + 1], t.fonts.label.clone(), t.label);
        right -= w;
    }
}

/// Draws one tree row `width` wide (Design A); click it to open/close or
/// select it. Value, Min, Avg and Max are right-aligned; a cut value shows in
/// full on hover.
pub fn tree_row(ui: &mut Ui, row: &TreeRow, width: f32) -> egui::Response {
    let t = crate::theme::of_ui(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, TREE_ROW_HEIGHT), Sense::click());
    let ink = if row.grey {
        t.faint
    } else if row.selected {
        t.on_selected
    } else {
        t.text
    };
    let p = ui.painter().clone();
    if row.selected {
        p.rect_filled(rect, CornerRadius::same(5), t.selected);
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(5), t.hover);
    }
    let cy = rect.center().y;
    let mut x = rect.left() + 10.0 + row.depth as f32 * 18.0;
    match row.lead {
        RowLead::Caret { open, icon } => {
            disclosure(&p, Pos2::new(x + 7.0, cy), open);
            x += 20.0;
            if let Some(g) = icon {
                glyph(&p, Pos2::new(x + 8.0, cy), 16.0, g, icons::Ink::Theme);
                x += 22.0;
            }
        }
        RowLead::Icon(g) => {
            x += 20.0;
            glyph(&p, Pos2::new(x + 8.0, cy), 16.0, g, icons::Ink::Theme);
            x += 22.0;
        }
        RowLead::Dot(col) => {
            x += 20.0;
            p.circle_filled(Pos2::new(x + 3.0, cy), 3.0, col);
            x += 12.0;
        }
    }
    let name_end = rect.right() - TREE_COLUMNS.iter().sum::<f32>() - 8.0;
    let name = if row.strong {
        let mut job = egui::text::LayoutJob::single_section(row.name.to_string(), egui::TextFormat { font_id: egui::FontId::new(13.0, crate::theme::semibold()), color: ink, ..Default::default() });
        job.wrap = egui::text::TextWrapping::truncate_at_width((name_end - x).max(1.0));
        ui.painter().layout_job(job)
    } else {
        fitted(ui, row.name, 13.0, ink, false, name_end - x)
    };
    let after = x + name.size().x;
    p.galley(Pos2::new(x, cy - name.size().y / 2.0), name, ink);
    let sub = crate::widgets::parts::sub_colour(&t, row.selected);
    if !row.note.is_empty() && name_end - after > 40.0 {
        let note = fitted(ui, row.note, 12.0, sub, false, name_end - after - 12.0);
        p.galley(Pos2::new(after + 12.0, cy - note.size().y / 2.0), note, sub);
    }
    let mut right = rect.right();
    let [vw, nw, aw, xw] = TREE_COLUMNS;
    for (text, w) in [(row.max, xw), (row.avg, aw), (row.min, nw)] {
        if !text.is_empty() {
            cell(&p, fitted(ui, text, 13.0, t.soft, false, w - 16.0), right, cy);
        }
        right -= w;
    }
    let mut cut = false;
    if !row.value.is_empty() {
        let room = vw - 20.0;
        if row.stale {
            let tag = fitted(ui, "(stale)", 11.5, t.amber, false, room);
            let tag_w = tag.size().x;
            cell(&p, tag, right, cy);
            let g = fitted(ui, row.value, 13.0, t.faint, false, room - tag_w - 5.0);
            cut = g.elided;
            cell(&p, g, right - tag_w - 5.0, cy);
        } else {
            let color = if row.missing { t.faint } else { ink };
            let g = fitted(ui, row.value, 13.0, color, row.missing, room);
            cut = g.elided;
            cell(&p, g, right, cy);
        }
    }
    if cut { resp.on_hover_text(row.value) } else { resp }
}

/// The "Create a restore point first" option of a confirm dialog: the same
/// administrator prompt carries it, so it costs no extra prompt.
pub fn restore_point_option(ui: &mut Ui, on: &mut bool) -> egui::Response {
    let th = crate::theme::of_ui(ui);
    ui.horizontal(|ui| {
        let r = ui.checkbox(on, "Create a restore point first");
        ui.label(egui::RichText::new("(same administrator prompt)").size(11.5).color(th.label));
        r
    })
    .inner
}

/// What a confirm dialog says while another job runs (one job at a time):
/// nothing when `idle`. The dialog disables its confirm button alongside.
pub fn busy_note(ui: &mut Ui, text: &str, idle: bool) {
    if !idle {
        let th = crate::theme::of_ui(ui);
        ui.label(egui::RichText::new(text).color(th.amber));
    }
}

/// A context-menu entry that asks Windows for administrator permission: the
/// UAC shield sits before the words. Greyed out while `enabled` is false.
pub fn admin_menu_item(ui: &mut Ui, label: &str, enabled: bool) -> egui::Response {
    let r = ui.add_enabled(enabled, egui::Button::new(format!("      {label}")));
    let ink = if enabled { icons::Ink::Theme } else { icons::Ink::Faded };
    parts::shield(ui.painter(), Pos2::new(r.rect.left() + 16.0, r.rect.center().y), ink);
    r
}

/// The stronger warning of a risky action: the warning in red and a box the
/// user must tick ("I understand, continue anyway") before going on. The
/// caller keeps its confirm button off until `understood` is true.
pub fn strong_confirm(ui: &mut Ui, warning: &str, understood: &mut bool) -> egui::Response {
    let th = crate::theme::of_ui(ui);
    ui.label(egui::RichText::new(warning).strong().color(th.red));
    ui.checkbox(understood, "I understand, continue anyway")
}

/// What a confirm dialog is made of besides its own content (see
/// [`confirm_window`]).
pub struct ConfirmWindow<'a> {
    pub title: &'a str,
    /// The confirm button's words.
    pub confirm: &'a str,
    /// The confirm button asks Windows for administrator permission (the
    /// UAC shield before its words).
    pub admin: bool,
    /// What the confirm button needs besides a free job and a ticked warning.
    pub enabled: bool,
    /// The "Create a restore point first" option, when the change offers one.
    pub restore_point: Option<&'a mut bool>,
    /// A stronger warning with the box to tick first, when the action is risky.
    pub strong_warning: Option<(&'a str, &'a mut bool)>,
    /// What to say while another job runs and whether none does; the confirm
    /// button waits for a free job. `None` for a dialog that never waits.
    pub busy: Option<(&'a str, bool)>,
}

impl<'a> ConfirmWindow<'a> {
    /// A dialog with a plain confirm button and nothing else.
    pub fn new(title: &'a str, confirm: &'a str) -> Self {
        ConfirmWindow { title, confirm, admin: false, enabled: true, restore_point: None, strong_warning: None, busy: None }
    }
}

/// A confirm dialog: a centred window without collapse or resize, its own
/// `body`, then the stronger warning, the restore point option and the busy
/// note when the dialog has them, and the Confirm and Cancel buttons.
/// Gives `Some(true)` on Confirm, `Some(false)` on Cancel and `None` while
/// the dialog waits for the user's answer.
pub fn confirm_window(ctx: &egui::Context, spec: ConfirmWindow<'_>, body: impl FnOnce(&mut Ui)) -> Option<bool> {
    let ConfirmWindow { title, confirm, admin, enabled, restore_point, strong_warning, busy } = spec;
    let mut decided = None;
    egui::Window::new(title).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
        body(ui);
        let mut ticked = true;
        if let Some((warning, understood)) = strong_warning {
            strong_confirm(ui, warning, understood);
            ticked = *understood;
        }
        if let Some(on) = restore_point {
            restore_point_option(ui, on);
        }
        let idle = busy.map_or(true, |(text, idle)| {
            busy_note(ui, text, idle);
            idle
        });
        ui.horizontal(|ui| {
            let ready = enabled && idle && ticked;
            let clicked = if admin { parts::admin_button(ui, confirm, false, ready).clicked() } else { ui.add_enabled(ready, egui::Button::new(confirm)).clicked() };
            if clicked {
                decided = Some(true);
            }
            if ui.button(crate::i18n::t("shell.confirm.cancel")).clicked() {
                decided = Some(false);
            }
        });
    });
    decided
}

/// A search field with the magnifier glyph, up to `width` wide. The
/// magnifier stays on the left in a right-to-left header too.
pub fn search_field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> egui::Response {
    let line = ui.visuals().widgets.inactive.bg_stroke;
    let mut out = None;
    // The field gets a box `width` wide of its own: laid out left to right
    // straight inside a right-to-left row, the frame would span the whole row.
    let size = vec2(width, ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        egui::Frame::new().stroke(line).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (r, _) = ui.allocate_exact_size(vec2(15.0, 15.0), Sense::hover());
            glyph(ui.painter(), r.center(), 15.0, Glyph::Search, icons::Ink::Theme);
            out = Some(ui.add(egui::TextEdit::singleline(text).hint_text(hint).frame(false).desired_width(width - 37.0)));
        });
    });
    out.expect("drawn above")
}
