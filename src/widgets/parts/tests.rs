//! Tests of the shared parts, with the helpers that read one drawn frame.

use super::*;
use crate::theme::{self, Mode};
use egui::{Event, Pos2, Rect, Ui};
use crate::test_ui::context;

mod buttons;
mod panels;
mod tables;
mod settings;
mod figures;
mod telemetry;
mod report;

/// One frame of a 900x700 page, with `events`.
fn frame(ctx: &egui::Context, events: Vec<Event>, draw: impl FnMut(&mut Ui)) -> egui::FullOutput {
    crate::test_ui::run(ctx, (900.0, 700.0), events, draw)
}

/// A Settings card with two groups as add-ons draw them, under `query`.
fn settings_demo(ui: &mut Ui, query: &str, tile: &mut bool, years: &mut i64) -> CardShown {
    set_settings_query(ui, query);
    settings_card(ui, "Drivers", "Installed drivers.", Some("Open Drivers"), |ui| {
        group_heading(ui, "Updates");
        setting_number(ui, "Suggest the maker's site for drivers older than", None, years, 1..=20, "years");
        setting_note(ui, "A note under the years.");
        group_heading(ui, "Summary");
        setting_switch(ui, "Show a tile on Summary", Some("Newer drivers, after you check"), tile);
    })
}

/// Where the text `word` was drawn in `out`.
fn place(out: &egui::FullOutput, word: &str) -> Pos2 {
    crate::test_ui::flat_shapes(out)
        .iter()
        .find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == word => Some(t.pos + t.galley.rect.center().to_vec2()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{word:?} is drawn"))
}

/// Clicks at `at` over three frames of `draw`.
fn click_at(ctx: &egui::Context, at: Pos2, mut draw: impl FnMut(&mut Ui)) {
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    frame(ctx, vec![Event::PointerMoved(at), press(true)], &mut draw);
    frame(ctx, vec![press(false)], &mut draw);
}

/// Every shape drawn, nested ones flattened.
fn shapes(out: &egui::FullOutput) -> Vec<egui::Shape> {
    crate::test_ui::flat_shapes(out)
}

/// The middle of the text shape that reads `words` (spaces trimmed).
fn text_at(out: &egui::FullOutput, words: &str) -> Option<Pos2> {
    shapes(out).iter().find_map(|s| match s {
        egui::Shape::Text(t) if t.galley.text().trim() == words => Some(t.visual_bounding_rect().center()),
        _ => None,
    })
}

/// The fill of the rectangle drawn exactly at `rect`.
fn fill_at(out: &egui::FullOutput, rect: Rect) -> Option<egui::Color32> {
    shapes(out).iter().find_map(|s| match s {
        egui::Shape::Rect(r) if r.rect == rect => Some(r.fill),
        _ => None,
    })
}

/// The colour of the first text drawn that contains `words`.
fn text_colour(out: &egui::FullOutput, words: &str) -> Option<egui::Color32> {
    shapes(out).iter().find_map(|s| match s {
        egui::Shape::Text(t) if t.galley.text().contains(words) => t.galley.job.sections.first().map(|s| s.format.color),
        _ => None,
    })
}

/// Where the first text that reads `words` (or starts with them) was drawn.
fn text_rect(out: &egui::FullOutput, words: &str) -> Rect {
    shapes(out)
        .iter()
        .find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text().starts_with(words) => Some(Rect::from_min_size(t.pos, t.galley.size())),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no text {words}"))
}

/// The fill of the last rectangle drawn under `at` that has one.
fn fill_under(out: &egui::FullOutput, at: Pos2) -> Option<egui::Color32> {
    shapes(out).iter().rev().find_map(|s| match s {
        egui::Shape::Rect(r) if r.rect.contains(at) && r.fill != egui::Color32::TRANSPARENT => Some(r.fill),
        _ => None,
    })
}

/// The colour of the outline drawn exactly at `rect`.
fn stroke_at(out: &egui::FullOutput, rect: Rect) -> Option<egui::Color32> {
    shapes(out).iter().find_map(|s| match s {
        egui::Shape::Rect(r) if r.rect == rect => Some(r.stroke.color),
        _ => None,
    })
}

/// The colour of the text section that reads `words` (spaces trimmed).
fn section_colour(out: &egui::FullOutput, words: &str) -> Option<egui::Color32> {
    shapes(out).iter().find_map(|s| match s {
        egui::Shape::Text(t) => {
            let job = &t.galley.job;
            job.sections.iter().find(|s| job.text[s.byte_range.clone()].trim() == words).map(|s| s.format.color)
        }
        _ => None,
    })
}

/// A left click at `at`, over two frames (press, then release); returns
/// what `draw` returned on the release frame.
fn click<R: Default>(ctx: &egui::Context, at: Pos2, mut draw: impl FnMut(&mut Ui) -> R) -> R {
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    let mut r = R::default();
    frame(ctx, vec![Event::PointerMoved(at), press(true)], |ui| {
        draw(ui);
    });
    frame(ctx, vec![press(false)], |ui| r = draw(ui));
    r
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Shown {
    #[default]
    Updates,
    All,
}

/// A three-row table in Design A's look; the second row is selected.
fn table(ui: &mut Ui) {
    use egui_extras::{Column, TableBuilder};
    design_table(ui, |ui| {
        TableBuilder::new(ui)
            .column(Column::initial(160.0))
            .column(Column::remainder())
            .header(TABLE_HEADER_HEIGHT, |mut h| {
                h.col(|ui| column_heading(ui, "Name"));
                h.col(|ui| column_heading(ui, "Status"));
            })
            .body(|body| {
                body.rows(TABLE_ROW_HEIGHT, 3, |mut row| {
                    let i = row.index();
                    let selected = i == 1;
                    row.set_selected(selected);
                    let name = ["Appinfo", "BITS", "Dhcp"][i];
                    row.col(|ui| {
                        cell_text(ui, name, CellInk::Main, selected);
                    });
                    row.col(|ui| {
                        cell_text(ui, &format!("state of {name}"), if i == 0 { CellInk::Good } else { CellInk::Soft }, selected);
                    });
                });
            });
    });
}

/// What a header row with one heading `text` in a column `width` wide
/// draws: per text, its words, whether it was cut and its rows.
fn heading_drawn(text: &str, width: f32, sort: Option<bool>) -> Vec<(String, bool, usize)> {
    use egui_extras::{Column, TableBuilder};
    let ctx = context(Mode::Dark);
    let out = frame(&ctx, vec![], |ui| {
        design_table(ui, |ui| {
            TableBuilder::new(ui).column(Column::exact(width).clip(true)).header(36.0, |mut h| {
                h.col(|ui| {
                    sort_heading(ui, text, sort);
                });
            });
        });
    });
    crate::test_ui::flat_shapes(&out)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.galley.elided, t.galley.rows.len())),
            _ => None,
        })
        .collect()
}

/// Two rows ("chrome.exe" selected, busy; "Code.exe" idle) under a
/// Name heading sorted descending and a CPU heading; returns the row
/// clicked.
fn sorted_table(ui: &mut Ui) -> Option<usize> {
    use egui_extras::{Column, TableBuilder};
    let mut clicked = None;
    design_table(ui, |ui| {
        TableBuilder::new(ui)
            .sense(egui::Sense::click())
            .column(Column::exact(200.0))
            .column(Column::exact(100.0))
            .header(TABLE_HEADER_HEIGHT, |mut h| {
                h.col(|ui| {
                    sort_heading(ui, "Name", Some(true));
                });
                h.col(|ui| {
                    sort_heading(ui, "CPU", None);
                });
            })
            .body(|body| {
                body.rows(TABLE_ROW_HEIGHT, 2, |mut row| {
                    let i = row.index();
                    row.set_selected(i == 0);
                    row.col(|ui| {
                        cell_text(ui, ["chrome.exe", "Code.exe"][i], CellInk::Main, i == 0);
                    });
                    row.col(|ui| {
                        heat_cell(ui, [1.0, 0.0][i], theme::of_ui(ui).cpu_ink);
                        cell_text(ui, ["80.0%", "0.0%"][i], CellInk::Main, i == 0);
                    });
                    if row.response().clicked() {
                        clicked = Some(i);
                    }
                });
            });
    });
    clicked
}

/// The first text shape that contains `words`.
fn text_shape(out: &egui::FullOutput, words: &str) -> Option<egui::epaint::TextShape> {
    shapes(out).into_iter().find_map(|s| match s {
        egui::Shape::Text(t) if t.galley.text().contains(words) => Some(t),
        _ => None,
    })
}

/// The fills of every rectangle drawn, the page's own background left out.
fn fills(out: &egui::FullOutput, page: egui::Color32) -> Vec<egui::Color32> {
    shapes(out)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Rect(r) if r.fill != page && r.fill != egui::Color32::TRANSPARENT => Some(r.fill),
            _ => None,
        })
        .collect()
}

/// The tints of the glyphs (textured images) drawn in `out`.
fn glyph_tints(out: &egui::FullOutput) -> Vec<Color32> {
    crate::test_ui::flat_shapes(out)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Mesh(m) if m.texture_id != egui::TextureId::default() => Some(m.vertices[0].color),
            _ => None,
        })
        .collect()
}
