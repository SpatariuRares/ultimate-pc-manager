//! The Installed Apps add-on: installed programs, their updates (winget)
//! and uninstalling them. Reading the list and asking winget stop at once
//! when the add-on is turned off; an update, uninstall or setup that is
//! running is not cut short: the add-on turns off when it ends, and starts
//! no further app of a batch meanwhile.

/// The list of apps, winget and the operations on them.
pub mod apps;
/// The Installed Apps page.
pub mod page;
/// Its words on the running system.
pub mod words;

use crate::i18n::{t as tr, tn};
use crate::addons::overview::Intensity;
use crate::addons::{is_default, read_settings, write_settings, Addon, Consumption, Declared, Asked, Capability, PathOwner, Requirements};
use crate::platform::{Action, AddonContext, PageContext};

use apps::Hub;

/// Its id (also in its install-queue requests).
const ID: &str = "installed-apps";
use page::AppsPage;

/// The add-on: its page while it is on, and while it waits to turn off.
#[derive(Default)]
pub struct InstalledApps {
    /// The page and its background work, while the add-on is on. Turned
    /// off during an update, uninstall or setup, the page stays (its hub
    /// stopped) to follow that operation until it ends.
    page: Option<AppsPage>,
    /// Its settings; the group and sort are taken from the page while
    /// there is one.
    prefs: Prefs,
}

/// Installed Apps' own settings, as saved: a default value is left out,
/// and the fields it does not know are kept as they were.
#[derive(serde::Deserialize, serde::Serialize, Default, Clone)]
#[serde(default)]
struct Prefs {
    /// The group of apps listed (None: Updates when there are updates).
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<page::ListGroup>,
    /// Saved as "sort" and "sortDesc" (see [`page::SortOrder`]).
    #[serde(flatten)]
    sort: page::SortOrder,
    /// "Check for updates when the page opens" (off by default).
    #[serde(rename = "checkOnOpen", skip_serializing_if = "is_default")]
    check_on_open: bool,
    /// The Summary tile is on (off by default).
    #[serde(rename = "summaryTile", skip_serializing_if = "is_default")]
    summary_tile: bool,
    /// Every package of the system's sources is listed, not only the
    /// desktop apps (off by default; Linux only).
    #[serde(rename = "allPackages", skip_serializing_if = "is_default")]
    all_packages: bool,
    /// The fields of newer versions, written back untouched.
    #[serde(flatten)]
    rest: serde_json::Map<String, serde_json::Value>,
}

impl Prefs {
    /// Puts the saved group, sort and "Check for updates when the page
    /// opens" on the page.
    fn apply_to(&self, page: &mut AppsPage) {
        page.apps_ui.list_group = self.group;
        page.apps_ui.sort = self.sort;
        page.check_on_open = self.check_on_open;
        page.all_packages = self.all_packages;
    }
}

impl InstalledApps {
    /// The page while the add-on is on (or waits to turn off).
    #[cfg(test)]
    pub fn page(&mut self) -> Option<&mut AppsPage> {
        self.page.as_mut()
    }

    /// The Summary tile's lines: how many apps have a newer version and
    /// when winget was asked. Only when the tile is on and the user
    /// pressed Check in this session; the tile never starts a check.
    pub fn summary_lines(&self) -> Option<Vec<String>> {
        if !self.prefs.summary_tile {
            return None;
        }
        let st = self.page.as_ref()?.apps.lock();
        if !st.checked_by_hand {
            return None;
        }
        let newer = st.apps.iter().filter(|a| a.has_update()).count();
        let found = tn("installedApps.newer", newer as u64, &[]);
        Some(crate::addons::checked_tile_lines(found, &st.checked_at))
    }

    /// The settings with the page's current choices.
    fn current(&self) -> Prefs {
        let mut prefs = self.prefs.clone();
        if let Some(page) = &self.page {
            prefs.group = page.apps_ui.list_group;
            prefs.sort = page.apps_ui.sort;
            prefs.all_packages = page.all_packages;
        }
        prefs
    }
}

impl Addon for InstalledApps {
    fn id(&self) -> &'static str {
        ID
    }
    fn description(&self) -> &'static str {
        crate::i18n::t(words::WORDS.description)
    }
    fn requirements(&self) -> Requirements {
        Requirements { note: words::WORDS.requirements.note.map(crate::i18n::t), ..words::WORDS.requirements }
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: Declared::MEDIUM, network: Declared::new(Intensity::Low, "installedApps.use.network"), disk: Declared::new(Intensity::Low, "installedApps.use.disk"), when: "addons.use.onOpenAndActions" }
    }

    /// Cheap: the list is read when the page first opens. A page left
    /// from waiting to turn off is replaced by a fresh one.
    /// The page opens on the group and sort last chosen.
    fn start(&mut self, context: &AddonContext) {
        self.prefs = self.current();
        let mut page = AppsPage::new(Hub::new(context.clone()), context.clone());
        self.prefs.apply_to(&mut page);
        self.page = Some(page);
    }

    /// Its settings ([`Prefs`]); `Null` while nothing was chosen nor saved.
    fn settings(&self) -> serde_json::Value {
        write_settings(&self.current())
    }

    fn load_settings(&mut self, settings: &serde_json::Value) {
        self.prefs = read_settings(settings);
        if let Some(page) = &mut self.page {
            self.prefs.apply_to(page);
        }
    }

    /// "Check for updates when the page opens", desktop apps or all
    /// packages (Linux) and the Summary tile; the
    /// six months after which an app counts as unused stay fixed.
    fn settings_section(&mut self, ui: &mut egui::Ui, _page: &mut PageContext) {
        use crate::widgets::parts::{group_heading, setting_switch};
        group_heading(ui, tr("installedApps.settings.updates"));
        if setting_switch(ui, tr("installedApps.settings.checkOnOpen"), None, &mut self.prefs.check_on_open) {
            if let Some(page) = &mut self.page {
                page.check_on_open = self.prefs.check_on_open;
            }
        }
        // Only where the list holds the packages of the system's sources.
        if apps::PACKAGE_VIEW {
            group_heading(ui, tr("installedApps.settings.list"));
            if setting_switch(ui, tr("installedApps.settings.allPackages"), Some(tr("installedApps.settings.allPackagesHint")), &mut self.prefs.all_packages) {
                if let Some(page) = &mut self.page {
                    page.all_packages = self.prefs.all_packages;
                }
            }
        }
        group_heading(ui, tr("installedApps.settings.summary"));
        setting_switch(ui, tr("installedApps.settings.tile"), Some(tr("installedApps.settings.tileHint")), &mut self.prefs.summary_tile);
    }

    /// How many apps have a newer version, once the user checked.
    fn summary(&mut self, ui: &mut egui::Ui, page: &mut PageContext) {
        if let Some(lines) = self.summary_lines() {
            crate::addons::summary_tile(ui, page, self.name(), lines);
        }
    }

    /// Stops the hub; the page goes at once unless an operation it must
    /// not cut short still runs, which the page keeps following. The
    /// group and sort chosen are kept.
    fn stop(&mut self) {
        self.prefs = self.current();
        if let Some(page) = &self.page {
            page.apps.stop();
            if !page.apps.running() {
                self.page = None;
            }
        }
    }

    fn uninterruptible(&self) -> bool {
        self.page.as_ref().is_some_and(|p| p.apps.running())
    }

    fn ui(&mut self, ui: &mut egui::Ui, ctx: &mut PageContext) {
        if let Some(page) = &mut self.page {
            page.ui(ui);
            ctx.actions.extend(page.said.drain(..).map(Action::Say));
        }
    }

    fn refresh(&mut self) {
        if let Some(page) = &self.page {
            page.apps.refresh();
        }
    }

    /// Re-reads its list after another add-on's install job (its own
    /// updates and uninstalls re-read it themselves).
    fn packages_changed(&mut self, by: &'static str) {
        if let (Some(page), false) = (&self.page, by == ID) {
            page.apps.packages_changed();
        }
    }

    fn offers(&mut self, asked: Asked) -> Option<Capability<'_>> {
        match asked {
            Asked::PathOwner => Some(Capability::PathOwner(self)),
            Asked::ReportSection => Some(Capability::ReportSection(self)),
            _ => None,
        }
    }

    fn report_section_title(&self) -> Option<&'static str> {
        Some(REPORT_TITLE)
    }
}

/// The title of its section in the system report.
const REPORT_TITLE: &str = "Installed apps";

/// Said in the report while the list is first read.
pub const REPORT_READING: &str = "Still reading the list of installed apps; the report updates when it is read.";

impl crate::addons::ReportSection for InstalledApps {
    /// One row per app: its name, then version, publisher and where it
    /// comes from. The list is read now when the page has not read it yet.
    fn report_section(&mut self) -> crate::addons::report::Section {
        use crate::addons::report::{Row, Section};
        let Some(page) = &self.page else {
            return Section::failed(REPORT_TITLE, "The add-on has not started.");
        };
        let (listing, read, message) = {
            let st = page.apps.lock();
            (st.listing, !st.listed_at.is_empty(), st.message.clone())
        };
        if !read && !listing {
            page.apps.refresh();
        }
        if !read {
            return match message {
                Some((why, true)) => Section::failed(REPORT_TITLE, why),
                _ => Section::failed(REPORT_TITLE, REPORT_READING),
            };
        }
        let st = page.apps.lock();
        let mut apps: Vec<&apps::App> = st.apps.iter().collect();
        apps.sort_by_key(|a| a.name.to_lowercase());
        let rows = apps
            .into_iter()
            .map(|a| {
                let details = [a.version.as_str(), a.publisher.as_str(), a.source.label()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" \u{b7} ");
                Row::plain(a.name.clone(), details)
            })
            .collect::<Vec<Row>>();
        // Shown only on the System report page: it follows the language.
        let about = tn("installedApps.report.about", rows.len() as u64, &[]);
        Section::new(REPORT_TITLE, rows).about(about).empty("No app is listed.")
    }
}

impl PathOwner for InstalledApps {
    /// The app whose own folder holds `path` (Disk Space links to it).
    /// Only apps already listed count: the list is read when the page
    /// first opens.
    fn owner_of(&self, path: &std::path::Path) -> Option<String> {
        let page = self.page.as_ref()?;
        let st = page.apps.lock();
        owner(&st.apps, path).map(|a| a.name.clone())
    }

    /// Selects that app's row and clears what would hide it.
    fn reveal(&mut self, path: &std::path::Path) {
        let Some(page) = &mut self.page else {
            return;
        };
        let key = owner(&page.apps.lock().apps, path).map(|a| a.key.clone());
        if let Some(key) = key {
            page.apps_ui.reveal(key);
        }
    }
}

/// The app whose own folder holds `path`, the deepest one when folders
/// nest (case and a trailing `\` aside).
fn owner<'a>(apps: &'a [apps::App], path: &std::path::Path) -> Option<&'a apps::App> {
    let norm = |s: &str| s.replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let file = norm(&path.to_string_lossy());
    apps.iter()
        .filter_map(|a| a.folder().map(|f| (a, norm(&f))))
        .filter(|(_, dir)| !dir.is_empty() && file.strip_prefix(dir.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\')))
        .max_by_key(|(_, dir)| dir.len())
        .map(|(a, _)| a)
}

#[cfg(test)]
mod tests;
