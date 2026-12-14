//! Tests of the System report's parts: the wells and the status words.

use super::*;

#[test]
fn both_text_wells_write_monospace_12_px_on_the_well() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let out = frame(&ctx, vec![], |ui| {
        code_well(ui, "code text");
        text_well(ui, "preview", "preview text", 80.0);
    });
    let shapes = crate::test_ui::flat_shapes(&out);
    for said in ["code text", "preview text"] {
        let size = shapes.iter().find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == said => Some(t.galley.job.sections[0].format.font_id.size),
            _ => None,
        });
        assert_eq!(size, Some(12.0), "{said}");
    }
    let well = theme::Theme::of(Mode::Dark).well;
    let wells = shapes.iter().filter(|s| matches!(s, egui::Shape::Rect(r) if r.fill == well)).count();
    assert_eq!(wells, 2, "each on its own well");
}

#[test]
fn a_status_words_dot_comes_before_it_in_either_direction() {
    let ctx = crate::test_ui::context(Mode::Dark);
    for layout in [egui::Layout::left_to_right(egui::Align::Center), egui::Layout::right_to_left(egui::Align::Center)] {
        let out = frame(&ctx, vec![], |ui| {
            ui.with_layout(layout, |ui| status_word(ui, "Waiting", Color32::RED, Color32::WHITE));
        });
        let shapes = crate::test_ui::flat_shapes(&out);
        let dot = shapes.iter().find_map(|s| match s {
            egui::Shape::Circle(c) if c.fill == Color32::RED => Some(c.center.x),
            _ => None,
        });
        let word = shapes.iter().find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == "Waiting" => Some(t.pos.x),
            _ => None,
        });
        assert!(dot.expect("a dot") < word.expect("the word"), "{layout:?}");
    }
}
