//! Startup apps' Scheduled tab parts: band notices, named switches, state cells,
//! figure pairs, ruled actions and the missing-facility card.

use super::*;

// ---- Design A scheduled tasks (#342) ----
// Startup apps' Scheduled tab (board P21): the notice with its dot inside
// a band, the named switch, the state cell with its dot, the panel's pair
// of figures, the actions under a rule and the card that replaces a page
// whose facility the system lacks.

/// A note inside a status band with a dot before its words: red for a
/// source that could not be read ([`crate::widgets::Tone::Bad`]), amber
/// for what this account cannot see ([`crate::widgets::Tone::Warm`]).
pub fn band_notice(ui: &mut Ui, tone: crate::widgets::Tone, text: &str) {
    let t = theme::of_ui(ui);
    let mark = match tone {
        crate::widgets::Tone::Bad => t.red,
        crate::widgets::Tone::Warm => t.amber,
        crate::widgets::Tone::Neutral => t.label,
    };
    crate::widgets::note(ui, tone, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            crate::widgets::dot(ui, mark);
            ui.add(egui::Label::new(RichText::new(text).size(13.0)).wrap());
        });
    });
}

/// A [`switch`] with its words after it ("Show system tasks"): a click on
/// either flips `on`; screen readers hear the words and the state. True
/// when it was flipped.
pub fn labeled_switch(ui: &mut Ui, on: &mut bool, label: &str) -> bool {
    let t = theme::of_ui(ui);
    let row = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let knob = switch(ui, *on, true);
        let words = ui.add(egui::Label::new(RichText::new(label).color(t.text)).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
        (knob, words)
    });
    let (knob, words) = row.inner;
    let flipped = knob.clicked() || words.clicked();
    if flipped {
        *on = !*on;
    }
    let state = *on;
    knob.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, state, label));
    flipped
}

/// A table cell with a state: a small dot (none for a row without a
/// state) and the word in `ink`.
pub fn dot_cell(ui: &mut Ui, text: &str, dot: Option<Color32>, ink: CellInk, selected: bool) -> Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (r, _) = ui.allocate_exact_size(vec2(7.0, 7.0), egui::Sense::hover());
        if let Some(c) = dot {
            ui.painter().circle_filled(r.center(), 3.5, c);
        }
        cell_text(ui, text, ink, selected)
    })
    .inner
}

/// Two figures side by side at the top of a side panel ("Status On",
/// "Next run …"): each a label over its value in the display face, in its
/// colour.
pub fn panel_figures(ui: &mut Ui, items: &[(&str, &str, Color32)]) {
    let t = theme::of_ui(ui);
    let w = ((ui.available_width() - 10.0) / items.len().max(1) as f32).max(40.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        for (label, value, colour) in items {
            ui.allocate_ui_with_layout(vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(*label).font(t.fonts.label.clone()).color(t.label));
                let face = crate::widgets::display_font(ui, 16.0);
                ui.add(egui::Label::new(RichText::new(*value).font(face).color(*colour)).wrap());
            });
        }
    });
}

/// A side panel's actions: a rule across the panel, then `add` in a
/// wrapping row.
pub fn panel_actions<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = theme::of_ui(ui);
    ui.add_space(4.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, t.line));
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
        add(ui)
    })
    .inner
}

/// The card that stands in for a page (or a tab) whose facility this
/// system lacks: a crossed-out clock, the headline and why, centred.
pub fn unavailable_card(ui: &mut Ui, headline: &str, why: &str) {
    let t = theme::of_ui(ui);
    egui::Frame::new().fill(t.band).stroke(Stroke::new(1.0, t.line)).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(24, 40)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), egui::Sense::hover());
            crossed_clock(ui.painter(), r.center(), t.label);
            ui.label(RichText::new(headline).font(t.fonts.band_title.clone()).color(t.text));
            ui.add(egui::Label::new(RichText::new(why).color(t.soft)).wrap());
        });
    });
}

/// A clock face with its hands and a stroke across it, 40 wide, on `c`.
fn crossed_clock(p: &Painter, c: Pos2, ink: Color32) {
    let s = 40.0 / 24.0;
    let at = |x: f32, y: f32| Pos2::new(c.x + (x - 12.0) * s, c.y + (y - 12.0) * s);
    let line = Stroke::new(1.6, ink);
    p.circle_stroke(c, 9.0 * s, line);
    p.line_segment([at(12.0, 7.0), at(12.0, 12.0)], line);
    p.line_segment([at(12.0, 12.0), at(15.0, 14.0)], line);
    p.line_segment([at(4.5, 19.5), at(19.5, 4.5)], line);
}
