//! Tests of the drawing helpers and number formatting.

use super::*;

/// The fills of the rectangles drawn by `draw` in one frame in `mode`.
fn fills(mode: crate::theme::Mode, draw: impl FnOnce(&mut Ui)) -> Vec<Color32> {
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx, mode);
    let mut draw = Some(draw);
    let out = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| (draw.take().unwrap())(ui));
    });
    fn flat(s: &Shape, out: &mut Vec<Color32>) {
        match s {
            Shape::Vec(v) => v.iter().for_each(|s| flat(s, out)),
            Shape::Rect(r) => out.push(r.fill),
            _ => {}
        }
    }
    let mut all = Vec::new();
    out.shapes.iter().for_each(|c| flat(&c.shape, &mut all));
    all
}

/// How far from the row's start edge the widget drawn after a search
/// field `width` wide lands, in a 1000-point row laid out with `layout`.
fn after_search_field(layout: egui::Layout, width: f32) -> f32 {
    let ctx = egui::Context::default();
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 200.0))), ..Default::default() };
    let mut gap = None;
    let _ = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.with_layout(layout, |ui| {
                let row = ui.max_rect();
                search_field(ui, &mut String::new(), "Find", width);
                let next = ui.label("next").rect;
                gap = Some(if layout.main_dir == egui::Direction::RightToLeft { row.right() - next.right() } else { next.left() - row.left() });
            });
        });
    });
    gap.expect("drawn above")
}

#[test]
fn a_search_field_takes_only_its_width_in_a_right_to_left_header() {
    // The Processes header: Refresh, the filter, then Process View, right
    // to left; the filter spanning the row pushed Process View over the title.
    let gap = after_search_field(egui::Layout::right_to_left(egui::Align::Center), 300.0);
    assert!((300.0..=320.0).contains(&gap), "the next widget starts {gap} from the right edge");
}

#[test]
fn a_search_field_takes_only_its_width_in_a_left_to_right_row() {
    let gap = after_search_field(egui::Layout::left_to_right(egui::Align::Center), 300.0);
    assert!((300.0..=320.0).contains(&gap), "the next widget starts {gap} from the left edge");
}

#[test]
fn a_graph_keeps_its_always_dark_surface_in_both_themes() {
    use crate::theme::{Mode, Theme};
    for mode in [Mode::Dark, Mode::Light] {
        let t = Theme::of(mode);
        let drawn = fills(mode, |ui| graph(ui, vec2(200.0, 80.0), &[10.0, 50.0, 30.0], 100.0, t.graphs.cpu));
        assert!(drawn.contains(&t.graph_bg), "{mode:?}: {drawn:?}");
    }
}

#[test]
fn a_level_bar_fills_its_share_on_its_track_and_nothing_at_zero_or_without_a_reading() {
    use crate::theme::{Mode, Theme};
    for mode in [Mode::Dark, Mode::Light] {
        let t = Theme::of(mode);
        let track = if mode == Mode::Dark { t.graphs.grid } else { t.line };
        let ink = t.graphs.disk;
        for (fraction, lit) in [(0.0, false), (0.5, true), (f32::NAN, false), (2.0, true)] {
            let drawn = fills(mode, |ui| {
                level_bar(ui, 100.0, fraction, ink);
            });
            assert!(drawn.contains(&track), "the track in {mode:?}: {drawn:?}");
            assert_eq!(drawn.contains(&ink), lit, "{fraction} in {mode:?}: {drawn:?}");
        }
    }
}

#[test]
fn the_reading_tones_are_the_graph_palette_in_both_modes() {
    for dark in [true, false] {
        let t = crate::theme::Theme::of(crate::theme::Mode::from_dark(dark));
        let g = t.graphs;
        assert_eq!(hue(Hue::Orange, &t), g.thermal);
        assert_eq!(hue(Hue::Green, &t), g.calm);
        assert_eq!(hue(Hue::Red, &t), g.saturated);
        assert_eq!(hue(Hue::Yellow, &t), g.gpu);
        assert_eq!(hue(Hue::Violet, &t), g.network);
        assert_eq!(hue(Hue::Teal, &t), g.disk);
        assert_eq!(hue(Hue::Blue, &t), g.cpu, "the CPU's colour, as on Summary and Performance");
        assert_eq!(hue(Hue::Grey, &t), t.label);
    }
}

#[test]
fn long_paths_are_cut_in_the_middle() {
    let p = "C:\\Users\\me\\Desktop\\progetti\\UltimatePCManager\\src\\addons";
    assert_eq!(mid_truncate(p, 100), p);
    let cut = mid_truncate(p, 32);
    assert!(cut.starts_with("C:\\Users\\\u{2026}\\"), "{cut}");
    assert!(cut.ends_with("\\addons"), "{cut}");
    assert!(cut.chars().count() <= 32, "{cut}");
    assert_eq!(mid_truncate("C:\\averyveryverylongname.iso", 12).chars().count(), 12);
}

#[test]
fn dates_read_well() {
    assert_eq!(long_date("2026-07-22"), "22 July 2026");
    assert_eq!(long_date("not a date"), "not a date");
    assert_eq!(short_time("17:52:36"), "17:52");
}

#[test]
fn version_split_marks_the_changed_part() {
    assert_eq!(split_version("1.0.4.7057", "1.0.4.55794"), ("1.0.4.".into(), "7057".into()));
    assert_eq!(split_version("4.22.1.0", "4.20.2.0"), ("4.".into(), "22.1.0".into()));
    assert_eq!(split_version("2.0", "1.0"), ("".into(), "2.0".into()));
}
