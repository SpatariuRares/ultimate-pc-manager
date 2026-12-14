//! The page's data, filled by the background work: the winget check, the
//! first catalog update, the search, an install and its outcome, a series,
//! the commands the page sends and the results' sort.

use super::*;

/// Where the winget check is.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Check {
    /// Not checked yet: the page has not been opened.
    #[default]
    NotChecked,
    /// Asking winget (and PowerShell) now.
    Checking,
    /// Registering App Installer again, then checking.
    Repairing,
    /// The answer.
    Known(Readiness),
}

/// Where the first catalog update is.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Catalogs {
    /// Not started (it starts once winget is ready).
    #[default]
    NotUpdated,
    /// winget is updating its catalogs.
    Updating,
    /// Done.
    Updated,
    /// winget could not update them; why.
    Failed(String),
}

/// What the page shows, filled by the background work.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct State {
    /// The catalog sources it uses: the running system's, or a test's pick.
    pub sources: catalog::Sources,
    pub check: Check,
    /// The readiness of every source after the first (Snap on Linux), in
    /// their order: known with the first's, shown in the band beside it.
    /// One not ready is absent from this PC, which is not an error: its
    /// searches and lists are empty.
    pub others: Vec<Readiness>,
    pub catalogs: Catalogs,
    /// The catalogs a source serves that are removed or disabled on this
    /// PC (known once the catalogs were updated).
    pub inactive_catalogs: Vec<String>,
    /// Why the last repair did not work, if it did not.
    pub repair_error: Option<String>,
    pub search: Search,
    /// The last install (running or done).
    pub install: Option<Install>,
    /// Held while an install job runs (or waits for the install queue).
    pub busy: Option<String>,
    /// The last series of installs (running or done).
    pub batch: Option<Batch>,
    /// The bundle being made or opened.
    pub bundle: Option<BundleView>,
    /// The installed packages, their updates and the last uninstall.
    pub installed: installed::Installed,
    /// A series of an earlier run that did not end, offered to continue.
    pub interrupted: Option<journal::Interrupted>,
}

impl State {
    /// Background work is running.
    pub(super) fn busy(&self) -> bool {
        matches!(self.check, Check::Checking | Check::Repairing) || self.catalogs == Catalogs::Updating || matches!(self.search, Search::Searching(_)) || self.busy.is_some() || self.installed.listing == installed::Listing::Reading
    }
}

/// Where the search is.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Search {
    /// Nothing searched yet.
    #[default]
    NotSearched,
    /// Searching for this text.
    Searching(String),
    /// What the search for `query` found; `note` says what is missing
    /// (which packages are installed could not be read).
    Found { query: String, packages: Vec<Found>, note: Option<String> },
    /// The search failed; why.
    Failed(String),
}

/// What the page says about the search, besides its results.
pub fn search_text(search: &Search) -> Option<String> {
    match search {
        Search::NotSearched => None,
        Search::Searching(q) => Some(tf("packageManager.search.searching", &[("query", q)])),
        Search::Found { query, packages, .. } if packages.is_empty() => Some(tf("packageManager.search.noMatch", &[("query", query)])),
        Search::Found { note, .. } => note.clone(),
        Search::Failed(why) => Some(why.clone()),
    }
}

/// An install, running or done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Install {
    pub package: Found,
    /// winget's output so far, line by line.
    pub lines: Vec<String>,
    /// The installer's log.
    pub log: PathBuf,
    /// How it ended (`None` while it runs).
    pub outcome: Option<Outcome>,
}

impl Install {
    /// The last lines of its output worth showing (no progress bars), in
    /// the words of its source among `sources`.
    pub fn last_lines(&self, sources: catalog::Sources) -> String {
        sources.serving(&self.package.catalog).last_lines(&self.lines.join("\n"), 5)
    }
}

/// How an install ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// winget could not be started; why.
    NotStarted(String),
    /// winget ran and exited with `code`; `found` is whether the package
    /// shows as installed afterwards (asked only when the code says it was
    /// installed; `None` when not asked or winget could not tell).
    Exited { code: i32, found: Option<bool> },
}

impl Outcome {
    /// The outcome in words, with the raw code.
    pub fn text(&self, source: &dyn PackageSource, name: &str) -> String {
        let (code, found) = match self {
            Outcome::NotStarted(why) => return tf("packageManager.outcome.notStarted", &[("name", &name), ("why", &why.trim())]),
            Outcome::Exited { code, found } => (*code, *found),
        };
        let words = source.describe(code);
        let class = source.classify(code);
        match class {
            _ if class.is_success() && found == Some(false) => {
                tf("packageManager.outcome.installedNotFound", &[("name", &name), ("code", &code_text(source, code))])
            }
            ExitClass::Installed => tf("packageManager.outcome.installed", &[("name", &name), ("code", &code_text(source, code))]),
            ExitClass::InstalledRestart => tf("packageManager.outcome.installedRestart", &[("name", &name), ("words", &words)]),
            ExitClass::Skipped => tf("packageManager.outcome.skipped", &[("name", &name), ("words", &words)]),
            ExitClass::Cancelled => tf("packageManager.outcome.cancelled", &[("name", &name), ("words", &words)]),
            ExitClass::Failed => tf("packageManager.outcome.failed", &[("name", &name), ("words", &words)]),
        }
    }

    /// The status it gives a package of a series.
    pub fn status(&self, source: &dyn PackageSource) -> Status {
        let (code, found) = match self {
            Outcome::NotStarted(why) => return Status::NotStarted(why.trim().trim_end_matches('.').to_string()),
            Outcome::Exited { code, found } => (*code, *found),
        };
        let class = source.classify(code);
        match class {
            _ if class.is_success() && found == Some(false) => {
                Status::Failed(tf("packageManager.outcome.installedNotFoundReason", &[("code", &code_text(source, code))]))
            }
            ExitClass::Installed => Status::Ok,
            ExitClass::InstalledRestart => Status::OkRestart,
            ExitClass::Skipped => Status::Skipped(source.describe(code)),
            ExitClass::Cancelled => Status::Cancelled,
            ExitClass::Failed => Status::Failed(source.describe(code)),
        }
    }
}

/// A raw exit code in words: "exit code 0".
pub fn exit_code(code: i32) -> String {
    tf("packageManager.exitCode", &[("code", &code)])
}

/// Why nothing started: the log folder `logs` could not be made.
pub fn log_folder_failed(logs: &Path, e: &std::io::Error) -> String {
    tf("packageManager.errors.logFolder", &[("folder", &logs.display()), ("error", e)])
}

/// An exit code as a raw code ("exit code 0"), or in words with the raw
/// code when it has some.
pub(super) fn code_text(source: &dyn PackageSource, code: i32) -> String {
    if code == 0 {
        exit_code(0)
    } else {
        source.describe(code)
    }
}

/// What the user asks of the page; applied at its next frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Enter in the search box.
    Search(String),
    /// "Install" on a result.
    Install(Found),
    /// "Open log" under the last install.
    OpenLog,
    /// A heading of the results: sorts by it, A to Z, or flips the
    /// direction when it already sorts by it.
    Sort(Column),
    /// "Accept license agreements automatically" in its settings.
    AcceptAgreements(bool),
    /// The bundle folder chosen in its settings (None: back to Documents).
    BundleFolder(Option<String>),
    /// "Install selected": these packages, in series.
    InstallAll(Vec<Found>),
    /// "Stop after this one" while a series runs.
    StopAfterCurrent,
    /// "Retry the failed ones" under a series' summary.
    RetryFailed,
    /// "Open the log folder".
    OpenLogs,
    /// "Open log" beside a package of the series (its index).
    OpenItemLog(usize),
    /// "Create a bundle": lists the installed packages into a new bundle.
    CreateBundle,
    /// "Add" under a bundle being made: an entry no catalog knows.
    AddManualEntry { name: String, url: String },
    /// The tick of the bundle's entry at this index.
    TickBundleEntry(usize, bool),
    /// "Save the bundle…": the ticked entries, to this file.
    SaveBundle(PathBuf),
    /// "Open a bundle…": this file.
    OpenBundle(PathBuf),
    /// "Install selected" under an opened bundle: its ticked entries, in series.
    InstallBundle,
    /// "Close" under a bundle.
    CloseBundle,
    /// "Check for updates": lists the installed packages.
    ListInstalled,
    /// "Update" beside an installed package (at its newer version).
    Update(Found),
    /// "Update all": these packages, in series.
    UpdateAll(Vec<Found>),
    /// "Uninstall" beside an installed package.
    Uninstall(installed::Package),
    /// "Stop waiting" for a program's own uninstaller.
    StopWaiting,
    /// "Continue" on the interrupted run: installs its missing packages.
    ContinueInterrupted,
    /// "Ignore" on the interrupted run: closes it.
    IgnoreInterrupted,
    /// The version box of the bundle's entry at this index (empty: the
    /// latest version).
    SetBundleVersion(usize, String),
    /// The scope choice of the bundle's entry at this index (None: winget's
    /// default).
    SetBundleScope(usize, Option<catalog::Scope>),
    /// "Export for winget…": the ticked package entries, to this file.
    ExportWinget(PathBuf),
    /// "Open the site" beside a package of the series to install by hand
    /// (its index).
    OpenItemSite(usize),
    /// "I have read the PKGBUILD — build …" under an AUR package waiting
    /// for review: builds that package, at that review, alone.
    BuildAur(Found, aur::Review),
    /// A file dialog could not be shown, for this reason: it is said.
    DialogFailed(String),
}

/// The command a file dialog's answer asks for: `then` with the chosen
/// path, [`Command::DialogFailed`] when it could not be shown, none when
/// cancelled.
pub fn on_picked(picked: crate::platform::Picked, then: impl FnOnce(String) -> Command) -> Option<Command> {
    match picked {
        Ok(path) => path.map(then),
        Err(why) => Some(Command::DialogFailed(why)),
    }
}

/// A column of the search results.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Column {
    Name,
    Id,
    Version,
    Catalog,
}

impl Column {
    /// The heading's text.
    pub(super) fn heading(self) -> &'static str {
        match self {
            Column::Name => tr("packageManager.columns.name"),
            Column::Id => tr("packageManager.columns.id"),
            Column::Version => tr("packageManager.columns.version"),
            Column::Catalog => tr("packageManager.columns.catalog"),
        }
    }
}

/// Sorts `packages` by `sort` (Z to A when `desc`); without a column they
/// keep the catalogs' order. Equal values keep their order.
pub(super) fn sort_packages(packages: &mut [Found], sort: Option<Column>, desc: bool) {
    let Some(column) = sort else { return };
    let text = |a: &str, b: &str| a.to_lowercase().cmp(&b.to_lowercase());
    packages.sort_by(|a, b| {
        let order = match column {
            Column::Name => text(&a.name, &b.name),
            Column::Id => text(&a.id, &b.id),
            Column::Version => crate::addons::installed_apps::page::compare_versions(&a.version, &b.version),
            Column::Catalog => text(&a.catalog, &b.catalog),
        };
        if desc {
            order.reverse()
        } else {
            order
        }
    });
}


/// A series of installs, running or done.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Batch {
    /// Its packages, in the order they run.
    pub items: Vec<Item>,
    /// The output of the package installing now, line by line.
    pub lines: Vec<String>,
    /// "Stop after this one" was asked.
    pub stopping: bool,
    /// The series ended.
    pub done: bool,
    /// What it does to its packages; its words come from it.
    pub kind: Kind,
}

impl Batch {
    /// The summary in words (see [`batch::summary`]).
    pub fn summary(&self, sources: catalog::Sources) -> Vec<String> {
        batch::summary(&self.items, self.kind, sources)
    }
}
