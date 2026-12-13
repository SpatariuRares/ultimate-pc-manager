//! Flatpak: a package source on Linux, with the catalog name "flatpak".
//! It runs the `flatpak` command through the add-on context (PRD #181,
//! decision 2). Like Installed Apps' Flatpak reader, it covers every
//! installation, runs the commands whose output it parses in a fixed,
//! untranslated locale, and asks for root through pkexec only for the
//! system's installations (the user's own needs no permission).

use std::sync::atomic::AtomicBool;

use crate::i18n::tf;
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
            Answer::NotStarted => Some(Err(tf("packageManager.source.didNotStart", &[("program", &"Flatpak")]))),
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
            Ok((code, text)) => Err(tf("packageManager.flatpak.listFailed", &[("code", &code), ("output", &text.trim())])),
            Err(e) => Err(e),
        })
    }
}

use crate::action_elevation::{PkexecRefusal, PKEXEC_NOT_AUTHORISED as NOT_AUTHORISED, PKEXEC_PROMPT_CLOSED as PROMPT_CLOSED};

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
            // the user's PATH finds first.
            let mut argv = match crate::platform::uninstaller::root_command(ctx, "flatpak", &self.env) {
                Ok(argv) => argv,
                Err(why) => return Ran::NotStarted(format!("{why}.")),
            };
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
            Ran::Exited(code) if as_root && PkexecRefusal::of(code, &said) == Some(PkexecRefusal::NoAgent) => Ran::NotStarted(format!("{}.", PkexecRefusal::NoAgent.words())),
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
            return Ran::NotStarted(tf("packageManager.source.notInstalled", &[("name", &target.id)]));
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
    Ran::NotStarted(tf("packageManager.flatpak.notAnId", &[("id", &id)]))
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
            PROMPT_CLOSED => tf("packageManager.source.promptClosed", &[("code", &code)]),
            NOT_AUTHORISED => tf("packageManager.source.notAuthorised", &[("code", &code)]),
            _ => super::exit_code(code),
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
            Ok((code, text)) => Err(tf("packageManager.flatpak.refreshFailed", &[("code", &code), ("output", &text.trim())])),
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
            Ok((code, text)) => Err(tf("packageManager.source.searchFailed", &[("code", &code), ("output", &text.trim())])),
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
mod tests;
