//! The Package Manager add-on: installs, updates and removes programs from
//! winget's catalogs. Starting it launches nothing; opening its page checks
//! that winget is ready (missing, not registered, too old or ready), offers
//! the matching repair, and then runs the first catalog update.
//!
//! A search runs when Enter is pressed (never when the page opens) in every
//! registered catalog; results already installed are marked. Installing a
//! result enters the app's install queue, runs the catalog with fixed
//! arguments and a log, then checks that the package shows as installed.
//!
//! A bundle (see [`bundle`]) is made from the installed packages plus
//! manual entries (name and link) and saved; opened, its ticked entries
//! install in series, the manual ones listed in the summary with their link.
//! Each package entry shows its version and scope, editable before starting
//! (empty: the latest version, winget's default scope). A `winget export`
//! file opens as a bundle, and a bundle exports to one without its manual
//! entries ([`winget_file`]).
//!
//! Turning it off ends what runs and drops every late result, except an
//! install, which finishes while the page follows it.
//!
//! Each series keeps a journal on disk ([`journal`]): a run cut short is
//! offered at the next start ("Continue" installs only what is missing),
//! and closing the app during a series asks first.
//!
//! Its settings, saved under its id and kept while it is off: automatic
//! acceptance of the agreements (on by default, with a note on the page
//! until the first install), the bundle folder and the results' sort.

/// The AUR through paru or yay: a source on Arch-based Linux.
pub mod aur;
/// A series of installs: each package's status, the order, the summary.
pub mod batch;
/// Bundles: the format of a list of programs in a file.
pub mod bundle;
/// Catalogs: the interface every catalog answers, and winget's.
pub mod catalog;
/// The curated table of one app's ids across catalogs, for bundles made on
/// another system.
pub mod equivalents;
/// Flatpak's apps: a source on Linux.
pub mod flatpak;
/// Homebrew's formulae and casks: the source on macOS.
pub mod homebrew;
/// The installed packages: updates and uninstalls (#118).
pub mod installed;
/// The journal of a series on disk, and resuming an interrupted one.
pub mod journal;
/// PackageKit's packages: the distribution's own, a source on Linux.
pub mod packagekit;
/// The page's layout in Design A: band, scopes, list and side panel.
pub mod page;
/// Whether winget can be used, and how to repair it.
pub mod readiness;
/// Snap's apps: a source on Linux when snapd is present.
pub mod snap;
/// `winget export` files: imported as a bundle and written from one.
pub mod winget_file;
/// Its description, requirements and source facility on the running system.
pub mod words;
/// The page's data: the check, the search, installs, commands and the
/// series, as the background work fills them.
mod model;
/// Where its logs, journals and bundles go.
mod paths;
/// Installs, single and in series, and the logs they open.
mod series;
/// The background checks: sources, catalog update, repairs, the queue.
mod work;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui::{RichText, Ui};

use crate::i18n::{t as tr, tf, tn};

use crate::addons::overview::Intensity;
use crate::addons::{is_default, read_settings, write_settings, Addon, Consumption, Declared, Requirements, CloseWait, Asked, Capability};
use crate::platform::install_queue::{Request, Work};
use crate::platform::series::{Run, Series};
use crate::availability::Availability;
use crate::platform::{lock_state, Action, AddonContext, Generation, Job, PageContext, Ran};

use batch::{Item, Kind, Status};
use bundle::BundleView;
use catalog::{ExitClass, Found, PackageSource, Pin, Target};
use readiness::{Readiness, Repair};

/// The add-on's id, and its page's.
pub const ID: &str = "package-manager";

/// The status bar's link, from the start of the app, to a run that was
/// interrupted (its key); it opens the page, which offers to continue it.
pub const INTERRUPTED_NOTICE: &str = "packageManager.notice.interrupted";

/// The note above the search until the first install, while agreements
/// are accepted automatically (its key).
pub const AGREEMENTS_NOTE: &str = "packageManager.notice.agreements";

pub use model::{exit_code, log_folder_failed, on_picked, search_text, Batch, Catalogs, Check, Column, Command, Install, Outcome, Search, State};
use model::{code_text, sort_packages};
use paths::{default_bundle_folder, default_journals, default_logs, log_path};
#[cfg(test)]
use paths::bundle_folder_in;
use series::catalog_needs_admin;
#[cfg(test)]
use series::EndBatch;

/// The page's commands waiting for its next frame.
type Commands = Arc<Mutex<Vec<Command>>>;

/// Its settings, saved under its id; fields left at their default are not
/// written.
#[derive(serde::Deserialize, serde::Serialize, Clone, Debug, PartialEq)]
#[serde(default)]
struct Prefs {
    /// Accept the package's and the catalog's agreements without asking
    /// (on by default).
    #[serde(rename = "acceptAgreements", skip_serializing_if = "is_true")]
    accept_agreements: bool,
    /// Where bundles are saved and opened (None: the Documents folder).
    #[serde(rename = "bundleFolder", skip_serializing_if = "Option::is_none")]
    bundle_folder: Option<String>,
    /// The column the results are sorted by (None: the catalogs' order).
    #[serde(skip_serializing_if = "Option::is_none")]
    sort: Option<Column>,
    /// The sort goes Z to A.
    #[serde(rename = "sortDesc", skip_serializing_if = "is_default")]
    sort_desc: bool,
    /// An install was started, so the note about the agreements was seen.
    #[serde(rename = "agreementsNoted", skip_serializing_if = "is_default")]
    agreements_noted: bool,
    /// The fields of newer versions, written back untouched.
    #[serde(flatten)]
    rest: serde_json::Map<String, serde_json::Value>,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { accept_agreements: true, bundle_folder: None, sort: None, sort_desc: false, agreements_noted: false, rest: Default::default() }
    }
}

/// The value is `true` (a setting on by default, left out when saved).
fn is_true(value: &bool) -> bool {
    *value
}

/// The Package Manager add-on.
pub struct PackageManager {
    /// Set while it is on.
    context: Option<AddonContext>,
    /// The availability of the context it was last started with.
    started_with: Availability,
    state: Arc<Mutex<State>>,
    generation: Generation,
    /// Ends the programs it runs when it is turned off (never an install).
    stop: Arc<AtomicBool>,
    /// Runs its install jobs; made when it is turned on.
    series: Option<Series<State>>,
    commands: Commands,
    /// The search box's text.
    query: String,
    /// Where install logs go.
    logs: PathBuf,
    /// Its settings, saved under its id.
    prefs: Prefs,
    /// Whether a package needs administrator rights (its catalog's word;
    /// tests declare their own).
    needs_admin: fn(catalog::Sources, &str, &str) -> Option<bool>,
    /// The results ticked for "Install selected", by (catalog, id).
    selected: Vec<(String, String)>,
    /// The name and link typed for a bundle's manual entry.
    manual_entry: (String, String),
    /// What the app says once the page is drawn: a file dialog that could
    /// not be shown.
    said: Vec<Action>,
    /// How what no catalog handles is uninstalled.
    fallback: installed::Fallback,
    /// Where the series' journals go.
    journals: PathBuf,
    /// What the page shows: the scope, the entry picked, the job followed.
    view: page::View,
    /// Tests: its jobs wait for this lock before they run (see
    /// [`Series::gated`]).
    #[cfg(test)]
    job_gate: Option<Arc<Mutex<()>>>,
}

impl Default for PackageManager {
    fn default() -> Self {
        PackageManager {
            context: None,
            started_with: Availability::nothing(),
            state: Default::default(),
            generation: Default::default(),
            stop: Default::default(),
            series: None,
            commands: Default::default(),
            query: String::new(),
            logs: default_logs(),
            prefs: Prefs::default(),
            needs_admin: catalog_needs_admin,
            selected: Vec::new(),
            manual_entry: Default::default(),
            said: Vec::new(),
            fallback: Default::default(),
            journals: default_journals(),
            view: page::View::default(),
            #[cfg(test)]
            job_gate: None,
        }
    }
}

impl PackageManager {
    /// A Package Manager using the sources of `system` (tests pick theirs).
    #[cfg(test)]
    pub fn on(system: crate::system::System) -> Self {
        let pm = Self::default();
        lock_state(&pm.state).sources = catalog::Sources::on(system);
        pm
    }

    /// The catalog sources it uses.
    fn sources(&self) -> catalog::Sources {
        lock_state(&self.state).sources
    }

    /// The system facilities it may use: those of the context it was last
    /// started with, kept once it is stopped (a running install keeps its
    /// page drawn). Never started: none, so it fails closed.
    fn availability(&self) -> Availability {
        self.started_with
    }

    /// What the page shows now.
    pub fn state(&self) -> State {
        lock_state(&self.state).clone()
    }

    /// The state shared with its background work (tests watch it while the
    /// add-on is inside a host).
    #[cfg(test)]
    pub fn view(&self) -> Arc<Mutex<State>> {
        self.state.clone()
    }

    /// The line the page's actions go through (tests act through it while
    /// the add-on is inside a host).
    #[cfg(test)]
    pub fn commands(&self) -> Commands {
        self.commands.clone()
    }

    /// Applies the commands waiting for this frame.
    fn apply_commands(&mut self) {
        let commands = std::mem::take(&mut *lock_state(&self.commands));
        for c in commands {
            self.view.follow(&c);
            match c {
                Command::Search(q) => self.search(&q),
                Command::Install(p) => self.install(p),
                Command::OpenLog => self.open_log(),
                Command::Sort(column) => self.sort_by(column),
                Command::AcceptAgreements(on) => self.prefs.accept_agreements = on,
                Command::BundleFolder(folder) => self.prefs.bundle_folder = folder,
                Command::InstallAll(packages) => self.install_all(packages),
                Command::StopAfterCurrent => self.stop_after_current(),
                Command::RetryFailed => self.retry_failed(),
                Command::OpenLogs => self.open_logs(),
                Command::OpenItemLog(i) => self.open_item_log(i),
                Command::CreateBundle => self.create_bundle(),
                Command::AddManualEntry { name, url } => self.add_manual_entry(&name, &url),
                Command::TickBundleEntry(i, on) => self.tick_bundle_entry(i, on),
                Command::SaveBundle(path) => self.save_bundle(&path),
                Command::OpenBundle(path) => self.open_bundle(&path),
                Command::InstallBundle => self.install_bundle(),
                Command::CloseBundle => lock_state(&self.state).bundle = None,
                Command::ListInstalled => self.list_installed(),
                Command::Update(p) => self.update_all(vec![p]),
                Command::UpdateAll(packages) => self.update_all(packages),
                Command::Uninstall(p) => self.uninstall(p),
                Command::StopWaiting => self.stop_waiting(),
                Command::ContinueInterrupted => self.close_interrupted(true),
                Command::IgnoreInterrupted => self.close_interrupted(false),
                Command::SetBundleVersion(i, version) => self.set_bundle_version(i, &version),
                Command::SetBundleScope(i, scope) => self.set_bundle_scope(i, scope),
                Command::ExportWinget(path) => self.export_winget(&path),
                Command::OpenItemSite(i) => self.open_item_site(i),
                Command::BuildAur(package, review) => self.build_aur(package, review),
                Command::DialogFailed(why) => self.said.push(Action::Say(crate::platform::not_shown(&why))),
            }
        }
    }

    /// Where bundles are saved and opened: the folder chosen in its
    /// settings, else Documents.
    pub fn bundle_folder(&self) -> PathBuf {
        self.prefs.bundle_folder.as_ref().map(PathBuf::from).unwrap_or_else(default_bundle_folder)
    }

    /// Sorts the results by `column`, A to Z, or flips the direction when
    /// they are already sorted by it; the choice is saved.
    fn sort_by(&mut self, column: Column) {
        let prefs = &mut self.prefs;
        prefs.sort_desc = prefs.sort == Some(column) && !prefs.sort_desc;
        prefs.sort = Some(column);
        if let Search::Found { packages, .. } = &mut lock_state(&self.state).search {
            sort_packages(packages, prefs.sort, prefs.sort_desc);
        }
    }

    /// Searches every catalog for `query` in the background (nothing for
    /// a blank query, or while a search runs).
    pub fn search(&mut self, query: &str) {
        let query = query.trim().to_string();
        let Some(context) = self.context.clone() else { return };
        if query.is_empty() || matches!(self.state().search, Search::Searching(_)) {
            return;
        }
        lock_state(&self.state).search = Search::Searching(query.clone());
        let (job, stop, accept) = (Job::new(&self.state, &self.generation), self.stop.clone(), self.prefs.accept_agreements);
        let (sort, desc, sources) = (self.prefs.sort, self.prefs.sort_desc, self.sources());
        std::thread::spawn(move || {
            // A failing source does not hide what the others found.
            let mut answers = Vec::new();
            for source in sources.all() {
                let Some(answer) = source.search(&context, &query, accept, &stop) else { return };
                answers.push((source.name(), answer));
            }
            let (mut packages, mut note) = match catalog::gathered(answers) {
                Ok(gathered) => gathered,
                Err(why) => return job.publish(|s| s.search = Search::Failed(why)),
            };
            for source in sources.all() {
                match source.list_installed(&context, accept, &stop) {
                    None => return,
                    Some(Ok(installed)) => catalog::mark_installed(&mut packages, &installed),
                    Some(Err(e)) => {
                        let unknown = tf("packageManager.search.installedUnknown", &[("error", &e)]);
                        note = Some(note.map_or(unknown.clone(), |n| format!("{n}\n{unknown}")));
                    }
                }
            }
            sort_packages(&mut packages, sort, desc);
            job.publish(|s| s.search = Search::Found { query, packages, note });
        });
    }
}

/// A spinner with `text`.
fn busy_line(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(RichText::new(text).size(13.0));
    });
}

/// What the page says about the first catalog update.
pub fn catalogs_text(catalogs: &Catalogs) -> Option<String> {
    match catalogs {
        Catalogs::NotUpdated => None,
        Catalogs::Updating => Some(tr("packageManager.catalogs.updating").into()),
        Catalogs::Updated => Some(tr("packageManager.catalogs.updated").into()),
        Catalogs::Failed(why) => Some(tf("packageManager.catalogs.failed", &[("why", why)])),
    }
}

impl CloseWait for PackageManager {
    /// Asked while a series runs: closing lets the current package finish
    /// and starts no other; the journal offers the rest at the next start.
    fn close_reason(&self) -> Option<String> {
        let b = self.state().batch.filter(|b| !b.done)?;
        let done = b.items.iter().filter(|i| i.status.finished()).count();
        let total = b.items.len();
        Some(match b.kind {
            Kind::Install => tf("packageManager.close.installs", &[("done", &done), ("total", &total)]),
            Kind::Update => tf("packageManager.close.updates", &[("done", &done), ("total", &total)]),
        })
    }
}

impl Addon for PackageManager {
    /// It gives the reason to wait while a series runs.
    fn offers(&mut self, asked: Asked) -> Option<Capability<'_>> {
        match asked {
            Asked::CloseWait => Some(Capability::CloseWait(self)),
            _ => None,
        }
    }

    fn id(&self) -> &'static str {
        ID
    }
    fn description(&self) -> &'static str {
        crate::i18n::t(words::DESCRIPTION)
    }
    fn requirements(&self) -> Requirements {
        words::requirements()
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: Declared::LOW, network: Declared::new(Intensity::Low, "packageManager.use.network"), disk: Declared::new(Intensity::Low, "packageManager.use.disk"), when: "packageManager.use.when" }
    }
    /// Its settings ([`Prefs`]); `Null` while nothing differs from the
    /// defaults.
    fn settings(&self) -> serde_json::Value {
        write_settings(&self.prefs)
    }
    fn load_settings(&mut self, settings: &serde_json::Value) {
        self.prefs = read_settings(settings);
    }
    /// Automatic acceptance of the agreements and the bundle folder; the
    /// results' sort is chosen on the page.
    fn settings_section(&mut self, ui: &mut Ui, page: &mut PageContext) {
        self.apply_commands();
        let mut chosen = Vec::new();
        use crate::widgets::parts::{group_heading, setting_folder, setting_switch, FolderAct};
        page.actions.append(&mut self.said);
        group_heading(ui, tr("packageManager.settings.installs"));
        let mut accept = self.prefs.accept_agreements;
        let why = tr("packageManager.settings.acceptWhy");
        if setting_switch(ui, tr("packageManager.settings.accept"), Some(why), &mut accept) {
            chosen.push(Command::AcceptAgreements(accept));
        }
        let folder = self.bundle_folder().display().to_string();
        match setting_folder(ui, tr("packageManager.settings.bundleFolder"), None, &folder, Some((tr("packageManager.settings.reset"), self.prefs.bundle_folder.is_some())), true) {
            FolderAct::Choose => {
                chosen.extend(self.context.as_ref().and_then(|c| on_picked(c.pick_folder(tr("packageManager.settings.chooseFolder"), tr("packageManager.settings.choose")), |dir| Command::BundleFolder(Some(dir)))));
            }
            FolderAct::Reset => chosen.push(Command::BundleFolder(None)),
            FolderAct::None => {}
        }
        if !chosen.is_empty() {
            lock_state(&self.commands).extend(chosen);
            ui.ctx().request_repaint();
        }
    }
    fn start(&mut self, context: &AddonContext) {
        self.context = Some(context.clone());
        self.started_with = context.availability();
        self.stop = Arc::new(AtomicBool::new(false));
        let series = Series::new(&self.state, &self.generation, |s: &mut State| &mut s.busy);
        #[cfg(test)]
        let series = series.gated(self.job_gate.clone());
        self.series = Some(series);
        // Reading a small folder: no program runs, and a broken journal is
        // passed over. Without the package source nothing could continue it,
        // so it is not read.
        if self.availability().is_available(words::SOURCE) {
            lock_state(&self.state).interrupted = journal::interrupted(&self.journals);
        }
    }
    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let sources = self.sources();
        match &self.series {
            // A running install stays on the page until it ends.
            Some(series) => series.stop(|s| {
                let removal = s.installed.removal.take();
                *s = State { install: s.install.take(), busy: s.busy.take(), batch: s.batch.take(), installed: installed::Installed { removal, ..Default::default() }, ..State::default() }
            }),
            None => {
                let mut s = lock_state(&self.state);
                self.generation.bump();
                *s = State::default();
            }
        }
        // Its sources stay those of the system it was made for.
        lock_state(&self.state).sources = sources;
        lock_state(&self.commands).clear();
        self.context = None;
    }
    /// An install-queue job ended: the installed packages are read again
    /// when they were read.
    fn packages_changed(&mut self, _by: &'static str) {
        self.relist();
    }
    fn uninterruptible(&self) -> bool {
        self.series.as_ref().is_some_and(|s| s.running())
    }
    /// While a run that was interrupted waits for an answer: a link that
    /// opens the page with its offer to continue (also when the page was
    /// never opened since the app started). Nothing without the package
    /// source, which the page would only say is not available.
    fn status_bar(&mut self, ui: &mut Ui, page: &mut PageContext) {
        if !self.availability().is_available(words::SOURCE) {
            return;
        }
        let Some(i) = self.state().interrupted else { return };
        let text = tf("packageManager.notice.interruptedDone", &[("notice", &tr(INTERRUPTED_NOTICE)), ("done", &(i.total - i.missing.len())), ("total", &i.total)]);
        if ui.link(text).on_hover_text(tr("packageManager.notice.interruptedHover")).clicked() {
            page.actions.push(crate::platform::Action::OpenPage(ID));
        }
    }
    fn refresh(&mut self) {
        if !self.state().busy() && self.availability().is_available(words::SOURCE) {
            self.begin_check();
        }
    }
    fn ui(&mut self, ui: &mut Ui, page: &mut PageContext) {
        if let Some(why) = self.availability().unavailable_text(words::SOURCE) {
            crate::widgets::note_text(ui, crate::widgets::Tone::Neutral, &why);
            return;
        }
        self.apply_commands();
        page.actions.append(&mut self.said);
        self.advance();
        let st = self.state();
        if st.busy() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        self.draw_page(ui, &st);
    }
}

#[cfg(test)]
mod tests;
