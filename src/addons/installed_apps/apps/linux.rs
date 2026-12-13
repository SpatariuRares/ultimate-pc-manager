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
    fn a_package_owning_an_entry_in_a_subfolder_is_a_desktop_app() {
        let root = fixture("desktop-subfolders");
        let listing = read_apps_in(&root, &RecordingRunner::default(), &|name| (name == "HOME").then(|| "/home/me".to_string()));
        let kate = listing.apps.iter().find(|a| a.key == "pacman\\kate").expect("kate's row");
        assert_eq!((kate.name.as_str(), kate.desktop_app), ("Kate", true));
        assert_eq!(kate.entry, root.path("usr/share/applications/kde4/kate.desktop").display().to_string());
    }

    /// The names of the package row "editor" and of the hand-installed
    /// entry "notes" of the fixture, for a user "me" whose locale
    /// variables are `vars`.
    fn names_with_locale(vars: &[(&str, &str)]) -> (String, String) {
        let env = |name: &str| if name == "HOME" { Some("/home/me".to_string()) } else { vars.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string()) };
        let apps = read_apps_in(&fixture("desktop-localized"), &RecordingRunner::default(), &env).apps;
        let name = |found: &dyn Fn(&App) -> bool| apps.iter().find(|a| found(a)).map(|a| a.name.clone()).expect("the row");
        (name(&|a| a.key == "pacman\\editor"), name(&|a| a.source == Source::DesktopEntry && a.package.ends_with("/notes.desktop")))
    }

    fn names(editor: &str, notes: &str) -> (String, String) {
        (editor.to_string(), notes.to_string())
    }

    #[test]
    fn with_an_italian_locale_rows_take_the_italian_name() {
        assert_eq!(names_with_locale(&[("LANG", "it_IT.UTF-8")]), names("Editor di testo", "Appunti"));
    }

    #[test]
    fn with_a_locale_no_entry_has_a_name_for_rows_take_the_plain_name() {
        for vars in [&[("LANG", "de_DE.UTF-8")][..], &[("LANG", "C.UTF-8")], &[]] {
            assert_eq!(names_with_locale(vars), names("Text Editor", "Notes"), "{vars:?}");
        }
    }

    #[test]
    fn a_locale_falls_back_from_its_country_to_its_language_then_to_the_plain_name() {
        assert_eq!(names_with_locale(&[("LANG", "pt_BR.UTF-8")]).0, "Editor de textos", "Name[pt_BR]");
        assert_eq!(names_with_locale(&[("LANG", "pt_PT.UTF-8")]).0, "Editor de texto", "no Name[pt_PT]: Name[pt]");
        assert_eq!(names_with_locale(&[("LANG", "sr_RS@latin")]).0, "Uređivač teksta", "no Name[sr_RS@latin] nor Name[sr_RS]: Name[sr@latin]");
        assert_eq!(names_with_locale(&[("LANG", "sr_RS.UTF-8")]).0, "Уређивач текста", "Name[sr]");
        assert_eq!(names_with_locale(&[("LANG", "pt_BR.UTF-8")]).1, "Notes", "no Name[pt_BR] nor Name[pt]: Name");
    }

    #[test]
    fn the_messages_locale_is_lc_all_else_lc_messages_else_lang() {
        assert_eq!(names_with_locale(&[("LANG", "de_DE.UTF-8"), ("LC_MESSAGES", "it_IT.UTF-8")]).0, "Editor di testo");
        assert_eq!(names_with_locale(&[("LANG", "it_IT.UTF-8"), ("LC_MESSAGES", "it_IT.UTF-8"), ("LC_ALL", "pt_BR.UTF-8")]).0, "Editor de textos");
        assert_eq!(names_with_locale(&[("LANG", "it_IT.UTF-8"), ("LC_MESSAGES", "")]).0, "Editor di testo", "an empty variable is not set");
    }

    /// (name, desktop app) of the pacman row of `package` in the fixture
    /// whose user "me" has a menu editor's copies of the system's entries.
    fn overridden(package: &str) -> (String, bool) {
        let env = |name: &str| (name == "HOME").then(|| "/home/me".to_string());
        let apps = read_apps_in(&fixture("desktop-overrides"), &RecordingRunner::default(), &env).apps;
        let a = apps.iter().find(|a| a.key == format!("pacman\\{package}")).unwrap_or_else(|| panic!("no row {package}"));
        (a.name.clone(), a.desktop_app)
    }

    #[test]
    fn a_user_override_that_hides_its_entry_hides_the_package_from_the_desktop_apps_view() {
        assert_eq!(overridden("gimp"), ("gimp".into(), false), "Hidden=true");
        assert_eq!(overridden("vlc"), ("vlc".into(), false), "NoDisplay=true");
    }

    #[test]
    fn a_user_override_names_the_package_row_it_overrides() {
        assert_eq!(overridden("firefox"), ("My Firefox".into(), true));
        assert_eq!(overridden("kate"), ("Kate (mine)".into(), true), "by id: kde4/kate.desktop is kde4-kate.desktop");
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
        // rpm lists its packages, so the owners of the entries are asked too.
        reading.prepare(When::Arg("-qa".into()), 0, "");
        for root in ["installed-rpm", "installed-snap"] {
            read_apps(&fixture(root), &reading);
        }
        let row = |source: Source, user_scope: bool| App { key: format!("{}\\tool", source.label()), package: "tool".into(), source, user_scope, installation: if user_scope { Installation::User } else { Installation::System }, ..Default::default() };
        let mut apps = [Source::Pacman, Source::Dpkg, Source::Rpm, Source::Snap, Source::Flatpak].map(|s| row(s, false)).to_vec();
        apps.push(row(Source::Flatpak, true));
        apps.push(App { installation: Installation::Named { id: "sdcard".into(), name: "SD card".into() }, ..row(Source::Flatpak, false) });
        let mut runs: Vec<crate::platform::Launch> = reading.launches();
        // Each rpm front end's check: dnf's, yum's and zypper's systems.
        for programs in ["root-programs", "root-programs-yum", "root-programs-zypper"] {
            let (ctx, checking) = AddonContext::recording();
            updates(&ctx.with_programs(fixture(programs)), &mut apps.clone());
            runs.extend(checking.launches());
        }
        let programs: std::collections::BTreeSet<String> = runs
            .iter()
            .filter_map(|l| match l {
                crate::platform::Launch::Run { program, .. } => Some(program.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(programs.into_iter().collect::<Vec<_>>(), ["/usr/bin/dnf", "/usr/bin/yum", "/usr/sbin/zypper", "apt-get", "checkupdates", "flatpak", "rpm", "snap"], "every reading and every update check");
        // rpm's "is not owned by any package" and yum's cached check are
        // read in English too.
        let ran = |program: &str, first: &[&str]| {
            runs.iter().any(|l| matches!(l, crate::platform::Launch::Run { program: p, args, .. } if p == program && args.iter().zip(first).all(|(a, b)| a == b) && args.len() >= first.len()))
        };
        assert!(ran("rpm", &["-qf", "--queryformat"]), "rpm's owners of the desktop entries: {runs:?}");
        assert!(ran("/usr/bin/yum", &["-C", "-q", "check-update"]), "yum's cached check: {runs:?}");
        assert!(
            runs.iter().any(|l| matches!(l, crate::platform::Launch::Run { args, .. } if args.iter().any(|a| a == "--installation=sdcard"))),
            "a Flatpak installation is asked too: {runs:?}"
        );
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

    /// The rows of the fixture `name`, read for a user without a home.
    fn rows_of(name: &str, runner: &RecordingRunner) -> Vec<App> {
        read_apps_in(&fixture(name), runner, &|_| None).apps
    }

    fn row<'a>(apps: &'a [App], key: &str) -> &'a App {
        apps.iter().find(|a| a.key == key).unwrap_or_else(|| panic!("no row {key}: {:?}", apps.iter().map(|a| &a.key).collect::<Vec<_>>()))
    }

    /// The Flatpak and hand-installed rows of `apps` are there and offer
    /// their actions.
    fn others_keep_their_actions(apps: &[App]) {
        for source in [Source::Flatpak, Source::DesktopEntry] {
            let rows: Vec<&App> = apps.iter().filter(|a| a.source == source).collect();
            assert!(!rows.is_empty(), "{source:?} rows are listed");
            assert!(rows.iter().all(|a| a.uninstall_blocker().is_none()), "{source:?}: {:?}", rows.iter().map(|a| a.uninstall_blocker()).collect::<Vec<_>>());
        }
    }

    #[test]
    fn on_an_rpm_ostree_system_rpm_rows_belong_to_the_system_image() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Arg("-qa".into()), 0, "firefox\t133.0-1.fc41\tx86_64\tFedora Project\tFedora Project\t250000000\t1733011200\n");
        runner.prepare(When::Arg("-qf".into()), 1, "/usr/share/applications/firefox.desktop\tfirefox\nfile /usr/share/applications/some-appimage.desktop is not owned by any package\n");
        let mut apps = rows_of("installed-image-ostree", &runner);
        assert_eq!(row(&apps, "rpm\\firefox").uninstall_blocker().as_deref(), Some("Firefox is part of the system image: it can't be uninstalled or updated here."));
        others_keep_their_actions(&apps);
        assert_eq!(rpm_updates_offered(&mut apps), Vec::<String>::new(), "no Update either");
    }

    /// The rpm rows of `apps` given a newer version, every front end's
    /// cached check reporting a newer firefox.
    fn rpm_updates_offered(apps: &mut [App]) -> Vec<String> {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("check-update".into()), 100, "firefox.x86_64    134.0-1    updates\n");
        runner.prepare(When::Arg("list-updates".into()), 0, "v | Main | firefox | 133.0-1.1 | 134.0-1.1 | x86_64\n");
        updates(&ctx, apps);
        apps.iter().filter(|a| a.source == Source::Rpm && a.has_update()).map(|a| a.key.clone()).collect()
    }

    #[test]
    fn on_a_read_only_package_root_zypper_rows_offer_no_uninstall_and_no_update() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Arg("-qa".into()), 0, "firefox\t133.0-1.1\tx86_64\topenSUSE\topenSUSE\t250000000\t1733011200\n");
        let mut apps = rows_of("installed-image-zypper", &runner);
        assert_eq!(row(&apps, "rpm\\firefox").uninstall_blocker().as_deref(), Some("firefox is part of the system image: it can't be uninstalled or updated here."), "zypper is installed, but /usr is read-only");
        assert_eq!(rpm_updates_offered(&mut apps), Vec::<String>::new());
    }

    #[test]
    fn on_a_read_only_package_root_package_rows_offer_no_action_and_say_why() {
        let apps = rows_of("installed-image-pacman", &RecordingRunner::default());
        assert_eq!(row(&apps, "pacman\\firefox").uninstall_blocker().as_deref(), Some("Firefox is part of the system image: it can't be uninstalled or updated here."));
        let pacman: Vec<&App> = apps.iter().filter(|a| a.source == Source::Pacman).collect();
        assert!(pacman.iter().all(|a| a.uninstall_blocker().is_some_and(|b| b.ends_with("is part of the system image: it can't be uninstalled or updated here."))));
        others_keep_their_actions(&apps);
        let writable = rows_of("installed-pacman", &RecordingRunner::default());
        assert!(writable.iter().all(|a| a.uninstall_blocker().is_none()), "a package root that is not read-only");
    }

    #[test]
    fn a_system_image_package_is_never_offered_an_update() {
        let mut apps = rows_of("installed-image-pacman", &RecordingRunner::default());
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, "firefox 133.0-1 -> 134.0-1\n");
        updates(&ctx, &mut apps);
        let offered: Vec<&str> = apps.iter().filter(|a| a.source == Source::Pacman && a.has_update()).map(|a| a.key.as_str()).collect();
        assert!(offered.is_empty(), "{offered:?}");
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
