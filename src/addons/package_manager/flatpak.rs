//! Flatpak: a package source on Linux, with the catalog name "flatpak".
//! It runs the `flatpak` command through the add-on context (PRD #181,
//! decision 2). Like Installed Apps' Flatpak reader, it covers every
//! installation, runs the commands whose output it parses in a fixed,
//! untranslated locale, and asks for root through pkexec only for the
//! system's installations (the user's own needs no permission).

use std::sync::atomic::AtomicBool;

use crate::platform::{AddonContext, Ran};

use super::catalog::{ExitClass, Found, InstalledPackage, PackageSource, Scope, Target};
use crate::platform::uninstaller::Installation;
use super::installed::Package;
use super::readiness::{self, Answer, Locale, Readiness};

/// The catalog name Flatpak's packages carry.
pub const CATALOG: &str = "flatpak";
/// Flatpak's catalogs.
const CATALOGS: &[&str] = &[CATALOG];

/// Flatpak, its root launches given the environment `env` answers (the
/// display variables pkexec passes on).
pub struct Flatpak {
    env: fn(&str) -> Option<String>,
}

impl Flatpak {
    /// Flatpak with the app's own environment.
    pub const fn new() -> Flatpak {
        Flatpak { env: |name| std::env::var(name).ok() }
    }

    /// Flatpak with the environment `env` answers.
    #[cfg_attr(not(test), allow(dead_code))]
    pub const fn with_env(env: fn(&str) -> Option<String>) -> Flatpak {
        Flatpak { env }
    }

    /// Runs flatpak with `args` in the fixed locale (its output is parsed).
    /// `Err`: it did not start. `None`: stopped.
    fn ask(&self, ctx: &AddonContext, args: &[&str], stop: &AtomicBool) -> Option<Result<(i32, String), String>> {
        match readiness::ask(ctx, "flatpak", args, stop, Locale::Fixed)? {
            Answer::Exited(code, text) => Some(Ok((code, text))),
            Answer::NotStarted => Some(Err("Flatpak did not start.".into())),
        }
    }
}

/// An app installed on this PC, as `flatpak list` shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct InstalledApp {
    name: String,
    id: String,
    version: String,
    /// "system", "user" or a configured installation's id.
    installation: String,
}

impl Flatpak {
    /// The apps (not runtimes) of every installation; an app in several
    /// installations is listed once, from the first.
    fn installed(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Result<Vec<InstalledApp>, String>> {
        Some(match self.ask(ctx, &["list", "--app", "--columns=name,application,version,installation"], stop)? {
            Ok((0, text)) => {
                let mut apps: Vec<InstalledApp> = Vec::new();
                for c in columns(&text) {
                    let field = |i: usize| c.get(i).copied().unwrap_or_default().to_string();
                    let app = InstalledApp { name: field(0), id: field(1), version: field(2), installation: field(3) };
                    if !app.id.is_empty() && !apps.iter().any(|a| a.id == app.id) {
                        apps.push(app);
                    }
                }
                Ok(apps)
            }
            Ok((code, text)) => Err(format!("Flatpak could not list the installed apps (exit code {code}). {}", text.trim())),
            Err(e) => Err(e),
        })
    }
}

/// pkexec's exit code when its permission prompt was dismissed.
const PROMPT_CLOSED: i32 = 126;
/// pkexec's exit code when permission was not granted.
const NOT_AUTHORISED: i32 = 127;

/// The installation a `flatpak list` or `flatpak remotes` word names.
fn installation_named(word: &str) -> Installation {
    match word {
        "user" => Installation::User,
        "system" => Installation::System,
        id => Installation::Named { id: id.to_string(), name: id.to_string() },
    }
}

impl Flatpak {
    /// Runs `flatpak <verb> <installation> --noninteractive -- <words>`
    /// for the package of `target`, its output written to the package's
    /// log: as the user for their own installation, else as root through
    /// pkexec. "--" ends the options, so an id is never read as one.
    #[allow(clippy::too_many_arguments)]
    fn run_package(&self, ctx: &AddonContext, verb: &str, installation: &Installation, words: &[&str], target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        let option = installation.flatpak_option();
        let mut command: Vec<String> = ["flatpak", verb, option.as_str(), "--noninteractive", "--"].iter().chain(words).map(|w| w.to_string()).collect();
        let as_root = !installation.is_user();
        if as_root {
            // pkexec and flatpak by their full paths in the folders only root
            // writes, as Installed Apps' uninstaller finds them: never ones
            // the user's PATH finds first. Flatpak is a Linux source; no
            // other system has them.
            #[cfg(target_os = "linux")]
            let (pkexec, flatpak) = {
                let root = crate::platform::uninstaller::programs_root(ctx);
                (crate::platform::uninstaller::pkexec_path(&root), crate::platform::uninstaller::root_program(&root, "flatpak"))
            };
            #[cfg(not(target_os = "linux"))]
            let (pkexec, flatpak): (Option<&str>, Option<String>) = (None, None);
            let Some(pkexec) = pkexec else {
                return Ran::NotStarted(crate::action_elevation::PKEXEC_MISSING.into());
            };
            let Some(flatpak) = flatpak else {
                return Ran::NotStarted("flatpak was not found in the system's program folders.".into());
            };
            let mut argv = match crate::action_elevation::elevated_argv(crate::system::System::Linux, &flatpak, &self.env) {
                Ok(argv) => argv,
                Err(e) => return Ran::NotStarted(e),
            };
            argv[0] = pkexec.to_string();
            argv.extend(command.drain(1..));
            command = argv;
        }
        let args: Vec<&str> = command[1..].iter().map(String::as_str).collect();
        let mut said = String::new();
        let ran = ctx.run(&command[0], &args, target.log, stop, &mut |line| {
            said.push_str(line);
            said.push('\n');
            on_line(line);
        });
        match ran {
            // pkexec's 127 is also what it exits with when no authentication
            // agent could ask: told apart by what it said.
            #[cfg(target_os = "linux")]
            Ran::Exited(NOT_AUTHORISED) if as_root && crate::platform::uninstaller::no_authentication_agent(&said) => {
                Ran::NotStarted("no authentication agent could ask for the password.".into())
            }
            ran => ran,
        }
    }

    /// Runs `verb` on an installed app, in the installation it is in.
    fn run_installed(&self, ctx: &AddonContext, verb: &str, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        if !valid_app_id(target.id) {
            return not_an_app_id(target.id);
        }
        let apps = match self.installed(ctx, stop) {
            None => return Ran::Stopped,
            Some(Err(e)) => return Ran::NotStarted(e),
            Some(Ok(apps)) => apps,
        };
        let Some(app) = apps.into_iter().find(|a| a.id == target.id) else {
            return Ran::NotStarted(format!("{} is not installed.", target.id));
        };
        self.run_package(ctx, verb, &installation_named(&app.installation), &[target.id], target, stop, on_line)
    }

    /// Where a new install of `target` goes, and the remote it comes from:
    /// the installation its pin asks for, else the user's own when one of
    /// its remotes has the app (no permission asked), else the system's.
    /// When no remote is known to have it, Flatpak looks for it by id in
    /// the user's installation if that has remotes, else in the system's.
    fn install_place(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool) -> Option<(Installation, Option<String>)> {
        let found_in: Vec<String> = match self.ask(ctx, &["search", "--columns=application,remotes", "--", target.id], stop)? {
            Ok((0, text)) => columns(&text)
                .filter(|c| c[0] == target.id)
                .flat_map(|c| c.get(1).copied().unwrap_or_default().split(',').map(|r| r.trim().to_string()).collect::<Vec<_>>())
                .filter(|r| !r.is_empty())
                .collect(),
            _ => Vec::new(),
        };
        let remotes: Vec<(String, Installation)> = match self.ask(ctx, &["remotes", "--columns=name,options"], stop)? {
            Ok((0, text)) => columns(&text)
                .filter_map(|c| {
                    let options = c.get(1).copied().unwrap_or_default();
                    let installation = options.split(',').map(str::trim).find(|o| *o == "user" || *o == "system")?;
                    Some((c[0].to_string(), installation_named(installation)))
                })
                .collect(),
            _ => Vec::new(),
        };
        let has = |installation: &Installation, remote: &str| remotes.iter().any(|(r, i)| r == remote && i == installation);
        let pinned = target.pin.scope.map(|scope| match scope {
            Scope::User => Installation::User,
            Scope::Machine => Installation::System,
        });
        let order = match &pinned {
            Some(installation) => vec![installation.clone()],
            None => vec![Installation::User, Installation::System],
        };
        for installation in order {
            if let Some(remote) = found_in.iter().find(|r| has(&installation, r)) {
                return Some((installation, Some(remote.clone())));
            }
        }
        let installation = match pinned {
            Some(installation) => installation,
            None if found_in.is_empty() && remotes.iter().any(|(_, i)| i.is_user()) => Installation::User,
            None => Installation::System,
        };
        Some((installation, found_in.into_iter().next()))
    }
}

/// Whether `id` is a Flatpak app id by Flatpak's own rules: at least three
/// dot-separated parts of ASCII letters, digits, `_` and `-`, none starting
/// with a digit or a dash, 255 characters at most; and not the name of a
/// `.flatpakref`, `.flatpakrepo` or `.flatpak` file, which Flatpak would
/// read as a file to install from. Anything else never reaches `flatpak`.
pub fn valid_app_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    if id.len() > 255 || [".flatpakref", ".flatpakrepo", ".flatpak"].iter().any(|file| lower.ends_with(file)) {
        return false;
    }
    let parts: Vec<&str> = id.split('.').collect();
    parts.len() >= 3
        && parts.iter().all(|p| p.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && p.chars().all(|c| c.is_ascii_alphanumeric() || "_-".contains(c)))
}

/// The refusal of an id that is not a Flatpak app id.
fn not_an_app_id(id: &str) -> Ran {
    Ran::NotStarted(format!("\"{id}\" is not a Flatpak app id."))
}

impl Default for Flatpak {
    fn default() -> Self {
        Flatpak::new()
    }
}

/// The version `flatpak --version` printed ("Flatpak 1.14.4" gives "1.14.4").
pub fn parse_version(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.trim().strip_prefix("Flatpak ")?.split_whitespace().next().map(String::from))
}

/// The tab-separated fields of each line of a `--columns=` listing (lines
/// without a tab, such as "No matches found", left out).
fn columns(text: &str) -> impl Iterator<Item = Vec<&str>> {
    text.lines().filter(|l| l.contains('\t')).map(|l| l.split('\t').map(str::trim).collect())
}

/// The apps `flatpak search --columns=name,application,version,remotes`
/// printed, each marked with the Flatpak catalog and its remotes.
pub fn parse_search(text: &str) -> Vec<Found> {
    columns(text)
        .filter_map(|c| {
            let field = |i: usize| c.get(i).copied().unwrap_or_default().to_string();
            let id = field(1);
            let remote = field(3).split(',').map(str::trim).filter(|r| !r.is_empty()).collect::<Vec<_>>().join(", ");
            (!id.is_empty()).then(|| Found { name: field(0), id, version: field(2), catalog: CATALOG.into(), installed: false, remote })
        })
        .collect()
}

impl PackageSource for Flatpak {
    fn name(&self) -> &'static str {
        "Flatpak"
    }
    fn catalogs(&self) -> &'static [&'static str] {
        CATALOGS
    }
    fn needs_admin(&self, _id: &str) -> Option<bool> {
        None
    }
    fn availability(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Readiness> {
        Some(match self.ask(ctx, &["--version"], stop)? {
            Ok((0, text)) => parse_version(&text).map_or(Readiness::FlatpakMissing, Readiness::FlatpakReady),
            _ => Readiness::FlatpakMissing,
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
    fn refresh_catalogs(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Result<(), String>> {
        Some(match self.ask(ctx, &["update", "--appstream", "--noninteractive"], stop)? {
            Ok((0, _)) => Ok(()),
            Ok((code, text)) => Err(format!("Flatpak could not update its remotes' app lists (exit code {code}). {}", text.trim())),
            Err(e) => Err(e),
        })
    }
    fn inactive_catalogs(&self, _ctx: &AddonContext, _stop: &AtomicBool) -> Option<Vec<String>> {
        Some(Vec::new())
    }
    fn search(&self, ctx: &AddonContext, query: &str, _accept: bool, stop: &AtomicBool) -> Option<Result<Vec<Found>, String>> {
        // "--" ends the options: a query starting with a dash is searched for.
        Some(match self.ask(ctx, &["search", "--columns=name,application,version,remotes", "--", query], stop)? {
            Ok((0, text)) => Ok(parse_search(&text)),
            Ok((code, text)) => Err(format!("The search failed (exit code {code}). {}", text.trim())),
            Err(e) => Err(e),
        })
    }
    fn list_packages(&self, ctx: &AddonContext, _accept: bool, stop: &AtomicBool) -> Option<Result<(Vec<Package>, usize), String>> {
        let apps = match self.installed(ctx, stop)? {
            Ok(apps) => apps,
            Err(e) => return Some(Err(e)),
        };
        // Without the update listing the apps are still listed, none newer.
        let newer = match self.ask(ctx, &["remote-ls", "--updates", "--columns=application,version"], stop)? {
            Ok((0, text)) => columns(&text).map(|c| (c[0].to_string(), c.get(1).copied().unwrap_or_default().to_string())).collect(),
            _ => Vec::new(),
        };
        let packages = apps
            .into_iter()
            .map(|a| {
                // No version, or the installed one: a rebuild of the same version.
                let available = newer.iter().find(|(id, _)| *id == a.id).map(|(_, v)| if v.is_empty() || *v == a.version { "newer build".to_string() } else { v.clone() });
                Package { name: a.name, id: a.id, version: a.version, available: available.unwrap_or_default(), catalog: CATALOG.into() }
            })
            .collect();
        Some(Ok((packages, 0)))
    }
    fn list_installed(&self, ctx: &AddonContext, _accept: bool, stop: &AtomicBool) -> Option<Result<Vec<InstalledPackage>, String>> {
        Some(self.installed(ctx, stop)?.map(|apps| apps.into_iter().map(|a| InstalledPackage { catalog: CATALOG.into(), id: a.id, version: a.version }).collect()))
    }
    fn installed_version(&self, ctx: &AddonContext, _catalog: &str, id: &str, _accept: bool, stop: &AtomicBool) -> Option<Option<String>> {
        match self.installed(ctx, stop)? {
            Ok(apps) => Some(apps.into_iter().find(|a| a.id == id).map(|a| a.version)),
            Err(_) => None,
        }
    }
    fn local_id(&self, _ctx: &AddonContext, _catalog: &str, _id: &str, _accept: bool, _stop: &AtomicBool) -> Option<String> {
        None
    }
    fn install(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        // An id from a bundle or a search is checked before anything runs:
        // a file's name (`x.flatpakref`) would make flatpak install from it.
        if !valid_app_id(target.id) {
            return not_an_app_id(target.id);
        }
        if let Some(version) = &target.pin.version {
            on_line(&format!("Flatpak installs the remote's current version: the bundle's version {version} is not applied."));
        }
        let Some((installation, remote)) = self.install_place(ctx, target, stop) else { return Ran::Stopped };
        let mut words = vec![target.id];
        if let Some(remote) = &remote {
            words.insert(0, remote.as_str());
        }
        self.run_package(ctx, "install", &installation, &words, target, stop, on_line)
    }
    fn update(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        self.run_installed(ctx, "update", target, stop, on_line)
    }
    fn uninstall(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        self.run_installed(ctx, "uninstall", target, stop, on_line)
    }
}

#[cfg(test)]
mod tests {
    use super::super::catalog::Pin;
    use super::*;
    use crate::platform::{Launch, When};

    const FLATPAK: Flatpak = Flatpak::with_env(|_| None);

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

    #[test]
    fn without_flatpak_the_readiness_band_says_what_to_install() {
        let (ctx, runner) = AddonContext::recording();
        let r = FLATPAK.availability(&ctx, &never()).unwrap();
        assert_eq!(r, Readiness::FlatpakMissing);
        assert_eq!(r.headline(), "Not available on this system: needs Flatpak.");
        assert!(r.detail().contains("\"flatpak\" package"), "{}", r.detail());
        assert_eq!(r.repair(), Some((readiness::Repair::Open(readiness::GET_FLATPAK), "Set up Flatpak")));
        assert!(!r.is_ready());
        assert_eq!(runs(&runner), [("flatpak".into(), vec!["--version".to_string()], true)]);
    }

    #[test]
    fn with_flatpak_the_source_is_ready_with_its_version() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("--version".into()), 0, "Flatpak 1.14.4\n");
        let r = FLATPAK.availability(&ctx, &never()).unwrap();
        assert_eq!(r, Readiness::FlatpakReady("1.14.4".into()));
        assert_eq!(r.headline(), "Flatpak 1.14.4 is ready");
        assert_eq!(r.repair(), None);
        assert!(r.is_ready());
    }

    #[test]
    fn a_search_marks_each_result_with_the_flatpak_catalog_and_its_remotes() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(
            When::Arg("search".into()),
            0,
            "Firefox\torg.mozilla.firefox\t134.0\tflathub\nÉditeur de texte\torg.gnome.TextEditor\t47.1\tfedora,flathub\nVLC\torg.videolan.VLC\t\tflathub\n",
        );
        let found = FLATPAK.search(&ctx, "-fire fox", true, &never()).unwrap().unwrap();
        assert_eq!(runs(&runner), [("flatpak".into(), ["search", "--columns=name,application,version,remotes", "--", "-fire fox"].map(String::from).to_vec(), true)]);
        let rows: Vec<(&str, &str, &str, &str, &str, bool)> =
            found.iter().map(|f| (f.name.as_str(), f.id.as_str(), f.version.as_str(), f.catalog.as_str(), f.remote.as_str(), f.installed)).collect();
        assert_eq!(
            rows,
            [
                ("Firefox", "org.mozilla.firefox", "134.0", "flatpak", "flathub", false),
                ("Éditeur de texte", "org.gnome.TextEditor", "47.1", "flatpak", "fedora, flathub", false),
                ("VLC", "org.videolan.VLC", "", "flatpak", "flathub", false),
            ]
        );
    }

    #[test]
    fn a_search_that_matches_nothing_finds_nothing() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("search".into()), 0, "No matches found\n");
        assert_eq!(FLATPAK.search(&ctx, "zzz", true, &never()), Some(Ok(Vec::new())));
    }

    #[test]
    fn a_failing_search_says_why_and_a_missing_flatpak_that_it_did_not_start() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("search".into()), 1, "error: No remote refs found\n");
        assert_eq!(FLATPAK.search(&ctx, "jq", true, &never()), Some(Err("The search failed (exit code 1). error: No remote refs found".into())));
        let (ctx, _) = AddonContext::recording();
        assert_eq!(FLATPAK.search(&ctx, "jq", true, &never()), Some(Err("Flatpak did not start.".into())));
    }

    const LIST: &str = "Firefox\torg.mozilla.firefox\t133.0\tsystem\nText Editor\torg.gnome.TextEditor\t47.1\tuser\nVLC\torg.videolan.VLC\t3.0.21\tsystem\n";

    #[test]
    fn the_installed_apps_of_every_installation_are_listed_with_their_updates() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("list".into()), 0, LIST);
        // A newer version, and a rebuild of the same one.
        runner.prepare(When::Arg("remote-ls".into()), 0, "org.mozilla.firefox\t134.0\norg.videolan.VLC\t3.0.21\n");
        let (packages, shortened) = FLATPAK.list_packages(&ctx, true, &never()).unwrap().unwrap();
        assert_eq!(
            runs(&runner),
            [
                ("flatpak".into(), ["list", "--app", "--columns=name,application,version,installation"].map(String::from).to_vec(), true),
                ("flatpak".into(), ["remote-ls", "--updates", "--columns=application,version"].map(String::from).to_vec(), true),
            ]
        );
        assert_eq!(shortened, 0);
        let rows: Vec<(&str, &str, &str, &str, &str)> =
            packages.iter().map(|p| (p.name.as_str(), p.id.as_str(), p.version.as_str(), p.available.as_str(), p.catalog.as_str())).collect();
        assert_eq!(
            rows,
            [
                ("Firefox", "org.mozilla.firefox", "133.0", "134.0", "flatpak"),
                ("Text Editor", "org.gnome.TextEditor", "47.1", "", "flatpak"),
                ("VLC", "org.videolan.VLC", "3.0.21", "newer build", "flatpak"),
            ]
        );
        assert!(packages[0].has_update() && !packages[1].has_update() && packages[2].has_update());
    }

    #[test]
    fn the_installed_list_marks_search_results_and_gives_the_installed_version() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, LIST);
        runner.prepare(When::Nth(1), 0, LIST);
        runner.prepare(When::Nth(2), 0, LIST);
        let installed = FLATPAK.list_installed(&ctx, true, &never()).unwrap().unwrap();
        assert_eq!(installed[1], InstalledPackage { catalog: "flatpak".into(), id: "org.gnome.TextEditor".into(), version: "47.1".into() });
        assert_eq!(FLATPAK.installed_version(&ctx, CATALOG, "org.videolan.VLC", true, &never()), Some(Some("3.0.21".into())));
        assert_eq!(FLATPAK.installed_version(&ctx, CATALOG, "org.gimp.GIMP", true, &never()), Some(None));
        assert_eq!(runs(&runner).len(), 3);
    }

    #[test]
    fn a_failing_list_says_why_and_an_unknown_installed_version_is_none() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("list".into()), 1, "error: boom\n");
        assert_eq!(FLATPAK.list_packages(&ctx, true, &never()), Some(Err("Flatpak could not list the installed apps (exit code 1). error: boom".into())));
        assert_eq!(FLATPAK.installed_version(&ctx, CATALOG, "org.videolan.VLC", true, &never()), None);
    }

    /// A target for `id` pinned to `pin`, logged to `log`.
    fn target<'a>(id: &'a str, pin: &'a Pin, log: &'a std::path::Path) -> Target<'a> {
        Target { catalog: CATALOG, id, log, accept_agreements: true, pin }
    }

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    fn test_log() -> std::path::PathBuf {
        std::env::temp_dir().join("upcm-flatpak-test.log")
    }

    #[test]
    fn update_and_uninstall_act_on_the_apps_installation_asking_through_pkexec_only_for_the_systems() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, LIST);
        runner.prepare(When::Nth(2), 0, LIST);
        let (log, pin) = (test_log(), Pin::default());
        drop(FLATPAK.update(&ctx, &target("org.mozilla.firefox", &pin, &log), &never(), &mut |_| {}));
        drop(FLATPAK.uninstall(&ctx, &target("org.gnome.TextEditor", &pin, &log), &never(), &mut |_| {}));
        let all = runs(&runner);
        assert_eq!((all[0].1.clone(), all[0].2), (strings(&["list", "--app", "--columns=name,application,version,installation"]), true));
        let package_runs: Vec<(String, Vec<String>)> = all.into_iter().filter(|(_, a, _)| a[0] != "list").map(|(p, a, _)| (p, a)).collect();
        assert_eq!(
            package_runs,
            [
                ("/usr/bin/pkexec".to_string(), strings(&["/usr/bin/flatpak", "update", "--system", "--noninteractive", "--", "org.mozilla.firefox"])),
                ("flatpak".to_string(), strings(&["uninstall", "--user", "--noninteractive", "--", "org.gnome.TextEditor"])),
            ]
        );
        let logged = runner.launches().iter().filter(|l| matches!(l, Launch::Run { output, .. } if *output == log)).count();
        assert_eq!(logged, 2, "each package's output goes to its log");
    }

    const REMOTES: &str = "fedora\tsystem,oci\nflathub\tsystem\nflathub\tuser\n";

    /// The install run (after its questions) of `id` pinned to `pin`, with
    /// the remotes the search finds it in.
    fn install_run(id: &str, found_in: &str, pin: &Pin) -> (String, Vec<String>) {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, &format!("{id}\t{found_in}\nsomething.else\tflathub\n"));
        runner.prepare(When::Nth(1), 0, REMOTES);
        drop(FLATPAK.install(&ctx, &target(id, pin, &test_log()), &never(), &mut |_| {}));
        let mut all = runs(&runner);
        assert_eq!((all[0].1.clone(), all[0].2), (strings(&["search", "--columns=application,remotes", "--", id]), true));
        assert_eq!((all[1].1.clone(), all[1].2), (strings(&["remotes", "--columns=name,options"]), true));
        assert_eq!(all.len(), 3, "{all:?}");
        let (program, args, _) = all.remove(2);
        (program, args)
    }

    #[test]
    fn an_install_goes_to_the_users_installation_when_it_has_the_apps_remote() {
        let run = install_run("org.mozilla.firefox", "flathub", &Pin::default());
        assert_eq!(run, ("flatpak".into(), strings(&["install", "--user", "--noninteractive", "--", "flathub", "org.mozilla.firefox"])));
    }

    #[test]
    fn an_install_from_a_remote_only_the_system_has_asks_through_pkexec() {
        let run = install_run("org.gnome.TextEditor", "fedora", &Pin::default());
        assert_eq!(run, ("/usr/bin/pkexec".into(), strings(&["/usr/bin/flatpak", "install", "--system", "--noninteractive", "--", "fedora", "org.gnome.TextEditor"])));
    }

    #[test]
    fn a_machine_pin_installs_in_the_system_installation() {
        let machine = Pin { scope: Some(Scope::Machine), ..Default::default() };
        let run = install_run("org.videolan.VLC", "flathub", &machine);
        assert_eq!(run, ("/usr/bin/pkexec".into(), strings(&["/usr/bin/flatpak", "install", "--system", "--noninteractive", "--", "flathub", "org.videolan.VLC"])));
    }

    #[test]
    fn an_app_no_remote_has_is_installed_by_id_where_flatpak_finds_it() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, "No matches found\n");
        runner.prepare(When::Nth(1), 0, "flathub\tuser\n");
        drop(FLATPAK.install(&ctx, &target("org.videolan.VLC", &Pin::default(), &test_log()), &never(), &mut |_| {}));
        assert_eq!(runs(&runner)[2].1, strings(&["install", "--user", "--noninteractive", "--", "org.videolan.VLC"]));
    }

    #[test]
    fn pkexec_passes_the_display_on() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("list".into()), 0, LIST);
        let with_display = Flatpak::with_env(|name| (name == "DISPLAY").then(|| ":0".to_string()));
        drop(with_display.uninstall(&ctx, &target("org.videolan.VLC", &Pin::default(), &test_log()), &never(), &mut |_| {}));
        let (program, args, _) = runs(&runner).pop().unwrap();
        assert_eq!((program.as_str(), args), ("/usr/bin/pkexec", strings(&["env", "DISPLAY=:0", "/usr/bin/flatpak", "uninstall", "--system", "--noninteractive", "--", "org.videolan.VLC"])));
    }

    #[test]
    fn an_app_that_is_not_installed_is_not_updated_or_uninstalled() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("list".into()), 0, LIST);
        let ran = FLATPAK.uninstall(&ctx, &target("org.gimp.GIMP", &Pin::default(), &test_log()), &never(), &mut |_| {});
        assert_eq!(ran, Ran::NotStarted("org.gimp.GIMP is not installed.".into()));
        assert_eq!(runs(&runner).len(), 1, "only the list ran");
    }

    #[test]
    fn exit_codes_say_a_closed_permission_prompt_changed_nothing() {
        assert_eq!(FLATPAK.classify(0), ExitClass::Installed);
        assert_eq!(FLATPAK.classify(126), ExitClass::Cancelled);
        assert_eq!(FLATPAK.classify(1), ExitClass::Failed);
        assert_eq!(FLATPAK.describe(126), "the permission prompt was closed, nothing was changed (exit code 126)");
        assert_eq!(FLATPAK.describe(127), "permission was not granted (exit code 127)");
        assert_eq!(FLATPAK.describe(1), "exit code 1");
        assert_eq!(FLATPAK.last_lines("Installing 1/2\u{2026}\n\nInstallation complete.\n", 1), "Installation complete.");
    }

    #[test]
    fn refreshing_the_catalogs_updates_the_remotes_app_data() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("--appstream".into()), 0, "");
        assert_eq!(FLATPAK.refresh_catalogs(&ctx, &never()), Some(Ok(())));
        assert_eq!(runs(&runner)[0].1, strings(&["update", "--appstream", "--noninteractive"]));
    }

    #[test]
    fn without_pkexec_a_system_change_does_not_start_and_says_what_to_install() {
        let (ctx, runner) = AddonContext::recording();
        let ctx = ctx.with_programs(crate::fs_root::fixture("root-programs-no-pkexec"));
        runner.prepare(When::Arg("list".into()), 0, LIST);
        let ran = FLATPAK.update(&ctx, &target("org.mozilla.firefox", &Pin::default(), &test_log()), &never(), &mut |_| {});
        assert_eq!(ran, Ran::NotStarted(crate::action_elevation::PKEXEC_MISSING.into()));
        assert_eq!(runs(&runner).len(), 1, "only the list ran");
    }

    #[test]
    fn pkexec_without_an_authentication_agent_is_told_apart_from_a_refusal() {
        let update = |said: &str| {
            let (ctx, runner) = AddonContext::recording();
            runner.prepare(When::Nth(0), 0, LIST);
            runner.prepare(When::Nth(1), 127, said);
            FLATPAK.update(&ctx, &target("org.mozilla.firefox", &Pin::default(), &test_log()), &never(), &mut |_| {})
        };
        assert_eq!(
            update("Error executing command as another user: No authentication agent found.\n"),
            Ran::NotStarted("no authentication agent could ask for the password.".into())
        );
        assert_eq!(update("Error executing command as another user: Not authorized\n"), Ran::Exited(127));
    }

    #[test]
    fn an_id_that_is_not_a_flatpak_app_id_never_reaches_flatpak() {
        for id in ["x.flatpakref", "org.example.App.flatpakref", "org.example.App.flatpak", "org.example.Repo.flatpakrepo", "org.example", "1org.example.App", "org.2example.App", "-org.example.App", "org.example.My App", "org..App", "org.example.App/../x", ""] {
            let (ctx, runner) = AddonContext::recording();
            let (log, pin) = (test_log(), Pin::default());
            let refused = Ran::NotStarted(format!("\"{id}\" is not a Flatpak app id."));
            assert_eq!(FLATPAK.install(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id}");
            assert_eq!(FLATPAK.update(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id}");
            assert_eq!(FLATPAK.uninstall(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id}");
            assert!(runner.launches().is_empty(), "{id}: {:?}", runner.launches());
        }
        for id in ["org.mozilla.firefox", "com.github.some_user.My-App", "io.github.A1.b2"] {
            assert!(valid_app_id(id), "{id}");
        }
    }

    #[test]
    fn a_version_pin_flatpak_cannot_apply_is_said_not_ignored() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, "org.videolan.VLC\tflathub\n");
        runner.prepare(When::Nth(1), 0, REMOTES);
        let pinned = Pin { version: Some("3.0.20".into()), ..Default::default() };
        let mut said = Vec::new();
        drop(FLATPAK.install(&ctx, &target("org.videolan.VLC", &pinned, &test_log()), &never(), &mut |l| said.push(l.to_string())));
        assert_eq!(said.first().map(String::as_str), Some("Flatpak installs the remote's current version: the bundle's version 3.0.20 is not applied."));
        assert_eq!(runs(&runner).len(), 3, "it installs all the same");
    }
}
