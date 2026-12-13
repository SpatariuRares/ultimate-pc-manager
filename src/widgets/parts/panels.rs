//! The status band, the warm and neutral notes, the row fill, the tiles, the side
//! panel, the header dropdown and the list with its side panel.

use super::*;

/// What stands before a status band's headline.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mark {
    None,
    /// Work is running: a spinner.
    Busy,
    /// A coloured dot: amber when a decision waits, red for a problem.
    Dot(Color32),
    /// A green tick: nothing to fix.
    Tick,
}

/// The parts of a status band a page fills.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BandArea {
    /// Under the headline and its sub-line, beside the actions.
    Body,
    /// The right-hand column: the main action and its captions.
    Actions,
    /// Across the band, under the rest (cards, tiles).
    Below,
}

/// The status band at the top of a page that answers a question: a mark,
/// a one-sentence headline (Inter SemiBold 20), an optional note after
/// it and a sub-line under it, then what the page adds in each
/// [`BandArea`].
pub struct StatusBand<'a> {
    pub mark: Mark,
    pub headline: &'a str,
    pub note: Option<&'a str>,
    pub sub: Option<&'a str>,
    /// Width of the actions column.
    pub actions_width: f32,
    /// What screen readers hear for the headline, when not its words.
    pub spoken: Option<&'a str>,
}

impl<'a> StatusBand<'a> {
    pub fn new(mark: Mark, headline: &'a str) -> Self {
        StatusBand { mark, headline, note: None, sub: None, actions_width: 220.0, spoken: None }
    }

    /// What screen readers hear for the headline (a fuller summary).
    pub fn spoken(mut self, spoken: &'a str) -> Self {
        self.spoken = Some(spoken);
        self
    }

    /// Small words after the headline ("Checked today at 21:03").
    pub fn note(mut self, note: &'a str) -> Self {
        self.note = Some(note);
        self
    }

    /// The line under the headline.
    pub fn sub(mut self, sub: &'a str) -> Self {
        self.sub = Some(sub);
        self
    }

    pub fn actions_width(mut self, width: f32) -> Self {
        self.actions_width = width;
        self
    }

    /// Draws the band; `add` is called for each area in turn (body,
    /// actions, below).
    pub fn show(self, ui: &mut Ui, mut add: impl FnMut(&mut Ui, BandArea)) {
        let t = theme::of_ui(ui);
        egui::Frame::new()
            .fill(t.band)
            .stroke(Stroke::new(1.0, t.line))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(22, 18))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.horizontal_top(|ui| {
                    let left_w = (ui.available_width() - self.actions_width - 24.0).max(200.0);
                    ui.vertical(|ui| {
                        ui.set_width(left_w);
                        ui.spacing_mut().item_spacing.y = 8.0;
                        ui.horizontal_wrapped(|ui| {
                            match self.mark {
                                Mark::None => {}
                                Mark::Busy => {
                                    ui.spinner();
                                }
                                Mark::Dot(c) => {
                                    let (r, _) = ui.allocate_exact_size(vec2(14.0, 24.0), egui::Sense::hover());
                                    ui.painter().circle_filled(r.center(), 6.0, c);
                                }
                                Mark::Tick => {
                                    let (r, _) = ui.allocate_exact_size(vec2(18.0, 24.0), egui::Sense::hover());
                                    crate::widgets::tick(ui.painter(), r.center());
                                }
                            }
                            let line = ui.label(RichText::new(self.headline).font(t.fonts.band_title.clone()).color(t.text));
                            if let Some(spoken) = self.spoken {
                                line.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, spoken));
                            }
                            if let Some(note) = self.note {
                                ui.add_space(6.0);
                                ui.label(RichText::new(note).font(t.fonts.label.clone()).color(t.label));
                            }
                        });
                        if let Some(sub) = self.sub {
                            ui.add(egui::Label::new(RichText::new(sub).font(t.fonts.label.clone()).color(t.label)).wrap());
                        }
                        add(ui, BandArea::Body);
                    });
                    ui.vertical(|ui| {
                        ui.set_width(self.actions_width);
                        ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| add(ui, BandArea::Actions));
                    });
                });
                add(ui, BandArea::Below);
            });
    }
}

/// A note on a fill, for a decision to weigh (`warm`) or for what Windows
/// can't tell (neutral).
fn note(ui: &mut Ui, text: &str, fill: Color32, ink: Color32) {
    egui::Frame::new().fill(fill).corner_radius(CornerRadius::same(5)).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(text).color(ink)).wrap());
    });
}

/// The warm note: something to decide, with the number that matters.
pub fn warm_note(ui: &mut Ui, text: &str) {
    let t = theme::of_ui(ui);
    note(ui, text, t.warm_note, t.warm_note_text);
}

/// The neutral note: what Windows can't tell us.
pub fn neutral_note(ui: &mut Ui, text: &str) {
    let t = theme::of_ui(ui);
    note(ui, text, t.neutral_note, t.neutral_note_text);
}

/// Paints a list row's background: the selection blue when `selected`,
/// the hover tone under the pointer, nothing otherwise.
pub fn row_fill(p: &Painter, rect: egui::Rect, selected: bool, hovered: bool) {
    let t = theme::current(p.ctx());
    if selected {
        p.rect_filled(rect, CornerRadius::same(4), t.selected);
    } else if hovered {
        p.rect_filled(rect, CornerRadius::same(4), t.hover);
    }
}

/// The colour of a row's explaining line: light blue on the selection,
/// faint otherwise.
pub fn sub_colour(t: &Theme, selected: bool) -> Color32 {
    if selected { t.selected_sub } else { t.faint }
}

/// A key-figure tile `width` wide on the panel: its label, the figure in the
/// display face (or, when `missing`, why it is missing, faint) and an
/// optional note under it.
pub fn kpi_tile(ui: &mut Ui, width: f32, label: &str, value: &str, note: Option<&str>, missing: bool) -> Response {
    tile(ui, width, label, value, note, missing, None)
}

/// A [`kpi_tile`] whose figure needs attention: the figure in `alert`
/// (amber, red) and the outline in a softer tone of it.
pub fn alert_tile(ui: &mut Ui, width: f32, label: &str, value: &str, note: Option<&str>, alert: Color32) -> Response {
    tile(ui, width, label, value, note, false, Some(alert))
}

fn tile(ui: &mut Ui, width: f32, label: &str, value: &str, note: Option<&str>, missing: bool, alert: Option<Color32>) -> Response {
    let t = theme::of_ui(ui);
    egui::Frame::new()
        .fill(t.panel)
        .stroke(Stroke::new(1.0, alert.map_or(t.line, |a| a.gamma_multiply(0.45))))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(width - 26.0);
            ui.set_min_height(58.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.add(egui::Label::new(RichText::new(label).font(t.fonts.label.clone()).color(t.label)).truncate());
                if missing {
                    ui.add(egui::Label::new(RichText::new(value).size(13.0).italics().color(t.faint)).wrap());
                } else {
                    let face = crate::widgets::display_font(ui, 17.0);
                    ui.add(egui::Label::new(RichText::new(value).font(face).color(alert.unwrap_or(t.text))).truncate());
                }
                if let Some(n) = note {
                    ui.add(egui::Label::new(RichText::new(n).size(11.5).color(t.faint)).truncate());
                }
            });
        })
        .response
}

/// Words that act like a link ("See up to 8 examples", "Dismiss"): the link
/// colour and a pointing hand under the pointer.
pub fn link_button(ui: &mut Ui, label: &str) -> Response {
    let t = theme::of_ui(ui);
    ui.add(egui::Button::new(RichText::new(label).font(t.fonts.row.clone()).color(t.link)).frame(false))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A section's title in a side panel ("File Type", "History"): Space Grotesk 14
/// in the text colour.
pub fn section_title(ui: &mut Ui, text: &str) -> Response {
    let t = theme::of_ui(ui);
    ui.label(RichText::new(text).font(t.fonts.section_title.clone()).color(t.text))
}

/// What the side panel says while no single row is chosen (a catalog key).
pub const EMPTY_DETAIL: &str = "packageManager.panel.placeholder";

/// The side panel beside a list: the chosen row's details and actions, or
/// its empty text.
pub struct SidePanel<'a> {
    id: &'a str,
}

impl<'a> SidePanel<'a> {
    /// `id` keeps the panel's scroll position apart from other panels'.
    pub fn new(id: &'a str) -> Self {
        SidePanel { id }
    }

    /// Fills the space given with the panel; `add` draws `item`'s details,
    /// or the empty text shows when there is no item.
    pub fn show<T>(self, ui: &mut Ui, item: Option<T>, add: impl FnOnce(&mut Ui, T)) {
        let t = theme::of_ui(ui);
        egui::Frame::new()
            .fill(t.panel)
            .stroke(Stroke::new(1.0, t.line))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(20, 18))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(ui.available_height() - 4.0);
                // Room for the scroll bar; nothing may widen the panel.
                let w = ui.available_width() - 12.0;
                egui::ScrollArea::vertical().id_salt(self.id).auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_max_width(w);
                    ui.spacing_mut().item_spacing.y = 7.0;
                    match item {
                        Some(item) => add(ui, item),
                        None => {
                            ui.add(egui::Label::new(RichText::new(crate::i18n::t(EMPTY_DETAIL)).color(t.label)).wrap());
                        }
                    }
                });
            });
    }
}

/// The UAC shield (the "admin-shield" glyph), centred on `c`.
pub fn shield(p: &Painter, c: Pos2, ink: crate::widgets::icons::Ink) {
    crate::widgets::icons::draw_glyph(p, c, 15.0, "admin-shield", ink);
}

/// A page header's button ("Start", "+ Run new task"): 32 high, as tall as
/// Refresh, on the control fill.
pub fn header_button(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    ui.add_enabled(enabled, egui::Button::new(label).min_size(vec2(0.0, HEADER_BUTTON_HEIGHT)))
}

pub const HEADER_BUTTON_HEIGHT: f32 = 32.0;

/// One entry of a header dropdown such as the Processes page's "Process
/// View ⌄": an item the user clicks (a toggle when `checked` is `Some`,
/// greyed when not `enabled`), or a separator line.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DropItem<T> {
    Item { id: T, label: &'static str, checked: Option<bool>, enabled: bool },
    Separator,
}

/// A page header's dropdown: a header button reading `label` with a chevron
/// after it, whose menu lists `items` in order. Returns the id of the item
/// clicked this frame. With no items the button opens nothing.
pub fn dropdown_button<T: Copy>(ui: &mut Ui, label: &str, items: &[DropItem<T>]) -> Option<T> {
    // Room after the words for the chevron glyph, as on "More actions".
    let resp = header_button(ui, &format!("{label}     "), true);
    chevron_down(ui.painter(), Pos2::new(resp.rect.right() - 16.0, resp.rect.center().y));
    if items.is_empty() {
        return None;
    }
    let mut picked = None;
    egui::Popup::menu(&resp).show(|ui| {
        for item in items {
            match *item {
                DropItem::Separator => {
                    ui.separator();
                }
                DropItem::Item { id, label, checked: Some(mut on), enabled } => {
                    if ui.add_enabled(enabled, egui::Checkbox::new(&mut on, label)).clicked() {
                        picked = Some(id);
                    }
                }
                DropItem::Item { id, label, checked: None, enabled } => {
                    if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                        picked = Some(id);
                    }
                }
            }
        }
    });
    picked
}

/// The side panel's width beside a list.
pub const SIDE_PANEL_WIDTH: f32 = 340.0;

/// A list with its side panel on the right, filling the space left: `list`
/// gets the left column and its width, then `panel` the right column and
/// what `list` returned (e.g. the row chosen this frame).
pub fn list_with_panel<R>(ui: &mut Ui, list: impl FnOnce(&mut Ui, f32) -> R, panel: impl FnOnce(&mut Ui, &R)) -> R {
    const GAP: f32 = 16.0;
    // The panel's frame (margins and line) adds 42 to its content width.
    let total = ui.available_width();
    let list_w = (total - SIDE_PANEL_WIDTH - GAP - 42.0).max(320.0);
    // The panel takes the rest of the row, so it ends with the band above.
    let panel_w = (total - list_w - GAP - 2.0 * ui.spacing().item_spacing.x).max(SIDE_PANEL_WIDTH);
    let height = ui.available_height();
    ui.horizontal_top(|ui| {
        let r = ui
            .allocate_ui_with_layout(vec2(list_w, height), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(list_w);
                // A list wider than its column (a table whose columns do not
                // fit) scrolls sideways rather than pushing the panel out of
                // the window.
                egui::ScrollArea::horizontal()
                    .id_salt("list-sideways")
                    .auto_shrink([false, false])
                    .show(ui, |ui| list(ui, list_w))
                    .inner
            })
            .inner;
        ui.add_space(GAP);
        ui.allocate_ui_with_layout(vec2(panel_w, height), egui::Layout::top_down(egui::Align::Min), |ui| panel(ui, &r));
        r
    })
    .inner
}
