//! System report's parts: titled cards, check rows, status words and the wells.

use super::*;

// ---- System report's parts (board P20) ----

/// A card with a Space Grotesk 17 title ("What goes in"), on the panel
/// fill in a line outline.
pub fn titled_card<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = theme::of_ui(ui);
    egui::Frame::new()
        .fill(t.panel)
        .stroke(Stroke::new(1.0, t.line))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(18, 16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).font(FontId::new(17.0, theme::display())).color(t.text));
            ui.add_space(4.0);
            add(ui)
        })
        .inner
}

/// A tick box with its name and an explaining line under it (`sub_ink`:
/// the label colour, amber for a choice to weigh). The whole row toggles
/// `on`; a disabled row is faint and does not change.
pub fn check_row(ui: &mut Ui, on: &mut bool, name: &str, sub: &str, sub_ink: Color32, enabled: bool) -> Response {
    let t = theme::of_ui(ui);
    let width = ui.available_width();
    let name_ink = if enabled { t.text } else { t.faint };
    let sub_ink = if enabled { sub_ink } else { t.faint };
    let inner = ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let (box_rect, _) = ui.allocate_exact_size(vec2(16.0, 18.0), egui::Sense::hover());
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.set_width(width - 26.0);
            ui.label(RichText::new(name).font(t.fonts.row.clone()).color(name_ink));
            ui.add(egui::Label::new(RichText::new(sub).font(t.fonts.label.clone()).color(sub_ink)).wrap());
        });
        box_rect
    });
    let row = inner.response.rect.expand2(vec2(0.0, 4.0));
    let mut resp = ui.interact(row, ui.id().with(("check_row", name)), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let side = egui::Rect::from_center_size(inner.inner.center() + vec2(0.0, 1.0), vec2(16.0, 16.0));
    let (fill, line) = match (*on, enabled) {
        (true, true) => (t.primary, t.primary),
        (_, false) => (Color32::TRANSPARENT, t.line),
        (false, true) => (Color32::TRANSPARENT, t.control_line),
    };
    ui.painter().rect(side, CornerRadius::same(3), fill, Stroke::new(1.0, line), egui::StrokeKind::Inside);
    if *on && enabled {
        crate::widgets::icons::draw_glyph(ui.painter(), side.center(), 14.0, "done", crate::widgets::icons::Ink::On(t.on_primary));
    }
    if enabled && resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let checked = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, checked, name));
    resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default })
}

/// A status word after its coloured dot: `dot` says the state, `ink` the
/// word (Settings › AI clients' Status).
pub fn status_word(ui: &mut Ui, word: &str, dot: Color32, ink: Color32) -> Response {
    let t = theme::of_ui(ui);
    // In a right-to-left row (a setting's control) the word is placed
    // first so the dot still reads before it.
    let backwards = ui.layout().prefer_right_to_left();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let word = |ui: &mut Ui| ui.label(RichText::new(word).font(t.fonts.row.clone()).color(ink));
        let dot = |ui: &mut Ui| {
            let (r, _) = ui.allocate_exact_size(vec2(8.0, 16.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 4.0, dot);
        };
        if backwards {
            let said = word(ui);
            dot(ui);
            said
        } else {
            dot(ui);
            word(ui)
        }
    })
    .inner
}

/// The text well (DESIGN.md): well fill, 8 px corners, 16 x 12 px
/// padding, as wide as its space, around `add`.
fn well<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = theme::of_ui(ui);
    egui::Frame::new()
        .fill(t.well)
        .stroke(Stroke::new(1.0, t.well_line))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// The text well's text: monospace 12 px in ink-soft.
fn well_text(ui: &Ui, text: &str) -> RichText {
    RichText::new(text).monospace().size(12.0).color(theme::of_ui(ui).soft)
}

/// Raw text the user may copy, in the text well, as tall as the text.
pub fn code_well(ui: &mut Ui, text: &str) -> Response {
    well(ui, |ui| {
        let text = well_text(ui, text);
        ui.add(egui::Label::new(text).wrap().selectable(true))
    })
}

/// Monospaced text in the text well, `height` tall, scrolling inside (a
/// preview of a file's text).
pub fn text_well(ui: &mut Ui, id: &str, text: &str, height: f32) {
    well(ui, |ui| {
        egui::ScrollArea::vertical().id_salt(id).min_scrolled_height(height).max_height(height).auto_shrink([false, false]).show(ui, |ui| {
            let text = well_text(ui, text);
            ui.add(egui::Label::new(text).wrap());
        });
    });
}
