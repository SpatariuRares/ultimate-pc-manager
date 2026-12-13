//! The page's layout in Design A (the prototype approved for #121): the
//! status band, which a job takes over while it runs; the search with the
//! scopes (search results, installed packages, bundles); the list of the
//! chosen scope, and the side panel with the selected entry or the job's
//! packages and output. Only how things are shown lives here: every button
//! sends the same [`Command`] as before.

use egui::{vec2, Align, Layout, RichText, Ui};

use crate::i18n::{t as tr, tf, tn};
use crate::platform::lock_state;
use crate::theme::Theme;
use crate::widgets::parts;
use crate::widgets::{
    display_font, key_values, note, note_text, output_box, row_button, search_field,
    table_line, tick, Col, Tone,
};

use super::batch::{self, Status};
use super::bundle::BundleView;
use super::installed::Listing;
use super::{busy_line, catalogs_text, search_text, Batch, Catalogs, Check, Column, Command, Install, PackageManager, Search, State, AGREEMENTS_NOTE};

/// The status band: readiness, repairs, the catalog update, a job.
mod band;
/// The side panel: a job's packages and output, or the entry picked.
mod panels;

/// The list the page shows under the search.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Scope {
    #[default]
    Results,
    Installed,
    Bundles,
}

/// The entry whose detail the side panel shows: a search result by
/// (catalog, id), an installed package by id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Result(String, String),
    Installed(String),
}

/// The kind of job asked for last: the one the band and the panel follow
/// once it ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Latest {
    #[default]
    None,
    Single,
    Series,
}

/// The page's own state: what it shows, never what it does.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub scope: Scope,
    pub pick: Option<Pick>,
    pub latest: Latest,
    /// The user moved on from the job that ended (picked or ticked an
    /// entry): the band and the panel go back to the page.
    pub moved_on: bool,
    /// Every up-to-date package shows, not only the first [`FOLDED`].
    pub show_all: bool,
}

impl View {
    /// Follows `command`: the scope it concerns comes to the front, and a
    /// job it starts is the one the band and the panel follow.
    pub fn follow(&mut self, command: &Command) {
        match command {
            Command::Search(_) => self.scope = Scope::Results,
            Command::ListInstalled => self.scope = Scope::Installed,
            Command::CreateBundle | Command::OpenBundle(_) => self.scope = Scope::Bundles,
            Command::Install(_) | Command::BuildAur(..) => self.started(Latest::Single),
            Command::InstallAll(_) | Command::InstallBundle | Command::RetryFailed | Command::Update(_) | Command::UpdateAll(_) | Command::ContinueInterrupted => {
                self.started(Latest::Series)
            }
            _ => {}
        }
    }

    fn started(&mut self, latest: Latest) {
        self.latest = latest;
        self.moved_on = false;
    }

    /// The user picked or ticked an entry.
    pub(super) fn picked(&mut self, pick: Pick) {
        self.pick = Some(pick);
        self.moved_on = true;
    }
}

/// How many up-to-date packages show before "Show all".
pub const FOLDED: usize = 8;

/// The width of the side panel.
const PANEL_WIDTH: f32 = 356.0;

/// The columns of the search results: tick, name, id, version, catalog, action.
const RESULT_COLS: [Col; 6] = [Col::Px(16.0), Col::Share(2.0), Col::Share(2.0), Col::Share(1.0), Col::Px(80.0), Col::Px(92.0)];

/// The columns of the installed packages: name, id, version, available, actions.
pub(super) const INSTALLED_COLS: [Col; 5] = [Col::Share(2.0), Col::Share(2.0), Col::Share(1.0), Col::Share(1.0), Col::Px(170.0)];

/// The columns of a bundle: tick, name, catalog, id or link, version, scope.
pub(super) const BUNDLE_COLS: [Col; 6] = [Col::Px(16.0), Col::Share(1.6), Col::Px(80.0), Col::Share(1.6), Col::Px(110.0), Col::Px(120.0)];

/// The job the band and the panel show.
#[derive(Clone, Copy)]
enum Job<'a> {
    Series(&'a Batch),
    Single(&'a Install),
    /// Waiting for the install queue (or another job's busy text).
    Waiting(&'a str),
}

/// The job to show: one running first, then one waiting for the install
/// queue (an uninstall shows in its list), then the last one asked for.
fn job<'a>(st: &'a State, view: &View) -> Option<Job<'a>> {
    let (series, single) = (st.batch.as_ref(), st.install.as_ref());
    if let Some(b) = series.filter(|b| !b.done) {
        return Some(Job::Series(b));
    }
    if let Some(i) = single.filter(|i| i.outcome.is_none()) {
        return Some(Job::Single(i));
    }
    let uninstalling = st.installed.removal.as_ref().is_some_and(|r| r.outcome.is_none());
    if let Some(busy) = st.busy.as_deref().filter(|_| !uninstalling) {
        return Some(Job::Waiting(busy));
    }
    if view.moved_on {
        return None;
    }
    match view.latest {
        Latest::Single => single.map(Job::Single).or(series.map(Job::Series)),
        _ => series.map(Job::Series).or(single.map(Job::Single)),
    }
}

/// A round dot of `color`, `size` across, centred on the line.
/// The review the page offers to confirm for `package`, which was not
/// started for `why`: only an AUR package stopped for review, with the
/// review asked for it.
pub(super) fn review_offer(package: &super::catalog::Found, why: &str) -> Option<super::aur::Review> {
    if package.catalog != super::aur::CATALOG {
        return None;
    }
    // Told apart by the PKGBUILD link it names, whatever the language.
    super::aur::pending_review(&package.id).filter(|r| why.contains(&r.pkgbuild_link()))
}

/// The confirmation of `review` for `package`: its PKGBUILD and page, what
/// building does, and the one button that builds it (`enabled` when no
/// other job runs).
fn review_confirmation(ui: &mut Ui, pal: &Theme, package: &super::catalog::Found, review: &super::aur::Review, enabled: bool, asked: &mut Vec<Command>) {
    ui.horizontal_wrapped(|ui| {
        ui.hyperlink_to(RichText::new(tr("packageManager.aur.readPkgbuild")).size(12.5), review.pkgbuild_link());
        ui.hyperlink_to(RichText::new(tr("packageManager.aur.page")).size(12.5), review.page_link());
    });
    ui.add(
        egui::Label::new(
            RichText::new(tf("packageManager.aur.reviewDetail", &[("version", &review.version), ("changed", &review.last_modified)]))
            .size(12.0)
            .color(pal.label),
        )
        .wrap(),
    );
    if crate::widgets::parts::outline_button(ui, &review.confirm_label(), enabled).clicked() {
        asked.push(Command::BuildAur(package.clone(), review.clone()));
    }
}

fn dot(ui: &mut Ui, color: egui::Color32, size: f32) {
    // As tall as the band's headline, so that the dot sits on its middle.
    let (r, _) = ui.allocate_exact_size(vec2(size + 2.0, 27.0), egui::Sense::hover());
    ui.painter().circle_filled(r.center(), size / 2.0, color);
}

/// The band's headline, in the theme's band title face.
fn headline(ui: &mut Ui, pal: &Theme, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).font(pal.fonts.band_title.clone()).color(pal.text)).wrap());
}

/// Design A's status band (the frame of [`parts::StatusBand`]) holding
/// what the page draws in it: its headline, lines and actions.
fn band<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = crate::theme::of_ui(ui);
    egui::Frame::new()
        .fill(t.band)
        .stroke(egui::Stroke::new(1.0, t.line))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(22, 18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A spinner before the band's headline.
fn busy_headline(ui: &mut Ui, pal: &Theme, text: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.spinner();
        headline(ui, pal, text);
    });
}

/// A line of the band under its headline.
fn band_line(ui: &mut Ui, color: egui::Color32, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(13.0).color(color)).wrap());
}

/// The colour of a package's status in a series.
fn status_color(status: &Status, pal: &Theme) -> egui::Color32 {
    match status {
        Status::Ok => pal.green,
        Status::OkRestart => pal.amber,
        Status::Failed(_) => pal.red,
        Status::Running | Status::Manual(_) => pal.link,
        Status::Pending | Status::Skipped(_) | Status::Cancelled | Status::NotStarted(_) => pal.label,
    }
}

/// A status in words split into its word and its reason ("Failed" and
/// "exit code 1603"); the reason is empty when there is none.
fn status_parts(text: &str) -> (&str, &str) {
    text.split_once(": ").unwrap_or((text, ""))
}

/// The headline of a series that ended: how many of its packages were done,
/// failed and not started.
fn series_headline(b: &Batch) -> String {
    let count = |pick: fn(&Status) -> bool| b.items.iter().filter(|i| pick(&i.status)).count();
    let done = count(|s| matches!(s, Status::Ok | Status::OkRestart));
    let total = b.items.len();
    let mut text = match b.kind {
        super::batch::Kind::Install => tf("packageManager.series.headlineInstall", &[("done", &done), ("total", &total)]),
        super::batch::Kind::Update => tf("packageManager.series.headlineUpdate", &[("done", &done), ("total", &total)]),
    };
    let failed = count(|s| matches!(s, Status::Failed(_)));
    let not_started = count(|s| matches!(s, Status::NotStarted(_)));
    if failed > 0 {
        text.push_str(&tf("packageManager.series.failed", &[("count", &failed)]));
    }
    if not_started > 0 {
        text.push_str(&tf("packageManager.series.notStarted", &[("count", &not_started)]));
    }
    text
}

impl PackageManager {
    /// The whole page: the offer to continue an interrupted run, the band,
    /// the install queue held by another add-on, then (once winget is
    /// ready) the search, the scopes, the list and the side panel.
    pub(super) fn draw_page(&mut self, ui: &mut Ui, st: &State) {
        let ready = self.context.is_some() && matches!(&st.check, Check::Known(r) if r.is_ready());
        let job = job(st, &self.view);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            self.draw_interrupted(ui, st);
            self.draw_band(ui, st, job);
            self.draw_queue(ui);
            if ready {
                if self.prefs.accept_agreements && !self.prefs.agreements_noted {
                    note(ui, Tone::Neutral, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(tr(AGREEMENTS_NOTE)).size(13.0));
                            ui.label(RichText::new(tr("packageManager.notice.agreementsShown")).size(13.0).color(crate::theme::of_ui(ui).label));
                        });
                    });
                }
                self.draw_toolbar(ui, st);
            } else {
                note_text(ui, Tone::Neutral, &waiting_note(st.sources.primary().name()));
            }
            ui.add_space(2.0);
        });
        if !ready {
            // A job that outlives the add-on still shows what it does.
            if let Some(job) = job {
                egui::ScrollArea::vertical().id_salt("package-manager-job").show(ui, |ui| {
                    parts::panel(ui, |ui| self.draw_job_panel(ui, st, job));
                });
            }
            return;
        }
        // The list on the left, the side panel on the right, each scrolling.
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, egui::Sense::hover());
        let side_w = PANEL_WIDTH.min(area.width() * 0.4);
        let list_rect = egui::Rect::from_min_max(area.min, egui::pos2(area.right() - side_w - 16.0, area.bottom()));
        let side_rect = egui::Rect::from_min_max(egui::pos2(area.right() - side_w, area.top()), area.max);
        let mut side_ui = ui.new_child(egui::UiBuilder::new().max_rect(side_rect));
        egui::ScrollArea::vertical().id_salt("package-manager-panel-scroll").show(&mut side_ui, |ui| {
            parts::panel(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                match job {
                    Some(job) => self.draw_job_panel(ui, st, job),
                    None => self.draw_pick_panel(ui, st),
                }
            });
        });
        let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list_rect));
        egui::ScrollArea::vertical().id_salt("package-manager-list").auto_shrink([false, false]).show(&mut list_ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            match self.view.scope {
                Scope::Results => self.draw_results(ui, st),
                Scope::Installed => self.draw_installed(ui, st),
                Scope::Bundles => self.draw_bundle(ui, st),
            }
        });
    }

    /// The search box (Enter searches) and the scopes with their counts.
    fn draw_toolbar(&mut self, ui: &mut Ui, st: &State) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let width = (ui.available_width() - 470.0).clamp(240.0, 560.0);
            let edit = search_field(ui, &mut self.query, tr("packageManager.search.hint"), width);
            if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                lock_state(&self.commands).push(Command::Search(self.query.clone()));
                ui.ctx().request_repaint();
            }
            let results = match &st.search {
                Search::Found { packages, .. } => packages.len(),
                _ => 0,
            };
            // The updates waiting, in amber, else how many are installed.
            let updates = st.installed.updates().len();
            let installed = match &st.installed.listing {
                Listing::Read { .. } if updates > 0 => updates,
                Listing::Read { packages, .. } => packages.len(),
                _ => 0,
            };
            let bundle = usize::from(matches!(&st.bundle, Some(BundleView::Draft { .. } | BundleView::Opened { .. })));
            let items = [(Scope::Results, tr("packageManager.scopes.results"), results), (Scope::Installed, tr("packageManager.scopes.installed"), installed), (Scope::Bundles, tr("packageManager.scopes.bundles"), bundle)];
            let mut group = parts::ScopeGroup::new(self.view.scope, &items);
            if updates > 0 {
                group = group.alert(Scope::Installed);
            }
            if let Some(scope) = group.show(ui).clicked {
                self.view.scope = scope;
            }
        });
    }

    /// The search results: the tick of each (for "Install selected"), its
    /// name, id, version and catalog, and its Install button or its
    /// "Installed" mark. A heading sorts.
    fn draw_results(&mut self, ui: &mut Ui, st: &State) {
        let pal = crate::theme::of_ui(ui);
        let text = search_text(&st.search);
        let packages = match &st.search {
            Search::NotSearched => return note_text(ui, Tone::Neutral, tr("packageManager.search.prompt")),
            Search::Searching(_) => return busy_line(ui, &text.unwrap_or_default()),
            Search::Failed(_) => return note_text(ui, Tone::Bad, &text.unwrap_or_default()),
            Search::Found { packages, .. } if packages.is_empty() => return note_text(ui, Tone::Neutral, &text.unwrap_or_default()),
            Search::Found { packages, .. } => packages,
        };
        let installing = st.busy.is_some();
        // Only results still shown stay ticked.
        self.selected.retain(|(c, id)| packages.iter().any(|p| !p.installed && &p.catalog == c && &p.id == id));
        let ticked: Vec<_> = packages.iter().filter(|p| self.selected.iter().any(|(c, id)| &p.catalog == c && &p.id == id)).cloned().collect();
        let mut asked = Vec::new();
        list_bar(ui, &pal, |ui| {
            ui.label(RichText::new(tr("packageManager.search.tickNote")).size(12.0).color(pal.label));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if crate::widgets::parts::primary_button(ui, &tf("packageManager.installSelected", &[("count", &ticked.len())]), !installing && !ticked.is_empty()).clicked() {
                    asked.push(Command::InstallAll(ticked.clone()));
                    self.selected.clear();
                }
            });
        });
        table_line(ui, &RESULT_COLS, 26.0, true, false, |i, ui| {
            let column = match i {
                1 => Column::Name,
                2 => Column::Id,
                3 => Column::Version,
                4 => Column::Catalog,
                _ => return,
            };
            let sorted = self.prefs.sort == Some(column);
            let color = if sorted { pal.text } else { pal.label };
            // Room after the words for the sort mark.
            let words = if sorted { format!("{}    ", column.heading()) } else { column.heading().to_string() };
            let resp = ui.add(egui::Button::new(RichText::new(words).size(12.0).color(color)).frame(false));
            if sorted {
                let at = egui::pos2(resp.rect.right() - 9.0, resp.rect.center().y);
                crate::widgets::parts::sort_mark(ui.painter(), at, self.prefs.sort_desc);
            }
            if resp.clicked() {
                asked.push(Command::Sort(column));
            }
        });
        let mut picked = None;
        for p in packages {
            let key = (p.catalog.clone(), p.id.clone());
            let selected = self.view.pick == Some(Pick::Result(key.0.clone(), key.1.clone()));
            let row = table_line(ui, &RESULT_COLS, 32.0, false, selected, |i, ui| match i {
                0 => {
                    let mut tick_on = self.selected.contains(&key);
                    if ui.add_enabled(!p.installed, egui::Checkbox::without_text(&mut tick_on)).changed() {
                        if tick_on {
                            self.selected.push(key.clone());
                        } else {
                            self.selected.retain(|k| *k != key);
                        }
                        picked = Some(Pick::Result(key.0.clone(), key.1.clone()));
                    }
                }
                1 => cell_text(ui, &p.name, pal.text, false),
                2 => cell_text(ui, &p.id, pal.label, true),
                3 => cell_text(ui, &p.version, pal.text, false),
                4 => cell_text(ui, &p.origin(), pal.label, false),
                _ => {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if p.installed {
                            ui.label(RichText::new(tr("packageManager.result.installed")).size(12.0).color(pal.green));
                            let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), egui::Sense::hover());
                            tick(ui.painter(), r.center());
                        } else if row_button(ui, tr("packageManager.result.install"), !installing).clicked() {
                            asked.push(Command::Install(p.clone()));
                        }
                    });
                }
            });
            if row.clicked() {
                picked = Some(Pick::Result(key.0.clone(), key.1.clone()));
            }
        }
        if let Some(pick) = picked {
            self.view.picked(pick);
        }
        if let Some(note) = text {
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(note).size(12.0).color(pal.label)).wrap());
        }
        self.ask(ui, asked);
    }

    /// Sends what the user asked for this frame.
    pub(super) fn ask(&mut self, ui: &Ui, asked: Vec<Command>) {
        if !asked.is_empty() {
            lock_state(&self.commands).extend(asked);
            ui.ctx().request_repaint();
        }
    }
}

/// A cell's text in `color`, cut with "…" to the column (monospaced for
/// ids).
pub(super) fn cell_text(ui: &mut Ui, text: &str, color: egui::Color32, mono: bool) {
    let mut t = RichText::new(text).color(color);
    if mono {
        t = t.monospace().size(12.0);
    }
    ui.add(egui::Label::new(t).truncate());
}

/// The bar above a list: a line of words and the list's main action.
pub(super) fn list_bar(ui: &mut Ui, pal: &Theme, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new().fill(pal.panel).stroke(egui::Stroke::new(1.0, pal.line)).corner_radius(egui::CornerRadius::same(5)).inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(add);
    });
}

/// Under the band until the source is ready: what appears then, and when.
pub(super) fn waiting_note(source: &str) -> String {
    tf("packageManager.waitingNote", &[("source", &source)])
}

#[cfg(test)]
mod tests;
