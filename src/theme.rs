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
///
/// egui follows the system theme by default and keeps one style per theme;
/// `set_visuals` writes only the active one. Pinning egui's theme to this
/// mode keeps its widgets on the same theme as the app's own colours.
pub fn apply(ctx: &egui::Context, mode: Mode) {
    ctx.set_theme(match mode {
        Mode::Dark => egui::Theme::Dark,
        Mode::Light => egui::Theme::Light,
    });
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
mod tests;
