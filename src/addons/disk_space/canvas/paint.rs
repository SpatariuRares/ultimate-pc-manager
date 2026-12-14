//! The Block view laid out as nested frames, and the painting of its
//! blocks, of the Balls view's discs and of their labels and outlines.

use super::*;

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
pub(super) enum Look {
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
pub(super) struct Block {
    /// Where it is drawn: its room less the [`GAP`].
    pub(super) tile: Tile,
    pub(super) at: Vec<usize>,
    /// 0 for the level's pieces, one more per frame around it.
    pub(super) depth: usize,
    pub(super) look: Look,
}

/// The blocks of the level's `pieces` laid out in their `tiles` (one per
/// piece), with what the folders hold inside them at every depth while
/// there is room.
pub(super) fn laid_blocks(pieces: &[Piece], tiles: &[Tile]) -> Vec<Block> {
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
pub(super) fn add(p: &Piece, r: Tile, depth: usize, at: Vec<usize>, out: &mut Vec<Block>) {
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
pub(super) fn place(n: &Piece, room: Tile, depth: usize, way: &[usize], total: u64, frame_at: &[usize], out: &mut Vec<Block>) {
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
pub(super) fn deepest(blocks: &[Block], x: f32, y: f32) -> Option<&Block> {
    // What a block holds comes after it and lies inside it.
    blocks.iter().rev().find(|b| b.tile.contains(x, y))
}

/// The piece `at` leads to.
pub(super) fn piece_at<'a>(pieces: &'a [Piece], at: &[usize]) -> &'a Piece {
    let mut p = &pieces[at[0]];
    for &i in &at[1..] {
        p = &p.inside[i];
    }
    p
}

/// The fill of a frame `depth` frames deep.
pub(super) fn frame_tone(depth: usize) -> Color32 {
    let tones = theme::PIECES.frames;
    tones[depth.min(tones.len() - 1)]
}

/// A block's corners: 2 points, a frame's 3, none when its short side is
/// under 8 points.
pub(super) fn corner(t: Tile, look: &Look) -> u8 {
    match look {
        _ if t.w.min(t.h) < 8.0 => 0,
        Look::Frame { .. } => 3,
        _ => 2,
    }
}

/// What hovering "files here" says.
pub(super) fn rest_text(bytes: u64, of: &str) -> String {
    tf("diskSpace.canvas.restTip", &[("size", &text::size(bytes)), ("of", &of)])
}

/// The size of the words on the blocks, never smaller.
pub(super) const LABEL_SIZE: f32 = 12.0;

/// The width of a character of [`LABEL_SIZE`], on average.
const LABEL_CHAR: f32 = 6.6;

/// A block's label: name and size.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Label {
    /// The name above the size.
    Two(String, String),
    /// "name size" on one line.
    One(String, String),
}

/// The label of a `w` x `h` block named `name`, of `size`: two lines from
/// 56x36, one from 56x16, none below; a cut label loses its name, never
/// its size.
pub(super) fn label(name: &str, size: &str, w: f32, h: f32) -> Option<Label> {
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
pub(super) fn cut(name: &str, width: f32) -> String {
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
pub(super) fn draw_block(painter: &egui::Painter, origin: Pos2, b: &Block, piece: &Piece, dark: &Theme) {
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
pub(super) fn deepest_disc(discs: &[Disc], x: f32, y: f32) -> Option<&Disc> {
    // What a ball holds comes after it and lies inside it.
    discs.iter().rev().find(|d| (x - d.ball.x).powi(2) + (y - d.ball.y).powi(2) <= d.ball.r * d.ball.r)
}

/// The ball of the piece `key` (not a folder's "small items", which
/// stands for the folder too).
pub(super) fn disc_of<'a>(pieces: &[Piece], discs: &'a [Disc], key: &Key) -> Option<&'a Disc> {
    discs.iter().find(|d| {
        let p = piece_at(pieces, &d.at);
        p.key == *key && !(d.kind == Kind::Small && matches!(p.key, Key::Folder(_)))
    })
}

/// What hovering a folder's "small items" says.
pub(super) fn small_text(bytes: u64, of: &str) -> String {
    tf("diskSpace.canvas.smallTip", &[("size", &text::size(bytes)), ("of", &of)])
}

/// Draws `d` (whose piece is `piece`; `lit` under the pointer) on the
/// canvas whose top left is `origin`: a filled ball (a closed folder with
/// its inner ring), an open folder's frame with its name on a band, or
/// "small items" in a dashed circle.
pub(super) fn draw_disc(painter: &egui::Painter, origin: Pos2, d: &Disc, piece: &Piece, lit: bool, dark: &Theme) {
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
pub(super) fn outline_ball_selection(painter: &egui::Painter, c: Pos2, r: f32, dark: &Theme) {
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
pub(super) fn outline_hover(painter: &egui::Painter, origin: Pos2, t: Tile, round: u8, dark: &Theme) {
    let rect = Rect::from_min_size(origin + vec2(t.x, t.y), vec2(t.w, t.h));
    painter.rect_stroke(rect, CornerRadius::same(round), Stroke::new(1.0, dark.text), StrokeKind::Inside);
}

/// Outlines the selected block `t` (cornered `round`), over what it
/// holds: 2 points of mint between 1-point dark rings.
pub(super) fn outline_selection(painter: &egui::Painter, origin: Pos2, t: Tile, round: u8, dark: &Theme) {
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
