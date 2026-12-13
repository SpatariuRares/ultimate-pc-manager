//! The Balls view: balls during and after a scan, the strip of kinds,
//! and opening big folders.

use super::*;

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
