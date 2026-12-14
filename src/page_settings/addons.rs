//! Settings › Add-ons: the band, the always-on core, the list of add-ons
//! with their switches and the selected add-on's side panel.

use super::*;

impl SettingsPage {
    /// Settings › Add-ons: the band, the always-on core, the list with one
    /// switch per add-on, and the selected add-on in a side panel. Its
    /// status line goes to the app's status bar.
    pub(super) fn settings_addons(&mut self, ui: &mut Ui, host: &mut AddonHost, actions: &mut Vec<Action>) {
        let view = Overview::of(host, self.addon_selected);
        let t = theme::of_ui(ui);
        let mut input = AddonInput::default();
        let stopping = view.rows.iter().any(|r| r.switch == Switch::Stopping);
        let headline = view.banner();
        let note = view.note();
        StatusBand::new(Mark::Dot(if stopping { t.amber } else { t.green }), &headline).sub(&note).actions_width(0.0).show(ui, |_, _| {});
        ui.add_space(14.0);
        let height = ui.available_height();
        ui.horizontal_top(|ui| {
            let list_w = (ui.available_width() - PANEL - GAP).max(360.0);
            ui.vertical(|ui| {
                ui.set_width(list_w);
                ui.set_height(height);
                egui::ScrollArea::vertical().id_salt("settings-addons").auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_width(list_w - 12.0);
                    core_block(ui, &view.core);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(RichText::new(tr("settings.addons.title")).font(t.fonts.group_heading.clone()).color(t.text));
                        ui.label(RichText::new(view.rows.len().to_string()).color(t.faint));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(20.0);
                            ui.label(RichText::new(tr("settings.addons.on")).font(t.fonts.label.clone()).color(t.faint));
                        });
                    });
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for row in &view.rows {
                        addon_row(ui, row, &mut input);
                    }
                });
            });
            ui.add_space(GAP);
            ui.vertical(|ui| {
                ui.set_width(PANEL);
                ui.set_height(height);
                SidePanel::new("addon-panel").show(ui, view.detail.as_ref(), |ui, d| addon_panel(ui, d, &mut input));
            });
        });
        if input.picked.is_some() {
            self.addon_selected = input.picked;
        }
        actions.extend(input.toggles.into_iter().map(|(id, on)| Action::SetAddon(id, on)));
        if let Some(id) = input.open {
            actions.push(Action::OpenPage(id));
        }
    }
}

/// What the user did on Settings › Add-ons this frame, applied after drawing.
#[derive(Default)]
struct AddonInput {
    toggles: Vec<(&'static str, bool)>,
    picked: Option<&'static str>,
    open: Option<&'static str>,
}

/// The tag of a tier: "Free" in green, "Paid" on the warm note.
fn tier_tag(ui: &mut Ui, tier: Tier) -> egui::Response {
    let t = theme::of_ui(ui);
    match tier {
        Tier::Free => tag(ui, tier.label(), t.green.gamma_multiply(0.16), t.green),
        Tier::Paid => tag(ui, tier.label(), t.warm_note, t.warm_note_text),
    }
}

/// The dot's colour for a declared use: faint none, green low, amber
/// medium, red high.
fn intensity_colour(t: &Theme, i: Intensity) -> Color32 {
    match i {
        Intensity::None => t.faint,
        Intensity::Low => t.green,
        Intensity::Medium => t.amber,
        Intensity::High => t.red,
    }
}

/// One add-on in the list: its name with its requirement icons, what it
/// does, its tier and its switch. Click the row to show it in the side
/// panel.
fn addon_row(ui: &mut Ui, row: &Row, input: &mut AddonInput) {
    let t = theme::of_ui(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
    row_fill(ui.painter(), rect, row.selected, resp.hovered());
    if resp.clicked() {
        input.picked = Some(row.id);
    }
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(12.0, 0.0))).layout(Layout::right_to_left(Align::Center)));
    ui.style_mut().interaction.selectable_labels = false;
    ui.spacing_mut().item_spacing.x = 14.0;
    let stopping = row.switch == Switch::Stopping;
    let on = row.switch != Switch::Off;
    let sw = switch(&mut ui, on, !stopping);
    if let Some(why) = row.switch.hint() {
        sw.on_hover_text(why);
    } else if sw.clicked() {
        input.toggles.push((row.id, !on));
    }
    if let Some(badge) = row.switch.badge() {
        tag(&mut ui, badge, t.warm_note, t.warm_note_text).on_hover_text(row.switch.label());
    }
    tier_tag(&mut ui, row.tier);
    let words = ui.available_rect_before_wrap();
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(words).layout(Layout::top_down(Align::Min)));
    ui.spacing_mut().item_spacing = vec2(8.0, 2.0);
    // An add-on that is off is drawn fainter.
    let fade = |c: Color32| if on { c } else { c.gamma_multiply(0.6) };
    let name_ink = fade(if row.selected { t.on_selected } else { t.text });
    let sub_ink = sub_colour(&t, row.selected);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add(egui::Label::new(RichText::new(row.name).font(egui::FontId::new(13.0, theme::semibold())).color(name_ink)).truncate());
        for (need, hint) in row.marks() {
            let (r, resp) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            need_icon(ui.painter(), r.center(), need);
            resp.on_hover_text(hint);
        }
    });
    ui.add(egui::Label::new(RichText::new(row.description).size(12.0).color(sub_ink)).truncate());
}

/// The core pages in one block, always on.
fn core_block(ui: &mut Ui, core: &[&str]) {
    let t = theme::of_ui(ui);
    panel(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("settings.addons.core")).font(t.fonts.group_heading.clone()).color(t.text));
            ui.label(RichText::new(core.len().to_string()).color(t.faint));
        });
        ui.add(egui::Label::new(RichText::new(core.join(", ")).size(12.5).color(t.label)).wrap());
    });
}

/// The side panel: the selected add-on in full, with what it needs, what it
/// uses and what can be done with it.
fn addon_panel(ui: &mut Ui, d: &Detail, input: &mut AddonInput) {
    let t = theme::of_ui(ui);
    ui.spacing_mut().item_spacing.y = 8.0;
    ui.label(RichText::new(d.name).font(egui::FontId::new(19.0, theme::display())).color(t.text));
    ui.horizontal(|ui| {
        tier_tag(ui, d.tier);
        let state = d.switch.label().to_lowercase();
        ui.label(RichText::new(tf("settings.addons.state", &[("state", &state)])).font(t.fonts.label.clone()).color(t.label));
    });
    ui.add(egui::Label::new(RichText::new(d.description).color(t.soft)).wrap());
    if let Some(note) = d.note {
        warm_note(ui, note);
    }
    let mut names = vec![tr("settings.addons.needs")];
    names.extend(d.consumption.iter().map(|u| u.what));
    facts(ui, &names, |ui, i| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        if i == 0 {
            ui.vertical(|ui| {
                for (k, text) in d.requirements.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        match d.needs.get(k) {
                            Some(need) => need_icon(ui.painter(), r.center(), *need),
                            None => tick(ui.painter(), r.center()),
                        }
                        ui.add(egui::Label::new(RichText::new(text).color(t.text)).wrap());
                    });
                }
            });
            return;
        }
        let used = d.consumption[i - 1];
        if let Some(level) = used.intensity {
            let (r, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 4.0, intensity_colour(&t, level));
        }
        ui.add(egui::Label::new(RichText::new(used.value).color(t.text)).wrap());
    });
    ui.add_space(6.0);
    match d.switch.hint() {
        Some(why) => warm_note(ui, &format!("{} {why}", d.switch.label())),
        None => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for &act in &d.actions {
                    let clicked = match act {
                        Act::TurnOn => primary_button(ui, act.label(), true).clicked(),
                        Act::TurnOff => outline_button(ui, act.label(), true).clicked(),
                        Act::OpenPage => ui.link(RichText::new(act.label()).color(t.link)).clicked(),
                    };
                    if clicked {
                        match act {
                            Act::TurnOn => input.toggles.push((d.id, true)),
                            Act::TurnOff => input.toggles.push((d.id, false)),
                            Act::OpenPage => input.open = Some(d.id),
                        }
                    }
                }
            });
        }
    }
}
