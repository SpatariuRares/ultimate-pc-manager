//! The page's panels and bands: the main buttons, the History section,
//! the status band, the chosen item's card and actions, and the note
//! about skipped folders.

use super::*;

/// The main button, laid right to left: the target (when given), then
/// Start, or Pause/Resume and Stop Scanning (the band's mark is the one
/// spinner while measuring).
pub(super) fn main_buttons(ui: &mut Ui, target: Option<&Target>, m: &Menu) -> Option<Command> {
    let t = theme::of_ui(ui);
    let mut cmd = None;
    if m.running {
        if destructive_button(ui, tr("diskSpace.stop.stopScanning"), true).clicked() {
            cmd = Some(Command::Stop);
        }
        if outline_button(ui, m.pause, true).clicked() {
            cmd = Some(if m.pause == tr("diskSpace.menu.resume") { Command::Resume } else { Command::Pause });
        }
    } else {
        // A long folder path is cut short, not pushed off the page.
        let (shown, cut) = fit_path(ui, &m.start, &FontId::new(13.0, theme::semibold()), 290.0);
        let start = primary_button(ui, &shown, m.can_start);
        let start = if cut { start.on_hover_text(&m.start) } else { start };
        if start.clicked() {
            cmd = Some(Command::Start);
        }
    }
    if let Some(target) = target {
        ui.scope(|ui| {
            ui.set_max_width(220.0);
            ui.add(egui::Label::new(RichText::new(target.shown_name()).size(13.0).color(t.label)).truncate());
        });
    }
    cmd
}

/// The side panel's frame when it follows the main column (a narrow
/// page): the same panel as [`SidePanel`], without its own scrolling.
pub(super) fn panel_frame(t: &Theme) -> egui::Frame {
    egui::Frame::new().fill(t.panel).stroke(Stroke::new(1.0, t.line)).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(20, 18))
}

/// A line between the side panel's sections.
pub(super) fn rule(ui: &mut Ui, t: &Theme) {
    ui.add_space(8.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, t.line));
    ui.add_space(8.0);
}

/// The History section: the saved scans (a click shows one), what could
/// not be read, and Clear History…
pub(super) fn history_section(ui: &mut Ui, d: &DiskSpace, running: bool, t: &Theme) -> HistoryClick {
    let shelf = d.history();
    let mut click = HistoryClick::None;
    ui.horizontal(|ui| {
        section_title(ui, tr("diskSpace.page.history"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(shelf.entries.len().to_string()).font(t.fonts.row.clone()).color(t.label));
        });
    });
    if shelf.entries.is_empty() {
        ui.label(RichText::new(tr(history::EMPTY)).size(12.0).color(t.faint));
    }
    let today = crate::platform::local_secs().div_euclid(86_400);
    for e in &shelf.entries {
        let done = Done::at(e.finished, 0);
        let when = tf("diskSpace.when.dayAt", &[("day", &text::day_word(done.day, today)), ("time", &done.at)]);
        if history_row(ui, target::shown_root(&e.root_path), &when, &text::size(e.total_bytes), &text::files(e.file_count), !running, t) {
            click = HistoryClick::Open(e.id.clone());
        }
    }
    if shelf.left_out > 0 {
        ui.label(RichText::new(history::left_out(shelf.left_out)).size(12.0).color(t.label));
    }
    if let Some(e) = &shelf.error {
        ui.label(RichText::new(e).size(12.0).color(t.red));
    }
    ui.add_space(6.0);
    if destructive_button(ui, tr("diskSpace.menu.clearHistory"), !shelf.entries.is_empty() && !running).clicked() {
        click = HistoryClick::Clear;
    }
    click
}

/// One saved scan: target in bold, then when, size and files; on two
/// lines when the target is long. True when clicked.
fn history_row(ui: &mut Ui, target: &str, when: &str, size: &str, files: &str, enabled: bool, t: &Theme) -> bool {
    let font = FontId::proportional(13.0);
    let rest = format!("{when}   {size}   ");
    let rest_w = ui.painter().layout_no_wrap(format!("{rest}{files}"), font.clone(), t.text).size().x;
    let width = ui.available_width();
    let target_w = ui.painter().layout_no_wrap(target.to_string(), font.clone(), t.text).size().x;
    let one_line = target_w + 12.0 + rest_w + 16.0 <= width;
    let height = if one_line { 26.0 } else { 42.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    row_fill(p, rect, false, enabled && resp.hovered());
    let ink = if enabled { t.text } else { t.faint };
    let sub = t.faint;
    let left = rect.left() + 8.0;
    let (shown, cut) = fit_path(ui, target, &font, width - 16.0);
    let top = if one_line { rect.center().y } else { rect.top() + 12.0 };
    p.text(Pos2::new(left, top), Align2::LEFT_CENTER, &shown, font.clone(), ink);
    // Bold words: drawn twice, half a point apart.
    p.text(Pos2::new(left + 0.5, top), Align2::LEFT_CENTER, &shown, font.clone(), ink);
    let (x, y) = if one_line { (left + target_w + 12.0, rect.center().y) } else { (left, rect.top() + 30.0) };
    let g = p.layout_no_wrap(rest, font.clone(), ink);
    let w = g.size().x;
    p.galley(Pos2::new(x, y - g.size().y / 2.0), g, ink);
    p.text(Pos2::new(x + w, y), Align2::LEFT_CENTER, files, font, sub);
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp.on_hover_text(tr("diskSpace.page.availableAtEnd")) };
    let resp = if cut { resp.on_hover_text(target) } else { resp };
    resp.clicked()
}

/// What was clicked in the History section.
pub(super) enum HistoryClick {
    None,
    /// A saved scan, by id.
    Open(String),
    /// Clear History…
    Clear,
}

/// The status band (the shared part): what the scan found (where the
/// space goes, or that it was stopped, or what is being measured), the
/// largest folder and file, when it finished and the note about unreadable
/// folders; the main button on the right. Gives whether the skipped-items
/// note was dismissed and the command clicked.
pub(super) fn status_band(ui: &mut Ui, v: &View, m: &Menu, link: Link, asked: &mut Option<Ask>) -> (bool, Option<Command>) {
    let t = theme::of_ui(ui);
    let root = target::shown_root(v.root.as_deref().unwrap_or(""));
    let (headline, sub) = if let Some(s) = &v.where_it_goes {
        (s.clone(), None)
    } else if let Some(r) = &v.running {
        (tf("diskSpace.page.measuring", &[("root", &target::shown_root(r))]), None)
    } else {
        let stopped = tf("diskSpace.page.stopped", &[("root", &root), ("size", &text::size(v.bytes)), ("files", &text::files(v.files))]);
        (stopped, (!v.phase.saveable()).then_some(tr("diskSpace.page.notSaved")))
    };
    let mut band = StatusBand::new(status_mark(v.phase, &t), &headline).actions_width(300.0);
    if let Some(s) = sub {
        band = band.sub(s);
    }
    let (mut dismissed, mut cmd) = (false, None);
    band.show(ui, |ui, area| match area {
        BandArea::Body => {
            ui.spacing_mut().item_spacing.y = 2.0;
            if let Some((path, bytes)) = &v.largest_folder {
                let cells = Cells { label: Some(tr("diskSpace.page.largestFolder")), size: text::size(*bytes), size_width: 64.0, text: path, path: true, ..Cells::default() };
                item_row(ui, &cells, nav::Key::Folder(PathBuf::from(path)), false, &t, &mut *link, asked);
            }
            if let Some((path, bytes)) = &v.largest_file {
                let cells = Cells { label: Some(tr("diskSpace.page.largestFile")), size: text::size(*bytes), size_width: 64.0, text: path, path: true, ..Cells::default() };
                item_row(ui, &cells, nav::Key::File(PathBuf::from(path)), false, &t, &mut *link, asked);
            }
            ui.spacing_mut().item_spacing.y = 8.0;
            for line in v.finished.iter().chain(&v.unmeasured) {
                ui.add(egui::Label::new(RichText::new(line).font(t.fonts.label.clone()).color(t.label)).wrap());
            }
            if let Some(note) = &v.skipped {
                dismissed = skipped_note(ui, note, v.skipped_why.as_deref(), &v.skipped_examples, &t);
            }
            if let Some(limit) = &v.hard_link_limit {
                egui::Frame::new().fill(t.warm_note).corner_radius(CornerRadius::same(5)).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(egui::Label::new(RichText::new(limit).size(13.0).color(t.warm_note_text)).wrap());
                });
            }
        }
        BandArea::Actions => {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    cmd = main_buttons(ui, None, m);
                });
            });
            // Under Start, as under the strip: "Saved to History".
            if let Some(note) = v.history_note().filter(|_| !m.running) {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    ui.label(RichText::new(note).font(t.fonts.label.clone()).color(t.label));
                });
            }
        }
        BandArea::Below => {}
    });
    (dismissed, cmd)
}

/// An item action asked for while the page is drawn.
pub(super) enum Ask {
    Act(actions::Verb, nav::Key),
    /// The link to the item's row in another add-on (Installed Apps).
    ShowOwner(nav::Key),
}

/// What the page knows of an item that decides its actions.
pub(super) struct Item {
    /// The row of another add-on that owns it (Installed Apps), when one does.
    pub(super) owner: Option<Owner>,
    /// It may be moved to the trash (not the scanned folder nor a drive).
    trashable: bool,
    /// What the system offers (the trash among them).
    pub(super) availability: Availability,
}

impl Item {
    /// No item behind the row: only the actions every item has.
    pub(super) fn none(availability: Availability) -> Self {
        Item { owner: None, trashable: false, availability }
    }
}

/// What the actions of the item at `path` depend on: who owns it among the
/// other add-ons that are on (cached), and whether it may go to the trash.
pub(super) fn item_info(links: &mut actions::Links, path: &Path, now: Instant, page: &PageContext, protected: &[PathBuf], availability: Availability) -> Item {
    Item { owner: links.get(path, now, |p| page.owner_of(p)), trashable: actions::trashable(path, protected), availability }
}

/// The item behind a path, asked for by its rows (see [`item_info`]).
pub(super) type Link<'a> = &'a mut dyn FnMut(&Path) -> Item;

/// The item actions (links in the panel, buttons in a context menu),
/// then the link to the item's row in another add-on when one owns it.
pub(super) fn item_actions(ui: &mut Ui, key: &nav::Key, item: &Item) -> Option<Ask> {
    item_actions_as(ui, key, item, |ui, words, _| ui.button(words))
}

/// [`item_actions`], each one drawn by `add` (told whether it is the
/// trash, which asks for confirmation before anything is moved).
fn item_actions_as(ui: &mut Ui, key: &nav::Key, item: &Item, mut add: impl FnMut(&mut Ui, &str, bool) -> egui::Response) -> Option<Ask> {
    let mut asked = None;
    for verb in actions::Verb::offered(item.trashable, item.availability) {
        if add(ui, verb.label(), verb == actions::Verb::MoveToTrash).clicked() {
            asked = Some(Ask::Act(verb, key.clone()));
        }
    }
    if let Some(o) = &item.owner {
        if add(ui, &tf("diskSpace.actions.seeIn", &[("item", &o.label), ("page", &o.page)]), false).clicked() {
            asked = Some(Ask::ShowOwner(key.clone()));
        }
    }
    asked
}

/// The chosen item's card, at the top of the side panel on the selection's
/// mint fill: "Selected", its name and size, what it holds (or its type),
/// where it is, and its actions; Move to trash asks first (the page's trash
/// confirmation), so it reads "…" and is drawn as a destructive button.
pub(super) fn selected_card(ui: &mut Ui, v: &View, key: &nav::Key, path: Option<&Path>, item: &Item, t: &Theme, asked: &mut Option<Ask>) {
    let chip = v.chip.as_ref().filter(|c| &c.key == key);
    let piece = v.pieces.iter().find(|p| &p.key == key);
    let named = chip.map(|c| (c.name.as_str(), c.bytes)).or_else(|| piece.map(|p| (p.label.as_str(), p.bytes)));
    egui::Frame::new().fill(t.selected).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.label(RichText::new(tr("diskSpace.page.selected")).font(t.fonts.label.clone()).color(t.selected_sub));
        if let Some((name, bytes)) = named {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(text::size(bytes)).font(t.fonts.figure_small.clone()).color(t.on_selected));
                    ui.add_space(10.0);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(name).font(FontId::new(15.0, theme::semibold())).color(t.on_selected)).truncate());
                    });
                });
            });
        }
        if let Some(c) = chip {
            ui.label(RichText::new(&c.detail).font(t.fonts.label.clone()).color(t.selected_sub));
        }
        if let Some(path) = path {
            ui.add(egui::Label::new(RichText::new(path.display().to_string()).font(t.fonts.label.clone()).color(t.soft)).wrap());
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(14.0, 8.0);
            let act = item_actions_as(ui, key, item, |ui, words, trash| if trash { destructive_button(ui, &format!("{words}\u{2026}"), true) } else { link_button(ui, words) });
            if let Some(a) = act {
                *asked = Some(a);
            }
        });
    });
}

/// The skipped-items note (the warm note, in the band): heading and count
/// once finished, the sentence, "See up to 8 examples" and Dismiss. True
/// when dismissed.
fn skipped_note(ui: &mut Ui, note: &text::Skipped, why: Option<&str>, examples: &[String], t: &Theme) -> bool {
    let mut dismissed = false;
    let open_id = ui.id().with("disk-space-skipped");
    let mut open = ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    egui::Frame::new().fill(t.warm_note).corner_radius(CornerRadius::same(5)).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        if note.heading.is_some() || note.count.is_some() {
            ui.horizontal(|ui| {
                if let Some(h) = &note.heading {
                    ui.label(RichText::new(h).size(13.0).color(t.warm_note_text).strong());
                }
                if let Some(c) = &note.count {
                    ui.label(RichText::new(c).size(13.0).color(t.warm_note_text));
                }
            });
        }
        ui.add(egui::Label::new(RichText::new(&note.sentence).size(13.0).color(t.warm_note_text)).wrap());
        if let Some(why) = why {
            ui.add(egui::Label::new(RichText::new(why).size(13.0).color(t.warm_note_text)).wrap());
        }
        let toggle = if open { tr("diskSpace.page.hideExamples").to_string() } else { tf("diskSpace.page.seeExamples", &[("count", &tree::EXAMPLES)]) };
        ui.horizontal(|ui| {
            if link_button(ui, &toggle).clicked() {
                open = !open;
            }
            ui.label(RichText::new("\u{00b7}").color(t.warm_note_text));
            dismissed = link_button(ui, tr("diskSpace.page.dismiss")).clicked();
        });
        if open {
            for path in examples {
                ui.add(egui::Label::new(RichText::new(path).size(12.0).monospace().color(t.warm_note_text)).truncate());
            }
            ui.label(RichText::new(tr(text::EXAMPLES_NOTE)).size(12.0).color(t.label));
        }
    });
    ui.data_mut(|d| d.insert_temp(open_id, open));
    dismissed
}
