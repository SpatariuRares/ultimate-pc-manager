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

/// The band on top of a folder's frame that holds its name (Block view).
const HEADER: f32 = 16.0;

/// The space left between neighbouring blocks, on a block's right and
/// bottom.
const GAP: f32 = 1.0;

/// The smallest side of a folder's block drawn as a frame showing what
/// it holds.
const MIN_FRAME: f32 = 20.0;

/// Frames get a header only above this depth.
const HEADER_DEPTHS: usize = 3;

/// The smallest side of "files here" worth drawing.
const MIN_REST: f32 = 3.0;

/// How a block of the Block view is drawn.
#[derive(Clone, Debug, PartialEq)]
enum Look {
    /// A file, or a folder whose inside is not shown: filled with its
    /// category's colour, its label in the middle.
    Leaf,
    /// A folder showing what it holds: an opaque frame, with its name on
    /// a header when there is room ("a / b" for a merged chain).
    Frame { header: Option<String> },
    /// "files here": the room of the folder's own files and of the items
    /// too small to draw (`bytes`), in the folder named `of`.
    Rest { bytes: u64, of: String },
}

/// A block of the Block view, in canvas coordinates: `at` leads to its
/// piece (its index among the level's pieces, then among each
/// [`Piece::inside`]); for "files here", to the folder whose frame holds
/// it. A parent comes before what it holds.
#[derive(Clone, Debug, PartialEq)]
struct Block {
    /// Where it is drawn: its room less the [`GAP`].
    tile: Tile,
    at: Vec<usize>,
    /// 0 for the level's pieces, one more per frame around it.
    depth: usize,
    look: Look,
}

/// The blocks of the level's `pieces` laid out in their `tiles` (one per
/// piece), with what the folders hold inside them at every depth while
/// there is room.
fn laid_blocks(pieces: &[Piece], tiles: &[Tile]) -> Vec<Block> {
    let mut out = Vec::new();
    for (i, (p, t)) in pieces.iter().zip(tiles).enumerate() {
        add(p, *t, 0, vec![i], &mut out);
    }
    out
}

/// Whether a folder's frame has room for its name on top.
fn has_header(t: Tile) -> bool {
    t.w >= 60.0 && t.h >= 40.0
}

/// Adds the block of `p` in its room `r` (before the gap), then what it
/// holds when it is a frame.
fn add(p: &Piece, r: Tile, depth: usize, at: Vec<usize>, out: &mut Vec<Block>) {
    let t = Tile { w: r.w - GAP, h: r.h - GAP, ..r };
    if t.w < 1.0 || t.h < 1.0 {
        return;
    }
    let (last, way, names) = chain(p, &at);
    let frame = !last.inside.is_empty() && t.w >= MIN_FRAME && t.h >= MIN_FRAME;
    let header = frame && depth < HEADER_DEPTHS && has_header(t);
    let look = if frame { Look::Frame { header: header.then(|| names.join(" / ")) } } else { Look::Leaf };
    out.push(Block { tile: t, at: at.clone(), depth, look });
    if frame {
        let top = if header { HEADER + 1.0 } else { 2.0 };
        let room = Tile { x: t.x + 2.0, y: t.y + top, w: t.w - 4.0, h: t.h - top - 2.0 };
        place(last, room, depth + 1, &way, p.bytes, &at, out);
    }
}

/// Lays out what `n` holds in `room`, areas in proportion to `total` (the
/// frame's size): the rest of `total` is "files here", acting on the
/// frame's piece `frame_at`.
fn place(n: &Piece, room: Tile, depth: usize, way: &[usize], total: u64, frame_at: &[usize], out: &mut Vec<Block>) {
    if room.w < 2.0 || room.h < 2.0 {
        return;
    }
    let mut sizes: Vec<u64> = n.inside.iter().map(|q| q.bytes).collect();
    let rest = total.saturating_sub(sizes.iter().sum());
    sizes.push(rest);
    let tiles: Vec<Tile> = block::split(&sizes, room.w, room.h).into_iter().map(|b| Tile { x: room.x + b.x, y: room.y + b.y, ..b }).collect();
    for (j, (q, t)) in n.inside.iter().zip(&tiles).enumerate() {
        add(q, *t, depth, way.iter().copied().chain([j]).collect(), out);
    }
    let r = tiles[n.inside.len()];
    let t = Tile { w: r.w - GAP, h: r.h - GAP, ..r };
    if rest > 0 && t.w >= MIN_REST && t.h >= MIN_REST {
        out.push(Block { tile: t, at: frame_at.to_vec(), depth, look: Look::Rest { bytes: rest, of: n.label.clone() } });
    }
}

/// The deepest block at (`x`, `y`), canvas coordinates.
fn deepest(blocks: &[Block], x: f32, y: f32) -> Option<&Block> {
    // What a block holds comes after it and lies inside it.
    blocks.iter().rev().find(|b| b.tile.contains(x, y))
}

/// The piece `at` leads to.
fn piece_at<'a>(pieces: &'a [Piece], at: &[usize]) -> &'a Piece {
    let mut p = &pieces[at[0]];
    for &i in &at[1..] {
        p = &p.inside[i];
    }
    p
}

/// The fill of a frame `depth` frames deep.
fn frame_tone(depth: usize) -> Color32 {
    let tones = theme::PIECES.frames;
    tones[depth.min(tones.len() - 1)]
}

/// A block's corners: 2 points, a frame's 3, none when its short side is
/// under 8 points.
fn corner(t: Tile, look: &Look) -> u8 {
    match look {
        _ if t.w.min(t.h) < 8.0 => 0,
        Look::Frame { .. } => 3,
        _ => 2,
    }
}

/// What hovering "files here" says.
fn rest_text(bytes: u64, of: &str) -> String {
    tf("diskSpace.canvas.restTip", &[("size", &text::size(bytes)), ("of", &of)])
}

/// The size of the words on the blocks, never smaller.
const LABEL_SIZE: f32 = 12.0;

/// The width of a character of [`LABEL_SIZE`], on average.
const LABEL_CHAR: f32 = 6.6;

/// A block's label: name and size.
#[derive(Clone, Debug, PartialEq)]
enum Label {
    /// The name above the size.
    Two(String, String),
    /// "name size" on one line.
    One(String, String),
}

/// The label of a `w` x `h` block named `name`, of `size`: two lines from
/// 56x36, one from 56x16, none below; a cut label loses its name, never
/// its size.
fn label(name: &str, size: &str, w: f32, h: f32) -> Option<Label> {
    if w < 56.0 || h < 16.0 {
        return None;
    }
    let room = w - 8.0;
    if h >= 36.0 {
        return Some(Label::Two(cut(name, room), size.into()));
    }
    let left = room - size.chars().count() as f32 * LABEL_CHAR - 5.0;
    Some(Label::One(cut(name, left), size.into()))
}

/// `name` cut with "…" to what fits in `width` points (nothing when not
/// even that does).
fn cut(name: &str, width: f32) -> String {
    let fits = (width / LABEL_CHAR).max(0.0) as usize;
    if name.chars().count() <= fits {
        return name.to_string();
    }
    if fits == 0 {
        return String::new();
    }
    name.chars().take(fits - 1).chain(['\u{2026}']).collect()
}

/// Draws `b` (whose piece is `piece`) on the canvas whose top left is
/// `origin`: a filled block with its label, a folder's frame with its
/// header, or "files here" in a dashed border.
fn draw_block(painter: &egui::Painter, origin: Pos2, b: &Block, piece: &Piece, dark: &Theme) {
    let t = b.tile;
    let rect = Rect::from_min_size(origin + vec2(t.x, t.y), vec2(t.w, t.h));
    let round = corner(t, &b.look);
    let font = FontId::proportional(LABEL_SIZE);
    match &b.look {
        Look::Leaf => {
            let (r, g, bl) = piece.category.colour();
            painter.rect_filled(rect, CornerRadius::same(round), Color32::from_rgb(r, g, bl));
            if let Some(l) = label(&piece.label, &text::size(piece.bytes), t.w, t.h) {
                draw_label(painter, rect, l, dark.text, dark.pieces.size_ink);
            }
        }
        Look::Frame { header } => {
            painter.rect(rect, CornerRadius::same(round), frame_tone(b.depth), Stroke::new(1.0, dark.pieces.frame_line), StrokeKind::Inside);
            if let Some(names) = header {
                let band = Rect::from_min_size(rect.min, vec2(t.w, HEADER));
                painter.rect_filled(band, CornerRadius { nw: round, ne: round, sw: 0, se: 0 }, dark.pieces.frame_line);
                let size = text::size(piece.bytes);
                let room = t.w - 12.0 - size.chars().count() as f32 * LABEL_CHAR - 6.0;
                let name = painter.layout_no_wrap(cut(names, room), bold_font(painter), dark.text);
                let at = rect.min + vec2(6.0, (HEADER - name.size().y) / 2.0);
                let after = at.x + name.size().x + if name.size().x > 0.0 { 6.0 } else { 0.0 };
                painter.galley(at, name, dark.text);
                painter.text(Pos2::new(after, rect.min.y + HEADER / 2.0), Align2::LEFT_CENTER, size, font, dark.soft);
            }
        }
        Look::Rest { bytes, .. } => {
            let fill = if b.depth > 0 { frame_tone(b.depth - 1) } else { dark.canvas_bg };
            painter.rect_filled(rect, CornerRadius::same(round), fill);
            dashed_rect(painter, rect.shrink(0.5), Stroke::new(1.0, dark.pieces.rest_line));
            if let Some(l) = label(tr("diskSpace.canvas.filesHere"), &text::size(*bytes), t.w, t.h) {
                draw_label(painter, rect, l, dark.label, dark.label);
            }
        }
    }
}

/// The labels' semibold face where it is loaded (a bare context, as in
/// tests, has only the body face).
fn bold_font(painter: &egui::Painter) -> FontId {
    let bold = FontId::new(LABEL_SIZE, theme::semibold());
    if painter.ctx().fonts(|f| f.definitions().families.contains_key(&bold.family)) {
        bold
    } else {
        FontId::proportional(LABEL_SIZE)
    }
}

/// The deepest ball at (`x`, `y`), canvas coordinates.
fn deepest_disc(discs: &[Disc], x: f32, y: f32) -> Option<&Disc> {
    // What a ball holds comes after it and lies inside it.
    discs.iter().rev().find(|d| (x - d.ball.x).powi(2) + (y - d.ball.y).powi(2) <= d.ball.r * d.ball.r)
}

/// The ball of the piece `key` (not a folder's "small items", which
/// stands for the folder too).
fn disc_of<'a>(pieces: &[Piece], discs: &'a [Disc], key: &Key) -> Option<&'a Disc> {
    discs.iter().find(|d| {
        let p = piece_at(pieces, &d.at);
        p.key == *key && !(d.kind == Kind::Small && matches!(p.key, Key::Folder(_)))
    })
}

/// What hovering a folder's "small items" says.
fn small_text(bytes: u64, of: &str) -> String {
    tf("diskSpace.canvas.smallTip", &[("size", &text::size(bytes)), ("of", &of)])
}

/// Draws `d` (whose piece is `piece`; `lit` under the pointer) on the
/// canvas whose top left is `origin`: a filled ball (a closed folder with
/// its inner ring), an open folder's frame with its name on a band, or
/// "small items" in a dashed circle.
fn draw_disc(painter: &egui::Painter, origin: Pos2, d: &Disc, piece: &Piece, lit: bool, dark: &Theme) {
    let (c, r) = (origin + vec2(d.ball.x, d.ball.y), d.ball.r);
    let font = FontId::proportional(LABEL_SIZE);
    match d.kind {
        Kind::File | Kind::Closed => {
            let (cr, cg, cb) = piece.category.colour();
            let fill = Color32::from_rgb(cr, cg, cb);
            // The piece under the pointer lights up.
            let fill = if lit { brighter(fill) } else { fill };
            shaded_ball(painter, c, r, fill, Stroke::new((r * 0.05).max(1.0), crate::theme::SHADING.ball_line));
            if d.kind == Kind::Closed && r >= nest::RING {
                painter.circle_stroke(c, r * 0.66, Stroke::new(1.0, dark.pieces.inner_ring));
            }
            if let Some((width, big)) = Shape::Ball(d.ball).room() {
                centred_label(painter, c, piece, width, big, dark);
            }
        }
        Kind::Open { header } => {
            painter.circle(c, r, frame_tone(d.depth), Stroke::new(1.0, dark.pieces.frame_line));
            if header {
                // "name size" ("a / b" for a merged chain) on a band at the top, as wide as the ball allows there.
                let size = painter.layout_no_wrap(text::size(piece.bytes), font, dark.soft);
                let room = r * 1.44 - 14.0 - size.size().x - 6.0;
                let names = chain(piece, &d.at).2.join(" / ");
                let name = painter.layout_no_wrap(cut(&names, room), bold_font(painter), dark.text);
                let gap = if name.size().x > 0.0 { 6.0 } else { 0.0 };
                let w = name.size().x + gap + size.size().x + 14.0;
                let band = Rect::from_min_size(Pos2::new(c.x - w / 2.0, c.y - r + 4.0), vec2(w, HEADER));
                painter.rect_filled(band, CornerRadius::same(8), dark.pieces.frame_line);
                let (nw, nh, sh) = (name.size().x, name.size().y, size.size().y);
                painter.galley(Pos2::new(band.left() + 7.0, band.center().y - nh / 2.0), name, dark.text);
                painter.galley(Pos2::new(band.left() + 7.0 + nw + gap, band.center().y - sh / 2.0), size, dark.soft);
            }
        }
        Kind::Small => {
            let fill = if d.depth > 0 { frame_tone(d.depth - 1) } else { dark.canvas_bg };
            painter.circle_filled(c, r, fill);
            dashed_circle(painter, c, r - 0.5, Stroke::new(1.0, dark.pieces.rest_line), 0.0);
            if r >= 30.0 {
                // A folder's own small items; the level's "this folder" and "N other items" keep their names.
                let name = if matches!(piece.key, Key::Folder(_)) { tr("diskSpace.canvas.smallItems") } else { piece.label.as_str() };
                draw_label(painter, Rect::from_center_size(c, vec2(r * 1.6, 36.0)), Label::Two(cut(name, r * 1.6 - 8.0), text::size(d.bytes)), dark.label, dark.label);
            }
        }
    }
}

/// Outlines the selected ball (centre `c`, radius `r`), over what it
/// holds: 2 points of mint between 1-point dark rings.
fn outline_ball_selection(painter: &egui::Painter, c: Pos2, r: f32, dark: &Theme) {
    painter.circle_stroke(c, r + 0.5, Stroke::new(1.0, dark.canvas_bg));
    painter.circle_stroke(c, r - 1.0, Stroke::new(2.0, dark.link));
    painter.circle_stroke(c, r - 2.5, Stroke::new(1.0, dark.canvas_bg));
}

/// A block's label in the middle of `rect`: the name in `ink`, the size
/// in `size_ink`.
fn draw_label(painter: &egui::Painter, rect: Rect, l: Label, ink: Color32, size_ink: Color32) {
    let font = FontId::proportional(LABEL_SIZE);
    let c = rect.center();
    match l {
        Label::Two(name, size) => {
            painter.text(c - vec2(0.0, 7.5), Align2::CENTER_CENTER, name, font.clone(), ink);
            painter.text(c + vec2(0.0, 7.5), Align2::CENTER_CENTER, size, font, size_ink);
        }
        Label::One(name, size) => {
            let name = painter.layout_no_wrap(name, font.clone(), ink);
            let size = painter.layout_no_wrap(size, font, size_ink);
            let gap = if name.size().x > 0.0 { 5.0 } else { 0.0 };
            let x = c.x - (name.size().x + gap + size.size().x) / 2.0;
            let (nw, sh) = (name.size().x, size.size().y);
            painter.galley(Pos2::new(x, c.y - name.size().y / 2.0), name, ink);
            painter.galley(Pos2::new(x + nw + gap, c.y - sh / 2.0), size, size_ink);
        }
    }
}

/// Outlines the block `t` (cornered `round`) under the pointer: 1 point
/// of light.
fn outline_hover(painter: &egui::Painter, origin: Pos2, t: Tile, round: u8, dark: &Theme) {
    let rect = Rect::from_min_size(origin + vec2(t.x, t.y), vec2(t.w, t.h));
    painter.rect_stroke(rect, CornerRadius::same(round), Stroke::new(1.0, dark.text), StrokeKind::Inside);
}

/// Outlines the selected block `t` (cornered `round`), over what it
/// holds: 2 points of mint between 1-point dark rings.
fn outline_selection(painter: &egui::Painter, origin: Pos2, t: Tile, round: u8, dark: &Theme) {
    let rect = Rect::from_min_size(origin + vec2(t.x, t.y), vec2(t.w, t.h));
    let corners = CornerRadius::same(round);
    painter.rect_stroke(rect, corners, Stroke::new(1.0, dark.canvas_bg), StrokeKind::Outside);
    painter.rect_stroke(rect, corners, Stroke::new(2.0, dark.link), StrokeKind::Inside);
    painter.rect_stroke(rect.shrink(2.0), CornerRadius::same(round.saturating_sub(2)), Stroke::new(1.0, dark.canvas_bg), StrokeKind::Inside);
}

/// A piece's name and size, centred on `centre` in `width` points (Balls
/// view).
fn centred_label(painter: &egui::Painter, centre: Pos2, piece: &Piece, width: f32, big: bool, dark: &Theme) {
    let size = if big { 13.0 } else { LABEL_SIZE };
    outlined_text(painter, centre - vec2(0.0, size * 0.55), &short(&piece.label, width, big), FontId::proportional(size), dark.text);
    outlined_text(painter, centre + vec2(0.0, size * 0.65), &text::size(piece.bytes), FontId::proportional(LABEL_SIZE), dark.text);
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

/// The least height kept under the Balls view for [`draw_strip`] (its
/// height as last drawn, when more).
const STRIP: f32 = 96.0;

/// The three kinds of ball and what each holds of a level of `total`
/// bytes: (kind, name, "size · share", "N balls, what they are").
fn shown_rows(s: nest::Shown, total: u64) -> [(Kind, String, String, String); 3] {
    let size = |bytes: u64| {
        let share = bytes as f64 * 100.0 / total.max(1) as f64;
        let share = if bytes > 0 && share < 1.0 { "<1".to_string() } else { format!("{share:.0}") };
        let size = if bytes == 0 { "0 B".to_string() } else { text::size(bytes) };
        format!("{size} \u{00b7} {share}%")
    };
    let balls = |n: usize| tn("diskSpace.canvas.balls", n as u64, &[]);
    let dashed = |n: usize| tn("diskSpace.canvas.dashedBalls", n as u64, &[]);
    let what = if s.files.1 == 1 { tr("diskSpace.canvas.oneFile") } else { tr("diskSpace.canvas.onePerFile") };
    [
        (Kind::File, tr("diskSpace.canvas.files").into(), size(s.files.0), tf("diskSpace.canvas.filesSub", &[("balls", &balls(s.files.1)), ("what", &what)])),
        (Kind::Closed, tr("diskSpace.canvas.closed").into(), size(s.closed.0), tf("diskSpace.canvas.closedSub", &[("balls", &balls(s.closed.1))])),
        (Kind::Small, tr("diskSpace.canvas.small").into(), size(s.small.0), tf("diskSpace.canvas.smallSub", &[("balls", &dashed(s.small.1))])),
    ]
}

/// What the balls show of the level named `of` (`total` bytes), under the
/// canvas: a bar and the three kinds. Gives the kind pointed at, the one
/// clicked and where each was drawn.
fn draw_strip(ui: &mut Ui, of: &str, total: u64, s: nest::Shown, pinned: Option<Kind>) -> (Option<Kind>, Option<Kind>, Vec<(Kind, Rect)>) {
    let pal = theme::of_ui(ui);
    let swatch = |k: Kind| match k {
        Kind::File => pal.label,
        Kind::Closed => pal.faint,
        _ => pal.control_line,
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tf("diskSpace.canvas.stripTitle", &[("of", &of)])).size(13.0).strong());
        ui.label(RichText::new(tf("diskSpace.canvas.stripTotal", &[("size", &text::size(total))])).size(12.0).color(pal.label));
    });
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
    let mut x = bar.left();
    for (k, bytes) in [(Kind::File, s.files.0), (Kind::Closed, s.closed.0), (Kind::Small, s.small.0)] {
        let w = (bar.width() - 4.0).max(0.0) * bytes as f32 / total.max(1) as f32;
        if w >= 0.5 {
            let part = Rect::from_min_size(Pos2::new(x, bar.top()), vec2(w, bar.height()));
            if k == Kind::Small {
                dashed_rect(ui.painter(), part.shrink(0.5), Stroke::new(1.0, swatch(k)));
            } else {
                ui.painter().rect_filled(part, CornerRadius::same(2), swatch(k));
            }
            x += w + 2.0;
        }
    }
    let (mut pointed, mut clicked, mut rects) = (None, None, Vec::new());
    // One column per kind, so the lines under each wrap in its own third.
    let rows = shown_rows(s, total);
    ui.columns(3, |cols| {
        for (i, ((k, name, size, sub), ui)) in rows.into_iter().zip(cols.iter_mut()).enumerate() {
            let fill = if pinned == Some(k) { pal.selected } else { Color32::TRANSPARENT };
            let inner = egui::Frame::new().fill(fill).corner_radius(5).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (dot, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    let (c, r) = (dot.center(), 6.5);
                    match k {
                        Kind::Small => dashed_circle(ui.painter(), c, r, Stroke::new(1.0, pal.label), 0.0),
                        _ => {
                            ui.painter().circle_filled(c, r, swatch(k));
                        }
                    }
                    if k == Kind::Closed {
                        ui.painter().circle_stroke(c, 3.5, Stroke::new(1.0, theme::PIECES.inner_ring));
                    }
                    ui.set_min_width(ui.available_width());
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(name).size(13.0));
                            ui.label(RichText::new(size).size(13.0).color(pal.soft));
                        });
                        ui.add(egui::Label::new(RichText::new(sub).size(12.0).color(pal.label)).wrap());
                    });
                });
            });
            let resp = ui
                .interact(inner.response.rect, focus_id().with(("kind", i)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tr("diskSpace.canvas.kindHint"));
            if resp.hovered() {
                pointed = Some(k);
            }
            if resp.clicked() {
                clicked = Some(k);
            }
            rects.push((k, resp.rect));
        }
    });
    (pointed, clicked, rects)
}

/// The gap between the anchor and the chip, so the anchor (where a
/// double click lands) stays uncovered.
const CHIP_GAP: f32 = 12.0;

/// The height of the chip's trash button.
const CHIP_BUTTON: f32 = 28.0;

/// Draws the chip (a rounded box: name; files or type and size; full
/// path; for an item with a path, the system's trash words beside the hint of its
/// click) next to `anchor`, inside `canvas`; gives its rectangle and its
/// trash button's.
fn draw_chip(ui: &Ui, painter: &egui::Painter, canvas: Rect, anchor: Pos2, chip: &Chip) -> (Rect, Option<Rect>) {
    let dark = on_canvas();
    let widest = (canvas.width() - 2.0 * PADDING - 2.0 * CHIP_GAP).clamp(80.0, 340.0);
    let (name_font, line_font) = (FontId::proportional(13.0), FontId::proportional(LABEL_SIZE));
    let name = fit_path(ui, &chip.name, &name_font, widest).0;
    let second = format!("{} \u{00b7} {}", chip.detail, text::size(chip.bytes));
    let path = chip.path.as_deref().map(|p| fit_path(ui, p, &line_font, widest).0);
    let mut lines = vec![(name, name_font, dark.text), (second, line_font.clone(), dark.label)];
    lines.extend(path.clone().map(|p| (p, line_font.clone(), dark.label)));
    let galleys: Vec<_> = lines.into_iter().map(|(s, f, c)| painter.layout_no_wrap(s, f, c)).collect();
    // The trash button and the hint of the chip's own click (Enter does the same).
    let row = path.map(|_| {
        let button = painter.layout_no_wrap(format!("{}\u{2026}", Verb::MoveToTrash.label()), line_font.clone(), dark.red);
        let hint = painter.layout_no_wrap(tf("diskSpace.canvas.enterHint", &[("action", &Verb::ShowInExplorer.label())]), line_font.clone(), dark.label);
        (button, hint)
    });
    let row_size = row.as_ref().map(|(b, h)| vec2(b.size().x + 20.0 + 8.0 + h.size().x, 6.0 + CHIP_BUTTON));
    let lines_h = galleys.iter().map(|g| g.size().y + 2.0).sum::<f32>() - 2.0;
    let widest_line = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max);
    let inner = vec2(widest_line.max(row_size.map_or(0.0, |s| s.x)), lines_h + row_size.map_or(0.0, |s| s.y));
    let size = inner + vec2(20.0, 14.0);
    // Below right of the anchor, or flipped to the other side when it
    // would leave the canvas.
    let room = canvas.shrink(4.0);
    let x = if anchor.x + CHIP_GAP + size.x <= room.right() { anchor.x + CHIP_GAP } else { anchor.x - CHIP_GAP - size.x };
    let y = if anchor.y + CHIP_GAP + size.y <= room.bottom() { anchor.y + CHIP_GAP } else { anchor.y - CHIP_GAP - size.y };
    let x = x.clamp(room.left(), (room.right() - size.x).max(room.left()));
    let y = y.clamp(room.top(), (room.bottom() - size.y).max(room.top()));
    let r = Rect::from_min_size(Pos2::new(x, y), size);
    painter.rect_filled(r.translate(vec2(0.0, 2.0)), CornerRadius::same(8), crate::theme::SHADING.chip_shadow);
    painter.rect(r, CornerRadius::same(8), dark.panel, Stroke::new(1.0, dark.control_line), StrokeKind::Inside);
    let mut at = r.min + vec2(10.0, 7.0);
    for g in galleys {
        let h = g.size().y;
        painter.galley(at, g, dark.text);
        at.y += h + 2.0;
    }
    let trash = row.map(|(button, hint)| {
        let b = Rect::from_min_size(Pos2::new(at.x, at.y - 2.0 + 6.0), vec2(button.size().x + 20.0, CHIP_BUTTON));
        painter.rect_stroke(b, CornerRadius::same(4), Stroke::new(1.0, dark.destructive_line), StrokeKind::Inside);
        painter.galley(b.center() - button.size() / 2.0, button, dark.red);
        painter.galley(Pos2::new(b.right() + 8.0, b.center().y - hint.size().y / 2.0), hint, dark.label);
        b
    });
    (r, trash)
}

/// The keyboard focus of the canvas, and of the veil drawn in its place
/// before the first scan (only one of them is on the page at a time).
pub fn focus_id() -> egui::Id {
    egui::Id::new("disk-space-canvas")
}

/// The veil over the empty canvas before the first scan, inviting to
/// "Measure C:\"; true when clicked, or Enter/Space while it has the focus.
pub fn veil(ui: &mut Ui, invite: &str) -> bool {
    let (rect, response) = focus_area(ui, 0.0);
    let painter = ui.painter_at(rect);
    let dark = on_canvas();
    painter.rect(rect, CornerRadius::same(6), dark.canvas_bg, Stroke::new(1.0, dark.canvas_line), StrokeKind::Inside);
    let ink = dark.text;
    let title = painter.layout_no_wrap(invite.to_string(), FontId::proportional(22.0), ink);
    let hint = painter.layout_no_wrap(tr("diskSpace.canvas.veilHint").into(), FontId::proportional(13.0), dark.label);
    let size = vec2(title.size().x.max(hint.size().x) + 80.0, title.size().y + hint.size().y + 62.0);
    let card = Rect::from_center_size(rect.center(), size.min(rect.size() - vec2(32.0, 32.0)));
    painter.rect_filled(card, CornerRadius::same(12), dark.panel);
    let lit = response.hovered() || response.has_focus();
    // The disk graph's green when it is about to start.
    let edge = if lit { dark.graphs.disk } else { dark.control_line };
    dashed_rect(&painter, card, Stroke::new(1.5, edge));
    let top = card.center().y - (title.size().y + hint.size().y + 6.0) / 2.0;
    let below = top + title.size().y + 6.0;
    painter.galley(Pos2::new(card.center().x - title.size().x / 2.0, top), title, ink);
    painter.galley(Pos2::new(card.center().x - hint.size().x / 2.0, below), hint, dark.label);
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    // egui counts Enter and Space on the focused veil as a click.
    response.clicked()
}

/// The canvas rectangle, as one widget Tab can reach, leaving `reserve`
/// points under it on screen; a click gives it the focus too.
fn focus_area(ui: &mut Ui, reserve: f32) -> (egui::Rect, egui::Response) {
    let width = ui.available_width();
    // The room under the canvas's top in the visible part of the column,
    // measured from the column's top so scrolling does not change it.
    let below_top = ui.cursor().top() - ui.min_rect().top();
    let room = ui.clip_rect().height() - below_top - 6.0 - reserve;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height(width, room)), Sense::hover());
    let response = ui.interact(rect, focus_id(), Sense::click());
    if response.clicked() {
        response.request_focus();
    }
    (rect, response)
}

/// Shows that the keys now go to the canvas: a ring in the focus blue.
fn outline_focus(ui: &Ui, rect: egui::Rect, response: &egui::Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(2.0, on_canvas().link), StrokeKind::Inside);
    }
}

/// A colour a fifth brighter (the piece under the pointer).
fn brighter(c: Color32) -> Color32 {
    let up = |v: u8| (v as f32 * 1.2).min(255.0) as u8;
    Color32::from_rgb(up(c.r()), up(c.g()), up(c.b()))
}

/// Light words (`ink`) with a dark edge, readable on any piece's colour.
fn outlined_text(p: &egui::Painter, at: Pos2, words: &str, font: FontId, ink: Color32) {
    let shade = crate::theme::SHADING.halo;
    for d in [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, -1.0), vec2(0.0, 1.0)] {
        p.text(at + d, Align2::CENTER_CENTER, words, font.clone(), shade);
    }
    p.text(at, Align2::CENTER_CENTER, words, font, ink);
}

/// What the keys pressed this frame ask for, while the canvas has the
/// focus: arrows move the selection between the `pieces` drawn at
/// `centres` (any view's layout), Backspace is Parent (Enter is the
/// chip's, see [`Canvas::show`]).
pub fn keyboard(ui: &Ui, response: &egui::Response, pieces: &[Piece], centres: &[[f32; 2]], selected: Option<&Key>) -> Option<Move> {
    if !response.has_focus() {
        return None;
    }
    // Arrows act on the canvas instead of moving the focus to another widget.
    let arrows = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
    ui.memory_mut(|m| m.set_focus_lock_filter(response.id, arrows));
    const KEYS: [(egui::Key, Press); 5] = [
        (egui::Key::ArrowLeft, Press::Left),
        (egui::Key::ArrowRight, Press::Right),
        (egui::Key::ArrowUp, Press::Up),
        (egui::Key::ArrowDown, Press::Down),
        (egui::Key::Backspace, Press::Back),
    ];
    let press = ui.input_mut(|i| KEYS.iter().find(|(k, _)| i.consume_key(Modifiers::NONE, *k)).map(|&(_, p)| p))?;
    keys::on_key(press, pieces, centres, selected)
}

/// "Parent", the breadcrumbs ("C:\ › Users › spata") and "This Folder Only".
/// Past four levels the breadcrumbs show the first and the last two, with
/// "…" between.
fn nav_bar(ui: &mut Ui, v: &View) -> Option<Move> {
    let mut asked = None;
    let pal = theme::of_ui(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let can_go_up = v.crumbs.len() > 1 || v.this_folder_only;
        if ui.add_enabled_ui(can_go_up, |ui| icon_button(ui, Glyph::Up, tr("diskSpace.canvas.parent"), None)).inner.clicked() {
            asked = Some(Move::Parent);
        }
        ui.add_space(6.0);
        let n = v.crumbs.len();
        let shown: Vec<Option<usize>> = if n > 4 { vec![Some(0), None, Some(n - 2), Some(n - 1)] } else { (0..n).map(Some).collect() };
        let full = v.crumbs.last().map(|c| c.path.display().to_string()).unwrap_or_default();
        // What the crumbs may take, leaving room for "This Folder Only".
        let mut room = ui.available_width() - 170.0 - 18.0 * shown.len() as f32;
        let mut left = shown.iter().filter(|i| i.is_some()).count();
        for (j, i) in shown.into_iter().enumerate() {
            if j > 0 {
                crate::widgets::crumb_separator(ui);
            }
            let Some(i) = i else {
                ui.label(RichText::new("\u{2026}").color(pal.label)).on_hover_text(&full);
                continue;
            };
            let c = &v.crumbs[i];
            let (label, _) = fit_path(ui, if i == 0 { super::target::shown_root(&c.label) } else { c.label.as_str() }, &FontId::proportional(13.0), (room / left.max(1) as f32).max(60.0));
            left = left.saturating_sub(1);
            let last = i + 1 == n && !v.this_folder_only;
            let resp = if last {
                ui.label(RichText::new(label).size(13.0).color(pal.text).strong()).on_hover_text(&full)
            } else {
                let resp = ui.add(egui::Button::new(RichText::new(label).size(13.0).color(pal.link)).frame(false)).on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.clicked() {
                    asked = Some(Move::Crumb(c.path.clone()));
                }
                resp.on_hover_text(c.path.display().to_string())
            };
            room -= resp.rect.width();
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut only = v.this_folder_only;
            if ui.checkbox(&mut only, tr("diskSpace.canvas.thisFolderOnly")).changed() {
                asked = Some(Move::ThisFolderOnly(only));
            }
        });
    });
    ui.add_space(2.0);
    asked
}

/// The label cut to what fits in `width` points.
fn short(label: &str, width: f32, big: bool) -> String {
    let fits = (width / if big { 7.4 } else { 6.6 }).max(3.0) as usize;
    if label.chars().count() <= fits {
        return label.to_string();
    }
    let mut s: String = label.chars().take(fits.saturating_sub(1)).collect();
    s.push('\u{2026}');
    s
}
#[cfg(test)]
mod tests {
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

    #[test]
    fn a_folder_is_a_frame_one_tone_deeper_per_depth_holding_its_inside_under_its_header() {
        let blocks = laid_blocks(&users(), &[TOP]);
        assert_eq!(ways(&blocks), [vec![0], vec![0, 0], vec![0, 1], vec![0, 1, 0], vec![0]]);
        // 1 point between neighbours: the block is its tile less the gap on the right and below.
        let frame = &blocks[0];
        assert_eq!(frame.tile, Tile { x: TOP.x, y: TOP.y, w: TOP.w - 1.0, h: TOP.h - 1.0 });
        assert_eq!(frame.look, Look::Frame { header: Some("C:/U".into()) });
        assert_eq!(frame.depth, 0);
        // Under a 16-point header: x+2, y+17, w-4, h-19.
        let room = Tile { x: frame.tile.x + 2.0, y: frame.tile.y + 17.0, w: frame.tile.w - 4.0, h: frame.tile.h - 19.0 };
        for b in &blocks[1..] {
            assert!(within(b.tile, room), "{:?} leaves {room:?}", b.tile);
        }
        // Areas follow the folder's size (each block with its gap).
        let share = |t: Tile| (t.w + 1.0) * (t.h + 1.0) / (room.w * room.h);
        assert!((share(blocks[1].tile) - 0.6).abs() < 0.01, "{}", share(blocks[1].tile));
        assert!((share(blocks[2].tile) - 0.3).abs() < 0.01, "{}", share(blocks[2].tile));
        assert_eq!((blocks[1].look.clone(), blocks[1].depth), (Look::Leaf, 1));
        assert_eq!((blocks[2].look.clone(), blocks[2].depth), (Look::Frame { header: Some("C:/U/Docs".into()) }, 1));
        assert_eq!(blocks[3].depth, 2);
        assert!(within(blocks[3].tile, blocks[2].tile));
        // The frames' tones, one deeper per depth, the last repeating.
        let tones: Vec<_> = (0..7).map(frame_tone).collect();
        let p = theme::PIECES.frames;
        assert_eq!(tones, [p[0], p[1], p[2], p[3], p[4], p[4], p[4]]);
    }

    #[test]
    fn a_frame_needs_20_points_and_a_header_60_by_40_above_the_third_depth() {
        let look = |w: f32, h: f32, depth: usize| {
            let mut out = Vec::new();
            add(&users()[0], Tile { x: 0.0, y: 0.0, w: w + 1.0, h: h + 1.0 }, depth, vec![0], &mut out);
            out.first().map(|b| b.look.clone())
        };
        let header = || Look::Frame { header: Some("C:/U".into()) };
        let bare = Look::Frame { header: None };
        assert_eq!(look(19.0, 30.0, 0), Some(Look::Leaf));
        assert_eq!(look(30.0, 19.0, 0), Some(Look::Leaf));
        assert_eq!(look(20.0, 20.0, 0), Some(bare.clone()));
        assert_eq!(look(59.0, 40.0, 0), Some(bare.clone()));
        assert_eq!(look(60.0, 39.0, 0), Some(bare.clone()));
        assert_eq!(look(60.0, 40.0, 0), Some(header()));
        assert_eq!(look(60.0, 40.0, 2), Some(header()));
        assert_eq!(look(400.0, 300.0, 3), Some(bare), "no header from the third depth");
        // Without a header the room is x+2, y+2, w-4, h-4.
        let mut out = Vec::new();
        add(&users()[0], Tile { x: 0.0, y: 0.0, w: 51.0, h: 31.0 }, 0, vec![0], &mut out);
        let room = Tile { x: 2.0, y: 2.0, w: 46.0, h: 26.0 };
        assert!(out[1..].iter().all(|b| within(b.tile, room)), "{out:?}");
        assert!(out[1..].iter().any(|b| b.tile.y < 3.0), "the inside starts right under the border");
    }

    #[test]
    fn the_corners_are_2_points_frames_3_and_none_under_8() {
        let tile = |w, h| Tile { x: 0.0, y: 0.0, w, h };
        assert_eq!(corner(tile(40.0, 40.0), &Look::Leaf), 2);
        assert_eq!(corner(tile(40.0, 40.0), &Look::Rest { bytes: 1, of: "a".into() }), 2);
        assert_eq!(corner(tile(40.0, 40.0), &Look::Frame { header: None }), 3);
        assert_eq!(corner(tile(40.0, 7.9), &Look::Leaf), 0);
        assert_eq!(corner(tile(7.0, 40.0), &Look::Frame { header: None }), 0);
    }

    #[test]
    fn the_room_of_loose_files_and_small_items_is_a_files_here_block() {
        let blocks = laid_blocks(&users(), &[TOP]);
        let rest = blocks.last().unwrap();
        assert_eq!(rest.look, Look::Rest { bytes: 100, of: "C:/U".into() });
        assert_eq!((rest.at.clone(), rest.depth), (vec![0], 1), "it acts on its folder, inside its frame");
        let room = Tile { x: TOP.x + 2.0, y: TOP.y + 17.0, w: TOP.w - 5.0, h: TOP.h - 20.0 };
        assert!(within(rest.tile, room));
        let share = (rest.tile.w + 1.0) * (rest.tile.h + 1.0) / (room.w * room.h);
        assert!((share - 0.1).abs() < 0.01, "{share}");
        // Hovering it: the block under the pointer is "files here", its piece the folder.
        let (x, y) = (rest.tile.x + rest.tile.w / 2.0, rest.tile.y + rest.tile.h / 2.0);
        let deep = deepest(&blocks, x, y).expect("a block");
        assert!(matches!(deep.look, Look::Rest { .. }));
        assert_eq!(piece_at(&users(), &deep.at).label, "C:/U");
        let gib = 1u64 << 30;
        assert_eq!(rest_text(12 * gib, "Users"), "files here \u{00b7} 12.0 GB \u{00b7} loose files of Users and items too small to draw");
        // A folder whose inside fills it has none; nor one with less than 3x3 points of room for it.
        let full = vec![holding("C:/F", 900, vec![a_file("C:/F/a", 600), a_file("C:/F/b", 300)])];
        assert!(!laid_blocks(&full, &[TOP]).iter().any(|b| matches!(b.look, Look::Rest { .. })));
        let crumbs = vec![holding("C:/S", 10_000_000, vec![a_file("C:/S/a", 9_999_999)])];
        assert!(!laid_blocks(&crumbs, &[TOP]).iter().any(|b| matches!(b.look, Look::Rest { .. })));
    }

    #[test]
    fn a_folder_holding_little_but_one_folder_merges_with_it() {
        let named = |p: Piece, label: &str| Piece { label: label.into(), ..p };
        let chain = |b_bytes| {
            let b = named(holding("C:/a/b", b_bytes, vec![a_file("C:/a/b/x", 500), a_file("C:/a/b/y", 300)]), "b");
            vec![named(holding("C:/a", 1000, vec![b]), "a")]
        };
        let blocks = laid_blocks(&chain(900), &[TOP]);
        assert_eq!(blocks[0].look, Look::Frame { header: Some("a / b".into()) });
        assert_eq!(ways(&blocks), [vec![0], vec![0, 0, 0], vec![0, 0, 1], vec![0]], "the inside shown is b's");
        assert_eq!(blocks[1].depth, 1);
        assert_eq!(blocks[3].look, Look::Rest { bytes: 200, of: "b".into() });
        // Under 90 % the folder keeps its own frame.
        let blocks = laid_blocks(&chain(899), &[TOP]);
        assert_eq!(blocks[0].look, Look::Frame { header: Some("a".into()) });
        assert_eq!(blocks[1].at, vec![0, 0]);
        assert_eq!(blocks[1].look, Look::Frame { header: Some("b".into()) });
        // A file alone in a folder does not merge.
        assert_eq!(laid_blocks(&users(), &[TOP])[2].look, Look::Frame { header: Some("C:/U/Docs".into()) });
    }

    #[test]
    fn a_label_is_12_points_on_two_lines_from_56x36_one_from_56x16_and_keeps_its_size_when_cut() {
        let two = |n: &str, s: &str| Some(Label::Two(n.into(), s.into()));
        let one = |n: &str, s: &str| Some(Label::One(n.into(), s.into()));
        assert_eq!(label("docs", "12 GB", 56.0, 36.0), two("docs", "12 GB"));
        assert_eq!(label("a", "12 GB", 56.0, 35.0), one("a", "12 GB"));
        assert_eq!(label("a", "12 GB", 56.0, 16.0), one("a", "12 GB"));
        assert_eq!(label("a", "12 GB", 56.0, 15.0), None);
        assert_eq!(label("a", "12 GB", 55.0, 80.0), None);
        assert_eq!(label("docs", "12 GB", 120.0, 20.0), one("docs", "12 GB"));
        // A cut label loses its name, never its size.
        let Some(Label::Two(name, size)) = label("a-very-long-folder-name", "713.4 GB", 60.0, 40.0) else { panic!("two lines") };
        assert!(name.ends_with('\u{2026}') && name.chars().count() < 23, "{name}");
        assert_eq!(size, "713.4 GB");
        let Some(Label::One(name, size)) = label("a-very-long-folder-name", "713.4 GB", 60.0, 20.0) else { panic!("one line") };
        assert!(!name.starts_with("a-very"), "{name}");
        assert_eq!(size, "713.4 GB");
        let Some(Label::One(name, size)) = label("a-long-name", "1.2 GB", 120.0, 20.0) else { panic!("one line") };
        assert!(name.ends_with('\u{2026}') && name.starts_with("a-lo"), "{name}");
        assert_eq!(size, "1.2 GB");
        assert_eq!(LABEL_SIZE, 12.0);
    }

    #[test]
    fn the_pointer_picks_the_deepest_block_under_it() {
        let blocks = laid_blocks(&users(), &[TOP]);
        let centre = |t: Tile| (t.x + t.w / 2.0, t.y + t.h / 2.0);
        let (x, y) = centre(blocks[3].tile);
        assert_eq!(deepest(&blocks, x, y).map(|b| b.at.as_slice()), Some(&[0, 1, 0][..]));
        let (x, y) = centre(blocks[1].tile);
        assert_eq!(deepest(&blocks, x, y).map(|b| b.at.as_slice()), Some(&[0, 0][..]));
        let header = deepest(&blocks, TOP.x + 20.0, TOP.y + 4.0).expect("the header");
        assert_eq!((header.at.as_slice(), header.depth), (&[0][..], 0), "the folder's name: the folder itself");
        assert_eq!(deepest(&blocks, TOP.x + TOP.w - 0.5, TOP.y + 30.0).map(|b| b.at.clone()), None, "the gap between blocks");
        assert_eq!(piece_at(&users(), &[0, 1, 0]).label, "C:/U/Docs/a.pdf");
    }

    #[test]
    fn a_block_too_small_for_a_frame_is_filled_and_shows_nothing_inside() {
        let blocks = laid_blocks(&users(), &[Tile { x: 0.0, y: 0.0, w: 9.0, h: 9.0 }]);
        assert_eq!(ways(&blocks), [vec![0]]);
        assert_eq!(blocks[0].look, Look::Leaf);
    }

    #[test]
    fn hovering_says_name_size_and_prevalent_type() {
        let gib = 1u64 << 30;
        let folder = piece(Key::Folder(PathBuf::from("C:\\Users")), "Users", 713 * gib, Category::Other);
        assert_eq!(hover_text(&folder), "Users\n713 GB \u{00b7} mostly Other");
        let this = piece(Key::ThisFolder, "this folder", 2048, Category::System);
        assert_eq!(hover_text(&this), "this folder\n2 KB \u{00b7} mostly System");
        let file = piece(Key::File(PathBuf::from("C:\\a.mkv")), "a.mkv", 2048, Category::Media);
        assert_eq!(hover_text(&file), "a.mkv\n2 KB \u{00b7} Media");
    }

    #[test]
    fn every_piece_lies_inside_the_canvas_minus_its_padding_whatever_its_size() {
        // The scan of the screenshot (addons, this folder, sensors) and a
        // long tail of small folders.
        let few = [724_000, 392_000, 320_000];
        let many: Vec<u64> = (1..=40).map(|i| 1_000_000 / i).collect();
        let canvases = [(763.0, 340.0), (1600.0, 260.0), (300.0, 900.0), (120.0, 80.0), (763.0, 427.0)];
        for (w, h) in canvases {
            for sizes in [&few[..], &many[..]] {
                for d in [Drawing::Balls, Drawing::Block] {
                    let shapes = layout(d, sizes, w, h);
                    assert_eq!(shapes.len(), sizes.len());
                    for s in shapes {
                        let (x0, y0, x1, y1) = match s {
                            Shape::Ball(b) => (b.x - b.r, b.y - b.r, b.x + b.r, b.y + b.r),
                            Shape::Block(t) => (t.x, t.y, t.x + t.w, t.y + t.h),
                        };
                        let inside = x0 >= PADDING - 0.01 && y0 >= PADDING - 0.01 && x1 <= w - PADDING + 0.01 && y1 <= h - PADDING + 0.01;
                        assert!(inside, "{d:?} in {w}x{h}: ({x0}, {y0}) to ({x1}, {y1}) leaves the padded canvas");
                    }
                }
            }
        }
    }

    #[test]
    fn the_canvas_fits_in_the_room_left_on_screen() {
        // Wide window, little room under the band: the canvas takes the
        // room instead of running under the status strip.
        assert_eq!(height(763.0, 340.0), 340.0);
        // Plenty of room: a wide landscape, at most 500 points.
        assert_eq!(height(763.0, 2000.0), 763.0 * 0.56);
        assert_eq!(height(2000.0, 2000.0), 500.0);
        // Almost no room left: still a usable canvas (the column scrolls).
        assert_eq!(height(763.0, 40.0), MIN_HEIGHT);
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

    #[test]
    fn the_focused_canvas_answers_arrows_enter_and_backspace_in_balls_and_block() {
        for d in [Drawing::Balls, Drawing::Block] {
            focused_keys(d);
        }
    }

    fn focused_keys(d: Drawing) {
        let ctx = egui::Context::default();
        let v = level();
        let mut c = Canvas::default();
        let a = Key::Folder(PathBuf::from("a"));
        frame(&ctx, vec![], |ui| c.show(ui, &v, d, None, &mut |_, _| {}));
        ctx.memory_mut(|m| m.request_focus(focus_id()));
        frame(&ctx, vec![], |ui| c.show(ui, &v, d, None, &mut |_, _| {}));
        let first = frame(&ctx, vec![key(egui::Key::ArrowRight)], |ui| c.show(ui, &v, d, None, &mut |_, _| {})).flatten();
        assert_eq!(first, Some(Move::Select(Some(a.clone()))), "the first arrow picks the largest");
        let arrows = [egui::Key::ArrowLeft, egui::Key::ArrowRight, egui::Key::ArrowUp, egui::Key::ArrowDown];
        let moves: Vec<_> = arrows.iter().map(|&k| frame(&ctx, vec![key(k)], |ui| c.show(ui, &v, d, Some(&a), &mut |_, _| {})).flatten()).collect();
        assert!(moves.iter().any(|m| matches!(m, Some(Move::Select(Some(k))) if *k != a)), "{d:?}: some arrow leaves the largest piece: {moves:?}");
        assert!(ctx.memory(|m| m.has_focus(focus_id())), "arrows keep the focus on the canvas");
        let chosen = View { chip: Some(chip_of(&a, None)), ..v.clone() };
        let enter = frame(&ctx, vec![key(egui::Key::Enter)], |ui| c.show(ui, &chosen, d, Some(&a), &mut |_, _| {})).flatten();
        assert_eq!(enter, None, "Enter does not enter the folder");
        assert_eq!(c.take_action(), Some((Verb::ShowInExplorer, a.clone())), "{d:?}: Enter shows the chip's item in File Explorer");
        let mut menu_for = None;
        let shift_f10 = egui::Event::Key { key: egui::Key::F10, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::SHIFT };
        frame(&ctx, vec![shift_f10], |ui| c.show(ui, &chosen, d, Some(&a), &mut |_, k| menu_for = Some(k.clone())));
        assert_eq!(menu_for, Some(a.clone()), "{d:?}: the context-menu key opens the chip's menu");
        let back = frame(&ctx, vec![key(egui::Key::Backspace)], |ui| c.show(ui, &v, d, None, &mut |_, _| {})).flatten();
        assert_eq!(back, Some(Move::Parent));
    }

    #[test]
    fn keys_do_nothing_while_the_canvas_has_no_focus() {
        let ctx = egui::Context::default();
        let v = level();
        let mut c = Canvas::default();
        frame(&ctx, vec![], |ui| c.show(ui, &v, Drawing::Balls, None, &mut |_, _| {}));
        let moved = frame(&ctx, vec![key(egui::Key::ArrowRight), key(egui::Key::Backspace)], |ui| c.show(ui, &v, Drawing::Balls, None, &mut |_, _| {})).flatten();
        assert_eq!(moved, None);
    }

    #[test]
    fn the_focused_veil_starts_the_scan_on_enter() {
        let ctx = egui::Context::default();
        frame(&ctx, vec![], |ui| veil(ui, "Measure C:\\"));
        assert_eq!(frame(&ctx, vec![key(egui::Key::Enter)], |ui| veil(ui, "Measure C:\\")), Some(false), "not focused yet");
        ctx.memory_mut(|m| m.request_focus(focus_id()));
        frame(&ctx, vec![], |ui| veil(ui, "Measure C:\\"));
        assert_eq!(frame(&ctx, vec![key(egui::Key::Enter)], |ui| veil(ui, "Measure C:\\")), Some(true));
    }

    /// The rectangles' fills and outlines drawn in one frame in `mode`.
    fn rects_drawn(mode: Mode, mut draw: impl FnMut(&mut Ui)) -> Vec<(egui::Color32, egui::Color32)> {
        let ctx = egui::Context::default();
        theme::apply(&ctx, mode);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 700.0))), ..Default::default() };
        let out = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| draw(ui));
        });
        fn flat(s: &egui::Shape, out: &mut Vec<(egui::Color32, egui::Color32)>) {
            match s {
                egui::Shape::Vec(v) => v.iter().for_each(|s| flat(s, out)),
                egui::Shape::Rect(r) => out.push((r.fill, r.stroke.color)),
                _ => {}
            }
        }
        let mut all = Vec::new();
        out.shapes.iter().for_each(|c| flat(&c.shape, &mut all));
        all
    }

    #[test]
    fn the_canvas_and_its_veil_stay_dark_in_the_light_theme() {
        let dark = Theme::of(Mode::Dark);
        let surface = (dark.canvas_bg, dark.canvas_line);
        for mode in [Mode::Dark, Mode::Light] {
            let veil_rects = rects_drawn(mode, |ui| {
                veil(ui, "Measure C:\\");
            });
            assert!(veil_rects.contains(&surface), "veil, {mode:?}");
            let v = level();
            let mut c = Canvas::default();
            let canvas_rects = rects_drawn(mode, |ui| {
                c.show(ui, &v, Drawing::Balls, None, &mut |_, _| {});
            });
            assert!(canvas_rects.contains(&surface), "canvas, {mode:?}");
        }
    }

    /// A level of `named` folders (largest first, as the add-on lists
    /// them) under `crumb`, while a scan runs or once it is over.
    fn scan_level(named: &[(&str, u64)], crumb: &str, running: bool) -> View {
        let mut named = named.to_vec();
        named.sort_by(|a, b| b.1.cmp(&a.1));
        let pieces = named.iter().map(|&(n, b)| piece(Key::Folder(PathBuf::from(n)), n, b, Category::Other)).collect();
        let crumbs = vec![crate::addons::disk_space::nav::Crumb { label: crumb.into(), path: PathBuf::from(crumb) }];
        View { pieces, crumbs, running: running.then(|| "C:\\".to_string()), ..Default::default() }
    }

    /// The balls drawn for `v`, by folder name.
    fn balls_of(ctx: &egui::Context, c: &mut Canvas, v: &View) -> Vec<(String, Ball)> {
        frame(ctx, vec![], |ui| c.show(ui, v, Drawing::Balls, None, &mut |_, _| {}));
        let laid = c.last.as_ref().map(|l| l.shapes.clone()).unwrap_or_default();
        v.pieces
            .iter()
            .zip(laid)
            .map(|(p, s)| match s {
                Shape::Ball(b) => (p.label.clone(), b),
                Shape::Block(_) => panic!("a block in the Balls view"),
            })
            .collect()
    }

    #[test]
    fn while_a_scan_runs_the_balls_still_growing_turn_a_rim() {
        let ctx = egui::Context::default();
        let mut c = Canvas::default();
        let growing = |c: &Canvas| c.growing.iter().map(|k| format!("{k:?}")).collect::<Vec<_>>();
        balls_of(&ctx, &mut c, &scan_level(&[("a", 1000), ("b", 500)], "C:\\", true));
        balls_of(&ctx, &mut c, &scan_level(&[("a", 1000), ("b", 700), ("c", 50)], "C:\\", true));
        let folder = |n: &str| format!("{:?}", Key::Folder(PathBuf::from(n)));
        assert_eq!(growing(&c), [folder("b"), folder("c")], "b grew, c came; a did not change");
        balls_of(&ctx, &mut c, &scan_level(&[("a", 1000), ("b", 700), ("c", 50)], "C:\\", false));
        assert!(c.growing.is_empty(), "the scan is over");
    }

    fn ball<'a>(balls: &'a [(String, Ball)], name: &str) -> &'a Ball {
        &balls.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no ball for {name}")).1
    }

    fn no_overlap(balls: &[(String, Ball)]) {
        for (i, (na, a)) in balls.iter().enumerate() {
            for (nb, b) in &balls[i + 1..] {
                let d = ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt();
                assert!(d >= a.r + b.r - 0.05, "{na} and {nb} overlap: {a:?} {b:?}");
            }
        }
    }

    #[test]
    fn during_a_scan_the_balls_keep_their_place_and_only_grow_or_shrink() {
        let ctx = egui::Context::default();
        let mut c = Canvas::default();
        let first = balls_of(&ctx, &mut c, &scan_level(&[("a", 1000), ("b", 500), ("c", 300), ("d", 100)], "C:\\", true));
        // More data: "c" overtakes "a", "b" grows, and two new folders appear.
        let more = scan_level(&[("a", 1100), ("b", 900), ("c", 3000), ("d", 100), ("e", 700), ("f", 40)], "C:\\", true);
        let later = balls_of(&ctx, &mut c, &more);
        for (name, before) in &first {
            let after = ball(&later, name);
            assert!((after.x - before.x).abs() < 0.01 && (after.y - before.y).abs() < 0.01, "{name} moved: {before:?} -> {after:?}");
        }
        // The areas still follow the sizes, the new balls are drawn and nothing overlaps.
        let (a, c3) = (ball(&later, "a"), ball(&later, "c"));
        assert!(((c3.r / a.r).powi(2) - 3000.0 / 1100.0).abs() < 0.01, "areas: {a:?} {c3:?}");
        assert!(ball(&later, "e").r > 0.0 && ball(&later, "f").r > 0.0);
        no_overlap(&later);
        // Yet more data: the balls appended before keep their place too.
        let again = balls_of(&ctx, &mut c, &scan_level(&[("a", 1200), ("b", 900), ("c", 3100), ("d", 150), ("e", 800), ("f", 60)], "C:\\", true));
        for (name, before) in &later {
            let after = ball(&again, name);
            assert!((after.x - before.x).abs() < 0.01 && (after.y - before.y).abs() < 0.01, "{name} moved: {before:?} -> {after:?}");
        }
        no_overlap(&again);
    }

    #[test]
    fn the_balls_are_laid_out_afresh_when_the_scan_ends_or_the_level_changes() {
        let named = [("a", 1100), ("b", 900), ("c", 3000), ("d", 100), ("e", 700)];
        let fresh = |v: &View| {
            let ctx = egui::Context::default();
            balls_of(&ctx, &mut Canvas::default(), v)
        };
        for next in [scan_level(&named, "C:\\", false), scan_level(&named, "Users", true)] {
            let ctx = egui::Context::default();
            let mut c = Canvas::default();
            balls_of(&ctx, &mut c, &scan_level(&[("a", 1000), ("b", 500), ("c", 300), ("d", 100)], "C:\\", true));
            assert_eq!(balls_of(&ctx, &mut c, &next), fresh(&next), "running: {:?}", next.running);
        }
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

    /// The canvas of one big ball "a": its centre, and a point of the canvas off the ball.
    fn one_ball(ctx: &egui::Context, c: &mut Canvas, v: &View) -> (Pos2, Pos2) {
        frame(ctx, vec![], |ui| c.show(ui, v, Drawing::Balls, None, &mut |_, _| {}));
        let Some(Laid { shapes, .. }) = &c.last else { panic!("nothing laid out") };
        let Shape::Ball(b) = shapes[0] else { panic!("not a ball") };
        let origin = ctx.read_response(focus_id()).expect("the canvas").rect.min;
        (origin + vec2(b.x, b.y), origin + vec2(4.0, 4.0))
    }

    fn big_ball() -> View {
        View { pieces: vec![piece(Key::Folder(PathBuf::from("a")), "a", 1000, Category::Other)], ..Default::default() }
    }

    #[test]
    fn a_click_on_a_piece_opens_its_chip_there_a_double_click_enters_and_empty_canvas_clears() {
        let a = Key::Folder(PathBuf::from("a"));
        let ctx = egui::Context::default();
        let (mut c, v) = (Canvas::default(), big_ball());
        let (centre, off) = one_ball(&ctx, &mut c, &v);
        let origin = ctx.read_response(focus_id()).unwrap().rect.min;
        let at = centre + vec2(5.0, 3.0);
        assert_eq!(click(&ctx, &mut c, &v, at, egui::PointerButton::Primary), [Move::Pick(a.clone(), [at.x - origin.x, at.y - origin.y])]);
        let twice = click(&ctx, &mut c, &v, at, egui::PointerButton::Primary);
        assert_eq!(twice, [Move::Activate(a.clone())], "the second click of a double click enters");

        let ctx = egui::Context::default();
        let mut c = Canvas::default();
        one_ball(&ctx, &mut c, &v);
        assert_eq!(click(&ctx, &mut c, &v, off, egui::PointerButton::Primary), [Move::Select(None)], "empty canvas clears the chip");
    }

    #[test]
    fn the_chip_shows_its_item_on_a_click_and_offers_its_menu_on_a_right_click() {
        let a = Key::Folder(PathBuf::from("a"));
        let ctx = egui::Context::default();
        let mut c = Canvas::default();
        let (centre, _) = one_ball(&ctx, &mut c, &big_ball());
        let origin = ctx.read_response(focus_id()).unwrap().rect.min;
        let at = centre - origin;
        let v = View { chip: Some(chip_of(&a, Some([at.x, at.y]))), ..big_ball() };
        frame(&ctx, vec![], |ui| c.show(ui, &v, Drawing::Balls, Some(&a), &mut |_, _| {}));
        let chip = c.chip_rect.expect("the chip is drawn");
        assert!(chip.min.x >= centre.x && chip.min.y >= centre.y, "next to the click point, which stays uncovered: {chip:?}");
        assert!(click(&ctx, &mut c, &v, chip.center(), egui::PointerButton::Primary).is_empty(), "a click on the chip is no click on the canvas");
        assert_eq!(c.take_action(), Some((Verb::ShowInExplorer, a.clone())));
        let mut menu_for = None;
        let at = chip.center();
        let right = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE };
        for events in [vec![egui::Event::PointerMoved(at)], vec![right(true)], vec![right(false)]] {
            frame(&ctx, events, |ui| c.show(ui, &v, Drawing::Balls, Some(&a), &mut |_, k| menu_for = Some(k.clone())));
        }
        assert_eq!(menu_for, Some(a.clone()), "the right click opens the item's menu");
        assert_eq!(c.take_action(), None);
    }

    #[test]
    fn the_chips_move_to_trash_asks_the_page_for_the_trash_and_nothing_else() {
        let a = Key::Folder(PathBuf::from("a"));
        let ctx = egui::Context::default();
        let mut c = Canvas::default();
        let (centre, _) = one_ball(&ctx, &mut c, &big_ball());
        let origin = ctx.read_response(focus_id()).unwrap().rect.min;
        let at = centre - origin;
        let v = View { chip: Some(chip_of(&a, Some([at.x, at.y]))), ..big_ball() };
        frame(&ctx, vec![], |ui| c.show(ui, &v, Drawing::Balls, Some(&a), &mut |_, _| {}));
        let (chip, trash) = (c.chip_rect.expect("the chip"), c.trash_rect.expect("the chip's Move to Trash…"));
        assert!(chip.contains_rect(trash), "{trash:?} in {chip:?}");
        assert!(click(&ctx, &mut c, &v, trash.center(), egui::PointerButton::Primary).is_empty(), "no click on the canvas");
        assert_eq!(c.take_action(), Some((Verb::MoveToTrash, a.clone())), "the page asks for confirmation");
        // "N other items" has no path, so nothing to trash.
        let others = View { chip: Some(Chip { path: None, ..chip_of(&a, Some([at.x, at.y])) }), ..big_ball() };
        frame(&ctx, vec![], |ui| c.show(ui, &others, Drawing::Balls, Some(&a), &mut |_, _| {}));
        assert_eq!(c.trash_rect, None);
    }

    #[test]
    fn the_balls_view_opens_big_folders_and_acts_on_what_they_hold() {
        let ctx = egui::Context::default();
        let v = View { pieces: users(), ..Default::default() };
        let (u, docs) = (Key::Folder(PathBuf::from("C:/U")), Key::Folder(PathBuf::from("C:/U/Docs")));
        let mut c = Canvas::default();
        frame(&ctx, vec![], |ui| c.show(ui, &v, Drawing::Balls, None, &mut |_, _| {}));
        let discs = c.last.as_ref().expect("laid out").discs.clone();
        let kinds: Vec<(Vec<usize>, Kind)> = discs.iter().map(|d| (d.at.clone(), d.kind)).collect();
        let open = Kind::Open { header: true };
        assert_eq!(kinds, [(vec![0], open), (vec![0, 0], Kind::File), (vec![0, 1], open), (vec![0, 1, 0], Kind::File), (vec![0], Kind::Small)]);
        let origin = ctx.read_response(focus_id()).expect("the canvas").rect.min;
        let at = |d: &Disc, dx: f32| origin + vec2(d.ball.x + dx, d.ball.y);
        // Docs' rim, off a.pdf: a double click enters Docs.
        let rim = at(&discs[2], discs[2].ball.r - 3.0);
        click(&ctx, &mut c, &v, rim, egui::PointerButton::Primary);
        assert_eq!(click(&ctx, &mut c, &v, rim, egui::PointerButton::Primary), [Move::Activate(docs.clone())]);
        // The small items stand for their folder.
        let small = at(&discs[4], 0.0);
        let picked = click(&ctx, &mut c, &v, small, egui::PointerButton::Primary);
        assert_eq!(picked, [Move::Pick(u.clone(), [small.x - origin.x, small.y - origin.y])]);
        // The chip of a piece inside a ball sits on that ball.
        let v = View { chip: Some(chip_of(&docs, None)), ..v };
        frame(&ctx, vec![], |ui| c.show(ui, &v, Drawing::Balls, Some(&docs), &mut |_, _| {}));
        assert!(c.chip_rect.is_some(), "the chip of Docs");
    }

    #[test]
    fn the_strip_says_how_much_each_kind_of_ball_holds() {
        let s = nest::Shown { files: (900, 16), closed: (4000, 1), small: (100, 4) };
        assert_eq!(
            shown_rows(s, 5000),
            [
                (Kind::File, "Files".to_string(), format!("{} \u{00b7} 18%", text::size(900)), "16 balls, one per file".to_string()),
                (Kind::Closed, "Folders, closed".to_string(), format!("{} \u{00b7} 80%", text::size(4000)), "1 ball \u{00b7} double click one to see inside".to_string()),
                (Kind::Small, "Small items, grouped".to_string(), format!("{} \u{00b7} 2%", text::size(100)), "4 dashed balls \u{00b7} loose files and items too small to draw".to_string()),
            ]
        );
        // Under 1 % but not nothing says so; nothing says 0 B.
        let rows = shown_rows(nest::Shown { files: (1, 1), closed: (0, 0), small: (999, 1) }, 1000);
        assert_eq!((rows[0].2.as_str(), rows[1].2.as_str()), (format!("{} \u{00b7} <1%", text::size(1)).as_str(), "0 B \u{00b7} 0%"));
        assert_eq!((rows[0].3.as_str(), rows[2].3.as_str()), ("1 ball, one file", "1 dashed ball \u{00b7} loose files and items too small to draw"));
    }

    #[test]
    fn pointing_at_a_kind_lights_its_balls_and_a_click_keeps_it_lit() {
        let ctx = egui::Context::default();
        let v = View { pieces: users(), ..Default::default() };
        let mut c = Canvas::default();
        let draw = |c: &mut Canvas, events| frame(&ctx, events, |ui| c.show(ui, &v, Drawing::Balls, None, &mut |_, _| {}));
        draw(&mut c, vec![]);
        let row = c.kind_rects.iter().find(|r| r.0 == Kind::File).expect("the Files row").1;
        assert!(c.kind_rects.iter().all(|r| r.1.min.y >= ctx.read_response(focus_id()).unwrap().rect.max.y), "under the canvas");
        draw(&mut c, vec![egui::Event::PointerMoved(row.center())]);
        draw(&mut c, vec![]);
        assert_eq!(c.lit(), Some(Kind::File));
        let press = |pressed| egui::Event::PointerButton { pos: row.center(), button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        draw(&mut c, vec![press(true)]);
        draw(&mut c, vec![press(false)]);
        let away = ctx.read_response(focus_id()).unwrap().rect.center();
        draw(&mut c, vec![egui::Event::PointerMoved(away)]);
        draw(&mut c, vec![]);
        assert_eq!(c.lit(), Some(Kind::File), "kept after the pointer leaves");
        draw(&mut c, vec![egui::Event::PointerMoved(row.center())]);
        draw(&mut c, vec![press(true)]);
        draw(&mut c, vec![press(false)]);
        draw(&mut c, vec![egui::Event::PointerMoved(away)]);
        draw(&mut c, vec![]);
        assert_eq!(c.lit(), None, "a second click lets it go");
        // The Block view has no strip.
        frame(&ctx, vec![], |ui| c.show(ui, &v, Drawing::Block, None, &mut |_, _| {}));
        assert!(c.kind_rects.is_empty());
    }

    #[test]
    fn while_a_scan_runs_no_ball_opens() {
        let ctx = egui::Context::default();
        let v = View { pieces: users(), running: Some("C:/U".into()), ..Default::default() };
        let mut c = Canvas::default();
        frame(&ctx, vec![], |ui| c.show(ui, &v, Drawing::Balls, None, &mut |_, _| {}));
        let kinds: Vec<Kind> = c.last.as_ref().expect("laid out").discs.iter().map(|d| d.kind).collect();
        assert_eq!(kinds, [Kind::Closed]);
    }

    #[test]
    fn the_block_view_draws_frames_and_files_here_without_panicking() {
        let ctx = egui::Context::default();
        let v = View { pieces: users(), ..Default::default() };
        let a = Key::Folder(PathBuf::from("C:/U/Docs"));
        let mut c = Canvas::default();
        let at = |c: &Canvas| c.last.as_ref().map(|l| l.blocks.len()).unwrap_or_default();
        frame(&ctx, vec![], |ui| c.show(ui, &v, Drawing::Block, Some(&a), &mut |_, _| {}));
        assert_eq!(at(&c), 5);
    }

    #[test]
    fn the_chip_stays_at_its_click_point_while_it_is_on_its_piece_else_moves_to_the_piece() {
        let a = Key::Folder(PathBuf::from("a"));
        let ctx = egui::Context::default();
        let mut c = Canvas::default();
        let (centre, off) = one_ball(&ctx, &mut c, &big_ball());
        let origin = ctx.read_response(focus_id()).unwrap().rect.min;
        let drawn_at = |c: &mut Canvas, at: Pos2| {
            let v = View { chip: Some(chip_of(&a, Some([at.x - origin.x, at.y - origin.y]))), ..big_ball() };
            frame(&ctx, vec![], |ui| c.show(ui, &v, Drawing::Balls, Some(&a), &mut |_, _| {}));
            c.chip_rect.expect("the chip is drawn").min
        };
        let on = centre + vec2(-20.0, 10.0);
        assert_eq!(drawn_at(&mut c, on), on + vec2(CHIP_GAP, CHIP_GAP), "on its ball: at the click point");
        assert_eq!(drawn_at(&mut c, off), centre + vec2(CHIP_GAP, CHIP_GAP), "off its ball (laid out again): on the ball's centre");
        let keyboard = View { chip: Some(chip_of(&a, None)), ..big_ball() };
        frame(&ctx, vec![], |ui| c.show(ui, &keyboard, Drawing::Balls, Some(&a), &mut |_, _| {}));
        assert_eq!(c.chip_rect.map(|r| r.min), Some(centre + vec2(CHIP_GAP, CHIP_GAP)), "chosen with the keyboard: on its piece");
    }
}
