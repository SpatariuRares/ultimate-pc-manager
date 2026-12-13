//! The Installed Apps page, design A ("updates first", see the Installed
//! Apps page redesign canvas): a status band that answers "are my apps up
//! to date?" and splits the updates by use (apps opened in the last six
//! months, tools and parts of other programs, apps not opened for six
//! months, where uninstalling may beat updating), the list, and a side
//! panel with installed and offered versions side by side. Where the disk
//! space goes belongs to the Disk Space page.

use std::collections::BTreeSet;

use egui::{vec2, Align, Align2, Color32, CornerRadius, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui};

use super::apps::{self, App, Hub, Source};
use super::words::WORDS;
use crate::availability::SystemFacility;
use crate::i18n::{t as tr, tf, tn};
use crate::page_perf::{display, fit};
use crate::platform::{csv_field, AddonContext};
use crate::theme::{self, Theme};
use crate::widgets::parts::{self, BandArea, Mark, StatusBand};
use crate::widgets::{long_date, separator, short_time, split_version, tick};

/// The group of apps listed: the Updates, All apps and Store apps
/// buttons (saved as "group").
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ListGroup {
    Updates,
    All,
    Store,
}

/// The column the list is sorted by (saved as "sort").
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sort {
    #[default]
    Name,
    Version,
    Size,
    LastUsed,
}

impl Sort {
    /// The direction a heading starts in when first clicked: names and
    /// versions A to Z, size and last opened biggest and newest first.
    fn starts_descending(self) -> bool {
        matches!(self, Sort::Size | Sort::LastUsed)
    }
}

/// The column the list is sorted by and which way it runs. Saved as
/// "sort" (the column) and "sortDesc", which is left out while the column
/// runs its own way, so settings saved before the direction was load with
/// that column's own direction.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, serde::Deserialize, serde::Serialize)]
#[serde(from = "SavedSort", into = "SavedSort")]
pub struct SortOrder {
    pub column: Sort,
    /// Biggest, newest or Z first.
    pub desc: bool,
}

/// [`SortOrder`] as saved.
#[derive(Clone, Copy, Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
struct SavedSort {
    #[serde(rename = "sort", skip_serializing_if = "crate::addons::is_default")]
    column: Sort,
    #[serde(rename = "sortDesc", skip_serializing_if = "Option::is_none")]
    desc: Option<bool>,
}

impl From<SavedSort> for SortOrder {
    fn from(s: SavedSort) -> Self {
        SortOrder { column: s.column, desc: s.desc.unwrap_or(s.column.starts_descending()) }
    }
}

impl From<SortOrder> for SavedSort {
    fn from(s: SortOrder) -> Self {
        SavedSort { column: s.column, desc: (s.desc != s.column.starts_descending()).then_some(s.desc) }
    }
}

/// Compares two versions by their numeric parts, so "3.10.0" comes after
/// "3.9.2". Versions that do not start with a number come after those that
/// do, and a missing version comes after both.
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let parts = |v: &str| -> Vec<String> { v.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()).map(str::to_lowercase).collect() };
    let rank = |p: &[String]| match p.first() {
        None => 2,
        Some(f) if f.chars().all(|c| c.is_ascii_digit()) => 0,
        Some(_) => 1,
    };
    let (pa, pb) = (parts(a), parts(b));
    rank(&pa).cmp(&rank(&pb)).then_with(|| {
        for (x, y) in pa.iter().zip(&pb) {
            let o = match (x.parse::<u128>(), y.parse::<u128>()) {
                (Ok(n), Ok(m)) => n.cmp(&m),
                (Ok(_), Err(_)) => Ordering::Less,
                (Err(_), Ok(_)) => Ordering::Greater,
                (Err(_), Err(_)) => x.cmp(y),
            };
            if o != Ordering::Equal {
                return o;
            }
        }
        pa.len().cmp(&pb.len())
    })
}

/// Orders the listed apps by a column. A missing version stays at the
/// bottom whichever way the Version column runs.
pub fn sort_shown(apps: &mut [&App], sort: Sort, desc: bool) {
    apps.sort_by(|a, b| {
        if sort == Sort::Version {
            let (ea, eb) = (a.version.trim().is_empty(), b.version.trim().is_empty());
            if ea || eb {
                return ea.cmp(&eb);
            }
        }
        let o = match sort {
            Sort::Name => display_name(&a.name, &a.version).to_lowercase().cmp(&display_name(&b.name, &b.version).to_lowercase()),
            Sort::Version => compare_versions(&a.version, &b.version),
            Sort::Size => a.size().cmp(&b.size()),
            Sort::LastUsed => a.last_used.cmp(&b.last_used),
        };
        if desc { o.reverse() } else { o }
    });
}

/// The three kinds of update the band and the list tell apart.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    /// Opened in the last six months.
    Recent,
    /// Not opened for over six months: uninstalling may beat updating.
    Unused,
    /// Never seen opened from Start: tools and parts of other programs.
    Tools,
}

/// What the page remembers between frames.
#[derive(Default)]
pub struct AppsUi {
    /// None: Updates when there are updates, else All apps.
    pub list_group: Option<ListGroup>,
    pub sort: SortOrder,
    pub search: String,
    /// Ticked apps, by key.
    pub checked: BTreeSet<String>,
    pub selected: Option<String>,
    pub confirm_uninstall: Option<Vec<String>>,
    pub confirm_update: Option<Vec<String>>,
    pub show_all_recent: bool,
    pub show_tools: bool,
    pub scroll_to_group: Option<Group>,
    /// Height of the tallest card in the status band, so all match.
    pub card_h: f32,
    pub started: bool,
}

impl AppsUi {
    /// Sorts by a column heading: a new column starts in its natural
    /// direction, the active one flips.
    pub fn click_heading(&mut self, column: Sort) {
        if self.sort.column == column {
            self.sort.desc = !self.sort.desc;
        } else {
            self.sort = SortOrder { column, desc: column.starts_descending() };
        }
    }

    /// Selects app `key`'s row and clears what would hide it (search,
    /// list group, the tools filter).
    pub fn reveal(&mut self, key: String) {
        self.selected = Some(key);
        self.search.clear();
        self.list_group = Some(ListGroup::All);
        self.show_tools = true;
    }
}


/// Apps not opened for this long count as unused.
const UNUSED_DAYS: i64 = 180;
/// Rows of the "recent" group shown before "Show N more".
const RECENT_ROWS: usize = 5;

fn text(size: f32) -> FontId {
    FontId::proportional(size)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub fn fmt_size(b: u64) -> String {
    if b == 0 {
        return String::new();
    }
    let mut v = b as f64;
    let mut unit = "B";
    for u in ["KB", "MB", "GB", "TB"] {
        if v < 1024.0 {
            break;
        }
        v /= 1024.0;
        unit = u;
    }
    if unit == "B" { format!("{v:.0} B") } else { format!("{v:.1} {unit}") }
}

/// How strongly to shade a Size cell, 0.0 to 1.0: the app's share of the
/// largest app shown. No size, no shade.
pub fn size_shade(size: u64, largest: u64) -> f32 {
    if size == 0 || largest == 0 {
        return 0.0;
    }
    (size as f64 / largest as f64).min(1.0) as f32
}

/// "Today", "Yesterday", "12 days ago", "5 months ago", "2 years ago".
pub fn ago(secs: i64, now: i64) -> String {
    match (now - secs).max(0) / 86_400 {
        0 => tr("installedApps.page.ago.today").into(),
        1 => tr("installedApps.page.ago.yesterday").into(),
        _ => tf("installedApps.page.ago.ago", &[("span", &span(secs, now))]),
    }
}

/// How long ago, from two days on: "12 days", "5 months", "2 years".
fn span(secs: i64, now: i64) -> String {
    let days = (now - secs).max(0) / 86_400;
    match days {
        d if d <= 44 => tn("installedApps.page.ago.days", days as u64, &[]),
        45..=729 => tn("installedApps.page.ago.months", ((days + 15) / 30) as u64, &[]),
        _ => tn("installedApps.page.ago.years", (days / 365) as u64, &[]),
    }
}

fn unused(a: &App, now: i64) -> bool {
    a.last_used.is_some_and(|t| now - t > UNUSED_DAYS * 86_400)
}

pub fn group_of(a: &App, now: i64) -> Group {
    match a.last_used {
        None => Group::Tools,
        Some(_) if unused(a, now) => Group::Unused,
        Some(_) => Group::Recent,
    }
}

/// The name without the version many installers append to it:
/// "Audacity 3.7.8" → "Audacity", "LocalSend versione 1.17.0" → "LocalSend".
pub fn display_name(name: &str, version: &str) -> String {
    let n = name.trim();
    let v = version.trim();
    if !v.is_empty() && n.len() > v.len() + 1 {
        for suffix in [format!(" {v}"), format!(" v{v}"), format!(" - {v}")] {
            if let Some(s) = n.strip_suffix(suffix.as_str()) {
                let s = s.trim_end();
                let s = s.strip_suffix(" versione").or_else(|| s.strip_suffix(" version")).unwrap_or(s);
                return s.trim_end().to_string();
            }
        }
    }
    n.to_string()
}

/// The name for a sentence: no version and no "(Python 3.13.5 64-bit)".
fn short_name(name: &str, version: &str) -> String {
    let n = display_name(name, version);
    match n.find(" (") {
        Some(i) if i > 0 => n[..i].to_string(),
        _ => n,
    }
}

/// "4.0.2.263060742" → "4.0.2" for a button; short versions stay whole.
fn short_version(v: &str) -> String {
    let parts: Vec<&str> = v.split('.').collect();
    if parts.len() > 3 && parts[3].len() > 4 {
        parts[..3].join(".")
    } else {
        v.to_string()
    }
}

/// "A, B, C and 4 more".
fn name_list(names: &[String], show: usize) -> String {
    match names.len() {
        0 => String::new(),
        n if n <= show => match n {
            1 => names[0].clone(),
            _ => tf("installedApps.page.names.last", &[("names", &names[..n - 1].join(", ")), ("last", &names[n - 1])]),
        },
        n => tf("installedApps.page.names.more", &[("names", &names[..show].join(", ")), ("count", &(n - show))]),
    }
}

/// What the app list says besides its rows: a title and a detail line.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ListNote {
    /// Above the rows, which are from the last read.
    Above(&'static str, &'static str),
    /// In place of the rows: there are none to show.
    Instead(&'static str, Option<&'static str>),
}

/// What the list says while `shown` apps are listed. `total` counts every
/// app the system reported, before the group and the search; `no_source`:
/// the system found no source of software to read.
fn list_note(listing: bool, shown: usize, total: usize, search: &str, group: ListGroup, no_source: bool) -> Option<ListNote> {
    let (scanning, reading) = (tr("installedApps.page.list.scanning"), tr("installedApps.page.list.reading"));
    let note = if listing {
        if shown > 0 {
            ListNote::Above(scanning, reading)
        } else {
            ListNote::Instead(scanning, Some(reading))
        }
    } else if shown > 0 {
        return None;
    } else if total == 0 {
        ListNote::Instead(tr("installedApps.page.list.noneReported"), WORDS.no_source.filter(|_| no_source).or(WORDS.nothing_reported).map(tr))
    } else if !search.trim().is_empty() {
        ListNote::Instead(tr("installedApps.page.list.noMatch"), None)
    } else if group == ListGroup::Updates {
        ListNote::Instead(tr("installedApps.page.list.noUpdate"), None)
    } else {
        ListNote::Instead(tr("installedApps.page.list.noApps"), None)
    };
    Some(note)
}

/// The rows the page lists: where the list holds the packages of the
/// system's sources, only the desktop apps unless `all_packages`; and how
/// many packages that hides.
fn in_view(list: &[App], all_packages: bool) -> (Vec<App>, usize) {
    if !apps::PACKAGE_VIEW || all_packages {
        return (list.to_vec(), 0);
    }
    let shown: Vec<App> = list.iter().filter(|a| a.source.catalog().is_none() || a.desktop_app).cloned().collect();
    let hidden = list.len() - shown.len();
    (shown, hidden)
}

/// The row matches the search `q` (lowercase): by its name, its publisher,
/// or a Linux row's package id.
fn matches_search(a: &App, q: &str) -> bool {
    a.name.to_lowercase().contains(q) || a.publisher.to_lowercase().contains(q) || (a.source.catalog().is_some() && a.package.to_lowercase().contains(q))
}

fn kind_words(a: &App) -> &'static str {
    match a.source {
        Source::Msix => tr("installedApps.page.kind.msix"),
        Source::Msi => tr("installedApps.page.kind.msi"),
        Source::Registry => tr("installedApps.page.kind.registry"),
        Source::Bundle => tr("installedApps.page.kind.bundle"),
        Source::AppStore => tr("installedApps.page.kind.appStore"),
        Source::Cask => tr("installedApps.page.kind.cask"),
        Source::Pacman => tr("installedApps.page.kind.pacman"),
        Source::Dpkg => tr("installedApps.page.kind.dpkg"),
        Source::Rpm => tr("installedApps.page.kind.rpm"),
        Source::Flatpak => tr("installedApps.page.kind.flatpak"),
        Source::Snap => "Snap",
        Source::DesktopEntry => tr("installedApps.page.kind.desktopEntry"),
    }
}

/// What Copy details puts on the clipboard: the name, then a line per fact.
fn details_text(a: &App) -> String {
    let newer = if a.has_update() { format!(" {}", tf("installedApps.page.details.onWinget", &[("version", &a.available)])) } else { String::new() };
    let mut lines = vec![
        a.name.clone(),
        format!("{}: {}", tr("installedApps.page.facts.publisher"), a.publisher),
        format!("{}: {}{newer}", tr("installedApps.page.facts.version"), a.version),
        format!("{}: {}", tr("installedApps.page.facts.installed"), a.installed),
        format!("{}: {}", tr("installedApps.page.facts.lastOpened"), a.last_used.map(apps::ymd).unwrap_or_else(|| tr("installedApps.page.details.notSeen").into())),
        format!("{}: {}", tr("installedApps.page.facts.size"), fmt_size(a.size())),
        format!("{}: {}", tr("installedApps.page.facts.scope"), a.scope_text()),
        format!("{}: {}", tr("installedApps.page.facts.source"), a.source.shown_label()),
    ];
    // A Store app has no registry key: no line for it.
    if !a.registry_key().is_empty() {
        lines.push(format!("{}: {}", tr("installedApps.page.facts.registryKey"), a.registry_key()));
    }
    lines.push(format!("{}: {}", tr("installedApps.page.facts.folder"), a.folder().unwrap_or_default()));
    lines.push(format!("{}: {}", tr("installedApps.page.facts.wingetId"), a.winget_id));
    lines.push(format!("{}: {}", tr("installedApps.page.facts.uninstall"), a.uninstall_text()));
    lines.join("\n")
}

/// The page while the add-on is on: built by `start`, dropped by `stop`.
pub struct AppsPage {
    pub apps: Hub,
    pub apps_ui: AppsUi,
    context: AddonContext,
    /// Status-bar messages for the app to show after the frame.
    pub said: Vec<String>,
    /// Asks winget when the page first opens (its setting, off by default).
    pub check_on_open: bool,
    /// Lists every package of the system's sources, not only the desktop
    /// apps (its setting, off by default; only where the list has sources).
    pub all_packages: bool,
}

impl AppsPage {
    pub fn new(apps: Hub, context: AddonContext) -> Self {
        AppsPage { apps, apps_ui: AppsUi::default(), context, said: Vec::new(), check_on_open: false, all_packages: false }
    }

    fn say(&mut self, msg: impl Into<String>) {
        self.said.push(msg.into());
    }

    /// Opens an app's folder in File Explorer through the platform's
    /// executor; a failure is told in the status bar.
    pub fn open_folder(&mut self, dir: &str) {
        if let Err(e) = self.context.open(dir) {
            self.say(e);
        }
    }

    /// The page is shown: the first time, the list is read (and winget
    /// asked, if "Check for updates when the page opens" is on).
    pub fn opened(&mut self) {
        if !self.apps_ui.started {
            self.apps_ui.started = true;
            self.apps.refresh();
            if self.check_on_open {
                self.apps.check_updates_on_open();
            }
        }
    }

    /// Draws the page below the app's header (title, Refresh).
    pub fn ui(&mut self, ui: &mut Ui) {
        let th = theme::of_ui(ui);
        self.opened();
        let st = self.apps.lock();
        let (list, hidden) = in_view(&st.apps, self.all_packages);
        let listing = st.listing;
        let measuring = st.measuring;
        let checked_at = st.checked_at.clone();
        // Newer versions are known: winget was asked, or the list's own
        // sources reported them.
        let checked = st.winget.is_some() || st.sources_checked;
        let busy = st.busy.clone();
        let waiting = st.waiting;
        let as_root = st.as_root;
        let message = st.message.clone();
        let output = st.output.clone();
        // The sources that could not be read, named under the list.
        let unread: Vec<String> = st.unread.iter().map(|u| format!("{}: {}.", u.source.shown_label(), u.why)).collect();
        // And those that could not check for newer versions.
        let unchecked: Vec<String> = st.unchecked.iter().map(|u| format!("{}: {}.", u.source.shown_label(), u.why)).collect();
        let no_source = st.no_source;
        drop(st);
        let idle = busy.is_none();
        let t = now();
        self.apps_ui.checked.retain(|k| list.iter().any(|a| &a.key == k));
        let n_updates = list.iter().filter(|a| a.has_update()).count();
        let group = self.apps_ui.list_group.unwrap_or(if checked && n_updates > 0 { ListGroup::Updates } else { ListGroup::All });

        // ------------------------------------------------ actions (the app's header has the title and Refresh)
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Room on the right for the chevron.
                let more = ui.add(egui::Button::new(format!("{}      ", tr("installedApps.page.moreActions"))).min_size(vec2(0.0, 32.0)));
                let c = Pos2::new(more.rect.right() - 16.0, more.rect.center().y);
                crate::widgets::parts::chevron_down(ui.painter(), c);
                egui::Popup::menu(&more).show(|ui| {
                    ui.set_min_width(260.0);
                    if ui.add(egui::Button::new(tr("installedApps.page.exportCsv")).min_size(vec2(0.0, 30.0))).clicked() {
                        self.export_apps_csv(&list);
                        ui.close();
                    }
                    if let Some((label, url)) = WORDS.settings_link {
                        if ui.add(egui::Button::new(tr(label)).min_size(vec2(0.0, 30.0))).clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                            ui.close();
                        }
                    }
                });
            });
        });
        ui.add_space(8.0);

        // The updates come from winget: without it there is nothing to check.
        if self.context.availability().is_available(SystemFacility::Winget) {
            self.apps_band(ui, &list, checked, &checked_at, busy.as_deref(), waiting, message.as_ref(), t, idle);
        } else if apps::PACKAGE_VIEW {
            // The sources check right after reading the list: until then
            // the band says so, not that none of them can.
            let busy = busy.as_deref().or((listing && !checked).then_some(tr("installedApps.page.checkingNewer")));
            self.sources_band(ui, &list, checked, busy, (waiting, as_root), message.as_ref());
        }
        if !output.is_empty() {
            egui::CollapsingHeader::new(RichText::new(tr("installedApps.page.output")).color(th.label)).id_salt("apps-output").show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                    ui.label(RichText::new(&output).monospace().size(11.0));
                });
            });
        }
        ui.add_space(12.0);

        // ------------------------------------------------ group row
        let n_store = list.iter().filter(|a| a.source.is_store()).count();
        ui.horizontal(|ui| {
            let mut list_groups = Vec::new();
            if checked {
                list_groups.push((ListGroup::Updates, tr("installedApps.page.groups.updates"), n_updates));
            }
            list_groups.push((ListGroup::All, tr("installedApps.page.groups.all"), list.len()));
            list_groups.push((ListGroup::Store, tr("installedApps.page.groups.store"), n_store));
            if let Some(s) = parts::scope_group(ui, group, &list_groups).clicked {
                self.apps_ui.list_group = Some(s);
            }
            ui.add_space(10.0);
            let mut note = String::new();
            if listing {
                note = tr("installedApps.page.readingList").into();
            } else if let Some((done, all)) = measuring {
                note = tf("installedApps.page.measuring", &[("done", &done), ("all", &all)]);
            }
            if !note.is_empty() {
                ui.spinner();
                ui.label(RichText::new(note).size(12.0).color(th.label));
            } else if hidden > 0 {
                ui.label(RichText::new(tn("installedApps.page.hidden", hidden as u64, &[])).size(12.0).color(th.label));
                if ui.link(RichText::new(tr("installedApps.page.showAllPackages")).size(12.0)).clicked() {
                    self.all_packages = true;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                crate::widgets::search_field(ui, &mut self.apps_ui.search, tr("installedApps.page.search"), 240.0);
            });
        });
        ui.add_space(10.0);

        // ------------------------------------------------ list + side panel
        let q = self.apps_ui.search.trim().to_lowercase();
        let shown: Vec<&App> = list
            .iter()
            .filter(|a| match group {
                ListGroup::Updates => a.has_update(),
                ListGroup::All => true,
                ListGroup::Store => a.source.is_store(),
            })
            .filter(|a| q.is_empty() || matches_search(a, &q))
            .collect();
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let side_w = 370.0f32.min(area.width() * 0.38);
        // The unread and unchecked sources' lines take the bottom of the list's column.
        let lines = if unread.is_empty() { 0 } else { unread.len() + 1 } + unchecked.len();
        let notes_h = if lines == 0 { 0.0 } else { 8.0 + 18.0 * lines as f32 };
        let list_rect = Rect::from_min_max(area.min, Pos2::new(area.right() - side_w - 16.0, (area.bottom() - notes_h).max(area.top())));
        let side_rect = Rect::from_min_max(Pos2::new(area.right() - side_w, area.top()), area.max);
        let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list_rect));
        let mut side_ui = ui.new_child(egui::UiBuilder::new().max_rect(side_rect));
        self.apps_list(&mut list_ui, group, shown, list.len(), listing, no_source, t);
        if lines > 0 {
            let notes_rect = Rect::from_min_max(Pos2::new(list_rect.left(), list_rect.bottom() + 8.0), Pos2::new(list_rect.right(), area.bottom()));
            let mut notes_ui = ui.new_child(egui::UiBuilder::new().max_rect(notes_rect));
            if !unread.is_empty() {
                notes_ui.label(RichText::new(tr("installedApps.page.incomplete")).size(12.0).color(th.amber));
            }
            for line in unread.iter().chain(&unchecked) {
                notes_ui.label(RichText::new(line).size(12.0).color(th.label));
            }
        }
        self.apps_side(&mut side_ui, &list, checked, t, idle);
        self.apps_dialogs(ui, &list);
    }

    /// The status band: the page's answer and its main actions.
    #[allow(clippy::too_many_arguments)]
    fn apps_band(&mut self, ui: &mut Ui, list: &[App], checked: bool, checked_at: &str, busy: Option<&str>, waiting: bool, message: Option<&(String, bool)>, t: i64, idle: bool) {
        let th = theme::of_ui(ui);
        let updates: Vec<&App> = list.iter().filter(|a| a.has_update()).collect();
        let n = updates.len();
        let headline = match busy {
            Some(b) => b.to_string(),
            None if !checked => tr("installedApps.page.band.notChecked").into(),
            None if n == 0 => tr("installedApps.page.band.upToDate").into(),
            None => tn("installedApps.newer", n as u64, &[]),
        };
        let mark = match busy {
            Some(_) => Mark::Busy,
            None if !checked => Mark::None,
            None if n == 0 => Mark::Tick,
            None => Mark::Dot(th.amber),
        };
        let note = tf("installedApps.page.band.checkedAt", &[("time", &short_time(checked_at))]);
        let mut band = StatusBand::new(mark, &headline).actions_width(170.0);
        if checked && busy.is_none() {
            band = band.note(&note);
        }
        if busy.is_some() {
            band = band.sub(tr("installedApps.page.band.keepUsing"));
        } else if !checked {
            band = band.sub(tr("installedApps.page.band.checkExplain"));
        }
        band.show(ui, |ui, area| match area {
            BandArea::Body => {
                if let Some((m, err)) = message.filter(|_| busy.is_none()) {
                    ui.label(RichText::new(m).size(12.5).color(if *err { th.red } else { th.green }));
                }
            }
            BandArea::Actions => {
                if waiting {
                    if parts::outline_button(ui, tr("installedApps.page.band.stopWaiting"), true).clicked() {
                        self.apps.stop_waiting();
                    }
                } else if !checked {
                    if parts::primary_button(ui, tr("installedApps.page.band.check"), idle).clicked() {
                        self.apps.check_updates();
                    }
                } else if ui.add_enabled(idle, egui::Button::new(RichText::new(tr("installedApps.page.band.checkAgain")).color(th.link)).min_size(vec2(0.0, 30.0))).clicked() {
                    self.apps.check_updates();
                }
            }
            BandArea::Below => {
                if checked && !updates.is_empty() && busy.is_none() {
                    self.update_cards(ui, &th, &updates, t, idle);
                }
            }
        });
    }

    /// The status band where the list's own sources report newer versions
    /// (Linux): what is running and how it ended; Stop while a command the
    /// user's stop can end runs (`waiting`), else that a command running
    /// as root (`as_root`) can't be stopped from here.
    fn sources_band(&mut self, ui: &mut Ui, list: &[App], checked: bool, busy: Option<&str>, (waiting, as_root): (bool, bool), message: Option<&(String, bool)>) {
        let th = theme::of_ui(ui);
        let n = list.iter().filter(|a| a.has_update()).count();
        let headline = match busy {
            Some(b) => b.to_string(),
            None if !checked => tr("installedApps.page.band.sourcesNotChecked").into(),
            None if n == 0 => tr("installedApps.page.band.packagesUpToDate").into(),
            None => tn("installedApps.newer", n as u64, &[]),
        };
        let mark = match busy {
            Some(_) => Mark::Busy,
            None if !checked => Mark::None,
            None if n == 0 => Mark::Tick,
            None => Mark::Dot(th.amber),
        };
        let mut band = StatusBand::new(mark, &headline).actions_width(170.0);
        if busy.is_some() {
            band = band.sub(if as_root { tr("installedApps.page.band.asRoot") } else { tr("installedApps.page.band.keepUsing") });
        } else if !checked {
            band = band.sub(tr("installedApps.page.band.sourcesExplain"));
        }
        band.show(ui, |ui, area| match area {
            BandArea::Body => {
                if let Some((m, err)) = message.filter(|_| busy.is_none()) {
                    ui.label(RichText::new(m).size(12.5).color(if *err { th.red } else { th.green }));
                }
            }
            BandArea::Actions => {
                if waiting {
                    if parts::outline_button(ui, tr("installedApps.page.band.stop"), true).clicked() {
                        self.apps.stop_waiting();
                    }
                } else if checked && busy.is_none() && n > 0 && parts::primary_button(ui, &tf("installedApps.page.band.updateAll", &[("count", &n)]), true).clicked() {
                    self.update_all(list);
                }
            }
            BandArea::Below => {}
        });
    }

    /// The band's cards: the updates split by use, each with its action.
    fn update_cards(&mut self, ui: &mut Ui, th: &Theme, updates: &[&App], t: i64, idle: bool) {
        ui.add_space(4.0);
        let in_group = |g: Group| -> Vec<&App> { updates.iter().copied().filter(|a| group_of(a, t) == g).collect() };
        let groups: Vec<(Group, Vec<&App>)> = [Group::Recent, Group::Tools, Group::Unused].into_iter().map(|g| (g, in_group(g))).filter(|(_, v)| !v.is_empty()).collect();
        let card_h = self.apps_ui.card_h;
        let mut tallest = 0.0f32;
        ui.columns(groups.len(), |cols| {
            for (i, (g, apps_in)) in groups.iter().enumerate() {
                // Not justified: wrapped text would be stretched.
                cols[i].with_layout(Layout::top_down(Align::Min), |ui| {
                    let n = apps_in.len();
                    let card = egui::Frame::new()
                        .fill(th.panel)
                        .stroke(Stroke::new(1.0, if *g == Group::Recent { th.primary } else { th.line }))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(16, 14))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            // As tall as the tallest card last frame.
                            ui.set_min_height((card_h - 30.0).max(100.0));
                            ui.spacing_mut().item_spacing.y = 8.0;
                            let (title, count_col) = match g {
                                Group::Recent => (tr("installedApps.page.cards.recent"), th.text),
                                Group::Tools => (tr("installedApps.page.cards.tools"), th.text),
                                Group::Unused => (tr("installedApps.page.cards.unused"), th.amber),
                            };
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(n.to_string()).font(th.fonts.figure_large.clone()).color(count_col));
                                ui.label(RichText::new(title).strong().color(th.text));
                            });
                            let mut sorted = apps_in.clone();
                            match g {
                                Group::Recent => sorted.sort_by_key(|a| std::cmp::Reverse(a.last_used)),
                                _ => sorted.sort_by_key(|a| display_name(&a.name, &a.version).to_lowercase()),
                            }
                            let names: Vec<String> = sorted.iter().map(|a| short_name(&a.name, &a.version)).collect();
                            let body = match g {
                                Group::Recent => format!("{}.", name_list(&names, 6)),
                                Group::Tools => tf("installedApps.page.cards.toolsBody", &[("names", &name_list(&names, 5))]),
                                Group::Unused => {
                                    let size: u64 = apps_in.iter().map(|a| a.size()).sum();
                                    tn("installedApps.page.cards.unusedBody", n as u64, &[("names", &name_list(&names, 4)), ("size", &fmt_size(size))])
                                }
                            };
                            ui.add(egui::Label::new(RichText::new(body).color(th.soft)).wrap());
                            ui.horizontal_wrapped(|ui| match g {
                                Group::Recent => {
                                    let label = if n == 1 { tf("installedApps.page.cards.updateOne", &[("name", &names[0])]) } else { tf("installedApps.page.cards.updateThese", &[("count", &n)]) };
                                    if parts::primary_button(ui, &label, idle).clicked() {
                                        self.apps_ui.confirm_update = Some(sorted.iter().map(|a| a.key.clone()).collect());
                                    }
                                    ui.label(RichText::new(tr("installedApps.page.cards.permission")).size(11.5).color(th.label));
                                }
                                _ => {
                                    if parts::outline_button(ui, &tf("installedApps.page.cards.review", &[("count", &n)]), true).clicked() {
                                        self.apps_ui.list_group = Some(ListGroup::Updates);
                                        self.apps_ui.search.clear();
                                        if *g == Group::Tools {
                                            self.apps_ui.show_tools = true;
                                        }
                                        self.apps_ui.scroll_to_group = Some(*g);
                                        self.apps_ui.selected = sorted.first().map(|a| a.key.clone());
                                    }
                                }
                            });
                        });
                    tallest = tallest.max(card.response.rect.height());
                });
            }
        });
        if tallest > card_h + 0.5 {
            // The other cards grow to match on the next frame.
            self.apps_ui.card_h = tallest;
            ui.ctx().request_repaint();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apps_list(&mut self, ui: &mut Ui, group: ListGroup, mut shown: Vec<&App>, total: usize, listing: bool, no_source: bool, t: i64) {
        let th = theme::of_ui(ui);
        match list_note(listing, shown.len(), total, &self.apps_ui.search, group, no_source) {
            Some(ListNote::Instead(title, detail)) => {
                ui.label(RichText::new(title).color(th.label));
                if let Some(detail) = detail {
                    ui.label(RichText::new(detail).size(12.0).color(th.faint));
                }
                return;
            }
            Some(ListNote::Above(title, detail)) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(title).color(th.label));
                    ui.label(RichText::new(detail).size(12.0).color(th.faint));
                });
                ui.add_space(4.0);
            }
            None => {}
        }
        let SortOrder { column: sort, desc } = self.apps_ui.sort;
        sort_shown(&mut shown, sort, desc);

        let w = ui.available_width();
        let gap = 12.0;
        // No Last opened column where the system records no use.
        let fixed = [if apps::USE_RECORDED { 118.0 } else { 0.0 }, 84.0];
        let gaps = if apps::USE_RECORDED { 3.0 } else { 2.0 };
        let flex = (w - 30.0 - fixed.iter().sum::<f32>() - gap * gaps - 10.0).max(220.0);
        let cols = [flex * 0.56, flex * 0.44, fixed[0], fixed[1]];
        let x0 = 30.0;
        let xs: Vec<f32> = cols
            .iter()
            .scan(x0, |x, c| {
                let start = *x;
                *x += c + gap;
                Some(start)
            })
            .collect();

        // Header: names that sort when clicked.
        let (hr, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
        let heads: [(&str, Option<Sort>); 4] = [
            (tr("installedApps.page.columns.application"), Some(Sort::Name)),
            (tr("installedApps.page.columns.version"), Some(Sort::Version)),
            (tr("installedApps.page.columns.lastOpened"), Some(Sort::LastUsed)),
            (tr("installedApps.page.columns.size"), Some(Sort::Size)),
        ];
        for (i, (h, s)) in heads.iter().enumerate() {
            if i == 2 && !apps::USE_RECORDED {
                continue;
            }
            let on = s.is_some_and(|s| s == sort);
            let pos = if i == 3 { Pos2::new(hr.left() + xs[i] + cols[i], hr.center().y) } else { Pos2::new(hr.left() + xs[i], hr.center().y) };
            let align = if i == 3 { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
            let r = ui.painter().text(pos, align, *h, text(12.0), if on { th.text } else { th.label });
            if on {
                // After the words; before them in the right-aligned Size column.
                let x = if i == 3 { r.left() - 9.0 } else { r.right() + 9.0 };
                crate::widgets::parts::sort_mark(ui.painter(), Pos2::new(x, r.center().y), desc);
            }
            if let Some(s) = s {
                let resp = ui.interact(r.expand(4.0), ui.id().with(("apps-head", i)), Sense::click());
                let resp = if i == 2 { resp.on_hover_text(tr("installedApps.page.columns.lastOpenedHint")) } else { resp };
                if resp.clicked() {
                    self.apps_ui.click_heading(*s);
                }
            }
        }
        // Tick all shown.
        let all_ticked = shown.iter().all(|a| self.apps_ui.checked.contains(&a.key));
        let tick_all = Rect::from_center_size(Pos2::new(hr.left() + 15.0, hr.center().y), vec2(14.0, 14.0));
        let tresp = ui.interact(tick_all.expand(4.0), ui.id().with("apps-tick-all"), Sense::click()).on_hover_text(tr("installedApps.page.tickAll"));
        tick_box(ui.painter(), tick_all, all_ticked, tresp.hovered());
        if tresp.clicked() {
            for a in &shown {
                if all_ticked {
                    self.apps_ui.checked.remove(&a.key);
                } else {
                    self.apps_ui.checked.insert(a.key.clone());
                }
            }
        }
        ui.painter().rect_filled(Rect::from_min_size(Pos2::new(hr.left(), hr.bottom() - 1.0), vec2(w, 1.0)), CornerRadius::ZERO, th.line);

        // Updates: three groups. Other list_groups: one plain list.
        let mut sections: Vec<(Option<Group>, Vec<&App>)> = Vec::new();
        if group == ListGroup::Updates && apps::USE_RECORDED {
            for g in [Group::Recent, Group::Unused, Group::Tools] {
                let v: Vec<&App> = shown.iter().copied().filter(|a| group_of(a, t) == g).collect();
                if !v.is_empty() {
                    sections.push((Some(g), v));
                }
            }
        } else {
            sections.push((None, shown.clone()));
        }
        // Nothing selected (or it is gone): the first row shown.
        if self.apps_ui.selected.as_ref().is_none_or(|k| !shown.iter().any(|a| &a.key == k)) {
            self.apps_ui.selected = sections.first().and_then(|(_, v)| v.first()).map(|a| a.key.clone());
        }

        let largest = shown.iter().map(|a| a.size()).max().unwrap_or(0);
        let searching = !self.apps_ui.search.trim().is_empty();
        let mut clicked: Option<String> = None;
        let mut toggled: Option<String> = None;
        let mut menu_uninstall: Option<String> = None;
        let mut copy: Option<String> = None;
        let mut open: Option<String> = None;
        let scroll_id = match group {
            ListGroup::Updates => "apps-list-updates",
            ListGroup::All => "apps-list-all",
            ListGroup::Store => "apps-list-store",
        };
        egui::ScrollArea::vertical().id_salt(scroll_id).auto_shrink([false, false]).show(ui, |ui| {
            for (g, rows) in &sections {
                let mut limit = rows.len();
                if let Some(g) = g {
                    let (title, col, hint) = match g {
                        Group::Recent => (tr("installedApps.page.sections.recent"), th.text, ""),
                        Group::Unused => (tr("installedApps.page.sections.unused"), th.amber, tr("installedApps.page.sections.unusedHint")),
                        Group::Tools => (tr("installedApps.page.sections.tools"), th.text, tr("installedApps.page.sections.toolsHint")),
                    };
                    let (gr, gresp) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
                    let title_r = ui.painter().text(Pos2::new(gr.left() + 10.0, gr.bottom() - 7.0), Align2::LEFT_BOTTOM, title, FontId::proportional(13.5), col);
                    ui.painter().text(Pos2::new(title_r.right() + 8.0, gr.bottom() - 7.0), Align2::LEFT_BOTTOM, rows.len().to_string(), text(12.0), th.faint);
                    ui.painter().text(Pos2::new(gr.right() - 10.0, gr.bottom() - 7.0), Align2::RIGHT_BOTTOM, hint, text(12.0), th.faint);
                    if self.apps_ui.scroll_to_group == Some(*g) {
                        gresp.scroll_to_me(Some(Align::Min));
                        self.apps_ui.scroll_to_group = None;
                    }
                    // A search shows every match, folded groups included.
                    match g {
                        _ if searching => {}
                        Group::Recent if !self.apps_ui.show_all_recent => limit = rows.len().min(RECENT_ROWS),
                        Group::Tools if !self.apps_ui.show_tools => limit = 0,
                        _ => {}
                    }
                }
                for a in rows.iter().take(limit) {
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 42.0), Sense::click());
                    let selected = self.apps_ui.selected.as_deref() == Some(a.key.as_str());
                    let ticked = self.apps_ui.checked.contains(&a.key);
                    let p = ui.painter();
                    parts::row_fill(p, r, selected, resp.hovered());
                    let tick_rect = Rect::from_center_size(Pos2::new(r.left() + 15.0, r.center().y), vec2(14.0, 14.0));
                    let over_tick = resp.hover_pos().is_some_and(|pos| pos.x < r.left() + 28.0);
                    tick_box(p, tick_rect, ticked, over_tick);
                    let name = display_name(&a.name, &a.version);
                    let y1 = r.top() + 13.0;
                    let y2 = r.top() + 30.0;
                    let n = fit(p, &name, &text(13.5), cols[0]);
                    p.text(Pos2::new(r.left() + xs[0], y1), Align2::LEFT_CENTER, n, text(13.5), if selected { th.on_selected } else { th.text });
                    let mut pubs = if a.publisher.is_empty() { kind_words(a).to_string() } else { a.publisher.clone() };
                    if a.held {
                        pubs.push_str(&format!(" \u{00b7} {}", tr("installedApps.page.held")));
                    }
                    if let Some(installation) = a.installation.name() {
                        pubs.push_str(&format!(" \u{00b7} {installation}"));
                    }
                    let s = fit(p, &pubs, &text(11.5), cols[0]);
                    p.text(Pos2::new(r.left() + xs[0], y2), Align2::LEFT_CENTER, s, text(11.5), parts::sub_colour(&th, selected));
                    // Version, and the newer one when winget has it.
                    let vx = r.left() + xs[1];
                    if a.has_update() {
                        let from = fit(p, &a.version, &text(13.0), cols[1] * 0.45);
                        let fr = p.text(Pos2::new(vx, r.center().y), Align2::LEFT_CENTER, from, text(13.0), th.label);
                        let arrow_right = fr.right() + 18.0;
                        crate::widgets::icons::draw_glyph(p, Pos2::new(fr.right() + 12.0, r.center().y), 12.0, "arrow-right", crate::widgets::icons::Ink::Theme);
                        let to = fit(p, &a.available, &text(13.0), (vx + cols[1] - arrow_right - 6.0).max(30.0));
                        p.text(Pos2::new(arrow_right + 6.0, r.center().y), Align2::LEFT_CENTER, to, text(13.0), th.amber);
                    } else {
                        let v = fit(p, &a.version, &text(13.0), cols[1]);
                        p.text(Pos2::new(vx, r.center().y), Align2::LEFT_CENTER, v, text(13.0), th.soft);
                    }
                    let (used, col) = match a.last_used {
                        Some(s) if unused(a, t) => (ago(s, t), th.amber),
                        Some(s) => (ago(s, t), th.soft),
                        None => ("\u{2014}".to_string(), th.faint),
                    };
                    if apps::USE_RECORDED {
                        p.text(Pos2::new(r.left() + xs[2], r.center().y), Align2::LEFT_CENTER, used, text(13.0), col);
                    }
                    // Size: brighter once measured in the folder.
                    let size = a.size();
                    if size > 0 {
                        let right = r.left() + xs[3] + cols[3];
                        // Shade in proportion to the largest app shown, so big apps stand out.
                        let shade = size_shade(size, largest);
                        let cell = Rect::from_min_max(Pos2::new(r.left() + xs[3] - 6.0, r.top() + 5.0), Pos2::new(right + 6.0, r.bottom() - 5.0));
                        p.rect_filled(cell, CornerRadius::same(3), th.primary.gamma_multiply(0.55 * shade));
                        p.text(Pos2::new(right, r.center().y), Align2::RIGHT_CENTER, fmt_size(size), text(13.0), if a.size_measured.is_some() { th.soft } else { th.faint });
                    }
                    if resp.clicked() {
                        if over_tick {
                            toggled = Some(a.key.clone());
                        } else {
                            clicked = Some(a.key.clone());
                        }
                    }
                    let key = a.key.clone();
                    let folder = a.folder();
                    let details = details_text(a);
                    let blocked = a.uninstall_blocker().is_some();
                    let can_uninstall = self.context.availability().is_available(SystemFacility::UninstallRegistry);
                    resp.context_menu(|ui| {
                        if can_uninstall && ui.add_enabled(!blocked, egui::Button::new(tr("installedApps.page.uninstallMenu"))).clicked() {
                            menu_uninstall = Some(key.clone());
                            ui.close();
                        }
                        if let Some(dir) = &folder {
                            if ui.button(tr("installedApps.page.openFolder")).clicked() {
                                open = Some(dir.clone());
                                ui.close();
                            }
                        }
                        if ui.button(tr("installedApps.page.copyDetails")).clicked() {
                            copy = Some(details.clone());
                            ui.close();
                        }
                    });
                }
                if let Some(g) = g {
                    let more = match g {
                        _ if searching => None,
                        Group::Recent if rows.len() > RECENT_ROWS => Some(if self.apps_ui.show_all_recent { tr("installedApps.page.showFewer").to_string() } else { tf("installedApps.page.showMore", &[("count", &(rows.len() - RECENT_ROWS))]) }),
                        Group::Tools => Some(if self.apps_ui.show_tools { tr("installedApps.page.showFewer").to_string() } else { tf("installedApps.page.showAll", &[("count", &rows.len())]) }),
                        _ => None,
                    };
                    if let Some(label) = more {
                        ui.horizontal(|ui| {
                            ui.add_space(10.0);
                            if ui.link(RichText::new(label).size(12.5)).clicked() {
                                match g {
                                    Group::Recent => self.apps_ui.show_all_recent = !self.apps_ui.show_all_recent,
                                    _ => self.apps_ui.show_tools = !self.apps_ui.show_tools,
                                }
                            }
                        });
                    }
                    ui.add_space(4.0);
                }
            }
        });
        if let Some(k) = toggled {
            if !self.apps_ui.checked.remove(&k) {
                self.apps_ui.checked.insert(k);
            }
        }
        if let Some(k) = clicked {
            self.apps_ui.selected = Some(k);
        }
        if let Some(k) = menu_uninstall {
            self.apps_ui.confirm_uninstall = Some(vec![k]);
        }
        if let Some(c) = copy {
            ui.ctx().copy_text(c);
            self.say(tr("installedApps.page.detailsCopied"));
        }
        if let Some(dir) = open {
            self.open_folder(&dir);
        }
    }

    fn apps_side(&mut self, ui: &mut Ui, list: &[App], checked: bool, t: i64, idle: bool) {
        let ticked: Vec<&App> = list.iter().filter(|a| self.apps_ui.checked.contains(&a.key)).collect();
        let shown = if ticked.len() > 1 {
            Some(None)
        } else {
            self.apps_ui.selected.as_ref().and_then(|k| list.iter().find(|a| &a.key == k)).map(|a| Some(a.clone()))
        };
        parts::SidePanel::new("apps-side").show(ui, shown, |ui, app| match app {
            None => self.side_ticked(ui, &ticked, idle),
            Some(a) => self.side_app(ui, &a, checked, t, idle),
        });
    }

    fn side_ticked(&mut self, ui: &mut Ui, ticked: &[&App], idle: bool) {
        let th = theme::of_ui(ui);
        let size: u64 = ticked.iter().map(|a| a.size()).sum();
        ui.label(RichText::new(tn("installedApps.page.ticked.count", ticked.len() as u64, &[])).font(display(17.0)).color(th.text));
        ui.label(RichText::new(tf("installedApps.page.ticked.size", &[("size", &fmt_size(size))])).size(12.0).color(th.label));
        ui.add_space(4.0);
        for a in ticked.iter().take(12) {
            ui.horizontal(|ui| {
                ui.label(RichText::new(display_name(&a.name, &a.version)).color(th.soft));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(fmt_size(a.size())).size(12.0).color(th.faint));
                });
            });
        }
        if ticked.len() > 12 {
            ui.label(RichText::new(tf("installedApps.page.ticked.more", &[("count", &(ticked.len() - 12))])).color(th.faint));
        }
        ui.add_space(6.0);
        separator(ui);
        ui.add_space(6.0);
        let upd: Vec<String> = ticked.iter().filter(|a| a.has_update()).map(|a| a.key.clone()).collect();
        ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
            if !upd.is_empty() && parts::primary_button(ui, &tf("installedApps.page.ticked.update", &[("count", &upd.len())]), idle).clicked() {
                self.apps_ui.confirm_update = Some(upd.clone());
            }
            if self.context.availability().is_available(SystemFacility::UninstallRegistry) && parts::destructive_button(ui, &tf("installedApps.page.ticked.uninstall", &[("count", &ticked.len())]), idle).clicked() {
                self.apps_ui.confirm_uninstall = Some(ticked.iter().map(|a| a.key.clone()).collect());
            }
            if parts::outline_button(ui, tr("installedApps.page.ticked.clear"), true).clicked() {
                self.apps_ui.checked.clear();
            }
        });
    }

    fn side_app(&mut self, ui: &mut Ui, a: &App, checked: bool, t: i64, idle: bool) {
        let th = theme::of_ui(ui);
        let name = display_name(&a.name, &a.version);
        ui.add(egui::Label::new(RichText::new(&name).font(display(19.0)).color(th.text)).wrap());
        let mut sub = if a.publisher.is_empty() { kind_words(a).to_string() } else { a.publisher.clone() };
        if !a.installed.is_empty() {
            sub.push_str(&format!(" \u{00b7} {}", tf("installedApps.page.side.installedOn", &[("date", &long_date(&a.installed))])));
        }
        ui.label(RichText::new(sub).size(12.0).color(th.label));
        ui.add_space(6.0);

        // ---- versions
        // Versions such as "N-125365-g9a01c1cb6a-20260630" have no place to
        // wrap: they break anywhere rather than widen the panel.
        let version = |ui: &mut Ui, v: &str, other: &str, col: Color32, size: f32, width: f32| {
            let (head, tail) = split_version(v, other);
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = width;
            job.wrap.break_anywhere = true;
            job.append(&head, 0.0, egui::TextFormat { font_id: display(size), color: th.faint, ..Default::default() });
            job.append(&tail, 0.0, egui::TextFormat { font_id: display(size), color: col, ..Default::default() });
            let galley = ui.painter().layout_job(job);
            ui.label(galley);
        };
        if a.has_update() {
            let half = ((ui.available_width() - 22.0) / 2.0).max(60.0);
            egui::Grid::new("apps-compare").striped(false).num_columns(2).spacing([22.0, 4.0]).min_col_width(half).max_col_width(half).show(ui, |ui| {
                ui.label(RichText::new(tr("installedApps.page.side.installed")).size(12.0).color(th.label));
                let origin = match a.source.catalog() {
                    Some(_) => tf("installedApps.page.side.from", &[("source", &a.source.shown_label())]),
                    None if a.winget_source == "msstore" => tr("installedApps.page.side.onWingetStore").into(),
                    None => tr("installedApps.page.side.onWinget").into(),
                };
                ui.label(RichText::new(origin).size(12.0).color(th.amber));
                ui.end_row();
                version(ui, &a.version, &a.available, th.text, 15.0, half);
                version(ui, &a.available, &a.version, th.amber, 15.0, half);
                ui.end_row();
            });
        } else {
            ui.label(RichText::new(tr("installedApps.page.side.version")).size(12.0).color(th.label));
            let w = ui.available_width();
            version(ui, if a.version.is_empty() { "\u{2014}" } else { &a.version }, "", th.text, 14.0, w);
            if a.source.catalog().is_some() {
                let said = if checked { tf("installedApps.page.side.noNewerFrom", &[("source", &a.source.shown_label())]) } else { tr("installedApps.page.side.sourceCantTell").to_string() };
                ui.label(RichText::new(said).size(12.0).color(th.label));
            } else if checked && !a.winget_id.is_empty() {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    tick(ui.painter(), r.center());
                    ui.label(RichText::new(tr("installedApps.page.side.upToDate")).color(th.green));
                });
            } else if checked {
                ui.label(RichText::new(tr("installedApps.page.side.wingetUnknown")).size(12.0).color(th.label));
            } else {
                ui.label(RichText::new(tr("installedApps.page.side.notChecked")).size(12.0).color(th.label));
            }
        }

        // ---- use
        let (note, warm) = match a.last_used {
            Some(s) if unused(a, t) => {
                let mut note = tf("installedApps.page.side.notOpenedFor", &[("span", &span(s, t)), ("date", &long_date(&apps::ymd(s)))]);
                if a.size() > 0 {
                    note.push(' ');
                    note.push_str(&tf("installedApps.page.side.frees", &[("size", &fmt_size(a.size()))]));
                }
                (note, true)
            }
            Some(s) => (tf("installedApps.page.side.lastOpened", &[("ago", &ago(s, t).to_lowercase()), ("date", &long_date(&apps::ymd(s)))]), false),
            None => (tr("installedApps.page.side.neverSeen").into(), false),
        };
        // Where the system records no use, nothing is said about it.
        if apps::USE_RECORDED {
            if warm {
                parts::warm_note(ui, &note);
            } else {
                parts::neutral_note(ui, &note);
            }
        }

        // ---- facts
        ui.add_space(2.0);
        egui::Grid::new("apps-facts").striped(false).num_columns(2).spacing([14.0, 5.0]).show(ui, |ui| {
            let mut fact = |k: &str, v: String| {
                if !v.is_empty() {
                    ui.label(RichText::new(k).color(th.label));
                    ui.add(egui::Label::new(v).wrap());
                    ui.end_row();
                }
            };
            fact(
                tr("installedApps.page.facts.size"),
                match (a.size_measured, a.size_reported) {
                    (Some(m), _) => tf("installedApps.page.facts.sizeMeasured", &[("size", &fmt_size(m))]),
                    (None, r) if r > 0 => tf("installedApps.page.facts.sizeReported", &[("size", &fmt_size(r))]),
                    _ => tr("installedApps.page.facts.unknown").into(),
                },
            );
            fact(tr("installedApps.page.facts.scope"), a.scope_text());
            fact(tr("installedApps.page.facts.installed"), if a.installed.is_empty() { String::new() } else { long_date(&a.installed) });
            fact(tr("installedApps.page.facts.source"), a.source.shown_label().into());
            // A Linux row's package id (a desktop entry's id is its file, below).
            if a.source.catalog().is_some() && a.source != Source::DesktopEntry {
                fact(tr("installedApps.page.facts.package"), a.package.clone());
            }
            fact(tr("installedApps.page.facts.installation"), a.installation.name().unwrap_or_default().to_string());
            if let Some(held) = WORDS.held_package.filter(|_| a.held) {
                fact(tr("installedApps.page.facts.held"), tr(held).into());
            }
            fact(tr("installedApps.page.facts.desktopEntry"), a.entry.clone());
            fact(tr("installedApps.page.facts.registryKey"), a.registry_key().into());
            fact(tr("installedApps.page.facts.folder"), a.folder().unwrap_or_default());
            fact(tr("installedApps.page.facts.wingetId"), a.winget_id.clone());
        });

        // ---- actions
        ui.add_space(8.0);
        separator(ui);
        ui.add_space(8.0);
        if a.has_update() {
            ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                let to = short_version(&a.available);
                let label = if to.chars().count() > 18 { tr("installedApps.page.side.updateToNewer").to_string() } else { tf("installedApps.page.side.updateTo", &[("version", &to)]) };
                if parts::primary_button(ui, &label, idle).clicked() {
                    self.update_one(a);
                }
            });
            let note = match a.source.catalog() {
                Some(_) => update_note(a.source).to_string(),
                None => tf("installedApps.page.side.installerNote", &[("name", &short_name(&a.name, &a.version))]),
            };
            ui.label(RichText::new(note).size(11.5).color(th.label));
            ui.add_space(4.0);
        }
        // Without the system's uninstall registry the app stays listed but
        // offers no uninstall.
        let can_uninstall = self.context.availability().is_available(SystemFacility::UninstallRegistry);
        let blocker = a.uninstall_blocker().filter(|_| can_uninstall);
        ui.horizontal_wrapped(|ui| {
            if can_uninstall {
                let un = parts::destructive_button(ui, tr("installedApps.page.uninstallMenu"), idle && blocker.is_none());
                if let Some(b) = &blocker {
                    un.on_disabled_hover_text(b);
                } else if un.clicked() {
                    self.apps_ui.confirm_uninstall = Some(vec![a.key.clone()]);
                }
            }
            if a.can_modify() && parts::outline_button(ui, tr("installedApps.page.side.modify"), idle).on_hover_text(tr("installedApps.page.side.modifyHint")).clicked() {
                self.apps.modify(a.key.clone(), false);
            }
            if a.can_repair() && parts::outline_button(ui, tr("installedApps.page.side.repair"), idle).on_hover_text(tr("installedApps.page.side.repairHint")).clicked() {
                self.apps.modify(a.key.clone(), true);
            }
        });
        if let Some(b) = &blocker {
            ui.label(RichText::new(b).size(11.5).color(th.label));
        }
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            if let Some(dir) = a.folder() {
                if ui.link(RichText::new(tr("installedApps.page.openFolder")).size(12.5)).clicked() {
                    self.open_folder(&dir);
                }
            }
            let site = if a.about_url.starts_with("http") { a.about_url.clone() } else { a.help_url.clone() };
            if site.starts_with("http") && ui.link(RichText::new(tr("installedApps.page.side.website")).size(12.5)).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(site));
            }
            if ui.link(RichText::new(tr("installedApps.page.copyDetails")).size(12.5)).clicked() {
                ui.ctx().copy_text(details_text(a));
                self.say(tr("installedApps.page.detailsCopied"));
            }
        });
    }

    /// The side panel's update of app `a`: at once, except a pacman package,
    /// whose update upgrades the whole system and so is confirmed first.
    fn update_one(&mut self, a: &App) {
        if a.source == Source::Pacman {
            self.apps_ui.confirm_update = Some(vec![a.key.clone()]);
        } else {
            self.apps.update(vec![a.key.clone()]);
        }
    }

    /// The sources band's "Update all": every listed row with a newer
    /// version, confirmed first (it may ask for permission once per source
    /// and upgrade the whole system for pacman).
    fn update_all(&mut self, list: &[App]) {
        self.apps_ui.confirm_update = Some(list.iter().filter(|a| a.has_update()).map(|a| a.key.clone()).collect());
    }

    fn apps_dialogs(&mut self, ui: &mut Ui, list: &[App]) {
        let th = theme::of_ui(ui);
        if let Some(keys) = self.apps_ui.confirm_update.clone() {
            let targets: Vec<&App> = keys.iter().filter_map(|k| list.iter().find(|a| &a.key == k)).collect();
            let mut close = false;
            let title = if targets.len() == 1 {
                tf("installedApps.page.dialog.updateOne", &[("name", &display_name(&targets[0].name, &targets[0].version))])
            } else {
                tf("installedApps.page.dialog.updateMany", &[("count", &targets.len())])
            };
            egui::Window::new(title)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .show(ui.ctx(), |ui| {
                    ui.set_max_width(480.0);
                    // What each of the targets' sources does, once.
                    let mut notes: Vec<&str> = Vec::new();
                    for a in targets.iter().filter(|a| a.source.catalog().is_some()) {
                        let note = update_note(a.source);
                        if !notes.contains(&note) {
                            notes.push(note);
                        }
                    }
                    if notes.is_empty() {
                        ui.label(tr("installedApps.page.dialog.wingetNote"));
                    }
                    for note in notes {
                        ui.label(note);
                    }
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                        for a in &targets {
                            ui.label(RichText::new(format!("\u{2022} {}  {} \u{2192} {}", display_name(&a.name, &a.version), a.version, a.available)).color(th.soft));
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let label = if targets.len() == 1 { tr("installedApps.page.dialog.update").to_string() } else { tf("installedApps.page.dialog.updateApps", &[("count", &targets.len())]) };
                        if parts::primary_button(ui, &label, true).clicked() {
                            self.apps.update(keys.clone());
                            close = true;
                        }
                        if ui.button(tr("installedApps.page.dialog.cancel")).clicked() {
                            close = true;
                        }
                    });
                });
            if close {
                self.apps_ui.confirm_update = None;
            }
        }
        let Some(keys) = self.apps_ui.confirm_uninstall.clone() else { return };
        let targets: Vec<&App> = keys.iter().filter_map(|k| list.iter().find(|a| &a.key == k)).collect();
        if targets.is_empty() {
            self.apps_ui.confirm_uninstall = None;
            return;
        }
        let mut close = false;
        let title = if targets.len() == 1 {
            tf("installedApps.page.dialog.uninstallOne", &[("name", &display_name(&targets[0].name, &targets[0].version))])
        } else {
            tf("installedApps.page.dialog.uninstallMany", &[("count", &targets.len())])
        };
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ui.ctx(), |ui| {
                ui.set_max_width(460.0);
                if targets.len() == 1 {
                    ui.label(single_uninstall_note(targets[0]));
                } else if targets.iter().all(|a| a.source.catalog().is_some()) {
                    ui.label(tr("installedApps.page.dialog.sourcesNote"));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                        for a in &targets {
                            ui.label(RichText::new(format!("\u{2022} {}  {}", display_name(&a.name, &a.version), a.source.shown_label())).color(th.soft));
                        }
                    });
                } else {
                    ui.label(tr("installedApps.page.dialog.appsNote"));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                        for a in &targets {
                            ui.label(RichText::new(format!("\u{2022} {}  {}", display_name(&a.name, &a.version), fmt_size(a.size()))).color(th.soft));
                        }
                    });
                }
                if let Some(files) = trash_list(&targets) {
                    ui.add_space(4.0);
                    ui.label(RichText::new(files).color(th.soft).size(12.0));
                }
                for b in targets.iter().filter_map(|a| a.uninstall_blocker()) {
                    ui.label(RichText::new(b).color(th.amber).size(12.0));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let label = if targets.len() == 1 { tr("installedApps.page.dialog.uninstall").to_string() } else { tf("installedApps.page.dialog.uninstallApps", &[("count", &targets.len())]) };
                    if parts::destructive_button(ui, &label, true).clicked() {
                        self.apps.uninstall(keys.clone());
                        self.apps_ui.checked.clear();
                        close = true;
                    }
                    if ui.button(tr("installedApps.page.dialog.cancel")).clicked() {
                        close = true;
                    }
                });
            });
        if close {
            self.apps_ui.confirm_uninstall = None;
        }
    }

    fn export_apps_csv(&mut self, list: &[App]) {
        let path = match self.context.pick_save_as(&crate::platform::CSV_FILE, "installed-apps.csv") {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(why) => return self.say(crate::platform::not_shown(&why)),
        };
        let out = apps_csv(list);
        match std::fs::write(&path, format!("\u{feff}{out}")) {
            Ok(()) => self.say(tf("installedApps.page.saved", &[("path", &path)])),
            Err(e) => self.say(tf("installedApps.page.notSaved", &[("error", &e)])),
        }
    }
}

/// The CSV export: the main columns (Application, Publisher, Version,
/// Installed, Estimated size, Scope, Source) first, then the details.
fn apps_csv(list: &[App]) -> String {
    let mut out = String::from(
        "Application,Publisher,Version,Installed,Estimated size,Scope,Source,Newer version,Last opened,Size measured,32-bit,Registry key,Folder,winget id,Uninstall\n",
    );
    for a in list {
        let row = [
            a.name.clone(),
            a.publisher.clone(),
            a.version.clone(),
            a.installed.clone(),
            a.size_reported.to_string(),
            a.scope_label().into(),
            a.source.label().into(),
            a.available.clone(),
            a.last_used.map(apps::ymd).unwrap_or_default(),
            a.size_measured.map(|m| m.to_string()).unwrap_or_default(),
            if a.bits32 { "yes".into() } else { "no".into() },
            a.registry_key().into(),
            a.folder().unwrap_or_default(),
            a.winget_id.clone(),
            a.uninstall_text().into(),
        ];
        out.push_str(&row.iter().map(|s| csv_field(s)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    out
}

/// A tick box painted in a row.
fn tick_box(p: &egui::Painter, r: Rect, on: bool, hovered: bool) {
    let th = theme::current(p.ctx());
    if on {
        p.rect_filled(r, CornerRadius::same(3), th.primary);
        p.line(vec![r.center() + vec2(-3.5, 0.0), r.center() + vec2(-1.0, 2.8), r.center() + vec2(3.8, -2.8)], Stroke::new(1.8, th.on_primary));
    } else {
        p.rect_stroke(r, CornerRadius::same(3), Stroke::new(1.0, if hovered { th.soft } else { th.control_line }), StrokeKind::Inside);
    }
}

/// What updating rows of a Linux source does.
fn update_note(source: Source) -> &'static str {
    match source {
        Source::Pacman => tr("installedApps.page.notes.updatePacman"),
        _ => tr("installedApps.page.notes.updateSource"),
    }
}

/// What the confirmation says before one app is uninstalled: a Store app is
/// removed by Windows for this account, a macOS bundle goes to the Trash, a
/// cask through Homebrew, any other runs its own uninstaller.
fn single_uninstall_note(a: &App) -> &'static str {
    match a.source {
        apps::Source::Msix => tr("installedApps.page.notes.uninstallMsix"),
        apps::Source::Bundle | apps::Source::AppStore => tr("installedApps.page.notes.uninstallBundle"),
        apps::Source::Cask => tr("installedApps.page.notes.uninstallCask"),
        // The app's own uninstaller (a classic installer or an MSI).
        apps::Source::Registry | apps::Source::Msi => tr("installedApps.page.notes.uninstallRegistry"),
        apps::Source::DesktopEntry if a.installation.is_user() => tr("installedApps.page.notes.uninstallEntryUser"),
        // pkexec runs gio as root: the files land in root's trash.
        apps::Source::DesktopEntry => tr("installedApps.page.notes.uninstallEntrySystem"),
        apps::Source::Pacman | apps::Source::Dpkg | apps::Source::Rpm | apps::Source::Flatpak | apps::Source::Snap if a.installation.is_user() => tr("installedApps.page.notes.uninstallPackageUser"),
        apps::Source::Pacman | apps::Source::Dpkg | apps::Source::Rpm | apps::Source::Flatpak | apps::Source::Snap => tr("installedApps.page.notes.uninstallPackage"),
    }
}

/// The files the confirmation names for the desktop entries among
/// `targets`, which go to the trash; none for packages.
fn trash_list(targets: &[&App]) -> Option<String> {
    let files: Vec<&String> = targets.iter().filter(|a| a.source == apps::Source::DesktopEntry).flat_map(|a| &a.files).collect();
    (!files.is_empty()).then(|| std::iter::once(tr("installedApps.page.notes.trash").to_string()).chain(files.iter().map(|f| format!("\u{2022} {f}"))).collect::<Vec<_>>().join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::uninstaller::Installation;

    #[test]
    fn the_store_group_holds_microsoft_store_and_mac_app_store_apps() {
        let store: Vec<apps::Source> = [apps::Source::Registry, apps::Source::Msi, apps::Source::Msix, apps::Source::Bundle, apps::Source::AppStore, apps::Source::Cask]
            .into_iter()
            .filter(|s| s.is_store())
            .collect();
        assert_eq!(store, [apps::Source::Msix, apps::Source::AppStore]);
    }

    #[test]
    fn a_store_app_is_not_said_to_run_its_own_uninstaller() {
        let store = App { source: apps::Source::Msix, ..Default::default() };
        let desktop = App { source: apps::Source::Registry, ..Default::default() };
        assert!(single_uninstall_note(&store).starts_with("Windows removes this Store app"));
        assert!(single_uninstall_note(&desktop).starts_with("The app's own uninstaller will start"));
    }

    #[test]
    fn the_confirmation_names_the_files_a_desktop_entry_moves_to_the_trash() {
        let files = vec!["/home/me/.local/share/applications/some.desktop".to_string(), "/home/me/Apps/Some.AppImage".to_string()];
        let entry = App { source: apps::Source::DesktopEntry, installation: Installation::User, files, ..Default::default() };
        let note = single_uninstall_note(&entry);
        assert!(note.contains("moved to the trash") && note.contains("no password"), "{note}");
        let listed = trash_list(&[&entry]).expect("the files are named");
        assert!(listed.contains("/home/me/.local/share/applications/some.desktop") && listed.contains("/home/me/Apps/Some.AppImage"), "{listed}");
        assert_eq!(trash_list(&[&App { source: apps::Source::Pacman, ..Default::default() }]), None, "a package names no files");
    }

    #[test]
    fn a_system_desktop_entry_goes_to_roots_trash_not_the_users() {
        let entry = App { source: apps::Source::DesktopEntry, installation: Installation::System, ..Default::default() };
        let note = single_uninstall_note(&entry);
        assert!(note.contains("root's trash") && note.contains("password"), "{note}");
        assert!(!note.contains("You can put them back from the trash"), "your own trash does not hold them: {note}");
    }

    #[test]
    fn a_mac_bundle_goes_to_the_trash_and_a_cask_through_homebrew() {
        for source in [apps::Source::Bundle, apps::Source::AppStore] {
            assert!(single_uninstall_note(&App { source, ..Default::default() }).starts_with("The app is moved to the Trash"), "{source:?}");
        }
        assert!(single_uninstall_note(&App { source: apps::Source::Cask, ..Default::default() }).starts_with("Homebrew uninstalls this cask"));
    }

    /// Installed Apps must keep working with Drivers turned off.
    #[test]
    fn installed_apps_uses_nothing_from_the_drivers_add_on() {
        for (file, src) in [("apps.rs", include_str!("apps.rs")), ("page.rs", include_str!("page.rs")), ("installed_apps.rs", include_str!("../installed_apps.rs"))] {
            assert!(!src.contains(concat!("crate::", "drivers")), "{file} uses the Drivers module");
            assert!(!src.contains(concat!("crate::", "page_drivers")), "{file} uses the Drivers page");
            assert!(!src.contains(concat!("addons::", "drivers")) && !src.contains(concat!("super::", "drivers")), "{file} uses the Drivers add-on");
        }
    }

    #[test]
    fn size_shading_grows_with_the_app_against_the_largest_shown() {
        let gb = 1 << 30;
        // The largest app shown gets the full shade.
        assert_eq!(size_shade(4 * gb, 4 * gb), 1.0);
        // Halfway and a quarter of the way read in proportion.
        assert_eq!(size_shade(2 * gb, 4 * gb), 0.5);
        assert_eq!(size_shade(gb, 4 * gb), 0.25);
        // The smallest app still gets a faint shade, never more than its share.
        let tiny = size_shade(1, 4 * gb);
        assert!(tiny > 0.0 && tiny < 0.01, "tiny app shade {tiny}");
        // No size: no shade, even when nothing else has a size either.
        assert_eq!(size_shade(0, 4 * gb), 0.0);
        assert_eq!(size_shade(0, 0), 0.0);
    }

    #[test]
    fn ages_read_well() {
        let n = 1_000 * 86_400;
        assert_eq!(ago(n, n), "Today");
        assert_eq!(ago(n - 86_400, n), "Yesterday");
        assert_eq!(ago(n - 10 * 86_400, n), "10 days ago");
        assert_eq!(ago(n - 200 * 86_400, n), "7 months ago");
        assert_eq!(ago(n - 800 * 86_400, n), "2 years ago");
    }

    #[test]
    fn names_lose_the_version_they_repeat() {
        assert_eq!(display_name("Audacity 3.7.8", "3.7.8"), "Audacity");
        assert_eq!(display_name("LocalSend versione 1.17.0", "1.17.0"), "LocalSend");
        assert_eq!(display_name("Anaconda3 2025.06-1 (Python 3.13.5 64-bit)", "2025.06-1"), "Anaconda3 2025.06-1 (Python 3.13.5 64-bit)");
        assert_eq!(display_name("7-Zip", ""), "7-Zip");
    }

    #[test]
    fn updates_split_by_use() {
        let n = 1_000 * 86_400;
        let a = |last: Option<i64>| App { last_used: last, ..Default::default() };
        assert_eq!(group_of(&a(Some(n - 5 * 86_400)), n), Group::Recent);
        assert_eq!(group_of(&a(Some(n - 400 * 86_400)), n), Group::Unused);
        assert_eq!(group_of(&a(None), n), Group::Tools);
    }

    #[test]
    fn versions_compare_by_numeric_parts() {
        use std::cmp::Ordering::*;
        assert_eq!(compare_versions("3.10.0", "3.9.2"), Greater);
        assert_eq!(compare_versions("3.9.2", "3.10.0"), Less);
        assert_eq!(compare_versions("10.0", "9.99.99"), Greater);
        assert_eq!(compare_versions("1.2", "1.2.1"), Less);
        assert_eq!(compare_versions("2.5.0", "2.5.0"), Equal);
        assert_eq!(compare_versions("2025.06-1", "2025.06-2"), Less);
    }

    #[test]
    fn non_numeric_versions_come_after_numeric_ones() {
        use std::cmp::Ordering::*;
        assert_eq!(compare_versions("N-125365-g9a01c1cb6a-20260630", "99.0"), Greater);
        assert_eq!(compare_versions("1.0", "beta"), Less);
        assert_eq!(compare_versions("alpha", "Beta"), Less);
    }

    #[test]
    fn missing_versions_come_last() {
        use std::cmp::Ordering::*;
        assert_eq!(compare_versions("", "1.0"), Greater);
        assert_eq!(compare_versions("  ", "unknown"), Greater);
        assert_eq!(compare_versions("1.0", ""), Less);
        assert_eq!(compare_versions("", ""), Equal);
    }

    #[test]
    fn version_sort_goes_both_ways_with_missing_last() {
        let app = |key: &str, v: &str| App { key: key.into(), name: key.into(), version: v.into(), ..Default::default() };
        let all = [app("a", ""), app("b", "3.9.2"), app("c", "beta"), app("d", "3.10.0")];
        let mut apps: Vec<&App> = all.iter().collect();
        let keys = |apps: &[&App]| apps.iter().map(|a| a.key.clone()).collect::<Vec<_>>().join("");
        sort_shown(&mut apps, Sort::Version, false);
        assert_eq!(keys(&apps), "bdca");
        sort_shown(&mut apps, Sort::Version, true);
        assert_eq!(keys(&apps), "cdba");
    }

    #[test]
    fn clicking_the_active_heading_flips_the_direction() {
        let mut ui = AppsUi::default();
        let order = |column, desc| SortOrder { column, desc };
        assert_eq!(ui.sort, order(Sort::Name, false));
        ui.click_heading(Sort::Version);
        assert_eq!(ui.sort, order(Sort::Version, false));
        ui.click_heading(Sort::Version);
        assert_eq!(ui.sort, order(Sort::Version, true));
        ui.click_heading(Sort::Size);
        assert_eq!(ui.sort, order(Sort::Size, true), "size starts biggest first");
        ui.click_heading(Sort::Size);
        assert_eq!(ui.sort, order(Sort::Size, false));
        ui.click_heading(Sort::LastUsed);
        assert_eq!(ui.sort, order(Sort::LastUsed, true), "last opened starts newest first");
        ui.click_heading(Sort::Name);
        ui.click_heading(Sort::Name);
        assert_eq!(ui.sort, order(Sort::Name, true), "names Z to A");
    }

    #[test]
    fn button_versions_stay_short() {
        assert_eq!(short_version("4.0.2.263060742"), "4.0.2");
        assert_eq!(short_version("13.827.2.6342"), "13.827.2.6342");
        assert_eq!(name_list(&["A".into(), "B".into(), "C".into()], 2), "A, B and 1 more");
        assert_eq!(name_list(&["A".into(), "B".into()], 4), "A and B");
    }

    #[test]
    fn empty_list_says_why_it_is_empty() {
        let reading = ListNote::Instead("Scanning", Some("Reading the machine and current-user application inventory."));
        // Why the running system reported nothing, in its own words.
        #[cfg(windows)]
        let why = Some("Windows did not publish any visible uninstall entries.");
        #[cfg(target_os = "macos")]
        let why = Some("No app bundle or Homebrew cask was found in the application folders.");
        #[cfg(target_os = "linux")]
        let why = Some("The package sources on this PC list no package.");
        let nothing = ListNote::Instead("No installed applications were reported", why);
        let no_match = ListNote::Instead("No app or publisher matches what you typed.", None);
        let no_update = ListNote::Instead("No app has a newer version.", None);
        let note = |listing, total, search, group| list_note(listing, 0, total, search, group, false);

        // Reading wins over everything else, even with a search typed.
        assert_eq!(note(true, 0, "zip", ListGroup::Updates), Some(reading));
        assert_eq!(note(true, 12, "", ListGroup::All), Some(reading));
        // The system reported nothing: not a filter problem.
        assert_eq!(note(false, 0, "", ListGroup::All), Some(nothing));
        assert_eq!(note(false, 0, "zip", ListGroup::Updates), Some(nothing));
        // Apps exist but the search hides them.
        assert_eq!(note(false, 12, "  zip ", ListGroup::Updates), Some(no_match));
        assert_eq!(note(false, 12, "zip", ListGroup::All), Some(no_match));
        // Apps exist, no search, none has an update.
        assert_eq!(note(false, 12, "   ", ListGroup::Updates), Some(no_update));
    }

    #[test]
    fn a_read_in_progress_shows_above_the_apps_of_the_last_read() {
        // Refresh: the apps of the last read stay listed, the scan is told above them.
        let above = ListNote::Above("Scanning", "Reading the machine and current-user application inventory.");
        assert_eq!(list_note(true, 30, 30, "", ListGroup::All, false), Some(above));
        assert_eq!(list_note(true, 2, 30, "zip", ListGroup::Updates, false), Some(above));
        // Read: the rows alone.
        assert_eq!(list_note(false, 30, 30, "", ListGroup::All, false), None);
    }
}

/// The CSV export (issue #76).
#[cfg(test)]
mod csv_export_tests {
    use super::*;

    #[test]
    fn csv_has_the_main_columns_then_the_details() {
        let audacity = App {
            key: "HKLM\\Audacity_is1".into(),
            name: "Audacity 3.7.8".into(),
            publisher: "Audacity Team, \"Muse\"".into(),
            version: "3.7.8".into(),
            installed: "2026-01-02".into(),
            size_reported: 1000,
            size_measured: Some(2048),
            source: Source::Registry,
            winget_id: "Audacity.Audacity".into(),
            ..Default::default()
        };
        let csv = apps_csv(&[audacity]);
        let mut lines = csv.lines();
        let head: Vec<&str> = lines.next().unwrap().split(',').collect();
        assert_eq!(&head[..7], ["Application", "Publisher", "Version", "Installed", "Estimated size", "Scope", "Source"]);
        for ours in ["Newer version", "Last opened", "Size measured", "32-bit", "Registry key", "Folder", "winget id", "Uninstall"] {
            assert!(head.contains(&ours), "missing column {ours}");
        }
        let row = lines.next().unwrap();
        assert!(row.starts_with("Audacity 3.7.8,\"Audacity Team, \"\"Muse\"\"\",3.7.8,2026-01-02,1000,Machine,Registry,"), "{row}");
        assert!(row.contains(",2048,no,Audacity_is1,"), "{row}");
        assert!(lines.next().is_none());
    }

    #[test]
    fn fields_with_commas_and_quotes_are_quoted() {
        let a = App {
            name: "Foo, the \"best\" app".into(),
            publisher: "Acme, Inc.".into(),
            version: "1.2".into(),
            size_reported: 2048,
            uninstall: "\"C:\\Program Files\\Foo\\uninst.exe\" /S".into(),
            ..Default::default()
        };
        let csv = apps_csv(&[a]);
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("Application,Publisher,Version,"));
        assert_eq!(lines[1], "\"Foo, the \"\"best\"\" app\",\"Acme, Inc.\",1.2,,2048,Machine,Registry,,,,no,,,,\"\"\"C:\\Program Files\\Foo\\uninst.exe\"\" /S\"");
    }

    #[test]
    fn plain_fields_stay_bare() {
        let a = App { name: "Bar".into(), publisher: "Acme".into(), user_scope: true, size_measured: Some(10), source: apps::Source::Msix, ..Default::default() };
        assert_eq!(apps_csv(&[a]).lines().nth(1), Some("Bar,Acme,,,0,Current user,MSIX,,,10,no,,,,"));
    }

    #[test]
    fn a_store_app_has_no_registry_key_and_is_uninstalled_by_its_package() {
        let calc = App {
            key: "MSIX\\Microsoft.WindowsCalculator_11.2502.2.0_x64__8wekyb3d8bbwe".into(),
            name: "Calculator".into(),
            user_scope: true,
            source: Source::Msix,
            package: "Microsoft.WindowsCalculator_11.2502.2.0_x64__8wekyb3d8bbwe".into(),
            ..Default::default()
        };
        let row = apps_csv(std::slice::from_ref(&calc));
        let row = row.lines().nth(1).unwrap();
        assert!(row.ends_with(",no,,,,Microsoft.WindowsCalculator_11.2502.2.0_x64__8wekyb3d8bbwe"), "no registry key; Uninstall is the package: {row}");
        let details = details_text(&calc);
        assert!(!details.contains("Registry key"), "no Registry key line: {details}");
        assert!(details.ends_with("Uninstall: Microsoft.WindowsCalculator_11.2502.2.0_x64__8wekyb3d8bbwe"), "{details}");

        let classic = App { key: "HKLM\\Audacity_is1".into(), uninstall: "unins000.exe".into(), ..Default::default() };
        assert!(details_text(&classic).contains("\nRegistry key: Audacity_is1\n"), "a classic program keeps its key");
    }
}

/// The page without the system's uninstall registry (issue #116).
#[cfg(test)]
mod unavailable_registry_tests {
    use super::*;
    use crate::availability::Availability;

    /// The words of one frame of a page listing `Tool`, selected or ticked,
    /// on a system with `availability`.
    fn words_of_page(ticked: bool, availability: Availability) -> Vec<String> {
        let (ctx, _) = AddonContext::recording();
        let ctx = ctx.on(availability);
        let hub = Hub::new(ctx.clone());
        hub.lock().apps = vec![App { key: "HKLM\\Tool".into(), name: "Tool".into(), uninstall: "tool.exe /S".into(), ..Default::default() }];
        let mut page = AppsPage::new(hub, ctx);
        page.apps_ui.started = true;
        page.apps_ui.list_group = Some(ListGroup::All);
        page.apps_ui.show_tools = true;
        if ticked {
            page.apps_ui.checked.insert("HKLM\\Tool".into());
            page.apps_ui.checked.insert("HKLM\\Other".into());
            page.apps.lock().apps.push(App { key: "HKLM\\Other".into(), name: "Other".into(), uninstall: "other.exe /S".into(), ..Default::default() });
        } else {
            page.apps_ui.selected = Some("HKLM\\Tool".into());
        }
        let ui_ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        crate::test_ui::texts(&crate::test_ui::run(&ui_ctx, (1500.0, 900.0), vec![], |ui| page.ui(ui)))
    }

    #[test]
    fn the_page_speaks_italian_when_italian_is_chosen() {
        crate::i18n::apply_choice("it");
        let words = words_of_page(false, Availability::everything());
        crate::i18n::apply_choice("");
        for italian in ["Altre azioni", "Tutte le app", "App dello Store", "Applicazione", "Versione", "Dimensione", "Copia dettagli", "Disinstalla\u{2026}"] {
            assert!(words.iter().any(|w| w.starts_with(italian)), "{italian:?} is shown: {words:?}");
        }
        assert!(!words.iter().any(|w| w.starts_with("All apps") || w == "Copy details"), "no English left: {words:?}");
    }

    #[test]
    fn an_unavailable_uninstall_registry_hides_the_uninstall_buttons_and_the_page_stays() {
        let uninstalls = |words: &[String]| words.iter().filter(|w| w.starts_with("Uninstall")).count();
        for ticked in [false, true] {
            assert!(uninstalls(&words_of_page(ticked, Availability::everything())) > 0, "the buttons are there when the registry is (ticked: {ticked})");
            let words = words_of_page(ticked, Availability::everything_without(&[SystemFacility::UninstallRegistry]));
            assert_eq!(uninstalls(&words), 0, "no uninstall offered (ticked: {ticked}): {words:?}");
            assert!(words.iter().any(|w| w == "Tool" || w.starts_with("Tool")), "the page and its apps stay (ticked: {ticked}): {words:?}");
        }
    }
}

/// The page on Linux, whose rows come from its sources (spec #271).
#[cfg(all(test, target_os = "linux"))]
mod linux_tests {
    use super::*;
    use crate::platform::uninstaller::Installation;

    fn package(package: &str, name: &str, desktop_app: bool) -> App {
        App { key: format!("pacman\\{package}"), name: name.into(), package: package.into(), version: "1.0-1".into(), source: Source::Pacman, desktop_app, ..Default::default() }
    }

    /// The words of one frame of the page over `apps`, after `set` (the
    /// hub's state and the page's choices).
    fn words_of_page(apps: Vec<App>, set: impl FnOnce(&mut AppsPage)) -> Vec<String> {
        let (ctx, _) = AddonContext::recording();
        let ctx = ctx.on(crate::availability::Availability::this_system());
        let hub = Hub::new(ctx.clone());
        hub.lock().apps = apps;
        hub.lock().listed_at = "now".into();
        let mut page = AppsPage::new(hub, ctx);
        page.apps_ui.started = true;
        set(&mut page);
        let ui_ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        crate::test_ui::texts(&crate::test_ui::run(&ui_ctx, (1500.0, 900.0), vec![], |ui| page.ui(ui)))
    }

    fn has(words: &[String], text: &str) -> bool {
        words.iter().any(|w| w.contains(text))
    }

    #[test]
    fn by_default_only_desktop_apps_are_listed_and_the_note_counts_the_others() {
        let apps = || vec![package("firefox", "Firefox", true), package("glibc", "glibc", false), package("helper-tool", "helper-tool", false)];
        let words = words_of_page(apps(), |_| {});
        assert!(has(&words, "Firefox"), "{words:?}");
        assert!(!has(&words, "glibc") && !has(&words, "helper-tool"), "{words:?}");
        assert!(has(&words, "2 packages hidden"), "{words:?}");

        let words = words_of_page(apps(), |p| p.all_packages = true);
        assert!(has(&words, "Firefox") && has(&words, "glibc") && has(&words, "helper-tool"), "{words:?}");
        assert!(!has(&words, "hidden"), "{words:?}");
    }

    #[test]
    fn modify_repair_last_opened_and_launches_are_not_shown() {
        let words = words_of_page(vec![package("firefox", "Firefox", true)], |p| p.apps_ui.selected = Some("pacman\\firefox".into()));
        assert!(has(&words, "Uninstall"), "the row's actions are there: {words:?}");
        for hidden in ["Last opened", "opened", "Modify", "Repair", "launches"] {
            assert!(!has(&words, hidden), "{hidden:?} is not shown: {words:?}");
        }
        assert!(has(&words, "pacman"), "its source is: {words:?}");
        assert!(!has(&words, "Registry key") && !has(&words, "winget"), "no Windows facts: {words:?}");
    }

    #[test]
    fn the_updates_group_shows_only_when_a_source_can_check() {
        let newer = || vec![App { available: "2.0-1".into(), ..package("firefox", "Firefox", true) }, package("gimp", "GIMP", true)];
        let words = words_of_page(vec![package("firefox", "Firefox", true)], |_| {});
        assert!(!words.iter().any(|w| w.starts_with("Updates")), "no source can check: {words:?}");

        let words = words_of_page(newer(), |p| {
            p.apps.lock().sources_checked = true;
            p.apps_ui.list_group = Some(ListGroup::Updates);
        });
        assert!(words.iter().any(|w| w.starts_with("Updates")), "{words:?}");
        assert!(has(&words, "Firefox") && !has(&words, "GIMP"), "only the row with a newer version: {words:?}");
        assert!(has(&words, "2.0-1"), "{words:?}");
    }

    #[test]
    fn the_updates_group_follows_whether_a_source_could_check_not_the_rows() {
        let newer = || vec![App { available: "2.0-1".into(), ..package("firefox", "Firefox", true) }];
        let updates = |words: &[String]| words.iter().any(|w| w.starts_with("Updates"));
        let words = words_of_page(newer(), |p| p.apps.lock().sources_checked = false);
        assert!(!updates(&words), "hidden when no source could check, even with a newer version: {words:?}");
        let words = words_of_page(newer(), |p| p.apps.lock().sources_checked = true);
        assert!(updates(&words), "shown beside All apps when one could: {words:?}");
        let words = words_of_page(vec![package("firefox", "Firefox", true)], |p| p.apps.lock().sources_checked = true);
        assert!(updates(&words), "shown when one could, even with nothing newer: {words:?}");
    }

    #[test]
    fn snap_rows_are_store_apps() {
        let snap = App { key: "snap\\firefox".into(), name: "Firefox".into(), package: "firefox".into(), version: "134.0".into(), source: Source::Snap, desktop_app: true, ..Default::default() };
        let words = words_of_page(vec![snap, package("gimp", "GIMP", true)], |p| p.apps_ui.list_group = Some(ListGroup::Store));
        assert!(has(&words, "Firefox") && !has(&words, "GIMP"), "the Snap, not the pacman row: {words:?}");
        assert!(words.iter().any(|w| w.starts_with("Store apps") && w.contains('1')), "counted under Store apps: {words:?}");
    }

    fn flatpak(id: &str, name: &str, runtime: bool) -> App {
        App { key: format!("flatpak\\system\\{id}"), name: name.into(), package: id.into(), version: "1".into(), source: Source::Flatpak, desktop_app: !runtime, ..Default::default() }
    }

    #[test]
    fn flatpak_apps_are_store_apps_and_runtimes_only_packages() {
        let apps = || vec![flatpak("org.mozilla.firefox", "Firefox", false), flatpak("org.gnome.Platform", "GNOME Platform", true), package("gimp", "GIMP", true)];
        let words = words_of_page(apps(), |p| p.apps_ui.list_group = Some(ListGroup::Store));
        assert!(has(&words, "Firefox") && !has(&words, "GIMP"), "the Flatpak app, not the pacman one: {words:?}");
        assert!(!has(&words, "GNOME Platform"), "a runtime is hidden among desktop apps: {words:?}");
        assert!(has(&words, "1 package hidden"), "{words:?}");

        let words = words_of_page(apps(), |p| p.all_packages = true);
        assert!(has(&words, "GNOME Platform") && has(&words, "Firefox"), "{words:?}");
    }

    #[test]
    fn the_empty_list_says_why_in_linux_words() {
        let words = words_of_page(Vec::new(), |p| p.apps.lock().no_source = true);
        assert!(has(&words, "No installed applications were reported"), "{words:?}");
        assert!(has(&words, "No package source was found on this PC"), "{words:?}");
        assert!(!has(&words, "list no package"), "{words:?}");

        let words = words_of_page(Vec::new(), |_| {});
        assert!(has(&words, "The package sources on this PC list no package"), "{words:?}");
        assert!(!has(&words, "No package source was found"), "{words:?}");
    }

    #[test]
    fn a_source_that_could_not_be_read_is_named_under_the_list() {
        let unread = vec![apps::Unread { source: Source::Pacman, why: "its local database could not be read (Permission denied)".into() }];
        let words = words_of_page(vec![package("firefox", "Firefox", true)], |p| p.apps.lock().unread = unread);
        assert!(has(&words, "Firefox"), "the other rows stay: {words:?}");
        assert!(has(&words, "pacman: its local database could not be read (Permission denied)"), "{words:?}");

        let words = words_of_page(vec![package("firefox", "Firefox", true)], |_| {});
        assert!(!has(&words, "could not be read"), "{words:?}");
    }

    #[test]
    fn a_source_that_could_not_check_for_newer_versions_is_named_under_the_list() {
        let unchecked = vec![apps::Unchecked { source: Source::Pacman, why: "update checks need pacman-contrib (checkupdates is not installed)".into() }];
        let words = words_of_page(vec![package("firefox", "Firefox", true)], |p| p.apps.lock().unchecked = unchecked);
        assert!(has(&words, "pacman: update checks need pacman-contrib (checkupdates is not installed)."), "{words:?}");
        assert!(!has(&words, "The list is incomplete"), "every row was read: {words:?}");

        let words = words_of_page(vec![package("firefox", "Firefox", true)], |_| {});
        assert!(!has(&words, "pacman-contrib (checkupdates is not installed)"), "{words:?}");
    }

    #[test]
    fn a_held_package_says_so_on_its_row_and_in_the_side_panel() {
        let vlc = App { key: "dpkg\\vlc".into(), name: "VLC media player".into(), package: "vlc".into(), publisher: "Debian Multimedia Maintainers".into(), version: "3.0.21".into(), source: Source::Dpkg, desktop_app: true, held: true, ..Default::default() };
        let words = words_of_page(vec![vlc.clone()], |_| {});
        assert!(has(&words, "Debian Multimedia Maintainers \u{00b7} held"), "the row: {words:?}");
        let words = words_of_page(vec![vlc], |p| p.apps_ui.selected = Some("dpkg\\vlc".into()));
        assert!(has(&words, "Held") && has(&words, "apt-mark hold"), "the side panel: {words:?}");

        let words = words_of_page(vec![package("gimp", "GIMP", true)], |p| p.apps_ui.selected = Some("pacman\\gimp".into()));
        assert!(!has(&words, "held") && !has(&words, "Held"), "{words:?}");
    }

    #[test]
    fn updating_one_pacman_row_asks_first_because_it_upgrades_the_whole_system() {
        let (ctx, runner) = AddonContext::recording();
        let hub = Hub::new(ctx.clone());
        let gimp = App { available: "2.0-1".into(), ..package("gimp", "GIMP", true) };
        hub.lock().apps = vec![gimp.clone()];
        let mut page = AppsPage::new(hub, ctx);
        page.update_one(&gimp);
        assert_eq!(page.apps_ui.confirm_update, Some(vec!["pacman\\gimp".to_string()]));
        assert!(!page.apps.running() && runner.launches().is_empty(), "nothing starts before the confirmation");

        let words = words_of_page(vec![gimp], |p| p.apps_ui.confirm_update = Some(vec!["pacman\\gimp".into()]));
        assert!(has(&words, "upgrades the whole system"), "{words:?}");
    }

    #[test]
    fn the_sources_band_offers_update_all_when_rows_have_a_newer_version() {
        let newer = || vec![App { available: "2.0-1".into(), ..package("firefox", "Firefox", true) }, App { available: "3.0-1".into(), ..package("gimp", "GIMP", true) }, package("vlc", "VLC", true)];
        let words = words_of_page(newer(), |p| p.apps.lock().sources_checked = true);
        assert!(has(&words, "Update all (2)"), "the rows with a newer version: {words:?}");

        let words = words_of_page(newer(), |p| p.apps.lock().sources_checked = false);
        assert!(!has(&words, "Update all"), "no source could check: {words:?}");
        let words = words_of_page(vec![package("vlc", "VLC", true)], |p| p.apps.lock().sources_checked = true);
        assert!(!has(&words, "Update all"), "nothing is newer: {words:?}");
        let words = words_of_page(newer(), |p| {
            let mut st = p.apps.lock();
            st.sources_checked = true;
            st.busy = Some("Updating Firefox".into());
        });
        assert!(!has(&words, "Update all"), "a job is running: {words:?}");
    }

    #[test]
    fn while_the_list_is_read_the_sources_band_says_it_is_checking_not_that_nothing_can_check() {
        let words = words_of_page(vec![package("firefox", "Firefox", true)], |p| p.apps.lock().listing = true);
        assert!(has(&words, "Checking for newer versions"), "{words:?}");
        assert!(!has(&words, "Newer versions are not checked") && !has(&words, "install pacman-contrib"), "{words:?}");

        let words = words_of_page(vec![package("firefox", "Firefox", true)], |p| p.apps.lock().listing = false);
        assert!(has(&words, "Newer versions are not checked on this PC"), "once read, no source could check: {words:?}");
    }

    #[test]
    fn update_all_asks_first_for_every_listed_row_with_a_newer_version() {
        let (ctx, runner) = AddonContext::recording();
        let hub = Hub::new(ctx.clone());
        let firefox = App { available: "2.0-1".into(), ..package("firefox", "Firefox", true) };
        let gimp = App { available: "3.0-1".into(), ..package("gimp", "GIMP", true) };
        let list = vec![firefox, package("vlc", "VLC", true), gimp];
        hub.lock().apps = list.clone();
        let mut page = AppsPage::new(hub, ctx);
        page.update_all(&list);
        assert_eq!(page.apps_ui.confirm_update, Some(vec!["pacman\\firefox".to_string(), "pacman\\gimp".into()]));
        assert!(!page.apps.running() && runner.launches().is_empty(), "nothing starts before the confirmation");
    }

    #[test]
    fn confirming_updates_from_several_sources_says_what_each_source_does() {
        let maps = App { key: "flatpak\\org.gnome.Maps".into(), name: "Maps".into(), package: "org.gnome.Maps".into(), version: "46".into(), available: "47".into(), source: Source::Flatpak, desktop_app: true, ..Default::default() };
        let gimp = App { available: "3.0-1".into(), ..package("gimp", "GIMP", true) };
        // The side panel shows Maps, whose note is not pacman's.
        let words = words_of_page(vec![maps, gimp], |p| {
            p.apps_ui.selected = Some("flatpak\\org.gnome.Maps".into());
            p.apps_ui.confirm_update = Some(vec!["flatpak\\org.gnome.Maps".into(), "pacman\\gimp".into()]);
        });
        assert!(has(&words, "upgrades the whole system"), "pacman's note, though its row is not first: {words:?}");
        assert!(has(&words, "Their source updates them"), "the other source's note: {words:?}");
    }

    #[test]
    fn a_job_running_as_root_says_it_cant_be_stopped_and_offers_no_stop() {
        let busy = |as_root: bool, waiting: bool| {
            words_of_page(vec![package("firefox", "Firefox", true)], move |p| {
                let mut st = p.apps.lock();
                st.busy = Some("Uninstalling Firefox".into());
                (st.as_root, st.waiting) = (as_root, waiting);
            })
        };
        let words = busy(true, false);
        assert!(has(&words, "administrator rights") && has(&words, "can't be stopped"), "{words:?}");
        assert!(!words.iter().any(|w| w == "Stop"), "{words:?}");

        let words = busy(false, true);
        assert!(words.iter().any(|w| w == "Stop"), "the user's own job can be stopped: {words:?}");
        assert!(!has(&words, "can't be stopped"), "{words:?}");
    }

    #[test]
    fn the_side_panel_names_the_package_id_and_the_desktop_entry() {
        let gimp = App { entry: "/usr/share/applications/gimp.desktop".into(), ..package("gimp", "GNU Image Manipulation Program", true) };
        let words = words_of_page(vec![gimp], |p| p.apps_ui.selected = Some("pacman\\gimp".into()));
        assert!(has(&words, "Package") && words.iter().any(|w| w == "gimp"), "{words:?}");
        assert!(has(&words, "Desktop entry") && has(&words, "/usr/share/applications/gimp.desktop"), "{words:?}");

        let words = words_of_page(vec![package("glibc", "glibc", true)], |p| p.apps_ui.selected = Some("pacman\\glibc".into()));
        assert!(!has(&words, "Desktop entry"), "none recorded: {words:?}");
    }

    #[test]
    fn a_flatpak_of_another_installation_names_it_on_its_row_and_in_the_side_panel() {
        let key = "flatpak\\installation=sdcard\\org.mozilla.firefox";
        let sd = App { key: key.into(), publisher: "flathub".into(), installation: Installation::Named { id: "sdcard".into(), name: "SD card".into() }, ..flatpak("org.mozilla.firefox", "Firefox", false) };
        let words = words_of_page(vec![sd.clone()], |_| {});
        assert!(has(&words, "flathub \u{00b7} SD card"), "the row: {words:?}");
        let words = words_of_page(vec![sd], |p| p.apps_ui.selected = Some(key.into()));
        assert!(words.iter().any(|w| w == "Installation") && words.iter().any(|w| w == "SD card"), "the side panel: {words:?}");

        let words = words_of_page(vec![flatpak("org.gimp.GIMP", "GIMP", false)], |p| p.apps_ui.selected = Some("flatpak\\system\\org.gimp.GIMP".into()));
        assert!(!words.iter().any(|w| w == "Installation"), "the default installations as before: {words:?}");
    }

    #[test]
    fn search_matches_the_package_id_too() {
        let apps = || vec![flatpak("org.mozilla.firefox", "Firefox", false), package("gimp", "GIMP", true)];
        let words = words_of_page(apps(), |p| p.apps_ui.search = "mozilla".into());
        assert!(has(&words, "Firefox") && !has(&words, "GIMP"), "found by its package id: {words:?}");
        let words = words_of_page(apps(), |p| p.apps_ui.search = "gim".into());
        assert!(has(&words, "GIMP") && !has(&words, "Firefox"), "still by its name: {words:?}");
    }
}
