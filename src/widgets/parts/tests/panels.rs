//! Tests of the status band, the notes, the side panel, the tiles and the section title.

use super::*;

#[test]
fn a_status_band_shows_its_answer_and_its_action_can_be_clicked() {
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let band = || StatusBand::new(Mark::Dot(t.amber), "1 newer driver is ready for this PC").sub("From Contoso, released 16 October 2026.");
        let mut action = None;
        let out = frame(&ctx, vec![], |ui| {
            band().show(ui, |ui, area| {
                if area == BandArea::Actions {
                    action = Some(primary_button(ui, "Install update", true).rect);
                }
            });
        });
        assert_eq!(text_colour(&out, "1 newer driver"), Some(t.text));
        assert_eq!(text_colour(&out, "From Contoso"), Some(t.label));
        assert!(shapes(&out).iter().any(|s| matches!(s, egui::Shape::Rect(r) if r.fill == t.band)), "{mode:?}");
        assert!(shapes(&out).iter().any(|s| matches!(s, egui::Shape::Circle(c) if c.fill == t.amber)), "{mode:?}");
        let at = action.expect("the action is drawn").center();
        let clicked = click(&ctx, at, |ui| {
            let mut clicked = false;
            band().show(ui, |ui, area| {
                if area == BandArea::Actions && primary_button(ui, "Install update", true).clicked() {
                    clicked = true;
                }
            });
            clicked
        });
        assert!(clicked, "{mode:?}");
    }
}

#[test]
fn notes_are_warm_or_neutral_from_the_theme() {
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let out = frame(&ctx, vec![], |ui| {
            warm_note(ui, "Uninstalling it frees 91.5 MB.");
            neutral_note(ui, "Windows has not seen it opened.");
        });
        assert_eq!(text_colour(&out, "frees 91.5 MB"), Some(t.warm_note_text), "{mode:?}");
        assert_eq!(text_colour(&out, "not seen it"), Some(t.neutral_note_text), "{mode:?}");
        let fills: Vec<_> = shapes(&out).iter().filter_map(|s| if let egui::Shape::Rect(r) = s { Some(r.fill) } else { None }).collect();
        assert!(fills.contains(&t.warm_note) && fills.contains(&t.neutral_note), "{mode:?}");
    }
}

#[test]
fn a_side_panel_without_a_selection_says_how_to_get_details() {
    let ctx = context(Mode::Dark);
    let t = theme::Theme::of(Mode::Dark);
    let out = frame(&ctx, vec![], |ui| SidePanel::new("empty").show(ui, None::<&str>, |ui, _| {
        ui.label("never");
    }));
    assert_eq!(text_colour(&out, "Select a single entry for detail information."), Some(t.label));
    assert_eq!(text_colour(&out, "never"), None);
    let out = frame(&ctx, vec![], |ui| SidePanel::new("full").show(ui, Some("Audacity"), |ui, name| {
        ui.label(name);
    }));
    assert!(text_colour(&out, "Audacity").is_some());
    assert_eq!(text_colour(&out, "Select a single entry"), None);
    assert!(shapes(&out).iter().any(|s| matches!(s, egui::Shape::Rect(r) if r.fill == t.panel)));
}

#[test]
fn a_kpi_tile_shows_its_label_figure_and_note_on_the_panel() {
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let mut tiles = Vec::new();
        let out = frame(&ctx, vec![], |ui| {
            tiles = vec![
                kpi_tile(ui, 200.0, "Core Average", "5.11 GHz", Some("Effective clock"), false).rect,
                kpi_tile(ui, 200.0, "Thermal state", "Not reported", None, true).rect,
            ];
        });
        assert_eq!(fill_at(&out, tiles[0]), Some(t.panel), "{mode:?}");
        assert_eq!(stroke_at(&out, tiles[0]), Some(t.line), "{mode:?}");
        assert_eq!(text_colour(&out, "Core Average"), Some(t.label), "{mode:?}");
        assert_eq!(text_colour(&out, "5.11 GHz"), Some(t.text), "{mode:?}");
        assert_eq!(text_colour(&out, "Effective clock"), Some(t.faint), "{mode:?}");
        assert_eq!(text_colour(&out, "Not reported"), Some(t.faint), "a missing figure is faint ({mode:?})");
    }
}

#[test]
fn a_section_title_is_the_display_face_at_14_in_the_text_colour() {
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let out = frame(&ctx, vec![], |ui| {
            section_title(ui, "File Type");
        });
        assert_eq!(text_colour(&out, "File Type"), Some(t.text), "{mode:?}");
        let font = shapes(&out).iter().find_map(|s| match s {
            egui::Shape::Text(x) if x.galley.text() == "File Type" => x.galley.job.sections.first().map(|s| s.format.font_id.clone()),
            _ => None,
        });
        assert_eq!(font, Some(FontId::new(14.0, theme::display())), "{mode:?}");
    }
}

#[test]
fn an_alert_tile_shows_its_figure_and_outline_in_the_alert_colour() {
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let mut rect = None;
        let out = frame(&ctx, vec![], |ui| {
            rect = Some(alert_tile(ui, 200.0, "Public", "28", None, t.amber).rect);
        });
        assert_eq!(text_colour(&out, "28"), Some(t.amber), "{mode:?}");
        assert_eq!(text_colour(&out, "Public"), Some(t.label), "{mode:?}");
        assert_eq!(stroke_at(&out, rect.unwrap()), Some(t.amber.gamma_multiply(0.45)), "{mode:?}");
    }
}
