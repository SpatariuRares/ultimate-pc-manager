//! Snap: a package source on Linux when snapd is present, with the catalog
//! name "snap" (#324, owner decision of #321). It runs the `snap` command
//! through the add-on context; the commands whose output it parses run in
//! a fixed, untranslated locale. A PC without snap (or whose snapd does not
//! answer) has no Snap source: its searches and lists are empty, never an
//! error, and the readiness band says why.

use std::sync::atomic::AtomicBool;

use crate::platform::{AddonContext, Ran};

use super::catalog::{ExitClass, Found, InstalledPackage, PackageSource, Target};
use super::installed::Package;
use super::readiness::{self, Answer, Locale, Readiness};

/// The catalog name Snap's packages carry.
pub const CATALOG: &str = "snap";
/// Snap's catalogs.
const CATALOGS: &[&str] = &[CATALOG];

/// Snap, its root launches given the environment `env` answers (the
/// display variables pkexec passes on).
pub struct Snap {
    env: fn(&str) -> Option<String>,
}

impl Snap {
    /// Snap with the app's own environment.
    pub const fn new() -> Snap {
        Snap { env: |name| std::env::var(name).ok() }
    }

    /// Snap with the environment `env` answers.
    #[cfg_attr(not(test), allow(dead_code))]
    pub const fn with_env(env: fn(&str) -> Option<String>) -> Snap {
        Snap { env }
    }

    /// Runs snap with `args` in the fixed locale (its output is parsed).
    /// `Err`: it did not start. `None`: stopped.
    fn ask(&self, ctx: &AddonContext, args: &[&str], stop: &AtomicBool) -> Option<Result<(i32, String), String>> {
        match readiness::ask(ctx, "snap", args, stop, Locale::Fixed)? {
            Answer::Exited(code, text) => Some(Ok((code, text))),
            Answer::NotStarted => Some(Err("Snap did not start.".into())),
        }
    }
}

/// pkexec's exit code when its permission prompt was dismissed.
const PROMPT_CLOSED: i32 = 126;
/// pkexec's exit code when permission was not granted.
const NOT_AUTHORISED: i32 = 127;

/// What snap says (in the fixed locale) when asked to install a snap
/// published with classic confinement without `--classic`.
const NEEDS_CLASSIC: &str = "was published using classic confinement";

impl Snap {
    /// Runs `snap <verb> -- <name>` as root for the snap of `target`, its
    /// output written to the snap's log. snapd lets polkit ask a non-root
    /// caller only when `snap`'s input is a terminal (it sends snapd
    /// X-Allow-Interaction only then); the runner starts it without one, so
    /// snapd would refuse with "access denied (try with sudo)". pkexec asks
    /// instead, as Installed Apps' uninstaller does for snaps. pkexec and
    /// snap are found by their full paths in the folders only root writes.
    /// "--" ends the options, so a name is never read as one; no
    /// confinement option (`--classic`, `--devmode`, `--dangerous`,
    /// `--jailmode`) is ever passed. It runs in the fixed locale: what
    /// snapd and pkexec say is read.
    fn run_change(&self, ctx: &AddonContext, verb: &str, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        if !valid_name(target.id) {
            return Ran::NotStarted(format!("\"{}\" is not a snap name.", target.id));
        }
        // Snap is a Linux source; no other system has pkexec or snap.
        #[cfg(target_os = "linux")]
        let (pkexec, snap) = {
            let root = crate::platform::uninstaller::programs_root(ctx);
            (crate::platform::uninstaller::pkexec_path(&root), crate::platform::uninstaller::root_program(&root, "snap"))
        };
        #[cfg(not(target_os = "linux"))]
        let (pkexec, snap): (Option<&str>, Option<String>) = (None, None);
        let Some(pkexec) = pkexec else {
            return Ran::NotStarted(crate::action_elevation::PKEXEC_MISSING.into());
        };
        let Some(snap) = snap else {
            return Ran::NotStarted("snap was not found in the system's program folders.".into());
        };
        let mut command = match crate::action_elevation::elevated_argv(crate::system::System::Linux, &snap, &self.env) {
            Ok(argv) => argv,
            Err(e) => return Ran::NotStarted(e),
        };
        command[0] = pkexec.to_string();
        command.extend([verb, "--", target.id].map(String::from));
        let args: Vec<&str> = command[1..].iter().map(String::as_str).collect();
        let mut said = String::new();
        let ran = ctx.run_untranslated(&command[0], &args, target.log, stop, &mut |line| {
            said.push_str(line);
            said.push('\n');
            on_line(line);
        });
        match ran {
            // snapd refuses a classic snap without --classic, which this app
            // never passes: the user is told why, and how to accept it.
            Ran::Exited(code) if code != 0 && said.contains(NEEDS_CLASSIC) => Ran::NotStarted(format!(
                "{id} needs classic confinement: it can change the system outside the sandbox snaps usually run in, so this app does not \
                 install it. To install it anyway, run \"snap install --classic {id}\" in a terminal.",
                id = target.id
            )),
            // pkexec's 127 is also what it exits with when no authentication
            // agent could ask: told apart by what it said.
            #[cfg(target_os = "linux")]
            Ran::Exited(NOT_AUTHORISED) if crate::platform::uninstaller::no_authentication_agent(&said) => {
                Ran::NotStarted("no authentication agent could ask for the password.".into())
            }
            ran => ran,
        }
    }
}

/// Whether `name` is a snap name by snapd's own rules: 2 to 40 characters,
/// lowercase ASCII letters, digits and `-`, at least one letter, no `-` at
/// either end nor two in a row. A file's name or path (`x.snap`), an
/// instance key (`name_key`) or an option never reaches `snap`.
pub fn valid_name(name: &str) -> bool {
    (2..=40).contains(&name.len())
        && name.chars().all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-'))
        && name.chars().any(|c| c.is_ascii_lowercase())
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
}

impl Default for Snap {
    fn default() -> Self {
        Snap::new()
    }
}

/// snapd's version, from the `snapd` line `snap --version` printed ("snapd
/// 2.66.1" gives "2.66.1"); `None` when snapd does not answer ("snapd
/// unavailable") or no such line is there.
pub fn parse_version(text: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let mut w = l.split_whitespace();
        (w.next()? == "snapd").then_some(())?;
        let version = w.next()?;
        (version != "unavailable").then(|| version.to_string())
    })
}

/// What a reply of snap's means for a listing: `None` when snap did not
/// start or its snapd does not answer (no Snap source on this PC: nothing
/// to list, no error), else the reply.
fn present(reply: Result<(i32, String), String>) -> Option<(i32, String)> {
    match reply {
        Err(_) => None,
        Ok((code, text)) if code != 0 && text.contains("cannot communicate with server") => None,
        Ok(reply) => Some(reply),
    }
}

/// The lines under the header of a snap table (the one starting with
/// "Name "); without a table (snap prints a sentence instead), none.
fn table(text: &str) -> impl Iterator<Item = &str> {
    text.lines().skip_while(|l| !l.starts_with("Name ")).skip(1).filter(|l| !l.trim().is_empty())
}

/// What a classic snap's results say where it comes from: it needs classic
/// confinement, which this app never accepts for the user (see `install`).
pub const CLASSIC: &str = "classic confinement";

/// The snaps `snap find` printed (Name, Version, Publisher, Notes, Summary;
/// the summary alone has spaces), each marked with the Snap catalog, a
/// classic one with [`CLASSIC`].
pub fn parse_find(text: &str) -> Vec<Found> {
    table(text)
        .filter_map(|line| {
            let w: Vec<&str> = line.split_whitespace().collect();
            let (name, version, notes) = (*w.first()?, *w.get(1)?, *w.get(3)?);
            let classic = notes.split(',').any(|n| n == "classic");
            Some(Found { name: name.into(), id: name.into(), version: version.into(), catalog: CATALOG.into(), installed: false, remote: if classic { CLASSIC.into() } else { String::new() } })
        })
        .collect()
}

/// A snap installed on this PC, as `snap list` shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct InstalledSnap {
    name: String,
    version: String,
}

/// The apps `snap list` printed (Name, Version, Rev, Tracking, Publisher,
/// Notes; a snap installed from a file tracks "-"). Bases, the core snaps,
/// snapd and a device's kernel and gadget run the other snaps: as
/// Installed Apps does, they are not apps, and are left out (Flatpak's
/// runtimes are too).
fn parse_list(text: &str) -> Vec<InstalledSnap> {
    table(text)
        .filter_map(|line| {
            let w: Vec<&str> = line.split_whitespace().collect();
            let notes = *w.get(5)?;
            let system = notes.split(',').any(|n| matches!(n, "base" | "core" | "snapd" | "kernel" | "gadget"));
            (!system).then(|| InstalledSnap { name: w[0].into(), version: w[1].into() })
        })
        .collect()
}

impl Snap {
    /// The installed app snaps: none when snap is not there.
    fn installed(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Result<Vec<InstalledSnap>, String>> {
        Some(match present(self.ask(ctx, &["list"], stop)?) {
            None => Ok(Vec::new()),
            Some((0, text)) => Ok(parse_list(&text)),
            Some((code, text)) => Err(format!("Snap could not list the installed snaps (exit code {code}). {}", text.trim())),
        })
    }
}

impl PackageSource for Snap {
    fn name(&self) -> &'static str {
        "Snap"
    }
    fn catalogs(&self) -> &'static [&'static str] {
        CATALOGS
    }
    fn needs_admin(&self, _id: &str) -> Option<bool> {
        None
    }
    fn availability(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Readiness> {
        Some(match self.ask(ctx, &["--version"], stop)? {
            Ok((0, text)) => parse_version(&text).map_or(Readiness::SnapMissing, Readiness::SnapReady),
            _ => Readiness::SnapMissing,
        })
    }
    fn register(&self, _ctx: &AddonContext, _stop: &AtomicBool) -> Option<Result<(), String>> {
        Some(Ok(()))
    }
    fn classify(&self, code: i32) -> ExitClass {
        match code {
            0 => ExitClass::Installed,
            PROMPT_CLOSED => ExitClass::Cancelled,
            _ => ExitClass::Failed,
        }
    }
    fn describe(&self, code: i32) -> String {
        match code {
            PROMPT_CLOSED => format!("the permission prompt was closed, nothing was changed (exit code {code})"),
            NOT_AUTHORISED => format!("permission was not granted (exit code {code})"),
            _ => format!("exit code {code}"),
        }
    }
    fn uninstall_needs_admin(&self, _code: i32) -> bool {
        false
    }
    fn join_names(&self, names: &[String]) -> String {
        crate::platform::winget::join_names(names)
    }
    fn last_lines(&self, output: &str, n: usize) -> String {
        let lines: Vec<&str> = output.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
        lines[lines.len().saturating_sub(n)..].join("\n")
    }
    fn refresh_catalogs(&self, _ctx: &AddonContext, _stop: &AtomicBool) -> Option<Result<(), String>> {
        // snapd keeps no local copy of the store's list: each search asks it.
        Some(Ok(()))
    }
    fn inactive_catalogs(&self, _ctx: &AddonContext, _stop: &AtomicBool) -> Option<Vec<String>> {
        Some(Vec::new())
    }
    fn search(&self, ctx: &AddonContext, query: &str, _accept: bool, stop: &AtomicBool) -> Option<Result<Vec<Found>, String>> {
        // "--" ends the options: a query starting with a dash is searched for.
        Some(match present(self.ask(ctx, &["find", "--", query], stop)?) {
            None => Ok(Vec::new()),
            Some((0, text)) => Ok(parse_find(&text)),
            Some((code, text)) => Err(format!("The search failed (exit code {code}). {}", text.trim())),
        })
    }
    fn list_packages(&self, ctx: &AddonContext, _accept: bool, stop: &AtomicBool) -> Option<Result<(Vec<Package>, usize), String>> {
        let snaps = match self.installed(ctx, stop)? {
            Ok(snaps) if snaps.is_empty() => return Some(Ok((Vec::new(), 0))),
            Ok(snaps) => snaps,
            Err(e) => return Some(Err(e)),
        };
        // Asked without root: it changes nothing. Nothing newer: "All snaps
        // up to date." and no table. Without the listing the snaps are
        // still listed, none newer.
        let newer: Vec<(String, String)> = match self.ask(ctx, &["refresh", "--list"], stop)? {
            Ok((0, text)) => table(&text)
                .filter_map(|l| {
                    let mut w = l.split_whitespace();
                    Some((w.next()?.to_string(), w.next()?.to_string()))
                })
                .collect(),
            _ => Vec::new(),
        };
        let packages = snaps
            .into_iter()
            .map(|s| {
                let available = newer.iter().find(|(name, _)| *name == s.name).map(|(_, v)| v.clone()).unwrap_or_default();
                Package { name: s.name.clone(), id: s.name, version: s.version, available, catalog: CATALOG.into() }
            })
            .collect();
        Some(Ok((packages, 0)))
    }
    fn list_installed(&self, ctx: &AddonContext, _accept: bool, stop: &AtomicBool) -> Option<Result<Vec<InstalledPackage>, String>> {
        Some(self.installed(ctx, stop)?.map(|snaps| snaps.into_iter().map(|s| InstalledPackage { catalog: CATALOG.into(), id: s.name, version: s.version }).collect()))
    }
    fn installed_version(&self, ctx: &AddonContext, _catalog: &str, id: &str, _accept: bool, stop: &AtomicBool) -> Option<Option<String>> {
        match self.installed(ctx, stop)? {
            Ok(snaps) => Some(snaps.into_iter().find(|s| s.name == id).map(|s| s.version)),
            Err(_) => None,
        }
    }
    fn local_id(&self, _ctx: &AddonContext, _catalog: &str, _id: &str, _accept: bool, _stop: &AtomicBool) -> Option<String> {
        None
    }
    fn install(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        // A snap is installed from its channel's current revision: a
        // bundle's version cannot be applied, and that is said. Snaps are
        // installed for the whole system: a scope changes nothing.
        if let Some(version) = target.pin.version.as_ref().filter(|_| valid_name(target.id)) {
            on_line(&format!("Snap installs the store's current version: the bundle's version {version} is not applied."));
        }
        self.run_change(ctx, "install", target, stop, on_line)
    }
    fn update(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        self.run_change(ctx, "refresh", target, stop, on_line)
    }
    fn uninstall(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        self.run_change(ctx, "remove", target, stop, on_line)
    }
}

#[cfg(test)]
mod tests {
    use super::super::catalog::Pin;
    use super::*;
    use crate::platform::{Launch, When};

    const SNAP: Snap = Snap::with_env(|_| None);

    fn never() -> AtomicBool {
        AtomicBool::new(false)
    }

    /// The program and arguments of every run, in order, and whether each
    /// ran in the fixed locale.
    fn runs(runner: &crate::platform::RecordingRunner) -> Vec<(String, Vec<String>, bool)> {
        runner
            .launches()
            .into_iter()
            .map(|l| match l {
                Launch::Run { program, args, untranslated, .. } => (program, args, untranslated),
                other => panic!("expected only runs, got {other:?}"),
            })
            .collect()
    }

    /// `snap --version` as snapd 2.66 prints it.
    const VERSION: &str = "snap    2.66.1+24.04\nsnapd   2.66.1+24.04\nseries  16\nubuntu  24.04\nkernel  6.8.0-49-generic\n";

    #[test]
    fn with_snapd_the_source_is_ready_with_its_version() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("--version".into()), 0, VERSION);
        let r = SNAP.availability(&ctx, &never()).unwrap();
        assert_eq!(r, Readiness::SnapReady("2.66.1+24.04".into()));
        assert_eq!(r.headline(), "Snap 2.66.1+24.04 is ready");
        assert!(r.is_ready());
        assert_eq!(runs(&runner), [("snap".into(), vec!["--version".to_string()], true)]);
    }

    #[test]
    fn without_snap_or_a_running_snapd_the_source_is_absent_and_explained() {
        let (ctx, _) = AddonContext::recording();
        assert_eq!(SNAP.availability(&ctx, &never()), Some(Readiness::SnapMissing), "snap does not start");
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("--version".into()), 0, "snap    2.66.1\nsnapd   unavailable\nseries  -\n");
        let r = SNAP.availability(&ctx, &never()).unwrap();
        assert_eq!(r, Readiness::SnapMissing, "snap is there but snapd does not answer");
        assert_eq!(r.headline(), "Snap is not installed");
        assert!(r.detail().contains("\"snapd\" package"), "{}", r.detail());
        assert_eq!(r.repair(), Some((readiness::Repair::Open(readiness::GET_SNAP), "Set up Snap")));
        assert!(!r.is_ready());
    }

    /// `snap find` as snapd 2.66 prints it in the C locale, without a
    /// terminal: "**" marks a verified publisher, "*" a starred one.
    const FIND: &str = "\
Name     Version     Publisher   Notes    Summary
firefox  134.0-1     mozilla**   -        Mozilla Firefox web browser
code     e170252f    vscode**    classic  Code editing. Redefined.
jq       1.5+dfsg-1  mvo*        -        Command-line JSON processor
";

    #[test]
    fn a_search_marks_each_result_with_the_snap_catalog_and_classic_confinement() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("find".into()), 0, FIND);
        let found = SNAP.search(&ctx, "-fire fox", true, &never()).unwrap().unwrap();
        assert_eq!(runs(&runner), [("snap".into(), ["find", "--", "-fire fox"].map(String::from).to_vec(), true)]);
        let rows: Vec<(&str, &str, &str, &str, &str, bool)> =
            found.iter().map(|f| (f.name.as_str(), f.id.as_str(), f.version.as_str(), f.catalog.as_str(), f.remote.as_str(), f.installed)).collect();
        assert_eq!(
            rows,
            [
                ("firefox", "firefox", "134.0-1", "snap", "", false),
                ("code", "code", "e170252f", "snap", "classic confinement", false),
                ("jq", "jq", "1.5+dfsg-1", "snap", "", false),
            ]
        );
        assert_eq!(found[1].origin(), "snap \u{b7} classic confinement", "a classic snap says so where it comes from");
    }

    #[test]
    fn a_search_that_matches_nothing_finds_nothing() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("find".into()), 0, "No matching snaps for \"zzz\"\n");
        assert_eq!(SNAP.search(&ctx, "zzz", true, &never()), Some(Ok(Vec::new())));
    }

    #[test]
    fn without_snap_or_snapd_a_search_finds_nothing_and_a_failing_one_says_why() {
        let (ctx, _) = AddonContext::recording();
        assert_eq!(SNAP.search(&ctx, "jq", true, &never()), Some(Ok(Vec::new())), "snap does not start: no source, no error");
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("find".into()), 1, "error: cannot communicate with server: Get \"http://localhost/v2/find\": dial unix /run/snapd.socket: connect: no such file or directory\n");
        assert_eq!(SNAP.search(&ctx, "jq", true, &never()), Some(Ok(Vec::new())), "snapd does not answer: no source, no error");
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("find".into()), 1, "error: unable to contact snap store\n");
        assert_eq!(SNAP.search(&ctx, "jq", true, &never()), Some(Err("The search failed (exit code 1). error: unable to contact snap store".into())));
    }

    /// `snap list` as snapd 2.66 prints it (the same table Installed Apps
    /// reads): a base, an app tracking a channel, one installed from a file
    /// (no channel) and snapd itself.
    const LIST: &str = "\
Name      Version        Rev    Tracking         Publisher     Notes
core22    20240111       1122   latest/stable    canonical**   base
firefox   133.0-2        3779   latest/stable/…  mozilla**     -
jq        1.5+dfsg-1     6      -                mvo*          -
snapd     2.66.1         23258  latest/stable    canonical**   snapd
";

    #[test]
    fn the_installed_apps_are_listed_with_their_updates_without_the_system_snaps() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("list".into()), 0, LIST);
        runner.prepare(When::Arg("refresh".into()), 0, "Name     Version  Rev   Size  Publisher  Notes\nfirefox  134.0-1  3836  250MB mozilla**  -\ncore22   20241119 1704  77MB  canonical** base\n");
        let (packages, shortened) = SNAP.list_packages(&ctx, true, &never()).unwrap().unwrap();
        assert_eq!(runs(&runner), [("snap".into(), strings(&["list"]), true), ("snap".into(), strings(&["refresh", "--list"]), true)]);
        assert_eq!(shortened, 0);
        let rows: Vec<(&str, &str, &str, &str, &str)> =
            packages.iter().map(|p| (p.name.as_str(), p.id.as_str(), p.version.as_str(), p.available.as_str(), p.catalog.as_str())).collect();
        assert_eq!(rows, [("firefox", "firefox", "133.0-2", "134.0-1", "snap"), ("jq", "jq", "1.5+dfsg-1", "", "snap")]);
    }

    #[test]
    fn the_installed_list_marks_search_results_and_gives_the_installed_version() {
        let (ctx, runner) = AddonContext::recording();
        for n in 0..3 {
            runner.prepare(When::Nth(n), 0, LIST);
        }
        let installed = SNAP.list_installed(&ctx, true, &never()).unwrap().unwrap();
        assert_eq!(installed, [InstalledPackage { catalog: "snap".into(), id: "firefox".into(), version: "133.0-2".into() }, InstalledPackage { catalog: "snap".into(), id: "jq".into(), version: "1.5+dfsg-1".into() }]);
        assert_eq!(SNAP.installed_version(&ctx, CATALOG, "jq", true, &never()), Some(Some("1.5+dfsg-1".into())));
        assert_eq!(SNAP.installed_version(&ctx, CATALOG, "vlc", true, &never()), Some(None));
    }

    #[test]
    fn without_snap_nothing_is_listed_and_a_failing_list_says_why() {
        let (ctx, _) = AddonContext::recording();
        assert_eq!(SNAP.list_packages(&ctx, true, &never()), Some(Ok((Vec::new(), 0))));
        assert_eq!(SNAP.list_installed(&ctx, true, &never()), Some(Ok(Vec::new())));
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("list".into()), 0, "No snaps are installed yet. Try 'snap install hello-world'.\n");
        assert_eq!(SNAP.list_packages(&ctx, true, &never()), Some(Ok((Vec::new(), 0))));
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 1, "error: boom\n");
        runner.prepare(When::Nth(1), 1, "error: boom\n");
        assert_eq!(SNAP.list_packages(&ctx, true, &never()), Some(Err("Snap could not list the installed snaps (exit code 1). error: boom".into())));
        assert_eq!(SNAP.installed_version(&ctx, CATALOG, "jq", true, &never()), None);
    }

    /// A target for `id` pinned to `pin`.
    fn target<'a>(id: &'a str, pin: &'a Pin, log: &'a std::path::Path) -> Target<'a> {
        Target { catalog: CATALOG, id, log, accept_agreements: true, pin }
    }

    fn test_log() -> std::path::PathBuf {
        std::env::temp_dir().join("upcm-snap-test.log")
    }

    #[test]
    fn install_update_and_remove_run_snap_as_root_through_pkexec_by_full_paths() {
        let (ctx, runner) = AddonContext::recording();
        let (log, pin) = (test_log(), Pin::default());
        drop(SNAP.install(&ctx, &target("firefox", &pin, &log), &never(), &mut |_| {}));
        drop(SNAP.update(&ctx, &target("firefox", &pin, &log), &never(), &mut |_| {}));
        drop(SNAP.uninstall(&ctx, &target("jq", &pin, &log), &never(), &mut |_| {}));
        assert_eq!(
            runs(&runner),
            [
                ("/usr/bin/pkexec".to_string(), strings(&["/usr/bin/snap", "install", "--", "firefox"]), true),
                ("/usr/bin/pkexec".to_string(), strings(&["/usr/bin/snap", "refresh", "--", "firefox"]), true),
                ("/usr/bin/pkexec".to_string(), strings(&["/usr/bin/snap", "remove", "--", "jq"]), true),
            ]
        );
        let logged = runner.launches().iter().filter(|l| matches!(l, Launch::Run { output, .. } if *output == log)).count();
        assert_eq!(logged, 3, "each package's output goes to its log");
    }

    #[test]
    fn pkexec_passes_the_display_on() {
        let (ctx, runner) = AddonContext::recording();
        let with_display = Snap::with_env(|name| (name == "DISPLAY").then(|| ":0".to_string()));
        drop(with_display.uninstall(&ctx, &target("jq", &Pin::default(), &test_log()), &never(), &mut |_| {}));
        let (program, args, _) = runs(&runner).pop().unwrap();
        assert_eq!((program.as_str(), args), ("/usr/bin/pkexec", strings(&["env", "DISPLAY=:0", "/usr/bin/snap", "remove", "--", "jq"])));
    }

    #[test]
    fn a_classic_snap_is_never_installed_with_classic_confinement_and_says_why() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(
            When::Nth(0),
            1,
            "error: This revision of snap \"code\" was published using classic confinement and thus may\nperform arbitrary system changes outside of the security sandbox that snaps are\nusually confined to, which may put your system at risk.\n\nIf you understand and want to proceed repeat the command including --classic.\n",
        );
        let ran = SNAP.install(&ctx, &target("code", &Pin::default(), &test_log()), &never(), &mut |_| {});
        assert_eq!(
            ran,
            Ran::NotStarted(
                "code needs classic confinement: it can change the system outside the sandbox snaps usually run in, so this app does not \
                 install it. To install it anyway, run \"snap install --classic code\" in a terminal."
                    .into()
            )
        );
        let all = runs(&runner);
        assert_eq!(all.len(), 1, "no second attempt: {all:?}");
        assert!(all[0].1.iter().all(|a| !["--classic", "--dangerous", "--devmode", "--jailmode"].contains(&a.as_str())), "{all:?}");
    }

    #[test]
    fn without_pkexec_a_change_does_not_start_and_says_what_to_install() {
        let (ctx, runner) = AddonContext::recording();
        let ctx = ctx.with_programs(crate::fs_root::fixture("root-programs-no-pkexec"));
        let ran = SNAP.install(&ctx, &target("firefox", &Pin::default(), &test_log()), &never(), &mut |_| {});
        assert_eq!(ran, Ran::NotStarted(crate::action_elevation::PKEXEC_MISSING.into()));
        assert!(runner.launches().is_empty());
    }

    #[test]
    fn pkexec_without_an_authentication_agent_is_told_apart_from_a_refusal() {
        let remove = |said: &str| {
            let (ctx, runner) = AddonContext::recording();
            runner.prepare(When::Nth(0), 127, said);
            SNAP.uninstall(&ctx, &target("jq", &Pin::default(), &test_log()), &never(), &mut |_| {})
        };
        assert_eq!(remove("Error executing command as another user: No authentication agent found.\n"), Ran::NotStarted("no authentication agent could ask for the password.".into()));
        assert_eq!(remove("Error executing command as another user: Not authorized\n"), Ran::Exited(127));
    }

    #[test]
    fn a_name_that_is_not_a_snap_name_never_reaches_snap() {
        for id in ["x.snap", "./x.snap", "/tmp/x.snap", "Firefox", "a", "-firefox", "firefox-", "fire--fox", "fire fox", "fire_fox", "123", "a2345678901234567890123456789012345678901", ""] {
            let (ctx, runner) = AddonContext::recording();
            let (log, pin) = (test_log(), Pin::default());
            let refused = Ran::NotStarted(format!("\"{id}\" is not a snap name."));
            assert_eq!(SNAP.install(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id}");
            assert_eq!(SNAP.update(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id}");
            assert_eq!(SNAP.uninstall(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id}");
            assert!(runner.launches().is_empty(), "{id}: {:?}", runner.launches());
        }
        for id in ["firefox", "jq", "hello-world", "0ad", "p7zip-desktop", "a234567890123456789012345678901234567890"] {
            assert!(valid_name(id), "{id}");
        }
    }

    #[test]
    fn a_version_pin_snap_cannot_apply_is_said_not_ignored() {
        let (ctx, runner) = AddonContext::recording();
        let pinned = Pin { version: Some("133.0".into()), ..Default::default() };
        let mut said = Vec::new();
        drop(SNAP.install(&ctx, &target("firefox", &pinned, &test_log()), &never(), &mut |l| said.push(l.to_string())));
        assert_eq!(said.first().map(String::as_str), Some("Snap installs the store's current version: the bundle's version 133.0 is not applied."));
        assert_eq!(runs(&runner).len(), 1, "it installs all the same");
    }

    #[test]
    fn exit_codes_say_a_closed_permission_prompt_changed_nothing() {
        assert_eq!(SNAP.classify(0), ExitClass::Installed);
        assert_eq!(SNAP.classify(126), ExitClass::Cancelled);
        assert_eq!(SNAP.classify(1), ExitClass::Failed);
        assert_eq!(SNAP.describe(126), "the permission prompt was closed, nothing was changed (exit code 126)");
        assert_eq!(SNAP.describe(127), "permission was not granted (exit code 127)");
        assert_eq!(SNAP.describe(1), "exit code 1");
        assert_eq!(SNAP.last_lines("Download snap \"jq\"\n\njq 1.5 from mvo installed\n", 1), "jq 1.5 from mvo installed");
    }

    #[test]
    fn refreshing_the_catalogs_runs_nothing() {
        let (ctx, runner) = AddonContext::recording();
        assert_eq!(SNAP.refresh_catalogs(&ctx, &never()), Some(Ok(())));
        assert!(runner.launches().is_empty(), "the store is asked at each search");
    }

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }
}
