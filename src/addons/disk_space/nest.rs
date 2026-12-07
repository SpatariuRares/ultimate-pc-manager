//! The nested Balls layout (pure: no UI): the level's balls with what the
//! folders hold packed inside them, and what the drawing shows of the
//! level (every byte is in a file's ball, a closed folder or a dashed
//! "small items" ball).

use super::balls::{self, Ball};
use super::nav::{chain, Key, Piece};

/// The smallest radius of a folder ball that opens to show what it holds.
pub const OPEN: f32 = 40.0;

/// How many levels of balls open (the level's own balls are the first).
pub const DEPTHS: usize = 3;

/// The smallest radius of an open ball with its name on a band at its top.
pub const HEADER: f32 = 44.0;

/// The smallest radius of a closed folder that shows its inner ring.
pub const RING: f32 = 9.0;

/// The smallest radius drawn.
pub const MIN: f32 = 3.0;

/// What a ball of the Balls view stands for, and so how it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A file: filled with its type's colour.
    File,
    /// A folder whose inside is not shown: filled, with an inner ring.
    Closed,
    /// A folder showing what it holds: a frame, its name on a band at its
    /// top when `header`.
    Open { header: bool },
    /// The loose files and the items too small to draw of a folder (or
    /// the level's "this folder" and "N other items"): a dashed ball.
    Small,
}

/// A ball of the Balls view, in canvas coordinates: `at` leads to its
/// piece (its index among the level's pieces, then among each
/// [`Piece::inside`]); for a folder's "small items", to that folder. A
/// parent comes before what it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Disc {
    pub ball: Ball,
    pub at: Vec<usize>,
    /// 0 for the level's balls, one more per open ball around it.
    pub depth: usize,
    pub kind: Kind,
    /// What it stands for: its piece's bytes, or the folder's small items.
    pub bytes: u64,
}

/// The balls of the level's `pieces` laid out as `top` (one per piece,
/// canvas coordinates), with what the folders hold inside them while
/// there is room, `depths` levels of balls opening at most ([`DEPTHS`];
/// 0 while a scan runs: nothing opens).
pub fn laid(pieces: &[Piece], top: &[Ball], depths: usize) -> Vec<Disc> {
    let mut out = Vec::new();
    for (i, (p, b)) in pieces.iter().zip(top).enumerate() {
        add(p, *b, 0, depths, vec![i], &mut out);
    }
    out
}

/// Adds the ball of `p`, then what it holds when it opens.
fn add(p: &Piece, b: Ball, depth: usize, depths: usize, at: Vec<usize>, out: &mut Vec<Disc>) {
    if b.r < MIN {
        return;
    }
    let kind = match p.key {
        Key::Folder(_) if !p.inside.is_empty() && b.r >= OPEN && depth < depths => Kind::Open { header: b.r >= HEADER },
        Key::Folder(_) => Kind::Closed,
        Key::File(_) => Kind::File,
        Key::ThisFolder | Key::Rest => Kind::Small,
    };
    out.push(Disc { ball: b, at: at.clone(), depth, kind, bytes: p.bytes });
    if let Kind::Open { header } = kind {
        // A folder holding little but one folder shows that one's inside
        // (its band says "a / b"); the rest of `p` is its small items.
        let (last, way, _) = chain(p, &at);
        // Under the band of the name, when there is one.
        let (down, rim) = if header { (7.0, 12.0) } else { (0.0, 4.0) };
        let mut sizes: Vec<u64> = last.inside.iter().map(|q| q.bytes).collect();
        let rest = p.bytes.saturating_sub(sizes.iter().sum());
        sizes.push(rest);
        let inner = balls::inside(&sizes, b.r - rim);
        let place = |q: Ball| Ball { x: b.x + q.x, y: b.y + down + q.y, r: q.r };
        for (j, (q, s)) in last.inside.iter().zip(&inner).enumerate() {
            add(q, place(*s), depth + 1, depths, way.iter().copied().chain([j]).collect(), out);
        }
        let last = place(inner[last.inside.len()]);
        if rest > 0 && last.r >= MIN {
            out.push(Disc { ball: last, at, depth: depth + 1, kind: Kind::Small, bytes: rest });
        }
    }
}

/// What the balls show of a level of `total` bytes: (bytes, balls) of
/// each kind; the small items take every byte not in a file's ball or a
/// closed folder (also what is too small to be drawn at all).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub files: (u64, usize),
    pub closed: (u64, usize),
    pub small: (u64, usize),
}

/// What `discs` show of a level of `total` bytes.
pub fn shown(discs: &[Disc], total: u64) -> Shown {
    let mut s = Shown::default();
    for d in discs {
        let part = match d.kind {
            Kind::File => &mut s.files,
            Kind::Closed => &mut s.closed,
            Kind::Small => &mut s.small,
            Kind::Open { .. } => continue,
        };
        part.0 += d.bytes;
        part.1 += 1;
    }
    s.small.0 = total.saturating_sub(s.files.0 + s.closed.0);
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::disk_space::kind::Category;
    use std::path::PathBuf;

    fn folder(name: &str, bytes: u64, inside: Vec<Piece>) -> Piece {
        Piece { key: Key::Folder(PathBuf::from(name)), label: name.into(), bytes, category: Category::Other, inside }
    }

    fn file(name: &str, bytes: u64) -> Piece {
        Piece { key: Key::File(PathBuf::from(name)), label: name.into(), bytes, category: Category::Other, inside: Vec::new() }
    }

    /// Users (1000): Docs (600: a.txt 520, b 30, 50 of its own) and c.bin
    /// 300; its own files are the 100 left.
    fn users() -> Piece {
        folder("Users", 1000, vec![folder("Docs", 600, vec![file("a.txt", 520), folder("b", 30, vec![file("x", 30)])]), file("c.bin", 300)])
    }

    const BIG: Ball = Ball { x: 300.0, y: 300.0, r: 250.0 };

    fn within(inner: Ball, outer: Ball) -> bool {
        ((inner.x - outer.x).powi(2) + (inner.y - outer.y).powi(2)).sqrt() + inner.r <= outer.r + 0.05
    }

    #[test]
    fn a_big_folder_opens_and_holds_its_inside_and_its_small_items() {
        let discs = laid(&[users()], &[BIG], DEPTHS);
        let ways: Vec<Vec<usize>> = discs.iter().map(|d| d.at.clone()).collect();
        // Users, Docs (open), a.txt, b, Docs' small items, c.bin, Users' small items.
        assert_eq!(ways, [vec![0], vec![0, 0], vec![0, 0, 0], vec![0, 0, 1], vec![0, 0], vec![0, 1], vec![0]], "{discs:?}");
        assert_eq!(discs[0].kind, Kind::Open { header: true });
        assert_eq!((discs[1].kind, discs[1].depth), (Kind::Open { header: true }, 1));
        assert_eq!((discs[2].kind, discs[2].depth), (Kind::File, 2));
        assert_eq!(discs[3].kind, Kind::Closed, "b is too small to open");
        assert_eq!((discs[4].kind, discs[4].bytes), (Kind::Small, 50));
        assert_eq!((discs[6].kind, discs[6].bytes, discs[6].depth), (Kind::Small, 100, 1));
        for d in &discs[1..] {
            assert!(within(d.ball, BIG), "{d:?} leaves Users");
        }
        assert!(within(discs[2].ball, discs[1].ball) && within(discs[3].ball, discs[1].ball), "Docs holds its own");
        // Siblings do not overlap.
        for (a, b) in [(1, 5), (1, 6), (5, 6), (2, 3), (2, 4), (3, 4)] {
            let (a, b) = (discs[a].ball, discs[b].ball);
            assert!(((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt() >= a.r + b.r - 0.05, "{a:?} {b:?}");
        }
        // Areas follow the bytes: Docs 600 against c.bin 300.
        let ratio = discs[1].ball.r.powi(2) / discs[5].ball.r.powi(2);
        assert!((ratio - 2.0).abs() < 0.02, "{ratio}");
    }

    #[test]
    fn a_folder_opens_only_when_big_enough_not_too_deep_and_not_empty() {
        let small = Ball { r: OPEN - 0.5, ..BIG };
        assert_eq!(laid(&[users()], &[small], DEPTHS).iter().map(|d| d.kind).collect::<Vec<_>>(), [Kind::Closed]);
        let open = laid(&[users()], &[Ball { r: OPEN, ..BIG }], DEPTHS);
        assert_eq!(open[0].kind, Kind::Open { header: false }, "no band under {HEADER}");
        assert_eq!(laid(&[folder("empty", 10, vec![])], &[BIG], DEPTHS)[0].kind, Kind::Closed);
        assert_eq!(laid(&[users()], &[BIG], 0).iter().map(|d| d.kind).collect::<Vec<_>>(), [Kind::Closed], "while a scan runs nothing opens");
        // Folders nested deeper than DEPTHS stay closed.
        let d = folder("d", 22, vec![file("f", 22)]);
        let deep = folder("a", 100, vec![folder("b", 60, vec![folder("c", 36, vec![d, file("g", 14)]), file("h", 24)]), file("i", 40)]);
        let discs = laid(&[deep], &[BIG], DEPTHS);
        let d = discs.iter().find(|d| d.at == [0, 0, 0, 0]).expect("d");
        assert_eq!((d.kind, d.depth), (Kind::Closed, DEPTHS));
        assert!(discs.iter().all(|d| d.depth <= DEPTHS));
    }

    #[test]
    fn a_folder_holding_little_but_one_folder_shows_that_one_s_inside() {
        // a (1000) holds only b (950, at least 90 %): one ball, b's inside in it.
        let a = folder("a", 1000, vec![folder("b", 950, vec![file("x", 600), file("y", 300)])]);
        let discs = laid(&[a], &[BIG], DEPTHS);
        let ways: Vec<Vec<usize>> = discs.iter().map(|d| d.at.clone()).collect();
        assert_eq!(ways, [vec![0], vec![0, 0, 0], vec![0, 0, 1], vec![0]], "{discs:?}");
        assert_eq!((discs[1].kind, discs[1].depth), (Kind::File, 1));
        assert_eq!((discs[3].kind, discs[3].bytes), (Kind::Small, 100), "a's bytes not in x or y");
        // Under 90 % it is a ball of its own.
        let a = folder("a", 1000, vec![folder("b", 899, vec![file("x", 600), file("y", 299)])]);
        assert_eq!(laid(&[a], &[BIG], DEPTHS)[1].at, vec![0, 0]);
    }

    #[test]
    fn the_level_s_own_pieces_are_files_or_small_items() {
        let pieces = [file("movie.mkv", 500), Piece { key: Key::ThisFolder, ..file("this folder", 200) }, Piece { key: Key::Rest, ..file("12 other items", 50) }];
        let top = [Ball { x: 100.0, y: 100.0, r: 60.0 }, Ball { x: 300.0, y: 100.0, r: 40.0 }, Ball { x: 400.0, y: 100.0, r: 2.0 }];
        let discs = laid(&pieces, &top, DEPTHS);
        assert_eq!(discs.iter().map(|d| d.kind).collect::<Vec<_>>(), [Kind::File, Kind::Small], "a ball under {MIN} is not drawn");
    }

    #[test]
    fn every_byte_of_the_level_is_in_one_of_the_three_kinds() {
        let discs = laid(&[users(), file("big.iso", 500)], &[BIG, Ball { x: 700.0, y: 300.0, r: 100.0 }], DEPTHS);
        let s = shown(&discs, 1500 + 7);
        assert_eq!(s.files, (520 + 300 + 500, 3));
        assert_eq!(s.closed, (30, 1));
        assert_eq!(s.small, (50 + 100 + 7, 2), "the small items and what is not drawn at all");
        assert_eq!(shown(&[], 9), Shown { small: (9, 0), ..Shown::default() });
    }
}
