//! Clicks and the chip: opening, entering, the chip's menu and where it
//! stays.

use super::*;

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
