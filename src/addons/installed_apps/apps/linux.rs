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
use crate::version_info::{application_dirs, data_home, desktop_entries_in, desktop_file_ids_in, name_locales, user_application_dir, DesktopEntry};
use std::collections::HashSet;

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
/// user's environment (their own folders), who owns a file under the root
/// and who the user is (what tells the system's desktop entries from the
/// user's).
pub(super) struct Reading<'a> {
    root: &'a FsRoot,
    runner: &'a dyn ProcessRunner,
    env: &'a dyn Fn(&str) -> Option<String>,
    owner: &'a dyn Fn(&std::path::Path) -> Option<desktop_entries::Owner>,
    user: &'a desktop_entries::User,
}

/// What a package source's `read` found.
pub(super) enum Read {
    /// The source is not on this PC.
    Absent,
    /// The source is there: its rows, and why some or all of its records
    /// could not be read (in words that follow its label).
    Found(Vec<App>, Option<String>),
    /// rpm's rows, read whole, and the system's desktop entries it does not
    /// say are hand-installed (paths relative to the root): a package owns
    /// them, or may.
    Claiming(Vec<App>, Vec<String>),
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
    read_listing(&Reading { root, runner, env, owner: &desktop_entries::owner_on_disk, user: &desktop_entries::User::current() })
}

/// The rows of every source `reading` finds.
fn read_listing(reading: &Reading) -> Listing {
    let readers: [(Source, fn(&Reading) -> Read); 5] = [(Source::Pacman, pacman::read), (Source::Dpkg, dpkg::read), (Source::Rpm, rpm::read), (Source::Snap, snap::read), (Source::Flatpak, flatpak::read)];
    let mut listing = Listing { no_source: true, ..Default::default() };
    let mut claimed = HashSet::new();
    for (source, read) in readers {
        let (rows, failed) = match read(reading) {
            Read::Absent => continue,
            Read::Found(rows, failed) => (rows, failed),
            Read::Claiming(rows, entries) => {
                claimed.extend(entries.iter().map(|e| reading.root.path(e).display().to_string()));
                (rows, None)
            }
        };
        listing.no_source = false;
        listing.apps.extend(rows);
        if let Some(why) = failed {
            listing.unread.push(Unread { source, why });
        }
    }
    // The packages of a system image change only with a new image: its
    // package manager refuses or fails on them. Flatpaks and hand-installed
    // entries live outside it.
    if system_image(reading.root) {
        for a in listing.apps.iter_mut().filter(|a| matches!(a.source, Source::Pacman | Source::Dpkg | Source::Rpm)) {
            a.blocked = Some(crate::i18n::tf("installedApps.linux.systemImage", &[("name", &a.name)]));
        }
    }
    // Last: the package rows tell which entries are theirs.
    let entries = desktop_entries::read(reading, &listing.apps);
    listing.apps.extend(entries.into_iter().filter(|a| !claimed.contains(&a.entry)));
    listing
}

/// Whether the system under `root` boots an image its package manager
/// can't change: rpm-ostree's (Fedora Silverblue, Kinoite), or one whose
/// package root `/usr` is mounted read-only (SteamOS, openSUSE MicroOS).
fn system_image(root: &FsRoot) -> bool {
    root.probe("run/ostree-booted") || read_only(root, "/usr")
}

/// Whether the mount that holds `path` is read-only, as the kernel's mount
/// table says; unknown counts as writable.
fn read_only(root: &FsRoot, path: &str) -> bool {
    let Some(table) = root.read("proc/self/mountinfo") else { return false };
    let holds = |point: &str| point == "/" || path == point || path.starts_with(&format!("{point}/"));
    // "22 1 0:23 / / ro,relatime shared:1 - btrfs /dev/sda2 ro": its mount
    // point, then its own options. The deepest mount holding the path is
    // the one it is on; of two at one point, the later covers the earlier.
    table
        .lines()
        .filter_map(|l| {
            let fields: Vec<&str> = l.split_whitespace().collect();
            Some((*fields.get(4)?, *fields.get(5)?))
        })
        .filter(|(point, _)| holds(point))
        .max_by_key(|(point, _)| point.len())
        .is_some_and(|(_, options)| options.split(',').any(|o| o == "ro"))
}

/// The last line `said`, without an "error:" in front: why a command failed.
fn last_line(said: &str) -> &str {
    let last = said.lines().map(str::trim).rev().find(|l| !l.is_empty()).unwrap_or_default();
    last.strip_prefix("error:").or_else(|| last.strip_prefix("Error:")).unwrap_or(last).trim()
}

/// The source's query `program` with `args`, which must end with exit code
/// 0: its output, or why it could not be read.
fn query(runner: &dyn ProcessRunner, program: &str, args: &[&str]) -> Result<String, String> {
    use crate::addons::package_manager::readiness::{ask_through, Answer, Locale};
    match ask_through(runner, program, args, &std::sync::atomic::AtomicBool::new(false), Locale::Fixed) {
        Some(Answer::Exited(0, text)) => Ok(text),
        Some(Answer::Exited(code, text)) => Err(match last_line(&text) {
            "" => crate::i18n::tf("installedApps.linux.exitCode", &[("program", &program), ("code", &code)]),
            why => crate::i18n::tf("installedApps.linux.notRead", &[("program", &program), ("why", &why)]),
        }),
        Some(Answer::NotStarted) | None => Err(crate::i18n::tf("installedApps.linux.notStarted", &[("program", &program)])),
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
/// hidden), and the sources that could not for want of a program.
pub fn updates(ctx: &AddonContext, apps: &mut [App]) -> Checked {
    let mut unchecked = Vec::new();
    // Every source is asked: `|`, not `||`.
    let any = pacman::updates(ctx, apps, &mut unchecked) | dpkg::updates(ctx, apps) | rpm::updates(ctx, apps) | snap::updates(ctx, apps) | flatpak::updates(ctx, apps);
    Checked { any, unchecked }
}

/// The shape of every source's `updates`: gives the rows `of` the newer
/// version `newer` finds for each in what `check` reported (none: it is up
/// to date). A row that offers no Update here ([`App::blocked`]) is never
/// given one. Whether it could check: false, and the rows untouched, when
/// no row is `of` or `check` could not tell.
fn give_newer<T>(apps: &mut [App], of: impl Fn(&App) -> bool, check: impl FnOnce() -> Option<T>, newer: impl Fn(&T, &App) -> Option<String>) -> bool {
    let of = |a: &App| of(a) && a.blocked.is_none();
    if !apps.iter().any(of) {
        return false;
    }
    let Some(reported) = check() else { return false };
    for a in apps.iter_mut().filter(|a| of(a)) {
        a.available = newer(&reported, a).unwrap_or_default();
    }
    true
}

/// Why a command asked here left nothing to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoReply {
    /// It did not start: its program is not installed.
    NotStarted,
    /// It ended with an exit code that is not an answer.
    Failed,
}

/// What `program` with `args` printed, asked without root, when it ended
/// with an exit code `ok` accepts; else whether it did not start or
/// failed. Like every command whose output is parsed here ([`query`] too),
/// it runs in a fixed, untranslated locale.
fn reply(runner: &dyn ProcessRunner, program: &str, args: &[&str], ok: fn(i32) -> bool) -> Result<String, NoReply> {
    use crate::addons::package_manager::readiness::{ask_through, Locale};
    accepted(ask_through(runner, program, args, &std::sync::atomic::AtomicBool::new(false), Locale::Fixed), ok)
}

/// [`reply`] through the context's runner (the update checks).
fn ctx_reply(ctx: &AddonContext, program: &str, args: &[&str], ok: fn(i32) -> bool) -> Result<String, NoReply> {
    use crate::addons::package_manager::readiness::{ask, Locale};
    accepted(ask(ctx, program, args, &std::sync::atomic::AtomicBool::new(false), Locale::Fixed), ok)
}

/// The output of `answer` when its exit code is one `ok` accepts.
fn accepted(answer: Option<crate::addons::package_manager::readiness::Answer>, ok: fn(i32) -> bool) -> Result<String, NoReply> {
    use crate::addons::package_manager::readiness::Answer;
    match answer {
        Some(Answer::Exited(code, text)) if ok(code) => Ok(text),
        Some(Answer::NotStarted) => Err(NoReply::NotStarted),
        Some(Answer::Exited(..)) | None => Err(NoReply::Failed),
    }
}

/// The desktop entries of the system's application folders, by path: the
/// desktop specification's defaults, where a package installs its entries
/// (never in a user's own folder). Named in the user's language.
struct SystemEntries(HashMap<String, DesktopEntry>);

impl SystemEntries {
    fn read(reading: &Reading) -> Self {
        let dirs = application_dirs(&|_| None);
        let locales = name_locales(reading.env);
        let overrides = Overrides::read(reading, &locales);
        SystemEntries(desktop_entries_in(reading.root, &dirs).filter_map(|e| overrides.apply(e.localized(&locales))).map(|e| (e.path.clone(), e)).collect())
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

/// The user's copies of other folders' desktop entries (a menu editor's
/// overrides, with the same id), by id: an override is not an app of its
/// own, its name and visibility are those of the entry it overrides.
struct Overrides {
    /// The user's own applications folder, relative to the root.
    dir: Option<String>,
    entries: HashMap<String, DesktopEntry>,
}

impl Overrides {
    /// The overrides in the user's applications folder, named for `locales`.
    fn read(reading: &Reading, locales: &[String]) -> Self {
        let Some(dir) = user_application_dir(reading.env) else { return Overrides { dir: None, entries: HashMap::new() } };
        // Every other folder, the system's defaults (where packages install) included.
        let mut others = application_dirs(reading.env);
        others.extend(application_dirs(&|_| None));
        others.retain(|d| *d != dir);
        let ids: std::collections::HashSet<String> = desktop_file_ids_in(reading.root, &others).collect();
        let user = [dir.clone()];
        let entries = desktop_entries_in(reading.root, &user).filter(|e| ids.contains(&e.id)).map(|e| (e.id.clone(), e.localized(locales))).collect();
        Overrides { dir: Some(dir.trim_start_matches('/').to_string()), entries }
    }

    /// `entry` as its override leaves it; `None` when it is an override.
    fn apply(&self, entry: DesktopEntry) -> Option<DesktopEntry> {
        let Some(user) = self.entries.get(&entry.id) else { return Some(entry) };
        let in_user_dir = self.dir.as_ref().is_some_and(|d| entry.path.strip_prefix(d.as_str()).is_some_and(|rest| rest.starts_with('/')));
        (!in_user_dir).then(|| entry.overridden_by(user))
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
mod tests;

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

    /// This PC's rows of `source`, read as the app reads them, for the
    /// ignored `real_linux_` tests: only that source's rows, whatever else
    /// the PC has. None, and the test says it is skipped, when the source
    /// has nothing to read here.
    pub fn real_rows(source: Source) -> Option<Vec<App>> {
        let t = std::time::Instant::now();
        let listing = read_apps(&FsRoot::system(), &crate::platform::SystemRunner);
        let unread: Vec<&Unread> = listing.unread.iter().filter(|u| u.source == source).collect();
        assert!(unread.is_empty(), "{} could not be read: {unread:?}", source.label());
        let apps: Vec<App> = listing.apps.into_iter().filter(|a| a.source == source).collect();
        if apps.is_empty() {
            println!("nothing from {} on this PC: skipped", source.label());
            return None;
        }
        println!("{} rows from {} in {:?}, {} desktop apps", apps.len(), source.label(), t.elapsed(), apps.iter().filter(|a| a.desktop_app).count());
        Some(apps)
    }
}
