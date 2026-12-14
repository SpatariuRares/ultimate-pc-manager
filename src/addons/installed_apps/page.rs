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


mod dialogs;
mod format;
mod layout;
mod list;
mod side;

pub use format::*;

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
            a.source.english_label().into(),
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
mod tests;

/// The CSV export (issue #76).
#[cfg(test)]
mod csv_export_tests;

/// The page without the system's uninstall registry (issue #116).
#[cfg(test)]
mod unavailable_registry_tests;

/// The page on Linux, whose rows come from its sources (spec #271).
#[cfg(all(test, target_os = "linux"))]
mod linux_tests;
