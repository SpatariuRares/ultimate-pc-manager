//! The Block view's layout: frames, headers, corners, labels, the
//! pointer's pick, and the canvas's size and padding.

use super::*;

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
