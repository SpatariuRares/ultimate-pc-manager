//! The Disk Space page as drawn: toolbar, status strip, side panel
//! (drive cards, File Type legend, largest folders, the chosen item,
//! History) and main column (canvas, the group's list), with the status
//! band above both, in the theme's tokens and Design A's shared parts
//! (#91, #129). The canvas and the LED bar stay dark in both themes.
//! Drawing only: what it shows comes from [`View`], what it asks for goes
//! back through [`Command`] and the add-on's methods.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{vec2, Align, Align2, Color32, CornerRadius, FontId, Galley, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui};

use super::kind::Category;
use super::phase::Phase;
use super::target::{self, Plan, Target};
use super::{actions, canvas, history, item_of, nav, text, tree, Command, DiskSpace, Done, Drawing, Group, Menu, View};
use crate::availability::Availability;
use crate::i18n::{t as tr, tf, tn};
use crate::platform::{Owner, PageContext};
use crate::sampler::DiskRow;
use crate::theme::{self, Theme};
use crate::widgets::parts::{destructive_button, link_button, outline_button, primary_button, row_fill, section_title, BandArea, Mark, SidePanel, StatusBand};
use crate::widgets::{fit_path, fmt_bytes, level_bar, rgb};

mod lists;
mod panels;

use lists::*;
use panels::*;

/// The side panel's width.
const SIDE_WIDTH: f32 = 330.0;
/// Below this page width the side panel moves under the main column.
const NARROW: f32 = 800.0;

impl DiskSpace {
    /// Draws the page (the add-on's `ui`).
    pub(super) fn draw_page(&mut self, ui: &mut Ui, page: &mut PageContext) {
        self.page_seen();
        let disks = &page.sample.disks;
        // Never offered the trash: the scanned folder and the drives' roots.
        self.protected = disks.iter().map(|d| PathBuf::from(&d.mount)).chain(self.view().root.map(PathBuf::from)).collect();
        let t = theme::of_ui(ui);
        if self.target.is_none() {
            self.target = disks.first().map(|d| Target::Drive(d.mount.clone()));
        }
        self.show_last_of_target();
        let v = self.view();
        if v.phase.active() || self.working() {
            ui.ctx().request_repaint_after(Duration::from_millis(200));
        }
        // The drives are listed again by the sampler, so a drive plugged in
        // or out shows up here; a chosen drive that is gone cannot start.
        let plan = self.target.as_ref().map(|t| t.plan(disks));
        let ready = plan.clone().and_then(Result::ok);
        let m = self.menu(disks);
        let now = Instant::now();
        // An item action asked for in the band, the panel or a context
        // menu, carried out once the page is drawn.
        let mut asked: Option<Ask> = None;
        // With results, the band leads the page and holds the main button;
        // before them the main button sits in the toolbar.
        let banded = v.root.is_some();
        let mut cmd = None;
        if banded {
            let (dismissed, c) = self.band(ui, page, &v, &m, now, &mut asked);
            if dismissed {
                self.dismiss_skipped();
            }
            cmd = c;
            ui.add_space(12.0);
        }
        // A toolbar command, carried out once the toolbar is drawn.
        let cmd = self.toolbar(ui, disks, &m, !banded).or(cmd);
        // The note under the toolbar: why Start is off, or that nothing
        // was measured yet.
        if let Some(Err(why)) = &plan {
            ui.label(RichText::new(why).size(12.0).color(t.red));
        } else if v.root.is_none() && v.running.is_none() && ready.is_some() {
            ui.label(RichText::new(tr("diskSpace.page.nothingYet")).size(12.0).color(t.label));
        }
        ui.add_space(6.0);
        if let Some(c) = cmd {
            self.command(c, disks);
        }
        self.stop_dialog(ui);
        self.clear_dialog(ui);
        self.trash_dialog(ui, page);

        status_strip(ui, &v, &t);

        let mut history_click = HistoryClick::None;
        let page_ref = &*page;

        if ui.available_width() < NARROW {
            // A narrow window: the side panel follows the main column.
            egui::ScrollArea::vertical().id_salt("disk-space-narrow-scroll").auto_shrink([false, false]).show(ui, |ui| {
                self.main_column(ui, page_ref, &v, ready, now, &t, &mut asked);
                ui.add_space(14.0);
                panel_frame(&t).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    history_click = self.side_panel(ui, page_ref, &v, now, &t, &mut asked);
                });
            });
        } else {
            // Side panel, in the prototype's order: the Selected card,
            // drive card, File Type, Largest Folders, History.
            egui::SidePanel::right("disk-space-side")
                .resizable(false)
                .show_separator_line(false)
                .exact_width(SIDE_WIDTH)
                .frame(egui::Frame::NONE)
                .show_inside(ui, |ui| {
                    SidePanel::new("disk-space-side-scroll").show(ui, Some(()), |ui, ()| {
                        history_click = self.side_panel(ui, page_ref, &v, now, &t, &mut asked);
                    });
                });
            egui::CentralPanel::default().frame(egui::Frame::NONE.inner_margin(Margin { right: 18, ..Default::default() })).show_inside(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("disk-space-main-scroll").auto_shrink([false, false]).show(ui, |ui| {
                    self.main_column(ui, page_ref, &v, ready, now, &t, &mut asked);
                });
            });
        }
        match history_click {
            HistoryClick::Open(id) => self.open_saved(&id),
            HistoryClick::Clear => self.ask_clear(),
            HistoryClick::None => {}
        }
        match asked {
            Some(Ask::Act(verb, key)) => self.act(verb, &key, page),
            Some(Ask::ShowOwner(key)) => self.show_owner(&key, page),
            None => {}
        }
    }

    /// The status band with the main button; gives whether the
    /// skipped-items note was dismissed and the command clicked.
    fn band(&mut self, ui: &mut Ui, page: &PageContext, v: &View, m: &Menu, now: Instant, asked: &mut Option<Ask>) -> (bool, Option<Command>) {
        let availability = self.availability();
        let (links, protected) = (&mut self.links, &self.protected);
        let mut link = |p: &Path| item_info(links, p, now, page, protected, availability);
        status_band(ui, v, m, &mut link, asked)
    }

    /// The main column: canvas (or the veil), the group's list.
    #[allow(clippy::too_many_arguments)]
    fn main_column(&mut self, ui: &mut Ui, page: &PageContext, v: &View, ready: Option<Plan>, now: Instant, t: &Theme, asked: &mut Option<Ask>) {
        ui.spacing_mut().item_spacing.y = 6.0;
        if v.root.is_some() {
            let availability = self.availability();
            let selected = self.selected();
            let (state, links, protected) = (&self.state, &mut self.links, &self.protected);
            let mut menu = |ui: &mut Ui, key: &nav::Key| {
                let item = match item_of(state, key) {
                    Some(p) => item_info(links, &p, now, page, protected, availability),
                    None => Item::none(availability),
                };
                if let Some(a) = item_actions(ui, key, &item) {
                    *asked = Some(a);
                    ui.close();
                }
            };
            let moved = self.canvas.show(ui, v, self.drawing, selected.as_ref(), &mut menu);
            if let Some(m) = moved {
                self.navigate(m);
            }
            // The chip's click or Enter: the same action as the lists'.
            if let Some((verb, key)) = self.canvas.take_action() {
                *asked = Some(Ask::Act(verb, key));
            }
            let n = self.list_length();
            let selected = self.selected();
            let (links, protected) = (&mut self.links, &self.protected);
            let mut link = |p: &Path| item_info(links, p, now, page, protected, availability);
            grouped_list(ui, v, self.group, n, selected.as_ref(), t, &mut link, asked);
        } else if let (None, Some(t), Some(plan)) = (&v.running, self.target.clone(), ready) {
            // The veil before the first scan: clicked, or Enter/Space
            // once Tab gave it the focus, it starts the scan.
            if canvas::veil(ui, &tf("diskSpace.page.veil", &[("name", &t.shown_name())])) {
                self.measure(&t, plan);
            }
        }
    }

    /// The side panel's content; gives what was clicked in History.
    fn side_panel(&mut self, ui: &mut Ui, page: &PageContext, v: &View, now: Instant, t: &Theme, asked: &mut Option<Ask>) -> HistoryClick {
        ui.spacing_mut().item_spacing.y = 4.0;
        let selected = self.selected();
        let availability = self.availability();
        // The chosen item leads the panel, with its actions.
        if let Some(key) = &selected {
            let path = item_of(&self.state, key);
            let item = match &path {
                Some(p) => item_info(&mut self.links, p, now, page, &self.protected, availability),
                None => Item::none(availability),
            };
            selected_card(ui, v, key, path.as_deref(), &item, t, asked);
            ui.add_space(14.0);
        }
        let cards = self.target.as_ref().map(|t| t.drives(&page.sample.disks)).unwrap_or_default();
        drive_cards(ui, &cards, rgb(page.settings.disk_color), t);
        if !cards.is_empty() {
            rule(ui, t);
        }
        legend(ui, v, t);
        rule(ui, t);
        section_title(ui, &tn("diskSpace.page.largestFolders", self.list_length() as u64, &[]));
        let mut picked = None;
        {
            let (links, protected) = (&mut self.links, &self.protected);
            let mut link = |p: &Path| item_info(links, p, now, page, protected, availability);
            if v.root.is_none() {
                ui.label(RichText::new(tr("diskSpace.page.nothingYet")).size(13.0).color(t.label));
            }
            for (path, bytes) in &v.folders {
                let key = nav::Key::Folder(PathBuf::from(path));
                let on = selected.as_ref() == Some(&key);
                let cells = Cells { size: text::size(*bytes), size_width: 58.0, text: path, path: true, ..Cells::default() };
                if item_row(ui, &cells, key.clone(), on, t, &mut link, asked) {
                    picked = Some(key);
                }
            }
            if !v.folders.is_empty() {
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(tr("diskSpace.page.clickSelects")).font(t.fonts.label.clone()).color(t.label)).wrap());
            }
        }
        if let Some(key) = picked {
            self.navigate(nav::Move::Select(Some(key)));
        }
        rule(ui, t);
        history_section(ui, self, v.running.is_some(), t)
    }

    /// The toolbar: target / Group / View drop-downs; with `buttons`, the
    /// target and the main button (Start, or Pause/Resume and Stop) on the
    /// right. Gives the command clicked.
    fn toolbar(&mut self, ui: &mut Ui, disks: &[DiskRow], m: &Menu, buttons: bool) -> Option<Command> {
        let mut cmd: Option<Command> = None;
        let wide = ui.available_width() >= 900.0;
        ui.horizontal(|ui| {
            ui.set_min_height(30.0);
            let mut picked = self.target.clone();
            let shown = self.target.as_ref().map_or(tr("diskSpace.page.noDrive"), Target::shown_name).to_string();
            let mut choose = false;
            ui.scope(|ui| {
                ui.set_max_width(240.0);
                egui::ComboBox::from_id_salt("disk-space-target").selected_text(shown).truncate().show_ui(ui, |ui| {
                    for t in target::choices(disks) {
                        let label = t.label(disks);
                        ui.selectable_value(&mut picked, Some(t), label);
                    }
                    choose = ui.selectable_label(false, tr("diskSpace.menu.chooseFolder")).clicked();
                });
            });
            if choose {
                picked = self.pick_folder().or(picked);
            }
            if picked != self.target {
                cmd = picked.map(Command::Target);
            }
            egui::ComboBox::from_id_salt("disk-space-group").selected_text(tf("diskSpace.page.groupBy", &[("name", &self.group.label())])).show_ui(ui, |ui| {
                for g in Group::ALL {
                    ui.selectable_value(&mut self.group, g, g.label());
                }
            });
            egui::ComboBox::from_id_salt("disk-space-view").selected_text(tf("diskSpace.page.viewAs", &[("name", &self.drawing.label())])).show_ui(ui, |ui| {
                for d in Drawing::ALL {
                    ui.selectable_value(&mut self.drawing, d, d.label());
                }
            });
            if wide && buttons {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(c) = main_buttons(ui, self.target.as_ref(), m) {
                        cmd = Some(c);
                    }
                });
            }
        });
        if !wide && buttons {
            // A narrow page: the main button gets a row of its own.
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(c) = main_buttons(ui, self.target.as_ref(), m) {
                        cmd = Some(c);
                    }
                });
            });
        }
        cmd
    }
}

/// The mark before the band's headline for a scan in `phase`: the one
/// spinner while measuring, a mint dot once finished, an amber one while
/// it pauses or stops (or was stopped), nothing before a scan.
pub(super) fn status_mark(phase: Phase, t: &Theme) -> Mark {
    match phase {
        Phase::Idle => Mark::None,
        Phase::Running => Mark::Busy,
        Phase::Finished => Mark::Dot(t.green),
        Phase::PausePending | Phase::Paused | Phase::Stopping | Phase::Stopped => Mark::Dot(t.amber),
    }
}

/// The dot before the status strip's phase word: the band's dot (see
/// [`status_mark`]); none while measuring, the band already spins.
pub(super) fn strip_dot(phase: Phase, t: &Theme) -> Option<Color32> {
    match status_mark(phase, t) {
        Mark::Dot(c) => Some(c),
        Mark::None | Mark::Busy | Mark::Tick => None,
    }
}
