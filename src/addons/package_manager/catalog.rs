//! Catalogs: where packages come from. Every catalog answers the same
//! interface ([`PackageSource`]) with plain data (no egui or Windows type),
//! and the registry ([`Sources`]) lists them. A package is known by its
//! catalog and its id: ("winget", "VideoLAN.VLC"), ("msstore", "9NBLGGH4VVNH").
//!
//! On Windows the source is winget, which serves two catalogs: its own
//! community catalog and the Microsoft Store (reached with `--source
//! msstore`); on macOS it is Homebrew, on Linux Flatpak, PackageKit, Snap
//! and the AUR. Adding a source
//! means one module and one row in [`sources_on`]; a system's sources are
//! searched together, each result marked with its catalog.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::platform::winget::{parse_local_id, parse_search_table, parse_source_list, parse_winget_table, SearchRow, ELLIPSIS, NO_PACKAGE_FOUND};
use crate::i18n::{t as tr, tf};
use crate::platform::{AddonContext, Ran};

use super::aur::Aur;
use super::flatpak::Flatpak;
use super::homebrew::Homebrew;
use super::packagekit::PackageKit;
use super::snap::Snap;
use super::installed::Package;
use crate::system::System;
use super::readiness::{self, Readiness};

/// A package a search found.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Found {
    pub name: String,
    /// The package's whole id (never a shortened one).
    pub id: String,
    pub version: String,
    /// The catalog it comes from ("winget", "msstore").
    pub catalog: String,
    /// It is installed on this PC already.
    pub installed: bool,
    /// The remotes it comes from, for a source that has several ("flathub",
    /// "fedora, flathub"); empty when the catalog says it all.
    pub remote: String,
}

impl Found {
    /// Where it comes from, as the page shows it: its catalog, and its
    /// remotes when it has them ("flatpak · flathub").
    pub fn origin(&self) -> String {
        if self.remote.is_empty() {
            self.catalog.clone()
        } else {
            format!("{} \u{b7} {}", self.catalog, self.remote)
        }
    }
}

/// A package installed on this PC, as a catalog knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledPackage {
    pub catalog: String,
    pub id: String,
    pub version: String,
}

/// Who a package is installed for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    User,
    Machine,
}

impl Scope {
    /// The word catalogs and bundles use ("user", "machine").
    pub fn word(self) -> &'static str {
        match self {
            Scope::User => "user",
            Scope::Machine => "machine",
        }
    }

    /// The scope a word names, if any.
    pub fn from_word(word: &str) -> Option<Scope> {
        match word {
            "user" => Some(Scope::User),
            "machine" => Some(Scope::Machine),
            _ => None,
        }
    }
}

/// What a bundle may fix about an install besides the package: its version
/// and its scope (both validated before they get here). Nothing else ever
/// reaches the catalog's arguments.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Pin {
    pub version: Option<String>,
    pub scope: Option<Scope>,
}

/// One package to install or update.
#[derive(Clone, Debug)]
pub struct Target<'a> {
    pub catalog: &'a str,
    pub id: &'a str,
    /// Where the installer's log goes.
    pub log: &'a Path,
    /// Accept the package's and the catalog's agreements without asking.
    pub accept_agreements: bool,
    /// The version and scope a bundle asked for.
    pub pin: &'a Pin,
}

/// What an exit code means for the package, whatever the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitClass {
    Installed,
    /// Installed; Windows must restart to finish.
    InstalledRestart,
    /// Nothing was done.
    Skipped,
    Cancelled,
    Failed,
}

impl ExitClass {
    /// The package is installed (updated, uninstalled) whatever the restart.
    pub fn is_success(self) -> bool {
        matches!(self, ExitClass::Installed | ExitClass::InstalledRestart)
    }
}

/// A catalog source (see the module docs). `None` from a method that takes
/// `stop`: it was set, and the work was ended.
pub trait PackageSource: Send + Sync {
    /// Its name in messages ("winget", "Homebrew").
    fn name(&self) -> &'static str;
    /// The catalogs it serves, by the name packages carry.
    fn catalogs(&self) -> &'static [&'static str];
    /// Whether installing `id` needs administrator rights, when known.
    fn needs_admin(&self, id: &str) -> Option<bool>;
    /// Whether it can be used, and how to repair it.
    fn availability(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Readiness>;
    /// Repairs a source that is installed but not registered; `Err` says why
    /// it failed. `None`: stopped.
    fn register(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Result<(), String>>;
    /// What an exit code of an install, update or uninstall means.
    fn classify(&self, code: i32) -> ExitClass;
    /// An exit code in words for a message, with the raw code beside them.
    fn describe(&self, code: i32) -> String;
    /// Whether this uninstall exit code means the uninstaller needs
    /// administrator rights.
    fn uninstall_needs_admin(&self, code: i32) -> bool;
    /// Names joined for a message ("A, B and C").
    fn join_names(&self, names: &[String]) -> String;
    /// The last `n` lines of its output worth showing (no progress bars).
    fn last_lines(&self, output: &str, n: usize) -> String;
    /// Lets it bring its catalogs up to date (slow the first time); `Err`
    /// says why it could not.
    fn refresh_catalogs(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Result<(), String>>;
    /// The catalogs it serves that are not active on this PC (removed or
    /// disabled there); empty when it could not tell.
    fn inactive_catalogs(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Vec<String>>;
    /// The packages matching `query` in every catalog it serves.
    fn search(&self, ctx: &AddonContext, query: &str, accept_agreements: bool, stop: &AtomicBool) -> Option<Result<Vec<Found>, String>>;
    /// Every package installed on this PC as it lists them, also those no
    /// catalog handles, with the newer version its catalog has; the second
    /// value is how many rows were left out (a shortened id is never
    /// updated or uninstalled).
    fn list_packages(&self, ctx: &AddonContext, accept_agreements: bool, stop: &AtomicBool) -> Option<Result<(Vec<Package>, usize), String>>;
    /// The packages installed on this PC that its catalogs know.
    fn list_installed(&self, ctx: &AddonContext, accept_agreements: bool, stop: &AtomicBool) -> Option<Result<Vec<InstalledPackage>, String>>;
    /// The version the package shows as installed now: `Some(None)` when
    /// it is not installed, `None` when it could not be asked.
    fn installed_version(&self, ctx: &AddonContext, catalog: &str, id: &str, accept_agreements: bool, stop: &AtomicBool) -> Option<Option<String>>;
    /// Whether the package shows as installed now (`None` when it could not
    /// be asked).
    fn is_installed(&self, ctx: &AddonContext, catalog: &str, id: &str, accept_agreements: bool, stop: &AtomicBool) -> Option<bool> {
        self.installed_version(ctx, catalog, id, accept_agreements, stop).map(|v| v.is_some())
    }
    /// The id Windows lists the installed package under, when it names an
    /// uninstall registry entry (`ARP\{Machine|User}\{X64|X86}\{key}`);
    /// `None` when it does not or could not be asked.
    fn local_id(&self, ctx: &AddonContext, catalog: &str, id: &str, accept_agreements: bool, stop: &AtomicBool) -> Option<String>;
    /// Installs a package; `on_line` gets each line of its output.
    fn install(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran;
    /// Updates an installed package.
    fn update(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran;
    /// Uninstalls a package.
    fn uninstall(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran;
}

/// Homebrew, found where it installs itself.
const HOMEBREW: Homebrew = Homebrew::located();

/// Flatpak, with the app's own environment.
const FLATPAK: Flatpak = Flatpak::new();

/// Snap, with the app's own environment.
const SNAP: Snap = Snap::new();

/// The sources registered on `system`: winget on Windows, Homebrew on
/// macOS, Flatpak and the distribution's own packages through PackageKit
/// on Linux (PRD #181). A PC without PackageKit has no native source: its
/// searches and lists are empty, never an error.
/// Snap joins them when snapd is present (#324); without it, likewise.
/// The AUR joins them through paru or yay (#336); on a PC without either
/// it is left out ([`Sources::all`]).
pub const fn sources_on(system: System) -> &'static [&'static dyn PackageSource] {
    match system {
        System::MacOs => &[&HOMEBREW],
        System::Windows => &[&Winget],
        System::Linux => LINUX,
    }
}

/// Linux's sources.
const LINUX: &[&dyn PackageSource] = &[&FLATPAK, &PackageKit, &SNAP, &Aur];
/// Linux's sources on a PC without an AUR helper.
const LINUX_WITHOUT_AUR: &[&dyn PackageSource] = &[&FLATPAK, &PackageKit, &SNAP];

/// What several sources gave: every source's results when none failed;
/// those found, with why the others did not answer as a note, when some
/// failed; and why each failed when the others found nothing (a source
/// absent from the PC, such as Snap without snapd, answers with nothing
/// and never hides the others' failures). One source's error is its own
/// words; with several, each is named.
pub fn gathered<T>(answers: Vec<(&'static str, Result<Vec<T>, String>)>) -> Result<(Vec<T>, Option<String>), String> {
    let named = answers.len() > 1;
    let (mut found, mut failed, mut answered) = (Vec::new(), Vec::new(), false);
    for (name, answer) in answers {
        match answer {
            Ok(items) => {
                answered |= !items.is_empty();
                found.extend(items);
            }
            Err(e) if named => failed.push(tf("packageManager.source.named", &[("source", &name), ("error", &e)])),
            Err(e) => failed.push(e),
        }
    }
    let why = (!failed.is_empty()).then(|| failed.join("\n"));
    match why {
        Some(why) if !answered => Err(why),
        note => Ok((found, note)),
    }
}

/// Leaves out the PackageKit rows of packages the AUR also lists (pacman's
/// foreign packages, which PackageKit's pacman backend shows too): each is
/// one row, the AUR's. `key` gives a row's catalog and package name.
pub fn one_row_per_aur_package<T>(rows: &mut Vec<T>, key: impl Fn(&T) -> (&str, &str)) {
    let aur: Vec<String> = rows.iter().map(&key).filter(|(catalog, _)| *catalog == super::aur::CATALOG).map(|(_, name)| name.to_string()).collect();
    if aur.is_empty() {
        return;
    }
    rows.retain(|row| {
        let (catalog, name) = key(row);
        catalog != super::packagekit::CATALOG || !aur.iter().any(|a| a == name)
    });
}

/// The registry of catalog sources the add-on uses: those of one system,
/// the running one unless a test picks another ([`Sources::on`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sources(System);

impl Default for Sources {
    fn default() -> Self {
        Sources(System::current())
    }
}

impl Sources {
    /// The sources registered on `system`.
    pub const fn on(system: System) -> Self {
        Sources(system)
    }

    /// Every registered source present on this PC: the AUR only when paru
    /// or yay is installed.
    pub fn all(self) -> &'static [&'static dyn PackageSource] {
        match self.0 {
            System::Linux if !super::aur::helper_installed() => LINUX_WITHOUT_AUR,
            system => sources_on(system),
        }
    }

    /// The source whose availability the page shows and whose catalogs it
    /// refreshes: v1 has one source, so the first registered.
    pub fn primary(self) -> &'static dyn PackageSource {
        self.all()[0]
    }

    /// The source serving `catalog`, if one is registered.
    pub fn of(self, catalog: &str) -> Option<&'static dyn PackageSource> {
        self.all().iter().copied().find(|s| s.catalogs().contains(&catalog))
    }

    /// The source a package of `catalog` comes from: the primary one stands
    /// in for a catalog nobody serves.
    pub fn serving(self, catalog: &str) -> &'static dyn PackageSource {
        self.of(catalog).unwrap_or_else(|| self.primary())
    }
}

// ---------------------------------------------------------------- winget

/// winget: its community catalog and the Microsoft Store.
pub struct Winget;

/// winget's catalogs.
const WINGET_CATALOGS: &[&str] = &["winget", "msstore"];

impl Winget {
    /// Runs winget with `args`, its output in a temporary file (deleted
    /// afterwards). None when `stop` ended it.
    fn ask(ctx: &AddonContext, args: &[&str], stop: &AtomicBool) -> Option<Result<(i32, String), String>> {
        match readiness::ask(ctx, "winget", args, stop, readiness::Locale::User)? {
            readiness::Answer::Exited(code, text) => Some(Ok((code, text))),
            readiness::Answer::NotStarted => Some(Err(tf("packageManager.source.didNotStart", &[("program", &"winget")]))),
        }
    }

    /// The whole row a shortened one stands for: winget asked again for
    /// ids starting with what it showed. `None` when no single row fits
    /// (the row is then left out: a shortened id is never installed).
    fn resolve(ctx: &AddonContext, row: &SearchRow, catalog: &str, accept: bool, stop: &AtomicBool) -> Option<Option<SearchRow>> {
        let prefix = row.id.trim_end_matches(ELLIPSIS);
        let args = with_source_agreements(vec!["search", "--id", prefix, "--source", catalog, "--disable-interactivity"], accept);
        let Ok((0, text)) = Self::ask(ctx, &args, stop)? else { return Some(None) };
        let fits: Vec<SearchRow> = parse_search_table(&text).into_iter().filter(|r| !r.truncated && r.id.starts_with(prefix)).collect();
        let named: Vec<&SearchRow> = fits.iter().filter(|r| r.name == row.name).collect();
        Some(match (fits.len(), named.len()) {
            (1, _) => fits.into_iter().next(),
            (_, 1) => Some(named[0].clone()),
            _ => None,
        })
    }

    /// winget's arguments to install or update `target` (`verb`): the id
    /// as an argument of its own, always exact, silent and logged.
    fn package_args<'a>(verb: &'a str, target: &'a Target, log: &'a str) -> Vec<&'a str> {
        let mut args = vec![verb, "--id", target.id, "--exact", "--source", target.catalog, "--silent", "--disable-interactivity"];
        if verb == "install" {
            args.push("--no-upgrade");
        }
        args.extend(["--log", log]);
        if target.accept_agreements {
            args.extend(["--accept-package-agreements", "--accept-source-agreements"]);
        }
        if let Some(version) = &target.pin.version {
            args.extend(["--version", version.as_str()]);
        }
        if let Some(scope) = target.pin.scope {
            args.extend(["--scope", scope.word()]);
        }
        args
    }

    /// Runs winget for a package, its output in a temporary file.
    fn run_package(ctx: &AddonContext, args: &[&str], stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        let output = readiness::temp_output();
        let ran = ctx.run("winget", args, &output, stop, on_line);
        let _ = std::fs::remove_file(&output);
        ran
    }
}

impl PackageSource for Winget {
    fn name(&self) -> &'static str {
        "winget"
    }
    fn catalogs(&self) -> &'static [&'static str] {
        WINGET_CATALOGS
    }
    fn needs_admin(&self, _id: &str) -> Option<bool> {
        // winget's search does not say; the installer asks through UAC.
        None
    }
    fn availability(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Readiness> {
        readiness::check(ctx, stop)
    }
    fn register(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Result<(), String>> {
        let args = readiness::powershell_args(readiness::REGISTER_APP_INSTALLER);
        run_to_end(ctx, "powershell.exe", &args, stop, &tf("packageManager.source.didNotStart", &[("program", &"PowerShell")]), |code, out| tf("packageManager.catalog.registerFailed", &[("code", &code), ("output", &out.trim())]))
    }
    fn classify(&self, code: i32) -> ExitClass {
        use crate::platform::winget::ExitClass as W;
        match crate::platform::winget::classify(code) {
            W::Installed => ExitClass::Installed,
            W::InstalledRestart => ExitClass::InstalledRestart,
            W::Skipped(_) => ExitClass::Skipped,
            W::Cancelled => ExitClass::Cancelled,
            W::Failed => ExitClass::Failed,
        }
    }
    fn describe(&self, code: i32) -> String {
        crate::platform::winget::describe(code)
    }
    fn uninstall_needs_admin(&self, code: i32) -> bool {
        code == crate::platform::winget::UNINSTALL_COMMAND_FAILED
    }
    fn join_names(&self, names: &[String]) -> String {
        crate::platform::winget::join_names(names)
    }
    fn last_lines(&self, output: &str, n: usize) -> String {
        crate::platform::winget::last_lines(output, n)
    }
    fn refresh_catalogs(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Result<(), String>> {
        run_to_end(ctx, "winget", &["source", "update"], stop, &tf("packageManager.source.didNotStart", &[("program", &"winget")]), |code, _| crate::platform::winget::describe(code))
    }
    fn inactive_catalogs(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Vec<String>> {
        Some(match Self::ask(ctx, &["source", "list", "--disable-interactivity"], stop)? {
            Ok((0, text)) => {
                let active = parse_source_list(&text);
                WINGET_CATALOGS.iter().filter(|c| !active.iter().any(|a| a.eq_ignore_ascii_case(c))).map(|c| c.to_string()).collect()
            }
            _ => Vec::new(),
        })
    }
    fn search(&self, ctx: &AddonContext, query: &str, accept: bool, stop: &AtomicBool) -> Option<Result<Vec<Found>, String>> {
        let args = with_source_agreements(vec!["search", "--query", query, "--disable-interactivity"], accept);
        let text = match Self::ask(ctx, &args, stop)? {
            Ok((0, text)) => text,
            Ok((NO_PACKAGE_FOUND, _)) => return Some(Ok(Vec::new())),
            Ok((code, _)) => return Some(Err(tf("packageManager.catalog.searchFailed", &[("why", &crate::platform::winget::describe(code))]))),
            Err(e) => return Some(Err(e)),
        };
        let mut found = Vec::new();
        for row in parse_search_table(&text) {
            // One catalog searched alone prints no Source column.
            let catalog = if row.source.is_empty() { "winget".to_string() } else { row.source.clone() };
            let row = if row.truncated {
                match Self::resolve(ctx, &row, &catalog, accept, stop)? {
                    Some(whole) => whole,
                    None => continue,
                }
            } else {
                row
            };
            found.push(Found { name: row.name, id: row.id, version: row.version, catalog, installed: false, remote: String::new() });
        }
        Some(Ok(found))
    }
    fn list_installed(&self, ctx: &AddonContext, accept: bool, stop: &AtomicBool) -> Option<Result<Vec<InstalledPackage>, String>> {
        let file = readiness::temp_output().with_extension("json");
        let path = file.to_string_lossy().into_owned();
        let args = with_source_agreements(vec!["export", "--output", path.as_str(), "--include-versions", "--disable-interactivity"], accept);
        let asked = Self::ask(ctx, &args, stop);
        let json = std::fs::read(&file).map(|b| String::from_utf8_lossy(&b).into_owned());
        let _ = std::fs::remove_file(&file);
        if let Err(e) = asked? {
            return Some(Err(e));
        }
        // winget may exit with an error after writing the file (packages no
        // catalog knows): the file is what counts.
        Some(json.map_err(|_| tr("packageManager.catalog.notListed").to_string()).and_then(|j| parse_export(&j)))
    }
    fn list_packages(&self, ctx: &AddonContext, accept: bool, stop: &AtomicBool) -> Option<Result<(Vec<Package>, usize), String>> {
        let args = with_source_agreements(vec!["list", "--disable-interactivity"], accept);
        Some(match Self::ask(ctx, &args, stop)? {
            Err(e) => Err(e),
            Ok((code, text)) => {
                let (packages, shortened) = parse_list(&text);
                if packages.is_empty() && code != 0 {
                    Err(tf("packageManager.catalog.listFailed", &[("why", &crate::platform::winget::describe(code))]))
                } else {
                    Ok((packages, shortened))
                }
            }
        })
    }
    fn installed_version(&self, ctx: &AddonContext, _catalog: &str, id: &str, accept: bool, stop: &AtomicBool) -> Option<Option<String>> {
        let args = with_source_agreements(vec!["list", "--id", id, "--exact", "--disable-interactivity"], accept);
        match Self::ask(ctx, &args, stop)? {
            Ok((0, text)) => Some(parse_winget_table(&text).into_iter().find(|r| r.id.eq_ignore_ascii_case(id)).map(|r| r.version)),
            Ok((NO_PACKAGE_FOUND, _)) => Some(None),
            _ => None,
        }
    }
    fn local_id(&self, ctx: &AddonContext, _catalog: &str, id: &str, accept: bool, stop: &AtomicBool) -> Option<String> {
        // `--details` names the entry ("Local Identifier"); older winget
        // versions refuse the flag, and the id is then not known.
        let args = with_source_agreements(vec!["list", "--id", id, "--exact", "--details", "--disable-interactivity"], accept);
        match Self::ask(ctx, &args, stop)? {
            Ok((0, text)) => parse_local_id(&text),
            _ => None,
        }
    }
    fn install(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        let log = target.log.to_string_lossy();
        Self::run_package(ctx, &Self::package_args("install", target, &log), stop, on_line)
    }
    fn update(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        let log = target.log.to_string_lossy();
        Self::run_package(ctx, &Self::package_args("upgrade", target, &log), stop, on_line)
    }
    fn uninstall(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        let log = target.log.to_string_lossy();
        let args = ["uninstall", "--id", target.id, "--exact", "--source", target.catalog, "--silent", "--disable-interactivity", "--log", &log];
        Self::run_package(ctx, &args, stop, on_line)
    }
}

/// Runs `program` and tells whether it ended well (exit code 0): `Err` is
/// `not_started` when it did not start, and `failed(code, output)` when it
/// exited otherwise. `None`: stopped.
fn run_to_end(ctx: &AddonContext, program: &str, args: &[&str], stop: &AtomicBool, not_started: &str, failed: impl FnOnce(i32, &str) -> String) -> Option<Result<(), String>> {
    Some(match readiness::ask(ctx, program, args, stop, readiness::Locale::User)? {
        readiness::Answer::Exited(0, _) => Ok(()),
        readiness::Answer::Exited(code, out) => Err(failed(code, &out)),
        readiness::Answer::NotStarted => Err(not_started.into()),
    })
}

/// `args` with `--accept-source-agreements` when the catalogs' agreements
/// are accepted.
fn with_source_agreements(mut args: Vec<&str>, accept: bool) -> Vec<&str> {
    if accept {
        args.push("--accept-source-agreements");
    }
    args
}

/// The rows of `winget list` as packages; a row whose catalog no source
/// serves keeps an empty catalog. Rows whose id winget shortened are left
/// out (never updated or uninstalled by a shortened id); the second value
/// says how many.
pub fn parse_list(text: &str) -> (Vec<Package>, usize) {
    let mut shortened = 0;
    let mut out = Vec::new();
    for row in parse_winget_table(text) {
        if row.id.ends_with(ELLIPSIS) {
            shortened += 1;
            continue;
        }
        let catalog = if Winget.catalogs().contains(&row.source.as_str()) { row.source } else { String::new() };
        out.push(Package { name: row.name, id: row.id, version: row.version, available: row.available, catalog });
    }
    (out, shortened)
}

/// The packages of a `winget export` file, by catalog.
pub fn parse_export(json: &str) -> Result<Vec<InstalledPackage>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| tf("packageManager.catalog.listUnreadable", &[("error", &e)]))?;
    let mut out = Vec::new();
    for source in v["Sources"].as_array().into_iter().flatten() {
        let catalog = source["SourceDetails"]["Name"].as_str().unwrap_or_default();
        for p in source["Packages"].as_array().into_iter().flatten() {
            if let Some(id) = p["PackageIdentifier"].as_str() {
                out.push(InstalledPackage { catalog: catalog.into(), id: id.into(), version: p["Version"].as_str().unwrap_or_default().into() });
            }
        }
    }
    Ok(out)
}

/// Marks the packages of `found` that `installed` lists; a package already
/// marked (by its own source, or another source's list) stays marked.
pub fn mark_installed(found: &mut [Found], installed: &[InstalledPackage]) {
    for f in found {
        f.installed = f.installed || installed.iter().any(|p| p.catalog == f.catalog && p.id.eq_ignore_ascii_case(&f.id));
    }
}

#[cfg(test)]
mod tests;
