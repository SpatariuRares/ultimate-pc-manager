//! Keyboard focus, the veil and the dark canvas in the light theme.

use super::*;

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
