---
name: Ultimate PC Manager
description: One Rust + egui window to see and look after a PC, dark or light, the same on Windows, Linux and macOS.
colors:
  primary: "#7fd9b0"
  primary-light: "#17734f"
  on-primary: "#0d1b15"
  on-primary-light: "#f2fbf6"
  ground: "#15171c"
  ground-light: "#f4f5f7"
  sidebar: "#101216"
  sidebar-light: "#eaecef"
  panel: "#1b1e24"
  panel-light: "#ffffff"
  well: "#13151a"
  well-light: "#ffffff"
  rule: "#23262d"
  rule-light: "#dcdfe4"
  control: "#22252c"
  control-light: "#e8eaee"
  control-hover: "#2a2e36"
  control-hover-light: "#dde0e5"
  control-line: "#343944"
  control-line-light: "#7d838e"
  ink-text: "#eceef2"
  ink-text-light: "#16181d"
  ink-soft: "#b3b8c2"
  ink-soft-light: "#3b404a"
  ink-label: "#8d93a0"
  ink-label-light: "#4f5560"
  ink-faint: "#7d8390"
  ink-faint-light: "#5a606b"
  cpu-ink: "#7aa2ff"
  cpu-ink-light: "#2f55c8"
  memory-ink: "#f2a65a"
  memory-ink-light: "#9a4f0c"
  gpu-ink: "#e3d26f"
  gpu-ink-light: "#6e5f00"
  disk-ink: "#4fd1c5"
  disk-ink-light: "#0f6b63"
  bar-track: "#2a2e36"
  amber: "#f2b84b"
  amber-light: "#7f5300"
  red: "#ff8a78"
  red-light: "#b02a1c"
typography:
  display:
    fontFamily: "Space Grotesk Medium, Inter, sans-serif"
    fontSize: "30px"
    fontWeight: 500
  headline:
    fontFamily: "Space Grotesk Medium, Inter, sans-serif"
    fontSize: "26px"
    fontWeight: 500
  title:
    fontFamily: "Space Grotesk Medium, Inter, sans-serif"
    fontSize: "22px"
    fontWeight: 500
  band-title:
    fontFamily: "Inter SemiBold, Inter, sans-serif"
    fontSize: "20px"
    fontWeight: 600
  body-lead:
    fontFamily: "Inter, sans-serif"
    fontSize: "14px"
    fontWeight: 400
  body:
    fontFamily: "Inter, sans-serif"
    fontSize: "13px"
    fontWeight: 400
  label:
    fontFamily: "Inter, sans-serif"
    fontSize: "12px"
    fontWeight: 400
  button:
    fontFamily: "Inter SemiBold, Inter, sans-serif"
    fontSize: "13px"
    fontWeight: 600
rounded:
  cell: "2px"
  bar: "3px"
  button: "4px"
  control: "6px"
  well: "8px"
spacing:
  row-gap: "6px"
  item: "8px"
  stack: "14px"
  band: "16px"
  column-gap: "32px"
  detail-gap: "40px"
components:
  button-primary:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.on-primary}"
    typography: "{typography.button}"
    rounded: "{rounded.button}"
    padding: "0 16px"
    height: "38px"
  button-primary-light:
    backgroundColor: "{colors.primary-light}"
    textColor: "{colors.on-primary-light}"
    typography: "{typography.button}"
    rounded: "{rounded.button}"
    padding: "0 16px"
    height: "38px"
  button-header:
    backgroundColor: "{colors.control}"
    textColor: "{colors.ink-text}"
    typography: "{typography.body}"
    rounded: "{rounded.control}"
    padding: "4px 10px"
    height: "32px"
  button-header-hover:
    backgroundColor: "{colors.control-hover}"
    textColor: "{colors.ink-text}"
  button-outline:
    textColor: "{colors.ink-text}"
    typography: "{typography.body}"
    rounded: "{rounded.button}"
    padding: "0 14px"
    height: "34px"
  text-well:
    backgroundColor: "{colors.well}"
    textColor: "{colors.ink-soft}"
    rounded: "{rounded.well}"
    padding: "12px 16px"
  band-figure-column:
    typography: "{typography.display}"
    width: "300px"
  detail-row:
    textColor: "{colors.ink-text}"
    typography: "{typography.body}"
    padding: "0 0 6px 0"
  level-bar:
    backgroundColor: "{colors.bar-track}"
    rounded: "{rounded.bar}"
    height: "6px"
    width: "120px"
---

# Design System: Ultimate PC Manager

## Overview

**Creative North Star: "The PC Cut Into Layers"**

A quiet, dense instrument panel drawn by egui on one continuous cool blue-grey ground. Words sit in Inter; anything that is a figure, a name to remember or a page title sits in Space Grotesk. Colour is spent on meaning, not decoration: mint marks the one main action, selection and links; each hardware part (processor, memory, graphics, disks) owns one colour everywhere it appears, on Performance's graphs and in System Info's figures alike. Depth is tonal and flat; there are no drop shadows on chrome.

The app-wide layer is the `Theme` struct in `src/theme.rs`: two palettes (dark and light) with identical roles, the font roles, egui's widget visuals (6 px corners, control fills) and spacing. Pages take every colour from there and never write one by hand; a test guards it. Graph backgrounds stay dark in both modes, so the graph palette is fixed and the light mode reads parts through darker `*_ink` tokens instead.

The System Info page (`src/page_system.rs`) is the first surface built under this document and is the source of its page-level grammar: a header with the computer's name at display size, then full-width bands, one per part, divided by hairline rules and never framed. The left column of each band carries the part's figure in its part colour and a measure drawn to its true count; the right carries label/value details in ruled columns. Those bands and measures are page-specific; the tokens they use are app-wide.

**Key Characteristics:**
- One continuous ground (#15171c dark, #f4f5f7 light) divided by 1 px rules rather than boxed into cards on System Info.
- Mint for the single main action; part colours only for their part.
- Figures in Space Grotesk, words in Inter; sizes from a small fixed set (12, 13, 14, 22, 26, 30).
- Flat, tonal depth; corners small (2 to 8 px).
- Facts the system does not give are left out: an empty figure, sub-line or row is not drawn.

## Colors

Cool blue-grey neutrals with one mint accent and a fixed family of part colours; every role exists in a dark and a light value.

### Primary
- **Mint** (primary, primary-light): the main action's fill (Copy all), selection, links, the System band's figure, the "calm" level. In the light mode it deepens to the forest value for contrast, and the text on it flips to the near-white on-primary-light.
- **Mint Ink on Primary** (on-primary): the near-black green of words on the mint fill in the dark mode.

### Secondary
- **Part colours** (cpu-ink, memory-ink, gpu-ink, disk-ink): Processor periwinkle, Memory apricot, Graphics brass, Storage teal. In the dark mode they equal the graph palette; in the light mode they are darker inks of the same hue so the figures read on #f4f5f7. They colour a part's figure, its measure (ticks, slots) and its disk bars, and nothing else.

### Tertiary
- **Status** (amber, red, and mint as green): a decision waiting, a problem or destructive action, fine. App-wide; System Info uses only green (the Security band's ink). In tables, `CellInk::Good`, `Warn` and `Bad` carry them: a service Running is green, Starting, Stopping or Paused amber, Failed red. Something the system does not offer, or a process that has ended, is not a problem and is never red: it takes a neutral mark or the `neutral_note` tint.

### Neutral
- **Ground** (ground / ground-light): the page itself; System Info's bands sit directly on it.
- **Sidebar** (sidebar / sidebar-light): the navigation column, a shade off the ground.
- **Panel** (panel / panel-light): cards, side panels and the status band on other pages.
- **Well** (well / well-light): a recessed area for raw content, such as Show as text's monospace block.
- **Rule** (rule / rule-light): band dividers and the header rule at full strength; detail-row rules at 60 % (`gamma_multiply(0.6)`).
- **Controls** (control, control-hover, control-line and their light values): egui's button fills and outlines; set in `theme::visuals`, not separate `Theme` fields.
- **Inks** (ink-text, ink-soft, ink-label, ink-faint): names and values; secondary lines and detail labels; part names above figures; hints and disabled words.
- **Bar Track** (bar-track): the empty part of a level bar in the dark mode; the light mode uses rule-light.

### Disk Space canvas pieces
The always-dark Disk Space canvas has its own palette, `Theme::pieces` (`PIECES` in `src/theme.rs`), the same in both modes:
- **Category fills** (Media #a33f6e, Documents #636420, Code #2f5fa8, Archives #8a5230, Applications #7445a8, System #4f5d70, Other #5e5852): mid-dark, so none reads as the status red or amber, a part's ink or the mint selection; white words pass 4.5:1 on each. The legend's dots use the same fills.
- **Frames** (#252a34, #1f232c, #1a1d25, #16191f, #13151b): a folder in the Block view that shows what it holds, one tone deeper per depth; border and name band #303644.
- **Files here** (#3d4453 dashed border): the room of a folder's own files and of items too small to draw.
- **Selection**: 2 px mint between 1 px dark rings, drawn over the block's contents; hover is a 1 px ink-text outline.
- **Balls view**: the same pieces as circles. A folder ball of radius 40 or more opens (three levels at most) as a frame circle, one tone deeper per depth, its name ("a / b" for a merged chain) and size on a #303644 band at its top from radius 44; a smaller folder stays filled with its category colour and shaded, with a faint inner ring (from radius 9) saying there is more inside; a folder's loose files and items too small to draw are one "small items" circle with the #3d4453 dashed border. Selection and hover are the blocks' rings, round.
- **What the balls show**: under the Balls view, a bar and three kinds (files, closed folders, small items) account for every byte of the level with size, share and ball count; pointing at a kind dims the other balls to the canvas, a click keeps it lit.
- **While a scan runs**: no ball opens; the balls still growing turn a 2 px dashed mint rim.

### Named Rules
**The One Part, One Colour Rule.** A part's colour appears only where that part is shown, the same hue on every page. Board and firmware have no part colour and use ink-text.

**The Ink-Not-Graph Rule.** Outside a dark graph well, a part is coloured with its `*_ink` token, never the raw graph colour; the light mode depends on it.

**The No Hand-Written Colour Rule.** Pages read colours from `Theme`; a hex literal in a page is a defect (a test guards this).

## Typography

**Display Font:** Space Grotesk Medium (falls back to egui's default fonts per glyph)
**Body Font:** Inter Regular, with Inter SemiBold for emphasis and the main button
**Label/Mono Font:** Inter for labels; egui's default monospace for raw text (Show as text)

**Character:** A geometric, slightly technical display face for the numbers and names people come for, set against a neutral, highly legible UI sans for everything that explains them. All three faces are bundled; no system font is relied on.

### Hierarchy
- **Display** (Space Grotesk 500, 30 px): System Info's computer name and the four lead figures (processor, memory, graphics, storage). Page-specific: set through `display_font(ui, 30.0)`, not a `FontRoles` field.
- **Headline** (Space Grotesk 500, 26 px): page titles (`fonts.page_title`), beside the page icon.
- **Title** (Space Grotesk 500, 22 px): secondary figures (`fonts.figure_large`); on System Info, the Motherboard & firmware and System figures, a step below the four parts that make the PC.
- **Figures, smaller** (Space Grotesk 500, 18 / 15 / 14 px): `figure`, `figure_small`, `section_title` on other pages.
- **Band title** (Inter SemiBold 20 px): the status band's headline on other pages.
- **Body lead** (Inter 400, 14 px, `fonts.body_lead`): the identity line under the computer name (model or board, system, up time) in ink-soft; the word beside Processes' "Running now" figure.
- **Body** (Inter 400, 13 px): rows, detail labels (ink-soft) and values (ink-text), a figure's sub-line (ink-soft), button words.
- **Label** (Inter 400, 12 px): a band's part name above its figure, in ink-label; column headings.

### Named Rules
**The Figure-Face Rule.** Numbers and names people look for (a model, a capacity, a page title) are Space Grotesk; sentences, labels and values in tables are Inter.

**The Two-Step Lead Rule.** On System Info the four parts that make the PC lead at 30 px; every other figure steps down to 22 px.

## Layout

A fixed left sidebar of pages, a status bar along the bottom, and a scrolling page area. egui spacing is set app-wide: item spacing 8 x 6 px, button padding 10 x 4 px. The page area leaves 16 px on its right for the floating scroll bar.

The whole page scrolls, header included (`TaskApp::draw_page`): under the header a page's body gets the rest of the window but never less than 420 px (`MIN_PAGE_BODY`), so a header that takes much of a short window never hides the list below it; the page's own lists keep their inner scroll. Beside a side panel (`parts::list_with_panel`) a list keeps its column; a table wider than that scrolls sideways instead of pushing the panel out of the window.

System Info stacks vertically: the header (name, identity line, and the Show as text / Copy all buttons aligned right), 14 px of air, a full-width rule, then the bands. Each band has 16 px above and below and a rule after it, except the last.

- **Wide band** (at least 760 px available): a 300 px figure column, a 32 px gap, then the details.
- **Narrow band** (under 760 px): the figure column above, 10 px, the details below.
- **Details**: two columns 40 px apart when at least 560 px is available, else one; rows split first half left, second half right; each column lays out on its own so a wrapped value moves only the rows beneath it. A single row stays one column wide, its value close to its label.
- **Detail row**: label left, value right-aligned and wrapping, 16 px minimum between them, 6 px above and below a 60 % rule.
- **Storage**: one full-width row per disk (model left; bus, capacity, role right), then a 120 px level bar at the right end.

## Elevation & Depth

Flat. Depth comes from tone alone: sidebar darker than the ground, panels and wells a shade off it, graph backgrounds always dark. No shadow sits under any button, card or band. The only shadows in the theme are inside Disk Space's canvas (sphere shading and a selection-chip drop shadow), which are part of that page's drawing, not of the chrome.

### Named Rules
**The Tonal Depth Rule.** A surface is separated by a step of tone or a 1 px rule, never by a shadow.

## Shapes

Small, quiet corners and hairlines. Measure cells 2 px; level bars 3 px (a pill at 6 px tall); sized buttons (primary, outlined) 4 px; egui's default widgets (header buttons, inputs) 6 px; wells and frames 8 px. Rules are 1 px. An empty memory slot is a dashed 1 px outline (3 px dash, 2 px gap) in the part colour at 50 %.

## Components

### Buttons
Compact and solid; one filled button per surface.
- **Shape:** gently squared (4 px) for sized buttons; 6 px for egui-default header buttons.
- **Primary:** mint fill, on-primary words in Inter SemiBold 13, 38 px tall, 16 px side padding, no outline (`parts::primary_button`). One per page: System Info's is Copy all.
- **Header:** egui button on the control fill with a control-line outline, 32 px tall, as tall as Refresh (`parts::header_button`); System Info's Show as text / Hide text.
- **Outlined:** 34 px, transparent with a control-line outline (plain), the control fill with strong words (secondary), link words in a 45 % link outline (link), or red words in the destructive outline (destructive).
- **Hover / Press:** egui's widget states: fill steps to control-hover and the outline brightens (#4a505c dark, #6b717c light); press steps to #343944 / #d2d6dc. Disabled words use ink-faint.

### Column headings
- **Style:** Inter 12 in ink-label over a 1 px rule; the sorted column in Inter SemiBold 12 ink-text with a sort mark (`parts::sort_heading`). Headings stay on one line where they fit, wrap to two rows, and truncate only beyond that.

### Level bar
- **Style:** a 6 px track (bar-track dark, rule light) with 3 px corners, filled from the left in the owning part's colour, at least 6 px lit when not empty (`widgets::level_bar`).

### Text well
- **Style:** well fill, 8 px corners, 16 x 12 px padding, monospace 12 px in ink-soft. Used for raw text the user may copy (Show as text).

### Cross-section band (System Info only)
The page's signature: one full-width layer per part on the open ground.
- **Figure column:** part name (Label, ink-label), figure (Display 30 or Title 22, part ink, wraps), sub-line (Body, ink-soft, wraps), then 8 px and the measure.
- **Details:** detail rows as in Layout; values repeated by the figure or sub-line are not shown again; a multi-line value becomes one row per line.
- **Order:** Processor, Memory, Graphics, Storage, Motherboard & firmware, System (Network folds into System), Security.

### Measures (System Info only)
Each drawn to its true count, never a fixed number of segments.
- **Ticks:** one 8 px tall cell per logical processor across up to 300 px, 3 px apart (1 px past 32 cells); the first *cores* cells in full part colour, the rest at 30 %.
- **Slots:** one 14 px tall cell per memory slot, up to 40 px each; used slots filled, empty slots a dashed outline at 50 %. Drawn only when the system reports slots.
- **Disk bar:** a level bar per physical disk, drawn only when its fullness can be told from the mounted drives.

## Do's and Don'ts

### Do:
- **Do** take every colour from `Theme` and pick the part's `*_ink` token for words and measures outside graph wells.
- **Do** keep one filled mint button per page for the main action; other actions are header or outlined buttons.
- **Do** set figures, capacities, model names and page titles in Space Grotesk, and labels, sentences and table values in Inter at 12, 13 or 14 px.
- **Do** draw a measure to the real count (one tick per logical processor, one cell per slot, one bar per disk) and skip it when the count is unknown.
- **Do** separate System Info's bands with a 1 px rule and 16 px of air, and its detail rows with a 60 % rule.
- **Do** leave out a figure, sub-line or row the system does not give.

### Don't:
- **Don't** frame System Info's bands as cards or lay its parts out as a grid of same-size cards; the only frame on that page is the text well.
- **Don't** use a part colour for anything but its part, or mint for anything but the main action, selection, links, values beside graphs and good status.
- **Don't** put a drop shadow under chrome; depth is tone and hairlines.
- **Don't** show zeros, dashes or placeholders for facts the system does not give.
- **Don't** introduce a font outside Inter, Inter SemiBold, Space Grotesk Medium and the monospace text block.
