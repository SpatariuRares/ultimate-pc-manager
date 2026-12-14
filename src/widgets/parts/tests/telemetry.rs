//! Tests of Flight Recorder's parts: the chart, the cells and the display runs.

use super::*;

#[test]
fn a_telemetry_chart_and_its_cells_stay_dark_in_both_modes() {
    let dark = Theme::of(Mode::Dark);
    for mode in [Mode::Dark, Mode::Light] {
        let (ctx, t) = (context(mode), Theme::of(mode));
        let values = [10.0, 60.0, 30.0];
        let out = frame(&ctx, vec![], |ui| {
            line_chart(ui, egui::vec2(300.0, 80.0), &[ChartLine { values: &values, max: 100.0, style: LineStyle::Solid, color: t.graphs.utilisation }]);
            cell_grid(ui, &[0.0, 50.0], &["CPU 0".into(), "CPU 1".into()], t.graphs.utilisation, None);
        });
        let fills: Vec<egui::Color32> = shapes(&out).iter().filter_map(|s| if let egui::Shape::Rect(r) = s { Some(r.fill) } else { None }).collect();
        assert!(fills.contains(&t.graph_bg), "{mode:?}: chart on graph_bg: {fills:?}");
        assert!(fills.iter().filter(|f| **f == dark.well).count() >= 2, "{mode:?}: idle and busy cells on the dark well: {fills:?}");
    }
}

#[test]
fn an_idle_cell_shows_the_well_and_a_busier_one_more_of_its_colour() {
    let (green, well) = (Color32::from_rgb(0x4c, 0xd2, 0x6a), Color32::from_rgb(0x18, 0x18, 0x18));
    assert_eq!(cell_fill(0.0, green, well), well);
    assert_eq!(cell_fill(10.0, green, well), Color32::from_rgba_unmultiplied(0x4c, 0xd2, 0x6a, 61));
    assert_eq!(cell_fill(100.0, green, well), Color32::from_rgba_unmultiplied(0x4c, 0xd2, 0x6a, 250));
    assert_eq!(cell_fill(140.0, green, well), cell_fill(100.0, green, well), "capped at full load");
}

#[test]
fn the_degree_sign_is_set_in_the_body_face_the_rest_in_the_display_face() {
    assert_eq!(display_runs("61.0 \u{00b0}C"), [("61.0 ", false), ("\u{00b0}", true), ("C", false)]);
    assert_eq!(display_runs("45.0%"), [("45.0%", false)]);
    assert_eq!(display_runs("\u{00b0}\u{00b0}F"), [("\u{00b0}\u{00b0}", true), ("F", false)]);
    assert_eq!(display_runs(""), []);
}

#[test]
fn a_panel_value_with_a_degree_sign_lays_out_with_the_body_faces_degree() {
    let job = display_job("61.0 \u{00b0}C", FontId::monospace(13.0), Color32::WHITE);
    assert_eq!(job.text, "61.0 \u{00b0}C");
    let fonts: Vec<&egui::FontFamily> = job.sections.iter().map(|s| &s.format.font_id.family).collect();
    assert_eq!(fonts, [&egui::FontFamily::Monospace, &egui::FontFamily::Proportional, &egui::FontFamily::Monospace]);
}

#[test]
fn a_chart_line_keeps_the_busiest_sample_of_each_pixel() {
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(2.0, 100.0));
    let pts = chart_points(rect, &[10.0, 50.0, 20.0, 0.0], 100.0);
    assert_eq!(pts, [Pos2::new(0.0, 50.0), Pos2::new(2.0, 80.0)], "two pixels: 50 then 20");
    let flat = chart_points(Rect::from_min_size(Pos2::ZERO, egui::vec2(100.0, 10.0)), &[200.0, 5.0], 100.0);
    assert_eq!(flat[0].y, 0.0, "clamped to the top");
    assert!(chart_points(rect, &[], 100.0).is_empty());
}
