//! The canvas's tests: shared fixtures, with the tests by topic in the
//! submodules below.

use super::*;
use crate::addons::disk_space::kind::Category;
use std::path::PathBuf;

fn piece(key: Key, label: &str, bytes: u64, category: Category) -> Piece {
    Piece { key, label: label.into(), bytes, category, inside: Vec::new() }
}

fn holding(path: &str, bytes: u64, inside: Vec<Piece>) -> Piece {
    Piece { inside, ..piece(Key::Folder(PathBuf::from(path)), path, bytes, Category::Other) }
}

fn a_file(path: &str, bytes: u64) -> Piece {
    piece(Key::File(PathBuf::from(path)), path, bytes, Category::Media)
}

/// Users (1000) holds movie.mkv (600) and Docs (300, holding a.pdf); 100 bytes of small items are left out.
fn users() -> Vec<Piece> {
    vec![holding("C:/U", 1000, vec![a_file("C:/U/movie.mkv", 600), holding("C:/U/Docs", 300, vec![a_file("C:/U/Docs/a.pdf", 300)])])]
}

const TOP: Tile = Tile { x: 10.0, y: 10.0, w: 400.0, h: 300.0 };

/// The ways to the blocks laid out, in drawing order.
fn ways(blocks: &[Block]) -> Vec<Vec<usize>> {
    blocks.iter().map(|b| b.at.clone()).collect()
}

fn within(t: Tile, room: Tile) -> bool {
    t.x >= room.x - 0.01 && t.y >= room.y - 0.01 && t.x + t.w <= room.x + room.w + 0.01 && t.y + t.h <= room.y + room.h + 0.01
}

fn key(k: egui::Key) -> egui::Event {
    egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
}

/// One frame of the page with `draw` in it, fed `events`.
fn frame<R>(ctx: &egui::Context, events: Vec<egui::Event>, mut draw: impl FnMut(&mut Ui) -> R) -> Option<R> {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0));
    let input = egui::RawInput { events, screen_rect: Some(screen), ..Default::default() };
    let mut out = None;
    let _ = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| out = Some(draw(ui)));
    });
    out
}

fn level() -> View {
    let pieces = ["a", "b", "c"]
        .iter()
        .enumerate()
        .map(|(i, n)| piece(Key::Folder(PathBuf::from(*n)), n, 1000 / (i as u64 + 1), Category::Other))
        .collect();
    View { pieces, ..Default::default() }
}

fn ball<'a>(balls: &'a [(String, Ball)], name: &str) -> &'a Ball {
    &balls.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no ball for {name}")).1
}

/// The chip of folder `key`, clicked `at` (canvas coordinates).
fn chip_of(key: &Key, at: Option<[f32; 2]>) -> Chip {
    Chip { key: key.clone(), name: "a".into(), detail: "2 files".into(), bytes: 1000, path: Some("C:\\a".into()), at }
}

/// One press and release of `button` at `at`; the moves asked meanwhile.
fn click(ctx: &egui::Context, c: &mut Canvas, v: &View, at: Pos2, button: egui::PointerButton) -> Vec<Move> {
    let press = |pressed| egui::Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE };
    [vec![egui::Event::PointerMoved(at)], vec![press(true)], vec![press(false)], vec![]]
        .into_iter()
        .filter_map(|events| frame(ctx, events, |ui| c.show(ui, v, Drawing::Balls, None, &mut |_, _| {})).flatten())
        .collect()
}

mod blocks;
mod focus;
mod balls;
mod chips;
