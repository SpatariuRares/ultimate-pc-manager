//! Linux: the software of every source present on the PC (spec #271), read
//! from the sources' own records on disk through an [`FsRoot`] (pacman's
//! local database, dpkg's status file, Flatpak's installations), or by their
//! own query command where the records are not plain files (rpm, snap).
//! There is no Store package, UserAssist or last-opened record here.
//!
//! Each source is a submodule with the same entry points: `read`, its rows
//! from a [`Reading`], and `updates`, the newer versions of its rows.

use super::*;
use crate::fs_root::FsRoot;
use crate::platform::ProcessRunner;
use crate::version_info::{application_dirs, desktop_entries_in, DesktopEntry};

mod desktop_entries;
mod dpkg;
mod flatpak;
mod pacman;
mod rpm;
mod snap;

/// The sources' records stand for the uninstall registry on Linux.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::UninstallRegistry];
/// Linux records no last use or launch count of an app.
pub const USE_RECORDED: bool = false;
/// The sources list libraries and system packages too.
pub const PACKAGE_VIEW: bool = true;

/// What every source's reader is given: the root its records are under,
/// the runner that asks the sources whose records are not plain files, the
/// user's environment (their own folders), and who owns a file under the
/// root (what tells the system's desktop entries from the user's).
pub(super) struct Reading<'a> {
    root: &'a FsRoot,
    runner: &'a dyn ProcessRunner,
    env: &'a dyn Fn(&str) -> Option<String>,
    owner: &'a dyn Fn(&std::path::Path) -> Option<desktop_entries::Owner>,
}

/// What a package source's `read` found.
pub(super) enum Read {
    /// The source is not on this PC.
    Absent,
    /// The source is there: its rows, and why some or all of its records
    /// could not be read (in words that follow its label).
    Found(Vec<App>, Option<String>),
}

impl Read {
    /// Rows read whole.
    fn all(rows: Vec<App>) -> Self {
        Read::Found(rows, None)
    }

    /// The source is there but its records could not be read at all.
    fn failed(why: String) -> Self {
        Read::Found(Vec::new(), Some(why))
    }
}

/// The software of this PC's sources. In the app's tests it is empty: a
/// page test would otherwise list every package of the PC running them. The
/// readers are tested on fixture roots ([`read_apps`]) and on this PC by
/// ignored `real_linux_` tests.
pub fn list_registry() -> Listing {
    if cfg!(test) {
        return Listing::default();
    }
    read_apps(&FsRoot::system(), &crate::platform::SystemRunner)
}

/// The rows of every source found under `root`, and the sources that could
/// not be read; a source that is not there lists nothing. `runner` answers
/// what the records on disk do not.
pub fn read_apps(root: &FsRoot, runner: &dyn ProcessRunner) -> Listing {
    read_apps_in(root, runner, &|name| std::env::var(name).ok())
}

/// [`read_apps`] for the user whose environment is `env` (their own
/// application folder).
pub fn read_apps_in(root: &FsRoot, runner: &dyn ProcessRunner, env: &dyn Fn(&str) -> Option<String>) -> Listing {
    read_listing(&Reading { root, runner, env, owner: &desktop_entries::owner_on_disk })
}

/// The rows of every source `reading` finds.
fn read_listing(reading: &Reading) -> Listing {
    let readers: [(Source, fn(&Reading) -> Read); 5] = [(Source::Pacman, pacman::read), (Source::Dpkg, dpkg::read), (Source::Rpm, rpm::read), (Source::Snap, snap::read), (Source::Flatpak, flatpak::read)];
    let mut listing = Listing { no_source: true, ..Default::default() };
    for (source, read) in readers {
        let Read::Found(rows, failed) = read(reading) else { continue };
        listing.no_source = false;
        listing.apps.extend(rows);
        if let Some(why) = failed {
            listing.unread.push(Unread { source, why });
        }
    }
    // Last: the package rows tell which entries are theirs.
    let entries = desktop_entries::read(reading, &listing.apps);
    listing.apps.extend(entries);
    listing
}

/// The last line `said`, without an "error:" in front: why a command failed.
fn last_line(said: &str) -> &str {
    let last = said.lines().map(str::trim).rev().find(|l| !l.is_empty()).unwrap_or_default();
    last.strip_prefix("error:").or_else(|| last.strip_prefix("Error:")).unwrap_or(last).trim()
}

/// The source's query `program` with `args`, which must end with exit code
/// 0: its output, or why it could not be read.
fn query(runner: &dyn ProcessRunner, program: &str, args: &[&str]) -> Result<String, String> {
    use crate::addons::package_manager::readiness::{ask_untranslated_with, Answer};
    match ask_untranslated_with(runner, program, args, &std::sync::atomic::AtomicBool::new(false)) {
        Some(Answer::Exited(0, text)) => Ok(text),
        Some(Answer::Exited(code, text)) => Err(match last_line(&text) {
            "" => format!("{program} ended with exit code {code}"),
            why => format!("{program} could not read its records ({why})"),
        }),
        Some(Answer::NotStarted) | None => Err(format!("{program} did not start")),
    }
}

pub fn list_msix_and_links(_: &AddonContext) -> (Vec<App>, Vec<Link>) {
    (Vec::new(), Vec::new())
}
pub fn user_assist() -> Vec<Opened> {
    Vec::new()
}
pub fn last_opened(_: &AddonContext, _: &mut [App]) {}

/// Gives each row the newer version its source reports, where the source
/// can tell without root and without syncing the system's databases:
/// pacman through `checkupdates` (pacman-contrib), which syncs a copy of
/// them; dpkg from the package lists apt already downloaded; rpm through
/// its front end's cached metadata; Flatpak from the metadata it already
/// fetched. Whether any source could check (else the Updates group is
/// hidden).
pub fn updates(ctx: &AddonContext, apps: &mut [App]) -> bool {
    // Every source is asked: `|`, not `||`.
    pacman::updates(ctx, apps) | dpkg::updates(ctx, apps) | rpm::updates(ctx, apps) | snap::updates(ctx, apps) | flatpak::updates(ctx, apps)
}

/// The shape of every source's `updates`: gives the rows `of` the newer
/// version `newer` finds for each in what `check` reported (none: it is up
/// to date). Whether it could check: false, and the rows untouched, when
/// no row is `of` or `check` could not tell.
fn give_newer<T>(apps: &mut [App], of: impl Fn(&App) -> bool, check: impl FnOnce() -> Option<T>, newer: impl Fn(&T, &App) -> Option<String>) -> bool {
    if !apps.iter().any(&of) {
        return false;
    }
    let Some(reported) = check() else { return false };
    for a in apps.iter_mut().filter(|a| of(a)) {
        a.available = newer(&reported, a).unwrap_or_default();
    }
    true
}

/// What `program` with `args` printed, asked without root, when it ended
/// with an exit code `ok` accepts; `None` when it did not start or failed.
/// Like every command whose output is parsed here ([`query`] too), it runs
/// in a fixed, untranslated locale.
fn reply(runner: &dyn ProcessRunner, program: &str, args: &[&str], ok: fn(i32) -> bool) -> Option<String> {
    use crate::addons::package_manager::readiness::ask_untranslated_with;
    accepted(ask_untranslated_with(runner, program, args, &std::sync::atomic::AtomicBool::new(false)), ok)
}

/// [`reply`] through the context's runner (the update checks).
fn ctx_reply(ctx: &AddonContext, program: &str, args: &[&str], ok: fn(i32) -> bool) -> Option<String> {
    use crate::addons::package_manager::readiness::ask_untranslated;
    accepted(ask_untranslated(ctx, program, args, &std::sync::atomic::AtomicBool::new(false)), ok)
}

/// The output of `answer` when its exit code is one `ok` accepts.
fn accepted(answer: Option<crate::addons::package_manager::readiness::Answer>, ok: fn(i32) -> bool) -> Option<String> {
    match answer? {
        crate::addons::package_manager::readiness::Answer::Exited(code, text) if ok(code) => Some(text),
        _ => None,
    }
}

/// The desktop entries of the system's application folders, by path: the
/// desktop specification's defaults, where a package installs its entries
/// (never in a user's own folder).
struct SystemEntries(HashMap<String, DesktopEntry>);

impl SystemEntries {
    fn read(root: &FsRoot) -> Self {
        let dirs = application_dirs(&|_| None);
        SystemEntries(desktop_entries_in(root, &dirs).map(|e| (e.path.clone(), e)).collect())
    }

    /// The first visible one among `owned` (paths relative to the root), the
    /// entries a package installed.
    fn first_visible(&self, owned: &[String]) -> Option<&DesktopEntry> {
        owned.iter().filter_map(|f| self.0.get(f)).find(|e| e.visible())
    }

    /// The visible ones, in folder order.
    fn visible(&self) -> Vec<&DesktopEntry> {
        let mut visible: Vec<&DesktopEntry> = self.0.values().filter(|e| e.visible()).collect();
        let dirs = application_dirs(&|_| None);
        let folder = |e: &DesktopEntry| dirs.iter().position(|d| e.path.starts_with(d.trim_start_matches('/'))).unwrap_or(usize::MAX);
        visible.sort_by(|a, b| folder(a).cmp(&folder(b)).then(a.path.cmp(&b.path)));
        visible
    }
}

/// The desktop entries (`.desktop` files) among a package's recorded files.
fn owned_entries<'a>(files: impl Iterator<Item = &'a str>) -> Vec<String> {
    files.map(|f| f.trim().trim_start_matches('/')).filter(|f| f.ends_with(".desktop")).map(String::from).collect()
}

/// A row's name: the name its desktop entry shows in the application menu,
/// else `id`, its package's.
fn row_name(entry: Option<&DesktopEntry>, id: &str) -> String {
    entry.map(|e| e.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| id.to_string())
}

/// The file of a row's desktop entry under `root`, as the system names it
/// ([`App::entry`]); empty without one.
fn entry_file(root: &FsRoot, entry: Option<&DesktopEntry>) -> String {
    entry.map(|e| root.path(&e.path).display().to_string()).unwrap_or_default()
}

/// "Jan Steffens <jan@example.org>" → "Jan Steffens".
fn without_email(packager: &str) -> String {
    packager.split('<').next().unwrap_or_default().trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_root::fixture;
    use crate::platform::{RecordingRunner, When};

    /// A root of its own under the system's temporary folder, removed by
    /// the caller.
    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("upcm-unread-{tag}-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The unread sources of `listing`, by label.
    fn unread(listing: &Listing) -> Vec<&'static str> {
        listing.unread.iter().map(|u| u.source.label()).collect()
    }

    #[test]
    fn a_source_whose_records_cannot_be_read_is_named_and_the_others_are_listed() {
        let dir = scratch("pacman");
        // pacman's local database is a file, not a folder; dpkg's status file reads.
        std::fs::create_dir_all(dir.join("var/lib/pacman")).unwrap();
        std::fs::write(dir.join("var/lib/pacman/local"), "").unwrap();
        std::fs::create_dir_all(dir.join("var/lib/dpkg")).unwrap();
        std::fs::write(dir.join("var/lib/dpkg/status"), "Package: tool\nStatus: install ok installed\nVersion: 1\n").unwrap();
        let listing = read_apps(&FsRoot::at(&dir), &RecordingRunner::default());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(listing.apps.iter().map(|a| a.key.as_str()).collect::<Vec<_>>(), ["dpkg\\tool"], "dpkg's rows are still listed");
        assert_eq!(unread(&listing), ["pacman"]);
        assert!(listing.unread[0].why.contains("local database"), "{:?}", listing.unread);
        assert!(!listing.no_source);
    }

    #[test]
    fn a_failed_query_command_is_a_read_failure_too() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Arg("-qa".into()), 1, "error: rpmdb: damaged header #42 retrieved -- skipping.\n");
        let listing = read_apps(&fixture("installed-rpm"), &runner);
        assert_eq!(unread(&listing), ["dnf/zypper"]);
        assert!(listing.unread[0].why.contains("damaged header #42"), "{:?}", listing.unread);
        assert!(listing.apps.iter().all(|a| a.source != Source::Rpm));
    }

    #[test]
    fn the_hub_keeps_what_the_read_could_not_read_for_the_page() {
        let (ctx, _) = AddonContext::recording();
        let unread = vec![Unread { source: Source::Snap, why: "snap did not start".into() }];
        let listing = Listing { apps: Vec::new(), unread: unread.clone(), no_source: false };
        let hub = Hub::new(ctx).with_registry(move || listing.clone());
        hub.refresh();
        crate::addons::until("the list is read", || !hub.lock().listing && !hub.lock().listed_at.is_empty());
        assert_eq!(hub.lock().unread, unread);
    }

    #[test]
    fn a_snap_list_is_still_read_when_the_users_locale_is_not_english() {
        let english = "Name      Version  Rev   Tracking         Publisher  Notes\nfirefox   122.0-2  3779  latest/stable/…  mozilla✓   -\n";
        let italian = "Nome      Versione  Rev   Tracciamento     Editore    Note\nfirefox   122.0-2   3779  latest/stable/…  mozilla✓   -\n";
        let runner = RecordingRunner::default();
        runner.prepare_translated(When::Arg("list".into()), 0, english, italian);
        let listing = read_apps(&fixture("installed-snap"), &runner);
        let snaps: Vec<&str> = listing.apps.iter().filter(|a| a.source == Source::Snap).map(|a| a.key.as_str()).collect();
        assert_eq!(snaps, ["snap\\firefox"], "unread: {:?}", listing.unread);
    }

    #[test]
    fn every_command_whose_output_is_read_runs_in_the_fixed_locale() {
        let reading = RecordingRunner::default();
        for root in ["installed-rpm", "installed-snap"] {
            read_apps(&fixture(root), &reading);
        }
        let (ctx, checking) = AddonContext::recording();
        let row = |source: Source, user_scope: bool| App { key: format!("{}\\tool", source.label()), package: "tool".into(), source, user_scope, ..Default::default() };
        let mut apps = [Source::Pacman, Source::Dpkg, Source::Rpm, Source::Snap, Source::Flatpak].map(|s| row(s, false)).to_vec();
        apps.push(row(Source::Flatpak, true));
        updates(&ctx, &mut apps);
        let runs: Vec<crate::platform::Launch> = reading.launches().into_iter().chain(checking.launches()).collect();
        let programs: std::collections::BTreeSet<String> = runs
            .iter()
            .filter_map(|l| match l {
                crate::platform::Launch::Run { program, .. } => Some(program.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(programs.into_iter().collect::<Vec<_>>(), ["apt-get", "checkupdates", "dnf", "flatpak", "rpm", "snap", "zypper"], "every reading and every update check");
        for run in runs {
            assert!(matches!(run, crate::platform::Launch::Run { untranslated: true, .. }), "{run:?}");
        }
    }

    #[test]
    fn no_source_on_the_pc_is_told_apart_from_sources_that_list_nothing() {
        let runner = RecordingRunner::default();
        let none = read_apps(&fixture("desktop"), &runner);
        assert!(none.no_source && none.unread.is_empty(), "no package source: {:?}", none.unread);
        let dir = scratch("empty-dpkg");
        std::fs::create_dir_all(dir.join("var/lib/dpkg")).unwrap();
        std::fs::write(dir.join("var/lib/dpkg/status"), "\n").unwrap();
        let empty = read_apps(&FsRoot::at(&dir), &runner);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!empty.no_source && empty.apps.is_empty() && empty.unread.is_empty(), "dpkg is there and lists nothing: {:?}", empty.unread);
    }
}

/// The page's and hub's helpers the sources' tests share.
#[cfg(test)]
mod testing {
    use super::*;

    /// The hub listing `apps` (read again as they are after a job).
    pub fn hub_of(ctx: AddonContext, apps: Vec<App>) -> Hub {
        let listed = apps.clone();
        let hub = Hub::new(ctx).with_registry(move || listed.clone());
        hub.lock().apps = apps;
        hub
    }

    /// Waits until the hub's job ended.
    pub fn until_idle(hub: &Hub) {
        crate::addons::until("the job ends", || hub.lock().busy.is_none() && !hub.running());
    }

    /// The program and arguments of each command run.
    pub fn commands(runner: &crate::platform::RecordingRunner) -> Vec<Vec<String>> {
        runner
            .launches()
            .into_iter()
            .filter_map(|l| match l {
                crate::platform::Launch::Run { program, args, .. } => Some(std::iter::once(program).chain(args).collect()),
                _ => None,
            })
            .collect()
    }

    pub fn words(w: &[&str]) -> Vec<String> {
        w.iter().map(|s| s.to_string()).collect()
    }
}
