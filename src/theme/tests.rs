//! Tests for `crate::theme`.

use super::*;

fn css(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

#[test]
fn dialogs_and_menus_have_no_shadow_in_either_mode() {
    for mode in [Mode::Dark, Mode::Light] {
        let v = visuals(&Theme::of(mode));
        assert_eq!((v.window_shadow, v.popup_shadow), (egui::Shadow::NONE, egui::Shadow::NONE), "{mode:?}");
    }
}

#[test]
fn the_dark_tokens_are_the_mint_identity() {
    let t = Theme::of(Mode::Dark);
    let expected = [
        ("page", t.page, "#15171c"),
        ("sidebar", t.sidebar, "#101216"),
        ("band", t.band, "#1b1e24"),
        ("panel", t.panel, "#1b1e24"),
        ("line", t.line, "#23262d"),
        ("control line", t.control_line, "#343944"),
        ("hover", t.hover, "#20232a"),
        ("selected", t.selected, "#1f2a26"),
        ("on selected", t.on_selected, "#eceef2"),
        ("selected sub", t.selected_sub, "#b2f0d2"),
        ("primary", t.primary, "#7fd9b0"),
        ("on primary", t.on_primary, "#0d1b15"),
        ("text", t.text, "#eceef2"),
        ("soft", t.soft, "#b3b8c2"),
        ("label", t.label, "#8d93a0"),
        ("faint", t.faint, "#7d8390"),
        ("green", t.green, "#7fd9b0"),
        ("amber", t.amber, "#f2b84b"),
        ("red", t.red, "#ff8a78"),
        ("destructive line", t.destructive_line, "#6b3a33"),
        ("link", t.link, "#7fd9b0"),
        ("link hover", t.link_hover, "#b2f0d2"),
        ("warm note", t.warm_note, "#272217"),
        ("calm note", t.calm_note, "#18241f"),
        ("warm note text", t.warm_note_text, "#f2e2bd"),
        ("neutral note", t.neutral_note, "#1f2229"),
        ("neutral note text", t.neutral_note_text, "#b3b8c2"),
        ("alert note", t.alert_note, "#2a1c1a"),
        ("alert note text", t.alert_note_text, "#ffb8ab"),
        ("well", t.well, "#13151a"),
        ("well line", t.well_line, "#23262d"),
        ("memory ink", t.memory_ink, "#f2a65a"),
        ("graph background", t.graph_bg, "#191c22"),
    ];
    for (name, got, want) in expected {
        assert_eq!(css(got), want, "{name}");
    }
}

#[test]
fn the_graph_palette_is_the_built_in_one() {
    for mode in [Mode::Dark, Mode::Light] {
        let g = Theme::of(mode).graphs;
        let expected = [
            ("cpu", g.cpu, "#7aa2ff"),
            ("utilisation", g.utilisation, "#7aa2ff"),
            ("kernel", g.kernel, "#f2a65a"),
            ("memory", g.memory, "#f2a65a"),
            ("disk", g.disk, "#4fd1c5"),
            ("disk write", g.disk_write, "#2f8f87"),
            ("network", g.network, "#c99bf5"),
            ("gpu", g.gpu, "#e3d26f"),
            ("power", g.power, "#ff8a78"),
            ("thermal", g.thermal, "#ff9f5a"),
            ("npu", g.npu, "#f08cc8"),
            ("value", g.value, "#7fd9b0"),
            ("network sent", g.network_sent, "#8a6bb8"),
            ("guides", g.grid, "#2a2e36"),
            ("heat map cold end", g.cells, "#20253a"),
            ("calm", g.calm, "#7fd9b0"),
            ("busy", g.busy, "#f2b84b"),
            ("saturated", g.saturated, "#ff8a78"),
        ];
        for (name, got, want) in expected {
            assert_eq!(css(got), want, "{name} in {mode:?}");
        }
    }
}

#[test]
fn the_disk_space_pieces_have_the_p14b_tones() {
    for mode in [Mode::Dark, Mode::Light] {
        let p = Theme::of(mode).pieces;
        assert_eq!(p.categories.map(css), ["#a33f6e", "#636420", "#2f5fa8", "#8a5230", "#7445a8", "#4f5d70", "#5e5852"], "{mode:?}");
        assert_eq!(p.frames.map(css), ["#252a34", "#1f232c", "#1a1d25", "#16191f", "#13151b"], "{mode:?}");
        assert_eq!([p.frame_line, p.rest_line, p.size_ink].map(css), ["#303644", "#3d4453", "#e0e2e8"], "{mode:?}");
    }
}

#[test]
fn the_words_on_a_piece_are_readable_on_every_category_fill() {
    let t = Theme::of(Mode::Dark);
    for fill in t.pieces.categories {
        for (name, ink) in [("white", Color32::WHITE), ("text", t.text), ("size", t.pieces.size_ink)] {
            assert!(contrast(ink, fill) >= 4.5, "{name} on {}: {}", css(fill), contrast(ink, fill));
        }
    }
}

#[test]
fn the_connections_globe_has_the_boards_wire_and_route() {
    let (d, l) = (Theme::of(Mode::Dark), Theme::of(Mode::Light));
    assert_eq!((css(d.globe_wire), css(d.globe_route)), ("#2a7f86".to_string(), "#6d5bd0".to_string()));
    assert_eq!((css(l.globe_wire), css(l.globe_route)), ("#2a7f86".to_string(), "#5b48c2".to_string()));
}

#[test]
fn the_font_roles_have_the_design_a_faces_and_sizes() {
    let f = Theme::of(Mode::Dark).fonts;
    assert_eq!(f.page_title, FontId::new(26.0, display()));
    assert_eq!(f.figure_small, FontId::new(15.0, display()));
    assert_eq!(f.figure, FontId::new(18.0, display()));
    assert_eq!(f.figure_large, FontId::new(22.0, display()));
    assert_eq!(f.band_title, FontId::new(20.0, semibold()));
    assert_eq!(f.row, FontId::proportional(13.0));
    assert_eq!(f.label, FontId::proportional(12.0));
    assert_eq!(Theme::of(Mode::Light).fonts, f, "fonts do not change with the mode");
}

/// WCAG contrast ratio of two colours.
fn contrast(a: Color32, b: Color32) -> f32 {
    fn lum(c: Color32) -> f32 {
        let ch = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    }
    let (x, y) = (lum(a) + 0.05, lum(b) + 0.05);
    x.max(y) / x.min(y)
}

#[test]
fn the_contrast_check_matches_known_values() {
    assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
    assert!((contrast(Color32::from_rgb(0x77, 0x77, 0x77), Color32::WHITE) - 4.48).abs() < 0.01);
}

#[test]
fn every_light_text_is_readable_on_its_background() {
    let t = Theme::of(Mode::Light);
    let grounds = [("page", t.page), ("sidebar", t.sidebar), ("band", t.band), ("panel", t.panel), ("hover", t.hover)];
    let texts = [
        ("text", t.text),
        ("soft", t.soft),
        ("label", t.label),
        ("faint", t.faint),
        ("green", t.green),
        ("amber", t.amber),
        ("red", t.red),
        ("link", t.link),
        ("link hover", t.link_hover),
        ("memory ink", t.memory_ink),
        ("processor ink", t.cpu_ink),
        ("graphics ink", t.gpu_ink),
        ("disk ink", t.disk_ink),
        ("replay", t.replay),
    ];
    let mut pairs: Vec<(String, Color32, Color32, f32)> = Vec::new();
    for (g, bg) in grounds {
        for (n, fg) in texts {
            pairs.push((format!("{n} on {g}"), fg, bg, 4.5));
        }
    }
    pairs.push(("text on selected".into(), t.on_selected, t.selected, 4.5));
    pairs.push(("sub-line on selected".into(), t.selected_sub, t.selected, 4.5));
    pairs.push(("text on primary".into(), t.on_primary, t.primary, 4.5));
    pairs.push(("warm note".into(), t.warm_note_text, t.warm_note, 4.5));
    pairs.push(("good news".into(), t.text, t.calm_note, 4.5));
    pairs.push(("good news word".into(), t.green, t.calm_note, 4.5));
    pairs.push(("neutral note".into(), t.neutral_note_text, t.neutral_note, 4.5));
    pairs.push(("alert note".into(), t.alert_note_text, t.alert_note, 4.5));
    pairs.push(("red outline text".into(), t.red, t.page, 4.5));
    pairs.push(("Stop on the recording fill".into(), t.on_primary, t.record_fill, 4.5));
    pairs.push(("alert figure on panel".into(), t.amber, t.panel, 4.5));
    pairs.push(("alert words on panel".into(), t.alert_note_text, t.panel, 4.5));
    // Large text (page titles, band headlines, big figures): 3:1.
    pairs.push(("page title".into(), t.text, t.page, 3.0));
    pairs.push(("band title".into(), t.text, t.band, 3.0));
    for (name, fg, bg, min) in pairs {
        let c = contrast(fg, bg);
        assert!(c >= min, "{name}: {c:.2} < {min}");
    }
}

#[test]
fn every_dark_token_has_its_own_light_variant() {
    let (d, l) = (Theme::of(Mode::Dark), Theme::of(Mode::Light));
    // Equal in both modes on purpose.
    let shared = [d.graph_bg, d.canvas_bg, d.canvas_line, d.timer_bg, d.globe_wire, d.record];
    let pairs = [
        (d.primary, l.primary), (d.on_primary, l.on_primary), (d.page, l.page), (d.sidebar, l.sidebar), (d.band, l.band), (d.panel, l.panel), (d.line, l.line),
        (d.control_line, l.control_line), (d.hover, l.hover), (d.selected, l.selected), (d.on_selected, l.on_selected),
        (d.selected_sub, l.selected_sub), (d.text, l.text), (d.soft, l.soft), (d.label, l.label), (d.faint, l.faint),
        (d.green, l.green), (d.amber, l.amber), (d.red, l.red), (d.destructive_line, l.destructive_line),
        (d.link, l.link), (d.link_hover, l.link_hover), (d.warm_note, l.warm_note), (d.calm_note, l.calm_note), (d.warm_note_text, l.warm_note_text),
        (d.neutral_note, l.neutral_note), (d.neutral_note_text, l.neutral_note_text),
        (d.alert_note, l.alert_note), (d.alert_note_text, l.alert_note_text), (d.globe_route, l.globe_route),
        (d.well, l.well), (d.well_line, l.well_line), (d.memory_ink, l.memory_ink), (d.replay, l.replay),
        (d.replay_line, l.replay_line), (d.record_fill, l.record_fill),
    ];
    for (dark, light) in pairs {
        assert!(!shared.contains(&dark));
        assert_ne!(dark, light, "{} has no light variant", css(dark));
    }
    assert_eq!((l.mode, d.mode), (Mode::Light, Mode::Dark));
}

#[test]
fn the_always_dark_surfaces_are_equal_in_both_modes() {
    let (d, l) = (Theme::of(Mode::Dark), Theme::of(Mode::Light));
    assert_eq!(
        (d.graph_bg, d.canvas_bg, d.canvas_line, d.timer_bg),
        (l.graph_bg, l.canvas_bg, l.canvas_line, l.timer_bg)
    );
    assert_eq!(d.graphs, l.graphs);
    assert_eq!(d.pieces, l.pieces);
    assert_eq!((d.globe_wire, d.record), (l.globe_wire, l.record));
    assert_eq!(css(l.primary), "#17734f", "the light main action is a deep mint");
}

#[test]
fn applying_a_theme_sets_egui_visuals_from_its_tokens() {
    for mode in [Mode::Dark, Mode::Light] {
        let ctx = egui::Context::default();
        apply(&ctx, mode);
        let t = Theme::of(mode);
        let v = ctx.style().visuals.clone();
        assert_eq!(v.dark_mode, mode == Mode::Dark);
        assert_eq!(v.panel_fill, t.page);
        assert_eq!(v.window_fill, t.panel);
        assert_eq!(v.selection.bg_fill, t.selected, "selection is the theme's, not the accent's");
        assert_eq!(v.selection.stroke.color, t.on_selected);
        assert_eq!(v.hyperlink_color, t.link);
        assert_eq!(v.widgets.noninteractive.bg_stroke.color, t.line);
        assert_eq!(v.widgets.inactive.bg_stroke.color, t.control_line);
        assert_eq!(v.widgets.noninteractive.fg_stroke.color, t.text);
        assert_eq!(current(&ctx), t, "the current theme is read back from the context");
    }
    assert_eq!(css(Theme::of(Mode::Dark).selected), "#1f2a26");
}

#[test]
fn a_context_without_a_theme_reads_its_visuals_mode() {
    let ctx = egui::Context::default();
    ctx.set_visuals(egui::Visuals::light());
    assert_eq!(current(&ctx).mode, Mode::Light);
    ctx.set_visuals(egui::Visuals::dark());
    assert_eq!(current(&ctx).mode, Mode::Dark);
}

fn family_of(f: &egui::FontDefinitions, family: FontFamily) -> Vec<String> {
    f.families.get(&family).cloned().unwrap_or_default()
}

#[test]
fn every_family_starts_with_its_bundled_face_then_egui_defaults() {
    let f = font_definitions(INTER, INTER_SEMIBOLD, SPACE_GROTESK);
    let defaults = egui::FontDefinitions::default().families[&FontFamily::Proportional].clone();
    for (family, face) in [(FontFamily::Proportional, "inter"), (semibold(), "inter-semibold"), (display(), "space-grotesk")] {
        let faces = family_of(&f, family);
        assert_eq!(faces[0], face);
        assert_eq!(faces[1..], defaults[..], "{face}: then the defaults, for characters it lacks");
    }
}

#[test]
fn the_bundled_files_are_truetype_fonts_that_lay_out_text() {
    for bytes in [INTER, INTER_SEMIBOLD, SPACE_GROTESK] {
        assert_eq!(&bytes[..4], &[0, 1, 0, 0], "a TrueType file starts with version 1.0");
    }
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    let mut widths = Vec::new();
    // The fonts apply from the frame after they are set.
    for _ in 0..2 {
        widths.clear();
        crate::test_ui::run(&ctx, (400.0, 200.0), vec![], |ui| {
            for family in [FontFamily::Proportional, semibold(), display()] {
                let galley = ui.painter().layout_no_wrap("Hamburgefonts".to_string(), egui::FontId::new(16.0, family), egui::Color32::WHITE);
                widths.push(galley.size().x);
            }
        });
    }
    assert!(widths.iter().all(|w| *w > 20.0), "text laid out with the bundled faces has a width: {widths:?}");
    assert!(widths[0] != widths[1] && widths[0] != widths[2], "three different files: {widths:?}");
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|a| a.to_string()).collect()
}

#[test]
fn the_theme_option_picks_the_mode_for_this_run() {
    assert_eq!(mode_from_args(&args(&["app", "--page", "Drivers", "--theme", "light"])), Some(Mode::Light));
    assert_eq!(mode_from_args(&args(&["app", "--theme", "Dark", "--screenshot", "x.png"])), Some(Mode::Dark));
    assert_eq!(mode_from_args(&args(&["app", "--screenshot", "x.png"])), None, "absent: the saved theme");
    assert_eq!(mode_from_args(&args(&["app", "--theme", "blue"])), None, "unknown: the saved theme");
    assert_eq!(mode_from_args(&args(&["app", "--theme"])), None);
}

/// Files that still write colours by hand, to align with the theme. The
/// list shrinks with each Design A ticket and ends empty.
const TO_ALIGN: &[&str] = &[];

/// Whether this code builds a colour from literal values
/// (`Color32::from_rgb(0x20, ..)`, `Color32::from_gray(160)`,
/// `Color32::WHITE`...). `TRANSPARENT` is not a colour.
fn writes_a_colour(code: &str) -> bool {
    let constructors =
        ["from_rgb(", "from_rgba_unmultiplied(", "from_rgba_premultiplied(", "from_gray(", "from_hex(", "from_white_alpha(", "from_black_alpha(", "from_additive_luminance("];
    code.match_indices("Color32::").any(|(at, m)| {
        let rest = &code[at + m.len()..];
        if let Some(c) = constructors.iter().find(|c| rest.starts_with(**c)) {
            let arg = rest[c.len()..].trim_start();
            return arg.starts_with(|ch: char| ch.is_ascii_digit() || ch == '"');
        }
        let name: String = rest.chars().take_while(|ch| ch.is_ascii_uppercase() || *ch == '_').collect();
        !name.is_empty() && name != "TRANSPARENT" && name != "PLACEHOLDER"
    })
}

#[test]
fn the_guard_sees_literal_colours_and_nothing_else() {
    assert!(writes_a_colour("let c = Color32::from_rgb(0x20, 0x20, 0x20);"));
    assert!(writes_a_colour("Color32::from_gray(
    160)"));
    assert!(writes_a_colour("fill(Color32::WHITE)"));
    assert!(writes_a_colour("Color32::from_rgba_unmultiplied(0, 0, 0, 90)"));
    assert!(writes_a_colour("Color32::from_white_alpha(56)"));
    assert!(writes_a_colour("Color32::from_black_alpha(72)"));
    assert!(writes_a_colour("Color32::from_additive_luminance(40)"));
    assert!(!writes_a_colour("Color32::from_black_alpha(alpha)"));
    assert!(!writes_a_colour("Color32::from_rgb(c[0], c[1], c[2])"));
    assert!(!writes_a_colour("Color32::TRANSPARENT"));
    assert!(!writes_a_colour("fn f(c: Color32) -> Color32 { t.text }"));
}

#[test]
fn colours_come_from_the_theme_outside_the_files_still_to_align() {
    // Shipped files only: a module's tests, in any file, may paint by hand.
    let mut writing: Vec<String> = crate::test_sources::all()
        .into_iter()
        .filter(|s| !s.test_only && s.path != "src/theme.rs")
        .filter_map(|s| {
            let code = crate::test_ui::non_test_code(&s.text);
            writes_a_colour(&code).then(|| s.path.trim_start_matches("src/").to_string())
        })
        .collect();
    writing.sort();
    let mut listed: Vec<String> = TO_ALIGN.iter().map(|s| s.to_string()).collect();
    listed.sort();
    let new: Vec<&String> = writing.iter().filter(|f| !listed.contains(f)).collect();
    let done: Vec<&String> = listed.iter().filter(|f| !writing.contains(f)).collect();
    assert!(new.is_empty(), "these files write colours by hand; take them from crate::theme: {new:?}");
    assert!(done.is_empty(), "these files are aligned; remove them from TO_ALIGN: {done:?}");
}

/// The window opens before the system theme is known and egui follows the
/// system by default: the chosen mode must hold whatever the system says,
/// or egui's own widgets take the system's style and the app's colours the
/// chosen one.
#[test]
fn the_chosen_mode_holds_whatever_the_system_theme() {
    for mode in [Mode::Dark, Mode::Light] {
        let ctx = egui::Context::default();
        apply(&ctx, mode);
        let want = visuals(&Theme::of(mode));
        for system in [egui::Theme::Dark, egui::Theme::Light] {
            let input = egui::RawInput { system_theme: Some(system), ..Default::default() };
            let _ = ctx.run(input, |_| {});
            let got = ctx.style().visuals.clone();
            assert_eq!((got.dark_mode, got.panel_fill, got.widgets.inactive.bg_fill), (want.dark_mode, want.panel_fill, want.widgets.inactive.bg_fill), "{mode:?} with system {system:?}");
        }
    }
}
