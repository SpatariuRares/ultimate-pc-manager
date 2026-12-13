//! Tests of the buttons, the header dropdown and the scope group.

use super::*;

#[test]
fn buttons_have_design_a_heights() {
    let ctx = context(Mode::Dark);
    let mut heights = Vec::new();
    frame(&ctx, vec![], |ui| {
        heights = vec![
            primary_button(ui, "Update", true).rect.height(),
            admin_button(ui, "Install update", true, true).rect.height(),
            admin_button(ui, "Unload", false, true).rect.height(),
            outline_button(ui, "Modify", true).rect.height(),
            destructive_button(ui, "Uninstall", true).rect.height(),
        ];
    });
    assert_eq!(heights, vec![38.0, 36.0, 34.0, 34.0, 34.0]);
}

#[test]
fn a_header_dropdown_lists_its_items_and_tells_which_was_clicked() {
    let ctx = context(Mode::Dark);
    let items = [
        DropItem::Item { id: 1, label: "Process tree", checked: Some(true), enabled: true },
        DropItem::Separator,
        DropItem::Item { id: 2, label: "Expand all", checked: None, enabled: true },
    ];
    let mut picked = None;
    let out = frame(&ctx, vec![], |ui| picked = dropdown_button(ui, "Process View", &items));
    let button = text_at(&out, "Process View").expect("the button reads Process View");
    assert_eq!(picked, None);
    click(&ctx, button, |ui| dropdown_button(ui, "Process View", &items));
    let out = frame(&ctx, vec![], |ui| picked = dropdown_button(ui, "Process View", &items));
    let expand = text_at(&out, "Expand all").expect("the open menu lists its items");
    assert!(text_at(&out, "Process tree").is_some());
    assert_eq!(click(&ctx, expand, |ui| dropdown_button(ui, "Process View", &items)), Some(2));
}

#[test]
fn a_header_dropdown_without_items_opens_nothing() {
    let ctx = context(Mode::Dark);
    let none: [DropItem<u8>; 0] = [];
    let out = frame(&ctx, vec![], |ui| {
        dropdown_button(ui, "Process View", &none);
    });
    let button = text_at(&out, "Process View").expect("the button is drawn");
    click(&ctx, button, |ui| dropdown_button(ui, "Process View", &none));
    frame(&ctx, vec![], |ui| {
        dropdown_button(ui, "Process View", &none);
    });
    assert!(!egui::Popup::is_any_open(&ctx), "no menu opened");
}

#[test]
fn a_scope_group_shows_counts_and_the_selection_and_reports_a_click() {
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let items = [(Shown::Updates, "Updates", 42), (Shown::All, "All", 175)];
        let mut first = Some(Shown::All);
        let out = frame(&ctx, vec![], |ui| {
            first = scope_group(ui, Shown::Updates, &items).clicked;
        });
        assert_eq!(first, None);
        assert_eq!(section_colour(&out, "Updates"), Some(t.on_selected));
        assert_eq!(section_colour(&out, "42"), Some(t.selected_sub));
        assert_eq!(section_colour(&out, "All"), Some(t.soft));
        assert_eq!(section_colour(&out, "175"), Some(t.faint));
        assert_eq!(fill_under(&out, text_rect(&out, "Updates").center()), Some(t.selected));
        let all = text_rect(&out, "All").center();
        let clicked = click(&ctx, all, |ui| scope_group(ui, Shown::Updates, &items).clicked);
        assert_eq!(clicked, Some(Shown::All), "{mode:?}");
    }
}

#[test]
fn buttons_take_their_colours_from_the_theme_in_both_modes() {
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let mut rects = Vec::new();
        let out = frame(&ctx, vec![], |ui| {
            rects = vec![primary_button(ui, "Main", true).rect, outline_button(ui, "Second", true).rect, destructive_button(ui, "Remove", true).rect];
        });
        assert_eq!(fill_at(&out, rects[0]), Some(t.primary), "{mode:?}");
        assert_eq!(text_colour(&out, "Main"), Some(t.on_primary), "{mode:?}");
        assert_eq!(stroke_at(&out, rects[1]), Some(t.control_line), "{mode:?}");
        assert_eq!(text_colour(&out, "Second"), Some(t.text), "{mode:?}");
        assert_eq!(stroke_at(&out, rects[2]), Some(t.destructive_line), "{mode:?}");
        assert_eq!(text_colour(&out, "Remove"), Some(t.red), "{mode:?}");
    }
}

#[test]
fn a_link_button_is_written_in_the_link_colour_and_reports_a_click() {
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let mut rect = Rect::NOTHING;
        let out = frame(&ctx, vec![], |ui| rect = link_button(ui, "See up to 8 examples").rect);
        assert_eq!(text_colour(&out, "See up to 8 examples"), Some(t.link), "{mode:?}");
        let clicked = click(&ctx, rect.center(), |ui| link_button(ui, "See up to 8 examples").clicked());
        assert!(clicked, "{mode:?}");
    }
}

#[test]
fn a_scope_group_can_mark_one_count_and_show_a_scope_that_cannot_be_chosen() {
    for mode in [Mode::Dark, Mode::Light] {
        let t = theme::Theme::of(mode);
        let ctx = context(mode);
        let items = [(Shown::Updates, "Updates", 42), (Shown::All, "All", 175)];
        let mut group = None;
        let out = frame(&ctx, vec![], |ui| {
            let s = ScopeGroup::new(Shown::Updates, &items).alert(Shown::All).unavailable("Local IPC", "unavailable on Windows", "Windows has none").show(ui);
            group = Some(s.group.rect);
        });
        assert_eq!(section_colour(&out, "175"), Some(t.amber), "{mode:?}");
        assert_eq!(section_colour(&out, "42"), Some(t.selected_sub), "{mode:?}");
        assert_eq!(section_colour(&out, "Local IPC"), Some(t.faint), "{mode:?}");
        assert_eq!(section_colour(&out, "unavailable on Windows"), Some(t.faint), "{mode:?}");
        assert!(group.expect("the group is drawn").width() > 100.0);
    }
}

#[test]
fn a_secondary_button_is_34_high_in_the_text_colour() {
    for mode in [Mode::Dark, Mode::Light] {
        let (ctx, t) = (context(mode), Theme::of(mode));
        let mut h = 0.0;
        let out = frame(&ctx, vec![], |ui| h = secondary_button(ui, "Run All Benchmarks", true).rect.height());
        assert_eq!(h, OUTLINE_HEIGHT);
        assert_eq!(text_colour(&out, "Run All Benchmarks"), Some(t.text));
        assert!(shapes(&out).iter().any(|s| matches!(s, egui::Shape::Rect(r) if r.stroke.color == t.control_line)), "outline in {mode:?}");
    }
}

#[test]
fn a_marked_button_is_a_main_action_with_its_mark() {
    let ctx = context(Mode::Light);
    let t = Theme::of(Mode::Light);
    let mut h = 0.0;
    let out = frame(&ctx, vec![], |ui| h = marked_button(ui, "Record", ButtonMark::Record, t.primary, None, true).rect.height());
    assert_eq!(h, PRIMARY_HEIGHT);
    assert_eq!(text_colour(&out, "Record"), Some(t.on_primary));
    assert_eq!(glyph_tints(&out), [t.on_primary], "the record glyph in the button's ink");
}
