//! The dark canvas: the navigation bar
//! (Parent, breadcrumbs, This Folder Only) and the Balls or Block view of
//! the level. It never changes the navigation itself: it returns the
//! [`Move`] asked for, which the add-on applies to its tree.

use egui::{vec2, Align, Align2, Color32, CornerRadius, FontId, Layout, Modifiers, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui};

use super::balls::{self, Ball};
use super::block::{self, Tile};
use super::keys::{self, Press};
use super::nav::{chain, Crumb, Key, Move, Piece};
use super::nest::{self, Disc, Kind};
use super::actions::Verb;
use super::{text, Chip, Drawing, View};
use crate::i18n::{t as tr, tf, tn};
use crate::theme::{self, Mode, Theme};
use crate::widgets::{dashed_circle, dashed_rect, fit_path, icon_button, shaded_ball, Glyph};

mod controls;
mod paint;

pub use controls::veil;
use controls::*;
use paint::*;

/// The canvas is dark in both themes (spec #123, US36): its fill and
/// border are the theme's always-dark tokens, and what is drawn on it
/// takes the dark theme's words, selection and focus colours.
fn on_canvas() -> Theme {
    Theme::of(Mode::Dark)
}

/// The lowest the canvas gets when little room is left on screen.
const MIN_HEIGHT: f32 = 220.0;

/// The canvas's height for a width: a wide landscape (at most 500 points)
/// that fits in the `room` left in the visible part of the column, so the
/// pieces are not cut by the status strip; never below [`MIN_HEIGHT`].
fn height(width: f32, room: f32) -> f32 {
    (width * 0.56).min(500.0).min(room).max(MIN_HEIGHT)
}

/// What hovering a piece says: its name, then "713 GB · mostly Other"
/// (a single file says its own type).
pub fn hover_text(p: &Piece) -> String {
    let kind = match p.key {
        Key::File(_) => p.category.label().to_string(),
        _ => tf("diskSpace.mostly", &[("category", &p.category.label())]),
    };
    format!("{}\n{} \u{00b7} {kind}", p.label, text::size(p.bytes))
}

/// One piece laid out: a ball or a block.
#[derive(Clone, Copy)]
enum Shape {
    Ball(Ball),
    Block(Tile),
}

impl Shape {
    fn centre(&self, origin: Pos2) -> Pos2 {
        match self {
            Shape::Ball(b) => origin + vec2(b.x, b.y),
            Shape::Block(t) => origin + vec2(t.x + t.w / 2.0, t.y + t.h / 2.0),
        }
    }

    fn contains(&self, origin: Pos2, p: Pos2) -> bool {
        match self {
            Shape::Ball(b) => p.distance(origin + vec2(b.x, b.y)) <= b.r,
            Shape::Block(t) => t.contains(p.x - origin.x, p.y - origin.y),
        }
    }

    /// The width a label can take and whether it is a big piece, or None
    /// when the piece is too small for one.
    fn room(&self) -> Option<(f32, bool)> {
        match self {
            Shape::Ball(b) => (b.r >= 28.0).then_some((b.r * 1.7, b.r > 70.0)),
            Shape::Block(t) => (t.w >= 60.0 && t.h >= 34.0).then_some((t.w - 10.0, t.w > 180.0 && t.h > 60.0)),
        }
    }
}

/// The empty margin kept between the canvas's edge and its pieces (it
/// also leaves room for a ball's rim and the selection's outline).
const PADDING: f32 = 10.0;

/// The pieces of `sizes` laid out in a `width` x `height` canvas, in its
/// coordinates (0,0 = top left), all inside it minus [`PADDING`].
fn layout(drawing: Drawing, sizes: &[u64], width: f32, height: f32) -> Vec<Shape> {
    let (w, h) = inside(width, height);
    match drawing {
        Drawing::Balls => balls::pack(sizes, w, h).into_iter().map(placed_ball).collect(),
        Drawing::Block => block::split(sizes, w, h).into_iter().map(|t| Shape::Block(Tile { x: t.x + PADDING, y: t.y + PADDING, ..t })).collect(),
    }
}

/// The balls of `sizes` in a `width` x `height` canvas, those with a
/// centre in `kept` (canvas coordinates) left there, the others added
/// around them (#228), unless that leaves them too small to read: then
/// laid out afresh ([`balls::settle`]).
fn keep_balls(kept: &[Option<(f32, f32)>], sizes: &[u64], width: f32, height: f32) -> Vec<Shape> {
    let (w, h) = inside(width, height);
    let kept: Vec<_> = kept.iter().map(|c| c.map(|(x, y)| (x - PADDING, y - PADDING))).collect();
    balls::settle(&kept, sizes, w, h).into_iter().map(placed_ball).collect()
}

/// The area the pieces are laid out in: the canvas less [`PADDING`] all
/// around.
fn inside(width: f32, height: f32) -> (f32, f32) {
    ((width - 2.0 * PADDING).max(1.0), (height - 2.0 * PADDING).max(1.0))
}

/// A ball laid out in [`inside`]'s area, moved back to canvas coordinates.
fn placed_ball(b: Ball) -> Shape {
    Shape::Ball(Ball { x: b.x + PADDING, y: b.y + PADDING, ..b })
}

/// While a scan runs in the Balls view: the level and canvas size the
/// balls were first laid out for, and where each piece's ball is since
/// (#228: the balls keep their place, only their size changes).
struct Kept {
    level: (Vec<Crumb>, bool),
    key: [u32; 2],
    at: Vec<(Key, (f32, f32))>,
    /// Each piece's bytes at that layout, to tell which still grow.
    bytes: Vec<(Key, u64)>,
}

/// The last layout: what was laid out (the view, the pieces, the canvas
/// size) and where each piece went.
struct Laid {
    drawing: Drawing,
    pieces: Vec<Piece>,
    key: [u32; 2],
    shapes: Vec<Shape>,
    /// The blocks of the Block view, what the folders hold included.
    blocks: Vec<Block>,
    /// The balls of the Balls view, what the folders hold included.
    discs: Vec<Disc>,
}

/// The canvas and its last layout: the same pieces in the same size and
/// view are not laid out again.
#[derive(Default)]
pub struct Canvas {
    last: Option<Laid>,
    kept: Option<Kept>,
    /// The piece whose context menu is open (right-clicked).
    menu_for: Option<Key>,
    /// Where the chip was drawn last (#223).
    chip_rect: Option<Rect>,
    /// Where the chip's trash button was drawn last.
    trash_rect: Option<Rect>,
    /// The item action asked from the chip (a click, or Enter), until taken.
    acted: Option<(Verb, Key)>,
    /// The kind of ball pointed at in the strip under the Balls view.
    pointed: Option<Kind>,
    /// The kind kept lit by a click in the strip.
    pinned: Option<Kind>,
    /// Where the strip's kinds were drawn last.
    kind_rects: Vec<(Kind, Rect)>,
    /// While a scan runs: the level's pieces that grew at the last
    /// layout (being measured), each ball with a turning rim.
    growing: Vec<Key>,
    /// The height of the strip under the Balls view, last drawn.
    strip_h: f32,
}

impl Canvas {
    /// Draws the navigation bar and the `drawing` view of `v`'s level,
    /// with `selected` outlined; returns the move the user asked for. A
    /// right click on a piece selects it and opens `menu` for it (#90).
    pub fn show(&mut self, ui: &mut Ui, v: &View, drawing: Drawing, selected: Option<&Key>, menu: &mut dyn FnMut(&mut Ui, &Key)) -> Option<Move> {
        let mut asked = nav_bar(ui, v);
        // The Balls view keeps room under the canvas for what it shows.
        let strip = drawing == Drawing::Balls && !v.pieces.is_empty();
        let (rect, response) = focus_area(ui, if strip { self.strip_h.max(STRIP) } else { 0.0 });
        let lit = self.lit();
        let painter = ui.painter_at(rect);
        let dark = on_canvas();
        painter.rect(rect, CornerRadius::same(6), dark.canvas_bg, Stroke::new(1.0, dark.canvas_line), StrokeKind::Inside);
        let sizes: Vec<u64> = v.pieces.iter().map(|p| p.bytes).collect();
        // Shapes are laid out in the canvas's own coordinates.
        let area = rect;
        let key = [rect.width() as u32, rect.height() as u32];
        let scanning = drawing == Drawing::Balls && v.running.is_some();
        let level = (v.crumbs.clone(), v.this_folder_only);
        // The end of the scan, another level or another canvas size lays
        // the balls out afresh.
        if !(scanning && matches!(&self.kept, Some(k) if k.level == level && k.key == key)) && self.kept.take().is_some() {
            self.last = None;
        }
        let fresh = !matches!(&self.last, Some(l) if l.drawing == drawing && l.pieces == v.pieces && l.key == key);
        if fresh {
            let shapes = match &self.kept {
                Some(k) => {
                    let at: Vec<_> = v.pieces.iter().map(|p| k.at.iter().find(|(key, _)| *key == p.key).map(|e| e.1)).collect();
                    keep_balls(&at, &sizes, rect.width(), rect.height())
                }
                None => layout(drawing, &sizes, rect.width(), rect.height()),
            };
            // The balls that grew (or came) since the last layout are being measured.
            self.growing = match (&self.kept, scanning) {
                (Some(k), true) => v.pieces.iter().filter(|p| k.bytes.iter().find(|(key, _)| *key == p.key).is_none_or(|e| p.bytes > e.1)).map(|p| p.key.clone()).collect(),
                _ => Vec::new(),
            };
            if scanning {
                let at = v.pieces.iter().zip(&shapes).filter_map(|(p, s)| if let Shape::Ball(b) = s { Some((p.key.clone(), (b.x, b.y))) } else { None }).collect();
                let bytes = v.pieces.iter().map(|p| (p.key.clone(), p.bytes)).collect();
                self.kept = Some(Kept { level, key, at, bytes });
            }
            // Block: each folder's frame shows what it holds.
            let blocks = match drawing {
                Drawing::Block => laid_blocks(&v.pieces, &shapes.iter().map(|s| if let Shape::Block(t) = s { *t } else { Tile { x: 0.0, y: 0.0, w: 0.0, h: 0.0 } }).collect::<Vec<_>>()),
                Drawing::Balls => Vec::new(),
            };
            // Balls: the folders big enough open, but not while a scan runs.
            let discs = match drawing {
                Drawing::Balls => {
                    let top: Vec<Ball> = shapes.iter().map(|s| if let Shape::Ball(b) = s { *b } else { Ball { x: 0.0, y: 0.0, r: 0.0 } }).collect();
                    nest::laid(&v.pieces, &top, if scanning { 0 } else { nest::DEPTHS })
                }
                Drawing::Block => Vec::new(),
            };
            self.last = Some(Laid { drawing, pieces: v.pieces.clone(), key, shapes, blocks, discs });
        }
        let laid = self.last.as_ref().map(|l| l.shapes.as_slice()).unwrap_or_default();
        let blocks = self.last.as_ref().map(|l| l.blocks.as_slice()).unwrap_or_default();
        let discs = self.last.as_ref().map(|l| l.discs.as_slice()).unwrap_or_default();
        let pointer = response.hover_pos();
        // The deepest block or ball under the pointer is the piece hovered,
        // clicked and outlined ("files here" and "small items" stand for
        // their folder).
        let deep = pointer.and_then(|p| deepest(blocks, p.x - area.min.x, p.y - area.min.y));
        let deep_disc = pointer.and_then(|p| deepest_disc(discs, p.x - area.min.x, p.y - area.min.y));
        let hovered = deep.map(|b| piece_at(&v.pieces, &b.at)).or_else(|| deep_disc.map(|d| piece_at(&v.pieces, &d.at)));
        for d in discs {
            let over = deep_disc.is_some_and(|h| std::ptr::eq(h, d));
            draw_disc(&painter, area.min, d, piece_at(&v.pieces, &d.at), over, &dark);
            // A kind lit in the strip dims the others (open folders stay: they are the structure).
            if lit.is_some_and(|k| k != d.kind) && !matches!(d.kind, Kind::Open { .. }) {
                painter.circle_filled(area.min + vec2(d.ball.x, d.ball.y), d.ball.r + 0.5, dark.canvas_bg.gamma_multiply(0.84));
            }
        }
        if v.running.is_some() && !self.growing.is_empty() {
            let turn = ui.input(|i| i.time) as f32 * 0.9;
            for d in discs.iter().filter(|d| d.depth == 0 && self.growing.contains(&piece_at(&v.pieces, &d.at).key)) {
                dashed_circle(&painter, area.min + vec2(d.ball.x, d.ball.y), d.ball.r + 4.0, Stroke::new(2.0, dark.link), turn);
            }
            ui.ctx().request_repaint();
        }
        let total: u64 = v.pieces.iter().map(|p| p.bytes).sum();
        let shown = nest::shown(discs, total);
        if let Some(d) = deep_disc.filter(|d| matches!(d.kind, Kind::Open { .. } | Kind::Small)) {
            painter.circle_stroke(area.min + vec2(d.ball.x, d.ball.y), d.ball.r - 0.5, Stroke::new(1.0, dark.text));
        }
        if let Some(d) = selected.and_then(|key| disc_of(&v.pieces, discs, key)) {
            outline_ball_selection(&painter, area.min + vec2(d.ball.x, d.ball.y), d.ball.r, &dark);
        }
        for b in blocks {
            draw_block(&painter, area.min, b, piece_at(&v.pieces, &b.at), &dark);
        }
        // The outlines go over what the blocks hold: the hovered one, then the selected one.
        if let Some(b) = deep {
            outline_hover(&painter, area.min, b.tile, corner(b.tile, &b.look), &dark);
        }
        if let Some(b) = selected.and_then(|key| block_of(&v.pieces, blocks, key)) {
            outline_selection(&painter, area.min, b.tile, corner(b.tile, &b.look), &dark);
        }
        if v.pieces.is_empty() {
            painter.text(rect.center(), Align2::CENTER_CENTER, tr("diskSpace.canvas.empty"), FontId::proportional(13.0), dark.label);
        }
        // Enter shows the chip's item in File Explorer; Shift+F10 (the
        // context-menu key) opens the chip's menu.
        let (enter, menu_key) = if response.has_focus() {
            ui.input_mut(|i| (i.consume_key(Modifiers::NONE, egui::Key::Enter), i.consume_key(Modifiers::SHIFT, egui::Key::F10)))
        } else {
            (false, false)
        };
        self.chip_rect = None;
        self.trash_rect = None;
        if let Some((chip, anchor)) = chip_anchor(v, laid, blocks, discs, area.min) {
            let (r, trash) = draw_chip(ui, &painter, rect, anchor, chip);
            self.chip_rect = Some(r);
            self.trash_rect = trash;
            let resp = ui.interact(r, focus_id().with("chip"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(Verb::ShowInExplorer.label());
            // Over the chip, so it takes the click.
            let trashed = trash.is_some_and(|t| ui.interact(t, focus_id().with("chip-trash"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked());
            if trashed {
                self.acted = Some((Verb::MoveToTrash, chip.key.clone()));
            } else if resp.clicked() || enter {
                self.acted = Some((Verb::ShowInExplorer, chip.key.clone()));
            }
            let open = if resp.secondary_clicked() || menu_key {
                Some(egui::SetOpenCommand::Bool(true))
            } else if resp.clicked() {
                Some(egui::SetOpenCommand::Bool(false))
            } else {
                None
            };
            egui::Popup::menu(&resp).open_memory(open).show(|ui| menu(ui, &chip.key));
        }
        if response.secondary_clicked() {
            self.menu_for = hovered.map(|p| p.key.clone());
            if let Some(key) = &self.menu_for {
                asked = Some(Move::Select(Some(key.clone())));
            }
        }
        if let Some(key) = self.menu_for.clone() {
            response.context_menu(|ui| menu(ui, &key));
        }
        outline_focus(ui, rect, &response);
        let centres: Vec<[f32; 2]> = laid.iter().map(|s| s.centre(Pos2::ZERO)).map(|c| [c.x, c.y]).collect();
        if let Some(m) = keyboard(ui, &response, &v.pieces, &centres, selected) {
            asked = Some(m);
        }
        // Not `clicked()`: egui also counts Enter on the focused canvas as a click.
        let pointer_click = response.clicked_by(egui::PointerButton::Primary);
        if let Some(p) = hovered {
            let tip = match (deep.map(|b| &b.look), deep_disc) {
                (Some(Look::Rest { bytes, of }), _) => rest_text(*bytes, of),
                (_, Some(d)) if d.kind == Kind::Small && matches!(p.key, Key::Folder(_)) => small_text(d.bytes, &p.label),
                (_, Some(d)) if d.kind == Kind::Closed => tf("diskSpace.canvas.closedTip", &[("tip", &hover_text(p))]),
                _ => hover_text(p),
            };
            // A click opens the piece's chip where it was clicked; a
            // double click enters a folder (our drill-in, #80).
            if response.double_clicked_by(egui::PointerButton::Primary) {
                asked = Some(Move::Activate(p.key.clone()));
            } else if let (true, Some(at)) = (pointer_click, pointer) {
                asked = Some(Move::Pick(p.key.clone(), [at.x - area.min.x, at.y - area.min.y]));
            }
            response.on_hover_text_at_pointer(tip);
        } else if pointer_click {
            asked = Some(Move::Select(None));
        }
        self.kind_rects.clear();
        if strip {
            let of = v.crumbs.last().map_or(tr("diskSpace.canvas.thisLevel"), |c| super::target::shown_root(&c.label));
            let top = ui.cursor().top();
            let (pointed, clicked, rects) = draw_strip(ui, of, total, shown, self.pinned);
            // The canvas keeps room for the strip as it was last drawn.
            self.strip_h = ui.cursor().top() - top;
            if pointed != self.pointed {
                ui.ctx().request_repaint();
            }
            self.pointed = pointed;
            if let Some(k) = clicked {
                self.pinned = if self.pinned == Some(k) { None } else { Some(k) };
            }
            self.kind_rects = rects;
        } else {
            self.pointed = None;
        }
        asked
    }

    /// The kind of ball lit by the strip: the one kept by a click, else
    /// the one pointed at.
    fn lit(&self) -> Option<Kind> {
        self.pinned.or(self.pointed)
    }

    /// The item action asked from the chip since the last call: a click
    /// on it, or Enter on the focused canvas (Show in File Explorer).
    pub fn take_action(&mut self) -> Option<(Verb, Key)> {
        self.acted.take()
    }
}

/// The chip of `v` and where it is anchored on the canvas whose top left
/// is `origin`: the click point while it is still on its piece (the balls
/// keep their place during a scan, #228), else the piece's centre.
fn chip_anchor<'a>(v: &'a View, laid: &[Shape], blocks: &[Block], discs: &[Disc], origin: Pos2) -> Option<(&'a Chip, Pos2)> {
    let chip = v.chip.as_ref()?;
    let top = v.pieces.iter().position(|p| p.key == chip.key).and_then(|i| laid.get(i)).copied();
    // A piece inside a folder's frame (Block view) or ball (Balls view).
    let shape = top
        .or_else(|| block_of(&v.pieces, blocks, &chip.key).map(|b| Shape::Block(b.tile)))
        .or_else(|| disc_of(&v.pieces, discs, &chip.key).map(|d| Shape::Ball(d.ball)))?;
    let click = chip.at.map(|[x, y]| origin + vec2(x, y)).filter(|p| shape.contains(origin, *p));
    Some((chip, click.unwrap_or_else(|| shape.centre(origin))))
}

/// The block of the piece `key` (not a "files here", which stands for its
/// folder too).
fn block_of<'a>(pieces: &[Piece], blocks: &'a [Block], key: &Key) -> Option<&'a Block> {
    blocks.iter().find(|b| !matches!(b.look, Look::Rest { .. }) && piece_at(pieces, &b.at).key == *key)
}
#[cfg(test)]
mod tests;
