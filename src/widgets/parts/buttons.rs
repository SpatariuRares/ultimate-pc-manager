//! Design A buttons (primary, administrator, outlined, destructive) and the
//! scope group with counts.

use super::*;

/// Heights of the buttons, from Design A's "Parts".
pub const PRIMARY_HEIGHT: f32 = 38.0;
pub const ADMIN_HEIGHT: f32 = 36.0;
pub const OUTLINE_HEIGHT: f32 = 34.0;

/// The face of button words: Inter 13, semibold for the main action.
pub(super) fn button_font(strong: bool) -> FontId {
    if strong { FontId::new(13.0, theme::semibold()) } else { FontId::proportional(13.0) }
}

/// Adds a button of exactly `height` whose words are `text`.
pub(super) fn sized_button(ui: &mut Ui, text: RichText, fill: Color32, line: Stroke, height: f32, pad: f32, enabled: bool) -> Response {
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = vec2(pad, 0.0);
        ui.spacing_mut().interact_size.y = height;
        let b = egui::Button::new(text).fill(fill).stroke(line).corner_radius(CornerRadius::same(4)).min_size(vec2(0.0, height));
        ui.add_enabled(enabled, b)
    })
    .inner
}

/// The page's main action: semibold words on the primary blue, 38 high.
pub fn primary_button(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    let t = theme::of_ui(ui);
    let text = RichText::new(label).font(button_font(true)).color(t.on_primary);
    sized_button(ui, text, t.primary, Stroke::NONE, PRIMARY_HEIGHT, 16.0, enabled)
}

/// The outlined buttons, 34 high: they differ only in ink, outline, fill
/// and weight.
#[derive(Clone, Copy)]
pub(super) enum Outlined {
    /// Words in a control-line outline.
    Plain,
    /// Strong words on the control fill.
    Secondary,
    /// Link words in a dim link outline.
    Link,
    /// Red words in a red outline.
    Destructive,
}

pub(super) fn outlined_button(ui: &mut Ui, label: &str, kind: Outlined, enabled: bool) -> Response {
    let t = theme::of_ui(ui);
    let (ink, line, fill) = match kind {
        Outlined::Plain => (t.text, t.control_line, Color32::TRANSPARENT),
        Outlined::Secondary => (t.text, t.control_line, ui.visuals().widgets.inactive.weak_bg_fill),
        Outlined::Link => (t.link, t.link.gamma_multiply(0.45), Color32::TRANSPARENT),
        Outlined::Destructive => (t.red, t.destructive_line, Color32::TRANSPARENT),
    };
    let mut text = RichText::new(label).font(button_font(false)).color(if enabled { ink } else { t.faint });
    if matches!(kind, Outlined::Secondary) {
        text = text.strong();
    }
    sized_button(ui, text, fill, Stroke::new(1.0, line), OUTLINE_HEIGHT, 14.0, enabled)
}

/// A secondary action: words in a control-line outline, 34 high.
pub fn outline_button(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    outlined_button(ui, label, Outlined::Plain, enabled)
}

/// A destructive action: red words in a red outline, 34 high. The page
/// asks for confirmation before acting.
pub fn destructive_button(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    outlined_button(ui, label, Outlined::Destructive, enabled)
}

/// An action Windows will ask administrator permission for, with the UAC
/// shield before its words so the prompt is no surprise: the main action
/// (white shield on the primary blue, 36 high) or an outlined one (amber
/// shield, 34 high).
pub fn admin_button(ui: &mut Ui, label: &str, primary: bool, enabled: bool) -> Response {
    let t = theme::of_ui(ui);
    // Room for the shield before the words.
    let words = format!("      {label}");
    let resp = if primary {
        let text = RichText::new(words).font(button_font(true)).color(t.on_primary);
        sized_button(ui, text, t.primary, Stroke::NONE, ADMIN_HEIGHT, 14.0, enabled)
    } else {
        let text = RichText::new(words).font(button_font(false)).color(if enabled { t.text } else { t.faint });
        sized_button(ui, text, Color32::TRANSPARENT, Stroke::new(1.0, t.control_line), OUTLINE_HEIGHT, 14.0, enabled)
    };
    let ink = match (primary, enabled) {
        (true, true) => crate::widgets::icons::Ink::On(t.on_primary),
        (true, false) => crate::widgets::icons::Ink::On(t.on_primary.gamma_multiply(0.5)),
        (false, true) => crate::widgets::icons::Ink::Theme,
        (false, false) => crate::widgets::icons::Ink::Faded,
    };
    shield(ui.painter(), Pos2::new(resp.rect.left() + 18.0, resp.rect.center().y), ink);
    resp
}

/// What a scope group did this frame.
pub struct Scopes<T> {
    /// The scope clicked, if any (it may be the one already chosen).
    pub clicked: Option<T>,
    /// The whole group (for its screen-reader description).
    pub group: Response,
}

/// A group of scopes, each with its count ("Updates 42", "All 175"), the
/// chosen one (`selected`) filled in the selection blue. The page keeps the
/// choice: it changes it when `clicked` is set.
pub fn scope_group<T: PartialEq + Copy>(ui: &mut Ui, selected: T, items: &[(T, &str, usize)]) -> Scopes<T> {
    ScopeGroup::new(selected, items).show(ui)
}

/// A [`scope_group`] with more to it: one scope whose count is amber while
/// it is not chosen (it needs attention), and a scope that cannot be chosen
/// on this system, in faint words in a dashed outline. Without counts
/// ([`ScopeGroup::choice`]) it is the compact framed choice of a setting.
pub struct ScopeGroup<'a, T> {
    selected: T,
    /// Each scope's value, words and count (none for a plain choice).
    items: Vec<(T, &'a str, Option<usize>)>,
    alert: Option<T>,
    /// Its words, the note after them and its hover text.
    unavailable: Option<(&'a str, &'a str, &'a str)>,
}

impl<'a, T: PartialEq + Copy> ScopeGroup<'a, T> {
    pub fn new(selected: T, items: &[(T, &'a str, usize)]) -> Self {
        let items = items.iter().map(|&(v, l, n)| (v, l, Some(n))).collect();
        ScopeGroup { selected, items, alert: None, unavailable: None }
    }

    /// A choice between a few options without counts ("Light", "Dark"):
    /// smaller words in a tighter frame.
    pub fn choice(selected: T, items: &[(T, &'a str)]) -> Self {
        let items = items.iter().map(|&(v, l)| (v, l, None)).collect();
        ScopeGroup { selected, items, alert: None, unavailable: None }
    }

    /// Whether the scopes carry counts (else it is a plain choice).
    fn counted(&self) -> bool {
        self.items.iter().any(|i| i.2.is_some())
    }

    /// The scope whose count is amber while it is not chosen.
    pub fn alert(mut self, scope: T) -> Self {
        self.alert = Some(scope);
        self
    }

    /// A scope that cannot be chosen: its `label`, a `note` after it and
    /// the `hover` text that says why.
    pub fn unavailable(mut self, label: &'a str, note: &'a str, hover: &'a str) -> Self {
        self.unavailable = Some((label, note, hover));
        self
    }

    pub fn show(self, ui: &mut Ui) -> Scopes<T> {
        let t = theme::of_ui(ui);
        let counted = self.counted();
        // Scopes with counts: row words, 30 high; a plain choice: label words, 24 high.
        let (margin, gap, height, font) = if counted { (3, 4.0, 30.0, t.fonts.row.clone()) } else { (2, 2.0, 24.0, t.fonts.label.clone()) };
        let mut clicked = None;
        let frame = egui::Frame::new().fill(t.panel).stroke(Stroke::new(1.0, t.line)).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::same(margin)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                if !counted {
                    ui.spacing_mut().button_padding = vec2(8.0, 0.0);
                }
                // Inside a right-to-left row the scopes are added from the
                // last, so they still read left to right.
                let rtl = ui.layout().main_dir() == egui::Direction::RightToLeft;
                let order: Vec<usize> = if rtl { (0..self.items.len()).rev().collect() } else { (0..self.items.len()).collect() };
                for i in order {
                    let (value, label, count) = self.items[i];
                    let on = value == self.selected;
                    let count_ink = match (on, self.alert == Some(value)) {
                        (true, _) => t.selected_sub,
                        (false, true) => t.amber,
                        (false, false) => t.faint,
                    };
                    let mut job = egui::text::LayoutJob::default();
                    let format = |color| egui::TextFormat { font_id: font.clone(), color, ..Default::default() };
                    job.append(label, 0.0, format(if on { t.on_selected } else { t.soft }));
                    if let Some(count) = count {
                        job.append(&format!("  {count}"), 0.0, format(count_ink));
                    }
                    let fill = if on { t.selected } else { Color32::TRANSPARENT };
                    let b = ui.add(egui::Button::new(job).fill(fill).stroke(Stroke::NONE).corner_radius(CornerRadius::same(4)).min_size(vec2(0.0, height)));
                    if b.clicked() {
                        clicked = Some(value);
                    }
                }
                if let Some((label, note, hover)) = self.unavailable {
                    let mut job = egui::text::LayoutJob::default();
                    job.append(label, 0.0, egui::TextFormat { font_id: t.fonts.row.clone(), color: t.faint, ..Default::default() });
                    job.append(note, 6.0, egui::TextFormat { font_id: FontId::proportional(11.0), color: t.faint, ..Default::default() });
                    let b = egui::Button::new(job).fill(Color32::TRANSPARENT).stroke(Stroke::NONE).min_size(vec2(0.0, 30.0));
                    let r = ui.add_enabled(false, b).on_disabled_hover_text(hover);
                    crate::widgets::dashed_rect(ui.painter(), r.rect.shrink(0.5), Stroke::new(1.0, t.line));
                }
            });
        });
        Scopes { clicked, group: frame.response }
    }
}
