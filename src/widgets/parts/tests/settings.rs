//! Tests of the settings parts: the search, switches, steppers, folders and rows.

use super::*;

#[test]
fn a_setting_matches_its_name_or_its_explaining_line_in_any_case() {
    assert!(setting_matches("", "Always on top", None));
    assert!(setting_matches("top", "Always on top", None));
    assert!(setting_matches("summary", "Show a tile", Some("While Summary is open")));
    assert!(!setting_matches("disk", "Always on top", Some("Keep the app above")));
}

#[test]
fn without_a_search_a_card_shows_its_title_blurb_link_groups_and_every_row() {
    let ctx = context(Mode::Dark);
    let (mut tile, mut years, mut shown) = (false, 3, CardShown::default());
    let out = frame(&ctx, vec![], |ui| shown = settings_demo(ui, "", &mut tile, &mut years));
    let words = crate::test_ui::texts(&out);
    for w in ["Drivers", "Installed drivers.", "Open Drivers", "UPDATES", "SUMMARY", "Show a tile on Summary", "Off", "years", "A note under the years."] {
        assert!(words.iter().any(|x| x == w), "{w:?} in {words:?}");
    }
    assert_eq!(shown.rows, 2);
}

#[test]
fn a_search_shows_only_matching_rows_without_their_groups_and_hides_a_card_with_none() {
    let ctx = context(Mode::Dark);
    let (mut tile, mut years, mut shown) = (false, 3, CardShown::default());
    let out = frame(&ctx, vec![], |ui| shown = settings_demo(ui, "  TILE ", &mut tile, &mut years));
    let words = crate::test_ui::texts(&out);
    assert_eq!(shown.rows, 1);
    assert!(words.iter().any(|w| w == "Drivers") && words.iter().any(|w| w == "Show a tile on Summary"), "{words:?}");
    for hidden in ["UPDATES", "SUMMARY", "years", "A note under the years.", "Open Drivers", "Installed drivers."] {
        assert!(!words.iter().any(|w| w == hidden), "{hidden:?} is hidden: {words:?}");
    }
    let out = frame(&ctx, vec![], |ui| shown = settings_demo(ui, "bluetooth", &mut tile, &mut years));
    assert_eq!(shown.rows, 0);
    assert!(crate::test_ui::texts(&out).is_empty(), "nothing of the card is drawn");
}

#[test]
fn the_switch_flips_its_setting_and_says_on_or_off() {
    let ctx = context(Mode::Dark);
    let (mut tile, mut years) = (false, 3);
    let out = frame(&ctx, vec![], |ui| {
        settings_demo(ui, "", &mut tile, &mut years);
    });
    let off = place(&out, "Off");
    // The switch sits right of its "Off".
    click_at(&ctx, off + egui::vec2(36.0, 0.0), |ui| {
        settings_demo(ui, "", &mut tile, &mut years);
    });
    assert!(tile, "flipped on");
    let out = frame(&ctx, vec![], |ui| {
        settings_demo(ui, "", &mut tile, &mut years);
    });
    assert!(crate::test_ui::texts(&out).iter().any(|w| w == "On"));
}

#[test]
fn the_number_steps_by_one_and_stays_in_its_range() {
    let ctx = context(Mode::Dark);
    let (mut tile, mut years) = (false, 19);
    let out = frame(&ctx, vec![], |ui| {
        settings_demo(ui, "", &mut tile, &mut years);
    });
    // The stepper's two glyphs: "minus" on the left, "plus" on the right.
    let mut steps: Vec<Pos2> = crate::test_ui::flat_shapes(&out)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Mesh(m) if m.texture_id != egui::TextureId::default() => Some(m.calc_bounds().center()),
            _ => None,
        })
        .collect();
    steps.sort_by(|a, b| a.x.total_cmp(&b.x));
    let (minus, plus) = (steps[steps.len() - 2], steps[steps.len() - 1]);
    for _ in 0..3 {
        click_at(&ctx, plus, |ui| {
            settings_demo(ui, "", &mut tile, &mut years);
        });
    }
    assert_eq!(years, 20, "stops at the top of 1..=20");
    years = 1;
    click_at(&ctx, minus, |ui| {
        settings_demo(ui, "", &mut tile, &mut years);
    });
    assert_eq!(years, 1, "stops at the bottom");
}

#[test]
fn a_folder_setting_offers_choose_and_its_reset_only_for_a_folder_of_the_users() {
    let ctx = context(Mode::Dark);
    let mut enabled = Vec::new();
    let out = frame(&ctx, vec![], |ui| {
        setting_folder(ui, "History folder", None, r"C:\Scans", Some(("Reset to default", false)), true);
    });
    let words = crate::test_ui::texts(&out);
    assert!(words.iter().any(|w| w == r"C:\Scans") && words.iter().any(|w| w == "Choose\u{2026}"), "{words:?}");
    for (custom, want) in [(false, false), (true, true)] {
        let out = frame(&ctx, vec![], |ui| {
            setting_folder(ui, "History folder", None, r"C:\Scans", Some(("Reset to default", custom)), true);
        });
        let reset = place(&out, "Reset to default");
        let mut act = FolderAct::None;
        click_at(&ctx, reset, |ui| {
            let got = setting_folder(ui, "History folder", None, r"C:\Scans", Some(("Reset to default", custom)), true);
            if got != FolderAct::None {
                act = got;
            }
        });
        enabled.push(act == FolderAct::Reset);
        assert_eq!(act == FolderAct::Reset, want);
    }
    assert_eq!(enabled, [false, true]);
}

#[test]
fn a_switch_is_blue_when_on_outlined_when_off_and_reports_a_click() {
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let mut rects = Vec::new();
        let out = frame(&ctx, vec![], |ui| {
            rects = vec![switch(ui, true, true).rect, switch(ui, false, true).rect];
        });
        assert_eq!(rects[0].size(), SWITCH_SIZE, "{mode:?}");
        assert_eq!(fill_at(&out, rects[0]), Some(t.primary), "{mode:?}");
        assert_eq!(stroke_at(&out, rects[1]), Some(t.label), "{mode:?}");
        let knobs: Vec<_> = shapes(&out).iter().filter_map(|s| if let egui::Shape::Circle(c) = s { Some(c.fill) } else { None }).collect();
        assert!(knobs.contains(&t.on_primary) && knobs.contains(&t.label), "{mode:?}: knobs {knobs:?}");
        let clicked = click(&ctx, rects[1].center(), |ui| {
            switch(ui, true, true);
            switch(ui, false, true).clicked()
        });
        assert!(clicked, "{mode:?}");
        let locked = click(&ctx, rects[1].center(), |ui| {
            switch(ui, true, true);
            switch(ui, false, false).clicked()
        });
        assert!(!locked, "{mode:?}: a disabled switch only shows its state");
    }
}

#[test]
fn a_segmented_control_marks_the_choice_and_reports_a_click() {
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let items = [(Shown::Updates, "Celsius"), (Shown::All, "Fahrenheit")];
        let mut picked = Some(Shown::All);
        let out = frame(&ctx, vec![], |ui| {
            picked = segmented(ui, Shown::Updates, &items).clicked;
        });
        assert_eq!(picked, None);
        assert_eq!(text_colour(&out, "Celsius"), Some(t.on_selected), "{mode:?}");
        assert_eq!(text_colour(&out, "Fahrenheit"), Some(t.soft), "{mode:?}");
        assert_eq!(fill_under(&out, text_rect(&out, "Celsius").center()), Some(t.selected), "{mode:?}");
        let clicked = click(&ctx, text_rect(&out, "Fahrenheit").center(), |ui| segmented(ui, Shown::Updates, &items).clicked);
        assert_eq!(clicked, Some(Shown::All), "{mode:?}");
        let rtl = frame(&ctx, vec![], |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                segmented(ui, Shown::Updates, &items);
            });
        });
        assert!(text_rect(&rtl, "Celsius").left() < text_rect(&rtl, "Fahrenheit").left(), "{mode:?}: options read left to right in a right-to-left row");
    }
}

#[test]
fn a_setting_row_shows_its_name_its_explaining_line_and_its_control() {
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let mut control = None;
        let out = frame(&ctx, vec![], |ui| {
            ui.set_width(400.0);
            setting_row(ui, "Default start page", Some("The page shown when the app opens"), |ui| {
                control = Some(outline_button(ui, "Summary", true).rect);
            });
        });
        assert_eq!(text_colour(&out, "Default start page"), Some(t.text), "{mode:?}");
        assert_eq!(text_colour(&out, "The page shown"), Some(t.faint), "{mode:?}");
        let control = control.expect("the control is drawn");
        assert!(control.right() > 380.0, "{mode:?}: the control is on the right, {control:?}");
    }
}
