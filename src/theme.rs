//! The app's theme: every colour, font role and size the pages use, for the
//! dark or the light mode. Pages take colours from here and never write them
//! by hand (a test guards this).
//!
//! The dark surfaces are cool blue-greys, the accent (main action, selection,
//! links) is mint, and each device has its own graph colour; the light mode
//! keeps the same roles and meanings, picked for contrast. Graph backgrounds,
//! the Disk Space canvas and the timer stay dark in both modes.

use egui::{Color32, FontFamily, FontId};

/// Dark or light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Dark,
    Light,
}

impl Mode {
    pub fn from_dark(dark: bool) -> Mode {
        if dark { Mode::Dark } else { Mode::Light }
    }
}

/// The graph colours: the built-in palette, fixed and equal in both modes
/// (graphs are drawn on an always-dark background).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphPalette {
    /// The CPU's colour: its tab, its row and the hot end of its heat map.
    pub cpu: Color32,
    /// CPU utilisation line.
    pub utilisation: Color32,
    /// Kernel time.
    pub kernel: Color32,
    pub memory: Color32,
    /// Disk read / active time.
    pub disk: Color32,
    pub disk_write: Color32,
    pub network: Color32,
    pub gpu: Color32,
    /// CPU power and energy.
    pub power: Color32,
    /// Temperatures.
    pub thermal: Color32,
    pub npu: Color32,
    /// Figures and values next to graphs.
    pub value: Color32,
    /// Network sent, under the received line.
    pub network_sent: Color32,
    /// The horizontal guides across a graph.
    pub grid: Color32,
    /// The cold end of the heat map of the logical processors.
    pub cells: Color32,
    /// A resource's pressure: calm, busy, saturated.
    pub calm: Color32,
    pub busy: Color32,
    pub saturated: Color32,
}

/// The text roles and their faces and sizes.
#[derive(Clone, Debug, PartialEq)]
pub struct FontRoles {
    /// Space Grotesk 26.
    pub page_title: FontId,
    /// Space Grotesk 15, 18 and 22: figures and versions.
    pub figure_small: FontId,
    pub figure: FontId,
    pub figure_large: FontId,
    /// Inter SemiBold 20: the status band's headline.
    pub band_title: FontId,
    /// Inter 13: rows and text.
    pub row: FontId,
    /// Inter 12: labels and sub-lines.
    pub label: FontId,
    /// Inter 14: a line that leads under or beside a figure.
    pub body_lead: FontId,
    /// Inter SemiBold 13.5: a group of settings' heading.
    pub group_heading: FontId,
    /// Inter SemiBold 13: a part of a side panel, under a rule.
    pub panel_heading: FontId,
    /// Space Grotesk 14: a side panel section's title.
    pub section_title: FontId,
}

/// Every Design A token for one mode, by role.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub mode: Mode,
    /// Page background.
    pub page: Color32,
    /// Navigation (sidebar) background.
    pub sidebar: Color32,
    /// Status band background.
    pub band: Color32,
    /// Side panel and cards.
    pub panel: Color32,
    /// Borders and separators.
    pub line: Color32,
    /// Border of outlined buttons and inputs.
    pub control_line: Color32,
    /// A hovered row.
    pub hover: Color32,
    /// The selection: row, scope, page.
    pub selected: Color32,
    /// Text on the selection.
    pub on_selected: Color32,
    /// A selected row's explaining line.
    pub selected_sub: Color32,
    /// The main action's fill.
    pub primary: Color32,
    /// Text on the main action.
    pub on_primary: Color32,
    /// Names and figures.
    pub text: Color32,
    /// Secondary text.
    pub soft: Color32,
    /// Labels.
    pub label: Color32,
    /// Faint text: hints, placeholders, sub-lines of unselected rows.
    pub faint: Color32,
    /// Fine, up to date.
    pub green: Color32,
    /// A decision is waiting.
    pub amber: Color32,
    /// A problem or a destructive action.
    pub red: Color32,
    /// Border of destructive buttons.
    pub destructive_line: Color32,
    /// Links and values.
    pub link: Color32,
    pub link_hover: Color32,
    /// Warm note (something to decide) and its text.
    pub warm_note: Color32,
    pub warm_note_text: Color32,
    /// Behind good news (Summary's verdict when the PC is fine).
    pub calm_note: Color32,
    /// Neutral note (what Windows can't tell) and its text.
    pub neutral_note: Color32,
    pub neutral_note_text: Color32,
    /// The Connections globe's wireframe and the routes drawn on it.
    pub globe_wire: Color32,
    pub globe_route: Color32,
    /// The alert note (something is wrong with every result) and its words;
    /// its border is `destructive_line`.
    pub alert_note: Color32,
    pub alert_note_text: Color32,
    /// A chart's or a cell's well, and its edge (Flight Recorder).
    pub well: Color32,
    pub well_line: Color32,
    /// Memory's words and tags outside graphs (the graph purple, darker in
    /// the light mode for contrast).
    pub memory_ink: Color32,
    /// The processor's, the graphics' and the disks' words outside graphs
    /// (their graph colours, darker in the light mode for contrast), like
    /// [`Theme::memory_ink`].
    pub cpu_ink: Color32,
    pub gpu_ink: Color32,
    pub disk_ink: Color32,
    /// A replay: its words and its edge.
    pub replay: Color32,
    pub replay_line: Color32,
    /// Record's dot (the same in both modes: it sits on the primary green)
    /// and the fill behind Stop while recording.
    pub record: Color32,
    pub record_fill: Color32,
    /// Always dark: graph background.
    pub graph_bg: Color32,
    /// Always dark: the Disk Space canvas and its border.
    pub canvas_bg: Color32,
    pub canvas_line: Color32,
    /// Always dark: behind the recording timer.
    pub timer_bg: Color32,
    /// Always dark: Disk Space's pieces on its canvas ([`PIECES`]).
    pub pieces: PiecePalette,
    pub graphs: GraphPalette,
    pub fonts: FontRoles,
}

/// The theme in use: the one whose mode the context's visuals have (set by
/// [`apply`]).
pub fn current(ctx: &egui::Context) -> Theme {
    Theme::of(Mode::from_dark(ctx.style().visuals.dark_mode))
}

/// The theme in use for a `Ui`.
pub fn of_ui(ui: &egui::Ui) -> Theme {
    Theme::of(Mode::from_dark(ui.visuals().dark_mode))
}

/// `--theme dark|light`: a development option that picks the theme for this
/// run (e.g. for `--screenshot`) without changing the saved setting. Absent
/// or unknown: `None`, the saved theme.
pub fn mode_from_args(args: &[String]) -> Option<Mode> {
    let value = args.iter().position(|a| a == "--theme").and_then(|i| args.get(i + 1))?;
    match value.to_ascii_lowercase().as_str() {
        "dark" => Some(Mode::Dark),
        "light" => Some(Mode::Light),
        _ => None,
    }
}

/// Sets egui's visuals (fills, lines, selection, links, corners) and
/// spacing from the theme of this mode.
pub fn apply(ctx: &egui::Context, mode: Mode) {
    ctx.set_visuals(visuals(&Theme::of(mode)));
    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 4.0);
    });
}

/// egui's visuals from the tokens. The control fills (button, hover, press)
/// and the table stripes are not tokens of their own; they are set here.
fn visuals(t: &Theme) -> egui::Visuals {
    use egui::{CornerRadius, Stroke};
    let dark = t.mode == Mode::Dark;
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    let (input, stripe, control, control_hover, control_active, hovered_line) = if dark {
        (hex(0x111317), hex(0x1d2026), hex(0x22252c), hex(0x2a2e36), hex(0x343944), hex(0x4a505c))
    } else {
        (hex(0xffffff), hex(0xeef0f3), hex(0xe8eaee), hex(0xdde0e5), hex(0xd2d6dc), hex(0x6b717c))
    };
    v.panel_fill = t.page;
    v.window_fill = t.panel;
    v.extreme_bg_color = input;
    v.faint_bg_color = stripe;
    v.striped = true;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.line);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, t.text);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, t.text);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, t.text);
    v.widgets.inactive.weak_bg_fill = control;
    v.widgets.inactive.bg_fill = control;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, t.control_line);
    v.widgets.hovered.weak_bg_fill = control_hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, hovered_line);
    v.widgets.active.weak_bg_fill = control_active;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(6);
    }
    v.selection.bg_fill = t.selected;
    v.selection.stroke = Stroke::new(1.0, t.on_selected);
    v.hyperlink_color = t.link;
    // Depth is tone and hairlines: no shadow under dialogs and menus.
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    v
}

/// Installs the theme's faces, bundled on every system (SIL Open Font
/// License, see assets/): Inter for text, Inter SemiBold for band
/// headlines, Space Grotesk Medium for page titles and figures. Each falls
/// back to egui's default fonts for a character it does not have.
pub fn install_fonts(ctx: &egui::Context) {
    ctx.set_fonts(app_fonts());
}

/// The font set [`install_fonts`] installs (a Chinese font may be added to
/// it, see [`crate::cjk_font`]).
pub fn app_fonts() -> egui::FontDefinitions {
    font_definitions(INTER, INTER_SEMIBOLD, SPACE_GROTESK)
}

const INTER: &[u8] = include_bytes!("../assets/Inter-Regular.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/Inter-SemiBold.ttf");
const SPACE_GROTESK: &[u8] = include_bytes!("../assets/SpaceGrotesk-Medium.ttf");

/// The font set from the body, semibold and display files: each family
/// starts with its own face, then egui's defaults.
fn font_definitions(body: &'static [u8], semibold_file: &'static [u8], display_file: &'static [u8]) -> egui::FontDefinitions {
    use std::sync::Arc;
    let mut fonts = egui::FontDefinitions::default();
    let defaults = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for (name, bytes, family) in [("inter", body, FontFamily::Proportional), ("inter-semibold", semibold_file, semibold()), ("space-grotesk", display_file, display())] {
        fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_static(bytes)));
        let mut faces = vec![name.to_string()];
        faces.extend(defaults.iter().cloned());
        fonts.families.insert(family, faces);
    }
    fonts
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// The face of page titles and figures (Space Grotesk).
pub fn display() -> FontFamily {
    FontFamily::Name("display".into())
}

/// The face of band headlines (Inter SemiBold).
pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Shading laid over coloured pieces (Disk Space's balls and blocks), the
/// same in both modes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shading {
    /// A ball's highlight (white, 22 %).
    pub highlight: Color32,
    /// A ball's darker rim (black, 28 %).
    pub rim_shadow: Color32,
    /// The outline of a ball (black, 50 %).
    pub ball_line: Color32,
    /// The outline of a block (black, 35 %).
    pub block_line: Color32,
    /// The dark edge around words on a piece (black, 45 %).
    pub halo: Color32,
    /// The drop shadow under the selection chip on the canvas (black, 35 %).
    pub chip_shadow: Color32,
}

/// The colours of Disk Space's pieces on its canvas (sheet P14b), the same
/// in both modes since the canvas stays dark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PiecePalette {
    /// The fills of the file categories, in the legend's order (Media,
    /// Documents, Code, Archives, Applications, System, Other): mid-dark,
    /// so none reads as the status red or amber, a part's ink or the mint
    /// selection, and white words pass 4.5:1 on each.
    pub categories: [Color32; 7],
    /// A folder's frame, one tone deeper per depth toward the canvas (the
    /// last repeats).
    pub frames: [Color32; 5],
    /// A frame's border and its name band.
    pub frame_line: Color32,
    /// The dashed border of "files here".
    pub rest_line: Color32,
    /// A size under or beside a name on a filled block.
    pub size_ink: Color32,
    /// The faint ring inside a closed folder's ball (Balls view): there
    /// is more inside.
    pub inner_ring: Color32,
}

pub const PIECES: PiecePalette = PiecePalette {
    categories: [hex(0xa33f6e), hex(0x636420), hex(0x2f5fa8), hex(0x8a5230), hex(0x7445a8), hex(0x4f5d70), hex(0x5e5852)],
    frames: [hex(0x252a34), hex(0x1f232c), hex(0x1a1d25), hex(0x16191f), hex(0x13151b)],
    frame_line: hex(0x303644),
    rest_line: hex(0x3d4453),
    size_ink: hex(0xe0e2e8),
    inner_ring: Color32::from_rgba_premultiplied(80, 80, 80, 80),
};

/// The tint that draws an image as it is (the page icons carry their own
/// colours, one set per theme).
pub const UNTINTED: Color32 = Color32::WHITE;

pub const SHADING: Shading = Shading {
    highlight: Color32::from_rgba_premultiplied(56, 56, 56, 56),
    rim_shadow: Color32::from_black_alpha(72),
    ball_line: Color32::from_black_alpha(128),
    block_line: Color32::from_black_alpha(90),
    halo: Color32::from_black_alpha(115),
    chip_shadow: Color32::from_black_alpha(90),
};

/// The graph palette, also usable in constants (it is the same in both
/// modes): `Theme::of(mode).graphs` is this.
pub const GRAPHS: GraphPalette = GraphPalette {
    cpu: hex(0x7aa2ff),
    utilisation: hex(0x7aa2ff),
    kernel: hex(0xf2a65a),
    memory: hex(0xf2a65a),
    disk: hex(0x4fd1c5),
    disk_write: hex(0x2f8f87),
    network: hex(0xc99bf5),
    gpu: hex(0xe3d26f),
    power: hex(0xff8a78),
    thermal: hex(0xff9f5a),
    npu: hex(0xf08cc8),
    value: hex(0x7fd9b0),
    network_sent: hex(0x8a6bb8),
    grid: hex(0x2a2e36),
    cells: hex(0x20253a),
    calm: hex(0x7fd9b0),
    busy: hex(0xf2b84b),
    saturated: hex(0xff8a78),
};

impl Theme {
    pub fn of(mode: Mode) -> Theme {
        let graphs = GRAPHS;
        let fonts = FontRoles {
            page_title: FontId::new(26.0, display()),
            figure_small: FontId::new(15.0, display()),
            figure: FontId::new(18.0, display()),
            figure_large: FontId::new(22.0, display()),
            band_title: FontId::new(20.0, semibold()),
            row: FontId::proportional(13.0),
            label: FontId::proportional(12.0),
            body_lead: FontId::proportional(14.0),
            group_heading: FontId::new(13.5, semibold()),
            panel_heading: FontId::new(13.0, semibold()),
            section_title: FontId::new(14.0, display()),
        };
        // Always dark, whatever the mode.
        // A shade under the dark panel, so a graph reads as a well.
        let graph_bg = hex(0x191c22);
        let canvas_bg = hex(0x0b0d13);
        let canvas_line = hex(0x1f2330);
        let timer_bg = hex(0x101010);
        match mode {
            Mode::Dark => Theme {
                mode,
                page: hex(0x15171c),
                sidebar: hex(0x101216),
                band: hex(0x1b1e24),
                panel: hex(0x1b1e24),
                line: hex(0x23262d),
                control_line: hex(0x343944),
                hover: hex(0x20232a),
                selected: hex(0x1f2a26),
                on_selected: hex(0xeceef2),
                selected_sub: hex(0xb2f0d2),
                primary: hex(0x7fd9b0),
                on_primary: hex(0x0d1b15),
                text: hex(0xeceef2),
                soft: hex(0xb3b8c2),
                label: hex(0x8d93a0),
                faint: hex(0x7d8390),
                green: hex(0x7fd9b0),
                amber: hex(0xf2b84b),
                red: hex(0xff8a78),
                destructive_line: hex(0x6b3a33),
                link: hex(0x7fd9b0),
                link_hover: hex(0xb2f0d2),
                warm_note: hex(0x272217),
                calm_note: hex(0x18241f),
                warm_note_text: hex(0xf2e2bd),
                neutral_note: hex(0x1f2229),
                neutral_note_text: hex(0xb3b8c2),
                globe_wire: hex(0x2a7f86),
                globe_route: hex(0x6d5bd0),
                alert_note: hex(0x2a1c1a),
                alert_note_text: hex(0xffb8ab),
                well: hex(0x13151a),
                well_line: hex(0x23262d),
                memory_ink: hex(0xf2a65a),
                cpu_ink: hex(0x7aa2ff),
                gpu_ink: hex(0xe3d26f),
                disk_ink: hex(0x4fd1c5),
                replay: hex(0x8fb0ff),
                replay_line: hex(0x435fbc),
                record: hex(0xff5c5c),
                record_fill: hex(0xff6b6b),
                graph_bg,
                canvas_bg,
                canvas_line,
                timer_bg,
                pieces: PIECES,
                graphs,
                fonts,
            },
            Mode::Light => Theme {
                mode,
                page: hex(0xf4f5f7),
                sidebar: hex(0xeaecef),
                band: hex(0xffffff),
                panel: hex(0xffffff),
                line: hex(0xdcdfe4),
                control_line: hex(0x7d838e),
                hover: hex(0xe4e7eb),
                selected: hex(0xcfeee0),
                on_selected: hex(0x111418),
                selected_sub: hex(0x125238),
                primary: hex(0x17734f),
                on_primary: hex(0xf2fbf6),
                text: hex(0x16181d),
                soft: hex(0x3b404a),
                label: hex(0x4f5560),
                faint: hex(0x5a606b),
                green: hex(0x17734f),
                amber: hex(0x7f5300),
                red: hex(0xb02a1c),
                destructive_line: hex(0xd9a39b),
                link: hex(0x17734f),
                link_hover: hex(0x0f573b),
                warm_note: hex(0xfbf0d9),
                calm_note: hex(0xe2f3ea),
                warm_note_text: hex(0x4f3b00),
                neutral_note: hex(0xeaecef),
                neutral_note_text: hex(0x3b404a),
                globe_wire: hex(0x2a7f86),
                globe_route: hex(0x5b48c2),
                alert_note: hex(0xfde8e6),
                alert_note_text: hex(0xb02a1c),
                well: hex(0xffffff),
                well_line: hex(0xdcdfe4),
                memory_ink: hex(0x9a4f0c),
                cpu_ink: hex(0x2f55c8),
                gpu_ink: hex(0x6e5f00),
                disk_ink: hex(0x0f6b63),
                replay: hex(0x2f55c8),
                replay_line: hex(0xa9bbef),
                record: hex(0xff5c5c),
                record_fill: hex(0xb33a30),
                graph_bg,
                canvas_bg,
                canvas_line,
                timer_bg,
                pieces: PIECES,
                graphs,
                fonts,
            },
        }
    }
}

#[cfg(test)]
mod tests {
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

    fn sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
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
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        sources(&root, &mut files);
        let mut writing: Vec<String> = files
            .iter()
            .filter_map(|path| {
                let name = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
                if name == "theme.rs" || path.file_name().is_some_and(|f| f == "tests.rs") {
                    return None;
                }
                let text = std::fs::read_to_string(path).unwrap();
                let code = text.split("#[cfg(test)]").next().unwrap();
                writes_a_colour(code).then_some(name)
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
}
