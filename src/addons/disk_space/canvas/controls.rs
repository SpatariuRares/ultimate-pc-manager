//! The controls around the canvas: the kind strip under the Balls view,
//! the selection chip, the keyboard focus veil and outline, the keyboard
//! moves and the navigation bar.

use super::*;

/// The least height kept under the Balls view for [`draw_strip`] (its
/// height as last drawn, when more).
pub(super) const STRIP: f32 = 96.0;

/// The three kinds of ball and what each holds of a level of `total`
/// bytes: (kind, name, "size · share", "N balls, what they are").
pub(super) fn shown_rows(s: nest::Shown, total: u64) -> [(Kind, String, String, String); 3] {
    let size = |bytes: u64| {
        let share = bytes as f64 * 100.0 / total.max(1) as f64;
        let share = if bytes > 0 && share < 1.0 { "<1".to_string() } else { format!("{share:.0}") };
        let size = if bytes == 0 { "0 B".to_string() } else { text::size(bytes) };
        format!("{size} \u{00b7} {share}%")
    };
    let balls = |n: usize| tn("diskSpace.canvas.balls", n as u64, &[]);
    let dashed = |n: usize| tn("diskSpace.canvas.dashedBalls", n as u64, &[]);
    let what = if s.files.1 == 1 { tr("diskSpace.canvas.oneFile") } else { tr("diskSpace.canvas.onePerFile") };
    [
        (Kind::File, tr("diskSpace.canvas.files").into(), size(s.files.0), tf("diskSpace.canvas.filesSub", &[("balls", &balls(s.files.1)), ("what", &what)])),
        (Kind::Closed, tr("diskSpace.canvas.closed").into(), size(s.closed.0), tf("diskSpace.canvas.closedSub", &[("balls", &balls(s.closed.1))])),
        (Kind::Small, tr("diskSpace.canvas.small").into(), size(s.small.0), tf("diskSpace.canvas.smallSub", &[("balls", &dashed(s.small.1))])),
    ]
}

/// What the balls show of the level named `of` (`total` bytes), under the
/// canvas: a bar and the three kinds. Gives the kind pointed at, the one
/// clicked and where each was drawn.
pub(super) fn draw_strip(ui: &mut Ui, of: &str, total: u64, s: nest::Shown, pinned: Option<Kind>) -> (Option<Kind>, Option<Kind>, Vec<(Kind, Rect)>) {
    let pal = theme::of_ui(ui);
    let swatch = |k: Kind| match k {
        Kind::File => pal.label,
        Kind::Closed => pal.faint,
        _ => pal.control_line,
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tf("diskSpace.canvas.stripTitle", &[("of", &of)])).size(13.0).strong());
        ui.label(RichText::new(tf("diskSpace.canvas.stripTotal", &[("size", &text::size(total))])).size(12.0).color(pal.label));
    });
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
    let mut x = bar.left();
    for (k, bytes) in [(Kind::File, s.files.0), (Kind::Closed, s.closed.0), (Kind::Small, s.small.0)] {
        let w = (bar.width() - 4.0).max(0.0) * bytes as f32 / total.max(1) as f32;
        if w >= 0.5 {
            let part = Rect::from_min_size(Pos2::new(x, bar.top()), vec2(w, bar.height()));
            if k == Kind::Small {
                dashed_rect(ui.painter(), part.shrink(0.5), Stroke::new(1.0, swatch(k)));
            } else {
                ui.painter().rect_filled(part, CornerRadius::same(2), swatch(k));
            }
            x += w + 2.0;
        }
    }
    let (mut pointed, mut clicked, mut rects) = (None, None, Vec::new());
    // One column per kind, so the lines under each wrap in its own third.
    let rows = shown_rows(s, total);
    ui.columns(3, |cols| {
        for (i, ((k, name, size, sub), ui)) in rows.into_iter().zip(cols.iter_mut()).enumerate() {
            let fill = if pinned == Some(k) { pal.selected } else { Color32::TRANSPARENT };
            let inner = egui::Frame::new().fill(fill).corner_radius(5).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (dot, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    let (c, r) = (dot.center(), 6.5);
                    match k {
                        Kind::Small => dashed_circle(ui.painter(), c, r, Stroke::new(1.0, pal.label), 0.0),
                        _ => {
                            ui.painter().circle_filled(c, r, swatch(k));
                        }
                    }
                    if k == Kind::Closed {
                        ui.painter().circle_stroke(c, 3.5, Stroke::new(1.0, theme::PIECES.inner_ring));
                    }
                    ui.set_min_width(ui.available_width());
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(name).size(13.0));
                            ui.label(RichText::new(size).size(13.0).color(pal.soft));
                        });
                        ui.add(egui::Label::new(RichText::new(sub).size(12.0).color(pal.label)).wrap());
                    });
                });
            });
            let resp = ui
                .interact(inner.response.rect, focus_id().with(("kind", i)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tr("diskSpace.canvas.kindHint"));
            if resp.hovered() {
                pointed = Some(k);
            }
            if resp.clicked() {
                clicked = Some(k);
            }
            rects.push((k, resp.rect));
        }
    });
    (pointed, clicked, rects)
}

/// The gap between the anchor and the chip, so the anchor (where a
/// double click lands) stays uncovered.
pub(super) const CHIP_GAP: f32 = 12.0;

/// The height of the chip's trash button.
const CHIP_BUTTON: f32 = 28.0;

/// Draws the chip (a rounded box: name; files or type and size; full
/// path; for an item with a path, the system's trash words beside the hint of its
/// click) next to `anchor`, inside `canvas`; gives its rectangle and its
/// trash button's.
pub(super) fn draw_chip(ui: &Ui, painter: &egui::Painter, canvas: Rect, anchor: Pos2, chip: &Chip) -> (Rect, Option<Rect>) {
    let dark = on_canvas();
    let widest = (canvas.width() - 2.0 * PADDING - 2.0 * CHIP_GAP).clamp(80.0, 340.0);
    let (name_font, line_font) = (FontId::proportional(13.0), FontId::proportional(LABEL_SIZE));
    let name = fit_path(ui, &chip.name, &name_font, widest).0;
    let second = format!("{} \u{00b7} {}", chip.detail, text::size(chip.bytes));
    let path = chip.path.as_deref().map(|p| fit_path(ui, p, &line_font, widest).0);
    let mut lines = vec![(name, name_font, dark.text), (second, line_font.clone(), dark.label)];
    lines.extend(path.clone().map(|p| (p, line_font.clone(), dark.label)));
    let galleys: Vec<_> = lines.into_iter().map(|(s, f, c)| painter.layout_no_wrap(s, f, c)).collect();
    // The trash button and the hint of the chip's own click (Enter does the same).
    let row = path.map(|_| {
        let button = painter.layout_no_wrap(format!("{}\u{2026}", Verb::MoveToTrash.label()), line_font.clone(), dark.red);
        let hint = painter.layout_no_wrap(tf("diskSpace.canvas.enterHint", &[("action", &Verb::ShowInExplorer.label())]), line_font.clone(), dark.label);
        (button, hint)
    });
    let row_size = row.as_ref().map(|(b, h)| vec2(b.size().x + 20.0 + 8.0 + h.size().x, 6.0 + CHIP_BUTTON));
    let lines_h = galleys.iter().map(|g| g.size().y + 2.0).sum::<f32>() - 2.0;
    let widest_line = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max);
    let inner = vec2(widest_line.max(row_size.map_or(0.0, |s| s.x)), lines_h + row_size.map_or(0.0, |s| s.y));
    let size = inner + vec2(20.0, 14.0);
    // Below right of the anchor, or flipped to the other side when it
    // would leave the canvas.
    let room = canvas.shrink(4.0);
    let x = if anchor.x + CHIP_GAP + size.x <= room.right() { anchor.x + CHIP_GAP } else { anchor.x - CHIP_GAP - size.x };
    let y = if anchor.y + CHIP_GAP + size.y <= room.bottom() { anchor.y + CHIP_GAP } else { anchor.y - CHIP_GAP - size.y };
    let x = x.clamp(room.left(), (room.right() - size.x).max(room.left()));
    let y = y.clamp(room.top(), (room.bottom() - size.y).max(room.top()));
    let r = Rect::from_min_size(Pos2::new(x, y), size);
    painter.rect_filled(r.translate(vec2(0.0, 2.0)), CornerRadius::same(8), crate::theme::SHADING.chip_shadow);
    painter.rect(r, CornerRadius::same(8), dark.panel, Stroke::new(1.0, dark.control_line), StrokeKind::Inside);
    let mut at = r.min + vec2(10.0, 7.0);
    for g in galleys {
        let h = g.size().y;
        painter.galley(at, g, dark.text);
        at.y += h + 2.0;
    }
    let trash = row.map(|(button, hint)| {
        let b = Rect::from_min_size(Pos2::new(at.x, at.y - 2.0 + 6.0), vec2(button.size().x + 20.0, CHIP_BUTTON));
        painter.rect_stroke(b, CornerRadius::same(4), Stroke::new(1.0, dark.destructive_line), StrokeKind::Inside);
        painter.galley(b.center() - button.size() / 2.0, button, dark.red);
        painter.galley(Pos2::new(b.right() + 8.0, b.center().y - hint.size().y / 2.0), hint, dark.label);
        b
    });
    (r, trash)
}

/// The keyboard focus of the canvas, and of the veil drawn in its place
/// before the first scan (only one of them is on the page at a time).
pub fn focus_id() -> egui::Id {
    egui::Id::new("disk-space-canvas")
}

/// The veil over the empty canvas before the first scan, inviting to
/// "Measure C:\"; true when clicked, or Enter/Space while it has the focus.
pub fn veil(ui: &mut Ui, invite: &str) -> bool {
    let (rect, response) = focus_area(ui, 0.0);
    let painter = ui.painter_at(rect);
    let dark = on_canvas();
    painter.rect(rect, CornerRadius::same(6), dark.canvas_bg, Stroke::new(1.0, dark.canvas_line), StrokeKind::Inside);
    let ink = dark.text;
    let title = painter.layout_no_wrap(invite.to_string(), FontId::proportional(22.0), ink);
    let hint = painter.layout_no_wrap(tr("diskSpace.canvas.veilHint").into(), FontId::proportional(13.0), dark.label);
    let size = vec2(title.size().x.max(hint.size().x) + 80.0, title.size().y + hint.size().y + 62.0);
    let card = Rect::from_center_size(rect.center(), size.min(rect.size() - vec2(32.0, 32.0)));
    painter.rect_filled(card, CornerRadius::same(12), dark.panel);
    let lit = response.hovered() || response.has_focus();
    // The disk graph's green when it is about to start.
    let edge = if lit { dark.graphs.disk } else { dark.control_line };
    dashed_rect(&painter, card, Stroke::new(1.5, edge));
    let top = card.center().y - (title.size().y + hint.size().y + 6.0) / 2.0;
    let below = top + title.size().y + 6.0;
    painter.galley(Pos2::new(card.center().x - title.size().x / 2.0, top), title, ink);
    painter.galley(Pos2::new(card.center().x - hint.size().x / 2.0, below), hint, dark.label);
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    // egui counts Enter and Space on the focused veil as a click.
    response.clicked()
}

/// The canvas rectangle, as one widget Tab can reach, leaving `reserve`
/// points under it on screen; a click gives it the focus too.
pub(super) fn focus_area(ui: &mut Ui, reserve: f32) -> (egui::Rect, egui::Response) {
    let width = ui.available_width();
    // The room under the canvas's top in the visible part of the column,
    // measured from the column's top so scrolling does not change it.
    let below_top = ui.cursor().top() - ui.min_rect().top();
    let room = ui.clip_rect().height() - below_top - 6.0 - reserve;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height(width, room)), Sense::hover());
    let response = ui.interact(rect, focus_id(), Sense::click());
    if response.clicked() {
        response.request_focus();
    }
    (rect, response)
}

/// Shows that the keys now go to the canvas: a ring in the focus blue.
pub(super) fn outline_focus(ui: &Ui, rect: egui::Rect, response: &egui::Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(2.0, on_canvas().link), StrokeKind::Inside);
    }
}

/// A colour a fifth brighter (the piece under the pointer).
pub(super) fn brighter(c: Color32) -> Color32 {
    let up = |v: u8| (v as f32 * 1.2).min(255.0) as u8;
    Color32::from_rgb(up(c.r()), up(c.g()), up(c.b()))
}

/// Light words (`ink`) with a dark edge, readable on any piece's colour.
pub(super) fn outlined_text(p: &egui::Painter, at: Pos2, words: &str, font: FontId, ink: Color32) {
    let shade = crate::theme::SHADING.halo;
    for d in [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, -1.0), vec2(0.0, 1.0)] {
        p.text(at + d, Align2::CENTER_CENTER, words, font.clone(), shade);
    }
    p.text(at, Align2::CENTER_CENTER, words, font, ink);
}

/// What the keys pressed this frame ask for, while the canvas has the
/// focus: arrows move the selection between the `pieces` drawn at
/// `centres` (any view's layout), Backspace is Parent (Enter is the
/// chip's, see [`Canvas::show`]).
pub fn keyboard(ui: &Ui, response: &egui::Response, pieces: &[Piece], centres: &[[f32; 2]], selected: Option<&Key>) -> Option<Move> {
    if !response.has_focus() {
        return None;
    }
    // Arrows act on the canvas instead of moving the focus to another widget.
    let arrows = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
    ui.memory_mut(|m| m.set_focus_lock_filter(response.id, arrows));
    const KEYS: [(egui::Key, Press); 5] = [
        (egui::Key::ArrowLeft, Press::Left),
        (egui::Key::ArrowRight, Press::Right),
        (egui::Key::ArrowUp, Press::Up),
        (egui::Key::ArrowDown, Press::Down),
        (egui::Key::Backspace, Press::Back),
    ];
    let press = ui.input_mut(|i| KEYS.iter().find(|(k, _)| i.consume_key(Modifiers::NONE, *k)).map(|&(_, p)| p))?;
    keys::on_key(press, pieces, centres, selected)
}

/// "Parent", the breadcrumbs ("C:\ › Users › spata") and "This Folder Only".
/// Past four levels the breadcrumbs show the first and the last two, with
/// "…" between.
pub(super) fn nav_bar(ui: &mut Ui, v: &View) -> Option<Move> {
    let mut asked = None;
    let pal = theme::of_ui(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let can_go_up = v.crumbs.len() > 1 || v.this_folder_only;
        if ui.add_enabled_ui(can_go_up, |ui| icon_button(ui, Glyph::Up, tr("diskSpace.canvas.parent"), None)).inner.clicked() {
            asked = Some(Move::Parent);
        }
        ui.add_space(6.0);
        let n = v.crumbs.len();
        let shown: Vec<Option<usize>> = if n > 4 { vec![Some(0), None, Some(n - 2), Some(n - 1)] } else { (0..n).map(Some).collect() };
        let full = v.crumbs.last().map(|c| c.path.display().to_string()).unwrap_or_default();
        // What the crumbs may take, leaving room for "This Folder Only".
        let mut room = ui.available_width() - 170.0 - 18.0 * shown.len() as f32;
        let mut left = shown.iter().filter(|i| i.is_some()).count();
        for (j, i) in shown.into_iter().enumerate() {
            if j > 0 {
                crate::widgets::crumb_separator(ui);
            }
            let Some(i) = i else {
                ui.label(RichText::new("\u{2026}").color(pal.label)).on_hover_text(&full);
                continue;
            };
            let c = &v.crumbs[i];
            let (label, _) = fit_path(ui, if i == 0 { super::super::target::shown_root(&c.label) } else { c.label.as_str() }, &FontId::proportional(13.0), (room / left.max(1) as f32).max(60.0));
            left = left.saturating_sub(1);
            let last = i + 1 == n && !v.this_folder_only;
            let resp = if last {
                ui.label(RichText::new(label).size(13.0).color(pal.text).strong()).on_hover_text(&full)
            } else {
                let resp = ui.add(egui::Button::new(RichText::new(label).size(13.0).color(pal.link)).frame(false)).on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.clicked() {
                    asked = Some(Move::Crumb(c.path.clone()));
                }
                resp.on_hover_text(c.path.display().to_string())
            };
            room -= resp.rect.width();
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut only = v.this_folder_only;
            if ui.checkbox(&mut only, tr("diskSpace.canvas.thisFolderOnly")).changed() {
                asked = Some(Move::ThisFolderOnly(only));
            }
        });
    });
    ui.add_space(2.0);
    asked
}

/// The label cut to what fits in `width` points.
pub(super) fn short(label: &str, width: f32, big: bool) -> String {
    let fits = (width / if big { 7.4 } else { 6.6 }).max(3.0) as usize;
    if label.chars().count() <= fits {
        return label.to_string();
    }
    let mut s: String = label.chars().take(fits.saturating_sub(1)).collect();
    s.push('\u{2026}');
    s
}
