//! Tests of Benchmarks' parts: bullet bar, rail, alert banner, figure card, sparkline.

use super::*;

#[test]
fn a_bullet_bar_and_a_progress_line_draw_on_the_theme() {
    for mode in [Mode::Dark, Mode::Light] {
        let (ctx, t) = (context(mode), Theme::of(mode));
        let colour = t.graphs.cpu;
        let out = frame(&ctx, vec![], |ui| bullet_bar(ui, 200.0, 0.5, colour, Some(0.6), Some(0.8)));
        let f = fills(&out, t.page);
        for (name, want) in [("track", t.hover), ("fill", colour), ("reference tick", t.text), ("best dashes", t.soft)] {
            assert!(f.contains(&want), "{name} in {mode:?}: {f:?}");
        }
        assert!(f.iter().all(|c| [t.hover, colour, t.text, t.soft].contains(c)), "only tokens in {mode:?}: {f:?}");
        let out = frame(&ctx, vec![], |ui| progress_line(ui, 0.4, colour));
        assert_eq!(fills(&out, t.page), vec![t.hover, colour], "progress track and fill in {mode:?}");
    }
}

#[test]
fn a_selected_rail_item_has_the_rail_fill_and_the_link_bar() {
    for mode in [Mode::Dark, Mode::Light] {
        assert_eq!(rail_fill(&Theme::of(mode)), Theme::of(mode).selected, "{mode:?}");
    }
    for mode in [Mode::Dark, Mode::Light] {
        let (ctx, t) = (context(mode), Theme::of(mode));
        let item = RailItem { name: "CPU", tag: Some("Added"), score: Some(("102".into(), t.amber)), status: "Not run yet", status_color: t.label };
        let out = frame(&ctx, vec![], |ui| {
            rail_item(ui, &item, true);
        });
        assert_eq!(fills(&out, t.page), vec![rail_fill(&t), t.link], "fill and accent bar in {mode:?}");
        assert_eq!(text_colour(&out, "CPU"), Some(t.text));
        assert_eq!(text_colour(&out, "Added"), Some(t.label));
        assert_eq!(text_colour(&out, "102"), Some(t.amber));
        assert_eq!(text_colour(&out, "Not run yet"), Some(t.label));
        let out = frame(&ctx, vec![], |ui| {
            rail_item(ui, &item, false);
        });
        assert!(fills(&out, t.page).is_empty(), "an idle entry has no fill in {mode:?}");
    }
}

#[test]
fn the_alert_banner_is_the_alert_note() {
    for mode in [Mode::Dark, Mode::Light] {
        let (ctx, t) = (context(mode), Theme::of(mode));
        let out = frame(&ctx, vec![], |ui| alert_banner(ui, "Runs are not saved"));
        assert_eq!(fills(&out, t.page), vec![t.alert_note], "{mode:?}");
        assert!(shapes(&out).iter().any(|s| matches!(s, egui::Shape::Rect(r) if r.stroke.color == t.destructive_line)), "border in {mode:?}");
        assert_eq!(text_colour(&out, "Runs are not saved"), Some(t.alert_note_text));
        assert_eq!(glyph_tints(&out), [crate::theme::UNTINTED], "the warning glyph in its own colours, {mode:?}");
    }
}

#[test]
fn a_figure_card_is_a_panel_with_a_soft_label_and_a_grey_unit() {
    for mode in [Mode::Dark, Mode::Light] {
        let (ctx, t) = (context(mode), Theme::of(mode));
        let card = FigureCard {
            label: "Single core",
            color: t.graphs.cpu,
            score: Some(("Score 102".into(), t.green)),
            value: "43,020".into(),
            unit: "Mops/sec",
            value_color: t.text,
        };
        let out = frame(&ctx, vec![], |ui| figure_card(ui, 400.0, &card, |_| {}));
        assert!(fills(&out, t.page).contains(&t.panel), "{mode:?}");
        assert!(shapes(&out).iter().any(|s| matches!(s, egui::Shape::Rect(r) if r.stroke.color == t.line)), "border in {mode:?}");
        assert_eq!(text_colour(&out, "Single core"), Some(t.soft));
        assert_eq!(text_colour(&out, "Score 102"), Some(t.green));
        assert_eq!(text_colour(&out, "Mops/sec"), Some(t.label));
        assert_eq!(text_colour(&out, "43,020"), Some(t.text));
    }
}

#[test]
fn a_run_sparkline_spans_its_box_lowest_at_the_bottom_highest_at_the_top() {
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(160.0, 30.0));
    assert_eq!(spark_points(&[1.0, 3.0, 2.0], rect), [Pos2::new(4.0, 26.0), Pos2::new(80.0, 4.0), Pos2::new(156.0, 15.0)]);
    assert_eq!(spark_points(&[5.0, 5.0], rect), [Pos2::new(4.0, 15.0), Pos2::new(156.0, 15.0)], "a flat run sits in the middle");
    assert!(spark_points(&[5.0], rect).is_empty(), "one run draws no line");
}
