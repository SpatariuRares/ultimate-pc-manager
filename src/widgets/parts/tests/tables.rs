//! Tests of the sensor tree and the Design A tables.

use super::*;

#[test]
fn a_sensor_tree_takes_its_colours_from_the_theme() {
    use crate::widgets::{tree_header, tree_row, RowLead, TreeRow};
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let row = |name, value, selected, missing| TreeRow {
            depth: 3,
            lead: RowLead::Dot(t.graphs.cpu),
            name,
            strong: false,
            grey: missing,
            note: "",
            value,
            missing,
            stale: false,
            min: "4.62 GHz",
            avg: "4.90 GHz",
            max: "5.29 GHz",
            selected,
        };
        let mut rects = Vec::new();
        let out = frame(&ctx, vec![], |ui| {
            tree_header(ui, 700.0, ["Sensor", "Value", "Min", "Avg", "Max"]);
            rects = vec![tree_row(ui, &row("Core Average", "5.11 GHz", true, false), 700.0).rect, tree_row(ui, &row("Fabric Clock", "Unavailable", false, true), 700.0).rect];
        });
        assert_eq!(text_colour(&out, "Sensor"), Some(t.label), "{mode:?}");
        assert_eq!(fill_at(&out, rects[0]), Some(t.selected), "{mode:?}");
        assert_eq!(text_colour(&out, "Core Average"), Some(t.on_selected), "{mode:?}");
        assert_eq!(text_colour(&out, "4.62 GHz"), Some(t.soft), "{mode:?}");
        assert_eq!(text_colour(&out, "4.90 GHz"), Some(t.soft), "Avg like Min and Max ({mode:?})");
        assert_eq!(text_colour(&out, "Unavailable"), Some(t.faint), "{mode:?}");
        assert_eq!(text_colour(&out, "Fabric Clock"), Some(t.faint), "{mode:?}");
    }
}

#[test]
fn a_sensor_tree_draws_min_avg_and_max_under_their_headers() {
    use crate::widgets::{tree_header, tree_row, RowLead, TreeRow};
    let t = theme::Theme::of(Mode::Dark);
    let ctx = context(Mode::Dark);
    let row = TreeRow {
        depth: 3,
        lead: RowLead::Dot(t.graphs.cpu),
        name: "Core Average",
        strong: false,
        grey: false,
        note: "",
        value: "5.11 GHz",
        missing: false,
        stale: false,
        min: "1.00 GHz",
        avg: "2.00 GHz",
        max: "3.00 GHz",
        selected: false,
    };
    let out = frame(&ctx, vec![], |ui| {
        tree_header(ui, 700.0, ["Sensor", "Value", "Min", "Avg", "Max"]);
        tree_row(ui, &row, 700.0);
    });
    let (min, avg, max) = (text_rect(&out, "1.00 GHz"), text_rect(&out, "2.00 GHz"), text_rect(&out, "3.00 GHz"));
    assert!(text_rect(&out, "5.11 GHz").right() < min.left() && min.right() < avg.left() && avg.right() < max.left(), "Value, Min, Avg, Max from left to right");
    for (header, cell) in [("Min", min), ("Avg", avg), ("Max", max)] {
        assert!((text_rect(&out, header).right() - cell.right()).abs() < 0.5, "{header} right-aligned over its column");
    }
}

#[test]
fn a_design_table_has_no_stripes_a_blue_selection_and_theme_words() {
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let stripe = ctx.style().visuals.faint_bg_color;
        let out = frame(&ctx, vec![], table);
        let fills: Vec<_> = shapes(&out).iter().filter_map(|s| if let egui::Shape::Rect(r) = s { Some(r.fill) } else { None }).collect();
        assert!(fills.contains(&t.selected), "{mode:?}: the selected row is blue");
        assert!(!fills.contains(&stripe), "{mode:?}: no stripes");
        assert_eq!(text_colour(&out, "Name"), Some(t.label), "{mode:?}");
        assert_eq!(text_colour(&out, "Appinfo"), Some(t.text), "{mode:?}");
        assert_eq!(text_colour(&out, "state of Appinfo"), Some(t.green), "{mode:?}");
        assert_eq!(text_colour(&out, "state of Dhcp"), Some(t.soft), "{mode:?}");
        assert_eq!(text_colour(&out, "BITS"), Some(t.on_selected), "{mode:?}");
        assert_eq!(text_colour(&out, "state of BITS"), Some(t.selected_sub), "{mode:?}");
        let rule = shapes(&out).iter().any(|s| matches!(s, egui::Shape::LineSegment { stroke, .. } if stroke.color == t.line));
        assert!(rule, "{mode:?}: a line under the headings");
    }
}

#[test]
fn a_heading_stays_on_one_line_where_its_column_has_room() {
    for sort in [None, Some(true)] {
        let drawn = heading_drawn("52% CPU", 100.0, sort);
        assert!(drawn.contains(&("52% CPU".to_string(), false, 1)), "{sort:?}: one whole row: {drawn:?}");
    }
}

#[test]
fn a_heading_in_a_narrow_column_wraps_between_its_words_not_inside_them() {
    let drawn = heading_drawn("52% Memory", 76.0, Some(true));
    let rows: Vec<String> = crate::test_ui::flat_shapes(&{
        let ctx = context(Mode::Dark);
        frame(&ctx, vec![], |ui| {
            design_table(ui, |ui| {
                egui_extras::TableBuilder::new(ui).column(egui_extras::Column::exact(76.0).clip(true)).header(36.0, |mut h| {
                    h.col(|ui| {
                        sort_heading(ui, "52% Memory", Some(true));
                    });
                });
            });
        })
    })
    .iter()
    .filter_map(|s| match s {
        egui::Shape::Text(t) => Some(t.galley.rows.iter().map(|r| r.text().trim().to_string()).collect::<Vec<_>>()),
        _ => None,
    })
    .flatten()
    .collect();
    assert!(drawn.iter().any(|(_, cut, n)| !*cut && *n == 2), "{drawn:?}");
    assert_eq!(rows, ["52%", "Memory"], "split at the space");
}

#[test]
fn a_heading_too_wide_for_its_column_is_cut_with_an_ellipsis() {
    let drawn = heading_drawn("Hard faults per second, pages read from the disk", 60.0, None);
    assert!(drawn.iter().any(|(_, cut, rows)| *cut && *rows <= 2), "{drawn:?}");
}

#[test]
fn the_sorted_heading_stands_out_with_its_arrow_and_can_be_clicked() {
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let mut head = None;
        let out = frame(&ctx, vec![], |ui| {
            head = Some(sort_heading(ui, "Memory", Some(false)).rect);
            sort_heading(ui, "PID", None);
        });
        assert_eq!(text_colour(&out, "Memory"), Some(t.text), "{mode:?}");
        assert_eq!(text_colour(&out, "PID"), Some(t.label), "{mode:?}");
        assert_eq!(glyph_tints(&out).len(), 1, "only the sorted heading has its sort glyph, {mode:?}");
        let clicked = click(&ctx, head.unwrap().center(), |ui| sort_heading(ui, "Memory", Some(false)).clicked());
        assert!(clicked, "{mode:?}");
    }
}

#[test]
fn a_busy_cell_is_lit_in_its_parts_colour_and_an_idle_one_is_not() {
    for mode in [Mode::Dark, Mode::Light] {
        let ctx = context(mode);
        let t = theme::Theme::of(mode);
        let empty = shapes(&frame(&ctx, vec![], |_| {})).len();
        let out = frame(&ctx, vec![], |ui| {
            heat_cell(ui, 0.0, t.memory_ink);
        });
        assert_eq!(shapes(&out).len(), empty, "idle: nothing painted, {mode:?}");
        for ink in [t.cpu_ink, t.memory_ink, t.disk_ink, t.gpu_ink] {
            let out = frame(&ctx, vec![], |ui| {
                heat_cell(ui, 1.0, ink);
            });
            let fill = shapes(&out).iter().filter_map(|s| if let egui::Shape::Rect(r) = s { Some(r.fill) } else { None }).next_back().expect("busy: lit");
            assert!(fill.a() < 255 && fill.a() > 0, "a translucent tint, {fill:?}");
            assert_eq!(fill, ink.gamma_multiply(0.27), "the part's own colour, {mode:?}");
        }
        assert!(heat_fill(0.1, t.cpu_ink).unwrap().a() < heat_fill(1.0, t.cpu_ink).unwrap().a(), "busier, stronger");
    }
}

#[test]
fn a_column_total_takes_its_parts_colour_before_the_title() {
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let out = frame(&ctx, vec![], |ui| {
            sort_heading_total(ui, Some(("43%", t.cpu_ink)), "CPU", None);
            sort_heading_total(ui, Some(("25%", t.memory_ink)), "Memory", Some(true));
        });
        let sections = |s: &str| {
            crate::test_ui::flat_shapes(&out)
                .iter()
                .find_map(|shape| match shape {
                    egui::Shape::Text(g) if g.galley.text() == s => Some(g.galley.job.sections.iter().map(|x| x.format.color).collect::<Vec<_>>()),
                    _ => None,
                })
                .expect(s)
        };
        assert_eq!(sections("43% CPU"), [t.cpu_ink, t.label], "{mode:?}");
        assert_eq!(sections("25% Memory"), [t.memory_ink, t.text], "the sorted title stands out, {mode:?}");
    }
}

#[test]
fn a_field_card_shows_labels_over_values_on_the_panel() {
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let out = frame(&ctx, vec![], |ui| {
            field_card(ui, "Hardware", "Processor", &[("Logical processors", "12".into()), ("Speed", "4.70 GHz".into())]);
        });
        assert_eq!(text_colour(&out, "Hardware"), Some(t.faint), "{mode:?}");
        assert_eq!(text_colour(&out, "Processor"), Some(t.text), "{mode:?}");
        assert_eq!(text_colour(&out, "Logical processors"), Some(t.label), "{mode:?}");
        assert_eq!(text_colour(&out, "4.70 GHz"), Some(t.text), "{mode:?}");
        assert!(shapes(&out).iter().any(|s| matches!(s, egui::Shape::Rect(r) if r.fill == t.panel)), "{mode:?}");
    }
}

#[test]
fn a_click_on_a_rows_words_picks_the_row() {
    let ctx = context(Mode::Dark);
    frame(&ctx, vec![], |ui| {
        sorted_table(ui);
    });
    let out = frame(&ctx, vec![], |ui| {
        sorted_table(ui);
    });
    let at = text_shape(&out, "Code.exe").expect("the second row is drawn").visual_bounding_rect().center();
    let clicked = click(&ctx, at, sorted_table);
    assert_eq!(clicked, Some(1));
}
