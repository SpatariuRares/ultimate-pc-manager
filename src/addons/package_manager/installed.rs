//! The installed packages: which have a newer version in their catalog,
//! updating them (one or in series: the same series, queue and summary as
//! installs) and uninstalling them.
//!
//! The list is `winget list`. A row a catalog serves (its Source is
//! "winget" or "msstore") is updated and uninstalled through that catalog;
//! after an uninstall the catalog is asked whether the package is gone. A
//! row no catalog handles (winget names it `ARP\…` for an uninstall
//! registry entry, `MSIX\…` for a Store package) falls back on the shared
//! uninstaller: the registry's command, `MsiExec /X` or the MSIX removal,
//! waiting for every process it starts (until "Stop waiting") and checking
//! that the entry is gone, as Installed Apps does. So does a catalog row
//! winget could not uninstall without administrator rights (a machine-wide
//! MSI run silently cannot ask for them): its machine-wide entry, whose
//! MSI then asks itself.
//!
//! Every update and uninstall goes through the app's install queue, so the
//! host tells the add-ons that are on that the packages changed; this
//! add-on then reads its list again.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use egui::{RichText, Ui};

use crate::i18n::{t as tr, tf, tn};

use crate::platform::install_queue::{Request, Work};
use crate::platform::uninstaller::{self, Uninstaller};
use super::catalog::ExitClass;
use crate::platform::{lock_state, AddonContext, Job, Ran};

use super::batch::{Kind, Status};
use super::catalog::{self, Found, PackageSource, Target};
use super::page::{cell_text, list_bar, Pick, FOLDED, INSTALLED_COLS};
use super::{busy_line, code_text, log_path, Command, Outcome, PackageManager, State, ID};
use crate::widgets::{dot, group_title, note, note_text, row_button, table_line, Tone};

/// A package installed on this PC, as `winget list` shows it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Package {
    pub name: String,
    /// winget's id: a catalog's package id, or `ARP\…` / `MSIX\…` for an
    /// entry no catalog handles.
    pub id: String,
    /// The version installed.
    pub version: String,
    /// The newer version its catalog has (empty: none).
    pub available: String,
    /// The catalog serving it ("winget", "msstore"; empty: none).
    pub catalog: String,
}

impl Package {
    /// Its catalog has a newer version.
    pub fn has_update(&self) -> bool {
        !self.available.is_empty() && !self.catalog.is_empty()
    }

    /// The package to update, at the version it goes to.
    pub fn update(&self) -> Found {
        Found { name: self.name.clone(), id: self.id.clone(), version: self.available.clone(), catalog: self.catalog.clone(), installed: false, remote: String::new() }
    }

    /// Its item in the app's install queue: (catalog, id), or the shared
    /// uninstaller's ("registry" or "msix") for an entry no catalog handles.
    fn queue_item(&self) -> (String, String) {
        let catalog = match self.catalog.as_str() {
            "" if self.id.starts_with("MSIX\\") => "msix",
            "" => "registry",
            c => c,
        };
        (catalog.to_string(), self.id.clone())
    }
}

/// Where the list of installed packages is.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Listing {
    /// Not asked for yet.
    #[default]
    NotRead,
    /// winget is listing them.
    Reading,
    /// The packages; `note` says which rows were left out.
    Read { packages: Vec<Package>, note: Option<String> },
    /// winget could not list them; why.
    Failed(String),
}

/// An uninstall, running or done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removal {
    pub package: Package,
    /// The shared uninstaller is waiting for the program's uninstaller.
    pub waiting: bool,
    /// How it ended in words (`Err`: it is not gone); `None` while it runs.
    pub outcome: Option<Result<String, String>>,
}

/// What the page shows about the installed packages.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Installed {
    pub listing: Listing,
    /// The last uninstall.
    pub removal: Option<Removal>,
}

impl Installed {
    /// The packages whose catalog has a newer version.
    pub fn updates(&self) -> Vec<Package> {
        match &self.listing {
            Listing::Read { packages, .. } => packages.iter().filter(|p| p.has_update()).cloned().collect(),
            _ => Vec::new(),
        }
    }
}

/// How the add-on uninstalls what no catalog handles.
pub struct Fallback {
    /// The uninstall registry entry for a key ("HKLM\{id}"); tests give
    /// their own.
    pub entry_of: fn(&str) -> Option<uninstaller::Target>,
    /// Whether the app runs as administrator; tests give their own.
    pub admin: fn(&AddonContext) -> bool,
    /// The shared uninstaller of the running uninstall ("Stop waiting").
    uninstaller: Option<Uninstaller>,
}

impl Default for Fallback {
    fn default() -> Self {
        Fallback { entry_of: uninstaller::registry_entry, admin: AddonContext::is_admin, uninstaller: None }
    }
}

/// Added to winget's failure when a machine-wide uninstall needs
/// administrator rights this app cannot ask for.
pub const ADMIN_HINT: &str = "packageManager.installed.adminHint";

/// The shared uninstaller's target for an entry no catalog handles:
/// `MSIX\{full name}` is a Store package; `ARP\{Machine|User}\{X64|X86}\{key}`
/// is an uninstall registry entry, read with `entry_of`. `None` when the id
/// is neither or the entry is gone.
pub fn local_target(id: &str, entry_of: fn(&str) -> Option<uninstaller::Target>) -> Option<uninstaller::Target> {
    if let Some(package) = id.strip_prefix("MSIX\\") {
        return Some(uninstaller::Target::Msix { package: package.to_string() });
    }
    entry_of(&registry_key(id)?)
}

/// The uninstall registry key winget's `ARP\…` id stands for.
pub fn registry_key(id: &str) -> Option<String> {
    let mut parts = id.splitn(4, '\\');
    let (Some("ARP"), Some(scope), Some(arch), Some(sub)) = (parts.next(), parts.next(), parts.next(), parts.next()) else { return None };
    let hive = match (scope, arch) {
        ("User", _) => "HKCU",
        ("Machine", "X86") => "HKLM32",
        ("Machine", _) => "HKLM",
        _ => return None,
    };
    (!sub.is_empty()).then(|| format!("{hive}\\{sub}"))
}

/// Lists the installed packages of every one of `sources`. None when
/// `stop` ended it.
fn read_list(sources: catalog::Sources, context: &AddonContext, accept: bool, stop: &AtomicBool) -> Option<Listing> {
    // A failing source does not hide the others' packages.
    let (mut answers, mut shortened) = (Vec::new(), 0);
    for source in sources.all() {
        let answer = source.list_packages(context, accept, stop)?.map(|(found, left_out)| {
            shortened += left_out;
            found
        });
        answers.push((source.name(), answer));
    }
    let (mut packages, failed) = match catalog::gathered(answers) {
        Ok(gathered) => gathered,
        Err(why) => return Some(Listing::Failed(why)),
    };
    catalog::one_row_per_aur_package(&mut packages, |p| (p.catalog.as_str(), p.name.as_str()));
    let left_out = (shortened > 0).then(|| tn("packageManager.installed.shortened", shortened as u64, &[]));
    let note = match (failed, left_out) {
        (Some(failed), Some(left_out)) => Some(format!("{failed}\n{left_out}")),
        (failed, left_out) => failed.or(left_out),
    };
    Some(Listing::Read { packages, note })
}

/// Updates `package` with `source`, its log in `log` (inside `logs`, made
/// first), then, when the exit code says it was updated, checks that it
/// shows as installed at its new version (`package.version`; any version
/// when that is not known). Never cut short.
pub(super) fn update_package(context: &AddonContext, source: &dyn PackageSource, package: &Found, log: &Path, logs: &Path, accept: bool, on_line: &mut dyn FnMut(&str)) -> Outcome {
    let never = AtomicBool::new(false);
    let target = Target { catalog: &package.catalog, id: &package.id, log, accept_agreements: accept, pin: &super::catalog::Pin::default() };
    let ran = match std::fs::create_dir_all(logs) {
        Err(e) => Ran::NotStarted(super::log_folder_failed(logs, &e)),
        Ok(()) => source.update(context, &target, &never, on_line),
    };
    match ran {
        Ran::NotStarted(why) => Outcome::NotStarted(why),
        Ran::Stopped => Outcome::NotStarted(tr("packageManager.errors.stopped").into()),
        Ran::Exited(code) => {
            let updated = source.classify(code).is_success();
            let found = if updated { source.installed_version(context, &package.catalog, &package.id, accept, &never) } else { None };
            let found = found.map(|version| version.is_some_and(|v| !known_version(&package.version) || v == package.version));
            Outcome::Exited { code, found }
        }
    }
}

/// A version winget names (it says "Unknown" when it does not know).
fn known_version(version: &str) -> bool {
    !version.is_empty() && !version.eq_ignore_ascii_case("unknown")
}

/// The status an update's `outcome` gives its package, which goes to
/// `version`: an update winget reports done but not found at that version
/// is told apart.
pub fn update_status(source: &dyn PackageSource, outcome: &Outcome, version: &str) -> Status {
    match outcome {
        Outcome::Exited { code, found: Some(false) } if source.classify(*code).is_success() => {
            let code = code_text(source, *code);
            Status::Failed(if known_version(version) {
                tf("packageManager.installed.updatedVersionNotFound", &[("version", &version), ("code", &code)])
            } else {
                tf("packageManager.installed.updatedNotFound", &[("code", &code)])
            })
        }
        _ => outcome.status(source),
    }
}

/// How an uninstall winget could not run for want of administrator rights
/// falls back on the shared uninstaller.
struct Elevating<'a> {
    /// The uninstall registry entry for a key.
    entry_of: fn(&str) -> Option<uninstaller::Target>,
    /// Runs the shared uninstaller on the entry.
    uninstall: &'a mut dyn FnMut(&uninstaller::Target) -> Result<(), String>,
}

/// Uninstalls `package` through its catalog, then asks the catalog whether
/// it is gone. When winget could not run its uninstaller and `elevating`
/// is given (the app is not administrator), a package with a machine-wide
/// uninstall registry entry is uninstalled by the shared uninstaller
/// instead: a machine-wide MSI winget runs silently cannot ask for
/// administrator rights, the MSI run by the shared uninstaller asks itself.
fn uninstall_with(context: &AddonContext, source: &dyn PackageSource, package: &Package, logs: &Path, accept: bool, elevating: Option<Elevating>) -> Result<String, String> {
    let never = AtomicBool::new(false);
    let name = &package.name;
    let log = log_path(logs, "uninstall", &package.catalog, &package.id);
    std::fs::create_dir_all(logs).map_err(|e| tf("packageManager.outcome.notStarted", &[("name", &name), ("why", &super::log_folder_failed(logs, &e))]))?;
    let target = Target { catalog: &package.catalog, id: &package.id, log: &log, accept_agreements: accept, pin: &super::catalog::Pin::default() };
    let code = match source.uninstall(context, &target, &never, &mut |_| {}) {
        Ran::NotStarted(why) => return Err(tf("packageManager.outcome.notStarted", &[("name", &name), ("why", &why.trim())])),
        Ran::Stopped => return Err(tf("packageManager.outcome.notStarted", &[("name", &name), ("why", &tr("packageManager.errors.stopped"))])),
        Ran::Exited(code) => code,
    };
    if let (true, Some(elevating)) = (source.uninstall_needs_admin(code), elevating) {
        let local = source.local_id(context, &package.catalog, &package.id, accept, &never);
        let entry = local.filter(|l| l.starts_with("ARP\\Machine\\")).and_then(|l| registry_key(&l)).and_then(|key| (elevating.entry_of)(&key));
        let Some(entry) = entry else {
            return Err(tf("packageManager.installed.needsAdmin", &[("name", &name), ("words", &source.describe(code)), ("hint", &tr(ADMIN_HINT))]));
        };
        (elevating.uninstall)(&entry)?;
        return match source.is_installed(context, &package.catalog, &package.id, accept, &never) {
            Some(true) => Err(tf("packageManager.installed.stillAfterUninstaller", &[("name", &name)])),
            _ => Ok(tf("packageManager.installed.uninstalled", &[("name", &name)])),
        };
    }
    let class = source.classify(code);
    match class {
        _ if class.is_success() && source.is_installed(context, &package.catalog, &package.id, accept, &never) == Some(true) => {
            Err(tf("packageManager.installed.stillAfterWinget", &[("name", &name), ("code", &code_text(source, code))]))
        }
        ExitClass::Installed => Ok(tf("packageManager.installed.uninstalled", &[("name", &name)])),
        ExitClass::InstalledRestart => Ok(tf("packageManager.installed.uninstalledRestart", &[("name", &name), ("words", &source.describe(code))])),
        ExitClass::Cancelled => Err(tf("packageManager.installed.notUninstalled", &[("name", &name), ("words", &source.describe(code))])),
        ExitClass::Skipped | ExitClass::Failed => Err(tf("packageManager.installed.couldNotUninstall", &[("name", &name), ("words", &source.describe(code))])),
    }
}

impl PackageManager {
    /// Reads the installed packages in the background (nothing while they
    /// are being read or the add-on is off).
    pub(super) fn list_installed(&mut self) {
        let Some(context) = self.context.clone() else { return };
        if lock_state(&self.state).installed.listing == Listing::Reading {
            return;
        }
        lock_state(&self.state).installed.listing = Listing::Reading;
        let (job, stop, accept, sources) = (Job::new(&self.state, &self.generation), self.stop.clone(), self.prefs.accept_agreements, self.sources());
        std::thread::spawn(move || {
            if let Some(listing) = read_list(sources, &context, accept, &stop) {
                job.publish(|s| s.installed.listing = listing);
            }
        });
    }

    /// The packages changed: reads the list again when it was read.
    pub(super) fn relist(&mut self) {
        if matches!(lock_state(&self.state).installed.listing, Listing::Read { .. } | Listing::Failed(_)) {
            self.list_installed();
        }
    }

    /// Updates `packages` one after another in the background: the same
    /// series as installs (one queue request, "Stop after this one", the
    /// summary, the journal), in update words.
    pub(super) fn update_all(&mut self, packages: Vec<Found>) {
        let items = self.new_items(Kind::Update, packages);
        self.run_series(Kind::Update, items);
    }

    /// Uninstalls `package` in the background through the app's install
    /// queue: through its catalog, or the shared uninstaller when no
    /// catalog handles it. Turning the add-on off lets it finish.
    pub(super) fn uninstall(&mut self, package: Package) {
        let (Some(context), Some(series)) = (self.context.clone(), self.series.clone()) else { return };
        let (logs, accept, entry_of) = (self.logs.clone(), self.prefs.accept_agreements, self.fallback.entry_of);
        let admin = (self.fallback.admin)(&context);
        let uninstaller = Uninstaller::new(context.clone());
        self.fallback.uninstaller = Some(uninstaller.clone());
        let busy = tf("packageManager.busy.uninstalling", &[("name", &package.name)]);
        let sources = self.sources();
        series.start(Some(busy), true, move |run| {
            let request = Request { addon: ID, name: crate::addons::shown_name(ID), work: Work::Uninstall, items: vec![package.queue_item()] };
            let Some(turn) = run.queue(context.install_queue(), request) else { return };
            run.follow().installed.removal = Some(Removal { package: package.clone(), waiting: false, outcome: None });
            let mut shared = |target: &uninstaller::Target| {
                uninstaller.uninstall(&package.name, target, |waiting| {
                    if let Some(r) = run.follow().installed.removal.as_mut() {
                        r.waiting = waiting;
                    }
                })
            };
            let outcome = match sources.of(&package.catalog) {
                Some(source) => {
                    let elevating = (!admin).then(|| Elevating { entry_of, uninstall: &mut shared });
                    uninstall_with(&context, source, &package, &logs, accept, elevating)
                }
                None => match local_target(&package.id, entry_of) {
                    None => Err(uninstaller::not_registered(&package.name)),
                    Some(target) => shared(&target),
                }
                .map(|()| tf("packageManager.installed.uninstalled", &[("name", &package.name)])),
            };
            drop(turn);
            if let Some(r) = run.follow().installed.removal.as_mut() {
                r.waiting = false;
                r.outcome = Some(outcome);
            }
        });
    }

    /// Stops waiting for the running uninstaller (it keeps running).
    pub(super) fn stop_waiting(&mut self) {
        if let Some(u) = &self.fallback.uninstaller {
            u.stop_waiting();
        }
    }

    /// The installed packages: "Check for updates", the last uninstall, the
    /// packages with a newer version first ("Update", "Update all"), then
    /// the others folded after the first few ("Show all"), each with
    /// "Uninstall".
    pub(super) fn draw_installed(&mut self, ui: &mut Ui, st: &State) {
        let pal = crate::theme::of_ui(ui);
        let idle = st.busy.is_none();
        let mut asked = Vec::new();
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("packageManager.scopes.installed")).size(14.0).strong().color(pal.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match &st.installed.listing {
                Listing::NotRead => {
                    if crate::widgets::parts::primary_button(ui, tr("packageManager.installed.checkUpdates"), true).clicked() {
                        asked.push(Command::ListInstalled);
                    }
                }
                listing => {
                    let reading = *listing == Listing::Reading;
                    if ui.add_enabled(!reading, egui::Button::new(RichText::new(tr("packageManager.band.checkAgain")).size(13.0)).min_size(egui::vec2(0.0, 30.0))).clicked() {
                        asked.push(Command::ListInstalled);
                    }
                }
            });
        });
        if let Some(r) = &st.installed.removal {
            match &r.outcome {
                None if r.waiting => note(ui, Tone::Warm, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(tf("packageManager.installed.waitingUninstaller", &[("name", &r.package.name)])).size(13.0));
                        if ui.add(egui::Button::new(RichText::new(tr("packageManager.installed.stopWaiting")).size(12.5)).min_size(egui::vec2(0.0, 26.0))).clicked() {
                            asked.push(Command::StopWaiting);
                        }
                    });
                }),
                None => note(ui, Tone::Neutral, |ui| busy_line(ui, &tf("packageManager.busy.uninstalling", &[("name", &r.package.name)]))),
                Some(Ok(text)) => note(ui, Tone::Neutral, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        dot(ui, pal.green);
                        ui.label(RichText::new(text).size(13.0));
                    });
                }),
                Some(Err(text)) => note_text(ui, Tone::Bad, text),
            }
        }
        match &st.installed.listing {
            Listing::NotRead => note_text(ui, Tone::Neutral, tr("packageManager.installed.notRead")),
            Listing::Reading => busy_line(ui, tr("packageManager.installed.reading")),
            Listing::Failed(why) => note_text(ui, Tone::Bad, why),
            Listing::Read { packages, note: left_out } => {
                let updates = st.installed.updates();
                list_bar(ui, &pal, |ui| {
                    if updates.is_empty() {
                        dot(ui, pal.green);
                        ui.label(RichText::new(tr("packageManager.installed.allCurrent")).size(13.0).color(pal.text));
                    } else {
                        ui.label(RichText::new(tn("packageManager.installed.newer", updates.len() as u64, &[])).size(13.0).color(pal.text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::widgets::parts::primary_button(ui, &tf("packageManager.installed.updateAll", &[("count", &updates.len())]), idle).clicked() {
                                asked.push(Command::UpdateAll(updates.iter().map(Package::update).collect()));
                            }
                        });
                    }
                });
                table_line(ui, &INSTALLED_COLS, 26.0, true, false, |i, ui| {
                    if let Some(heading) = [tr("packageManager.columns.name"), tr("packageManager.columns.id"), tr("packageManager.columns.version"), tr("packageManager.columns.available")].get(i) {
                        ui.label(RichText::new(*heading).size(12.0).color(pal.label));
                    }
                });
                let (newer, current): (Vec<&Package>, Vec<&Package>) = packages.iter().partition(|p| p.has_update());
                let mut picked = None;
                let mut row = |ui: &mut Ui, p: &Package| {
                    let selected = self.view.pick.as_ref() == Some(&Pick::Installed(p.id.clone()));
                    let line = table_line(ui, &INSTALLED_COLS, 32.0, false, selected, |i, ui| match i {
                        0 => cell_text(ui, &p.name, pal.text, false),
                        1 => cell_text(ui, &p.id, pal.label, true),
                        2 => cell_text(ui, &p.version, pal.text, false),
                        3 => cell_text(ui, if p.has_update() { p.available.as_str() } else { "" }, pal.amber, false),
                        _ => {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if crate::widgets::row_danger_button(ui, tr("packageManager.installed.uninstall"), idle).clicked() {
                                    asked.push(Command::Uninstall(p.clone()));
                                }
                                if p.has_update() && row_button(ui, tr("packageManager.installed.update"), idle).clicked() {
                                    asked.push(Command::Update(p.update()));
                                }
                            });
                        }
                    });
                    if line.clicked() {
                        picked = Some(Pick::Installed(p.id.clone()));
                    }
                };
                if !newer.is_empty() {
                    group_title(ui, tr("packageManager.installed.newerGroup"), &newer.len().to_string());
                    for p in &newer {
                        row(ui, p);
                    }
                }
                group_title(ui, tr("packageManager.installed.currentGroup"), &current.len().to_string());
                let shown = if self.view.show_all { current.len() } else { current.len().min(FOLDED) };
                for p in &current[..shown] {
                    row(ui, p);
                }
                if current.len() > FOLDED {
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        let words = if self.view.show_all { tr("packageManager.installed.showFewer").to_string() } else { tf("packageManager.installed.showAll", &[("count", &current.len())]) };
                        if ui.link(RichText::new(words).size(12.5)).clicked() {
                            self.view.show_all = !self.view.show_all;
                        }
                    });
                }
                if let Some(pick) = picked {
                    self.view.picked(pick);
                }
                if let Some(text) = left_out {
                    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(pal.label)).wrap());
                }
            }
        }
        self.ask(ui, asked);
    }
}

#[cfg(test)]
mod tests;
