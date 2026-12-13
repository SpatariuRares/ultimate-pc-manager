//! The AUR: Arch Linux's user-maintained build scripts, as a package source
//! on Linux with the catalog name "aur" (#336, owner decision in #321).
//!
//! It is there only when an AUR helper (`paru`, else `yay`) is installed in
//! the system's program folders; without one the source is absent: its
//! searches and lists are empty, never an error.
//!
//! Questions (search, the version a package would build, updates) go
//! through the helper's non-mutating commands in a fixed, untranslated
//! locale; installed AUR packages are pacman's foreign ones (`pacman -Qm`).
//! A package name is checked against Arch's rules and always follows `--`.
//!
//! An AUR package is a build script its maintainer wrote and nobody checked.
//! An install or update (single or in a series) never builds it: it ends as
//! "needs review" with its PKGBUILD (by package base) and AUR page. Only
//! the explicit confirmation of that package's review ([`confirmed`],
//! bound to its version and "Last Modified") builds it; a dependency only
//! the AUR has and not installed refuses the build instead of being built
//! unreviewed with it. The helper then runs as the user (never as root),
//! without its own questions (which also imports the PGP keys the PKGBUILD
//! names), its sudo loop off, and calls pkexec for the pacman steps only.
//! Removal is pacman's, as root through pkexec, and never takes the
//! packages that depend on it.

use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

use crate::i18n::{t as tr, tf};
use crate::platform::{AddonContext, Ran};

use super::catalog::{ExitClass, Found, InstalledPackage, PackageSource, Target};
use super::installed::Package;
use super::readiness::{self, Answer, Locale, Readiness};

/// The catalog name AUR packages carry.
pub const CATALOG: &str = "aur";
/// The AUR's catalogs.
const CATALOGS: &[&str] = &[CATALOG];

/// A package's page on the AUR, its name appended.
pub const PACKAGE_PAGE: &str = "https://aur.archlinux.org/packages/";
/// A package's build script on the AUR, its name appended.
pub const PKGBUILD_PAGE: &str = "https://aur.archlinux.org/cgit/aur.git/tree/PKGBUILD?h=";

/// Why nothing is built when no helper is installed.
const NO_HELPER: &str = "packageManager.aur.noHelper";

use crate::action_elevation::{PkexecRefusal, PKEXEC_NOT_AUTHORISED as NOT_AUTHORISED, PKEXEC_PROMPT_CLOSED as PROMPT_CLOSED};

/// What the user must have read before a package is built, and its
/// confirmation.
mod review;
/// Whether the helper's settings allow a build through pkexec.
mod settings;

pub(crate) use review::ask_review;
pub use review::{confirmed, pending_review, Review};
use review::{is_confirmed, PENDING};
use settings::settings_refusal;
/// The AUR helpers the source drives, in the order they are preferred.
/// Found only on Linux.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelperKind {
    Paru,
    Yay,
}

impl HelperKind {
    /// The helper's program name.
    pub fn program(self) -> &'static str {
        match self {
            HelperKind::Paru => "paru",
            HelperKind::Yay => "yay",
        }
    }
}

/// An installed AUR helper: which one, and its full path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Helper {
    pub kind: HelperKind,
    pub path: String,
}

/// The AUR helper whose full path `find` gives (paru before yay).
fn helper_found(find: impl Fn(&str) -> Option<String>) -> Option<Helper> {
    [HelperKind::Paru, HelperKind::Yay].into_iter().find_map(|kind| find(kind.program()).map(|path| Helper { kind, path }))
}

/// The AUR helper installed in the system's program folders (paru before
/// yay), never one the user's PATH finds first. None on other systems.
pub fn helper(ctx: &AddonContext) -> Option<Helper> {
    helper_found(|program| crate::platform::uninstaller::root_program_of(ctx, program))
}

/// Whether paru or yay is installed on this PC, so the AUR is a source
/// (in the app's tests, the fixture system's programs, which have neither).
pub fn helper_installed() -> bool {
    helper_found(crate::platform::uninstaller::system_root_program).is_some()
}

/// pacman run as root through pkexec, both by their full paths in the
/// system's program folders; why not when either is missing.
fn root_pacman(ctx: &AddonContext) -> Result<Vec<String>, Ran> {
    crate::platform::uninstaller::root_command(ctx, "pacman", &|_| None).map_err(|why| Ran::NotStarted(format!("{why}.")))
}

/// Whether `name` is an Arch package name: lowercase ASCII letters, digits
/// and `@ . _ + -`, not starting with a dash or a dot, 255 characters at
/// most. Anything else never reaches the helper or pacman.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.starts_with(['-', '.'])
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "@._+-".contains(c))
}

/// The refusal of something that is not an Arch package name.
fn not_a_name(name: &str) -> Ran {
    Ran::NotStarted(tf("packageManager.aur.notAName", &[("name", &name)]))
}

/// `text` without its terminal colour sequences.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The AUR packages `paru -Ssa` or `yay -Ssa` printed: a line
/// `aur/<name> <version> ...` per package, marked installed when it says
/// so ("(Installed)", "[Installed: 1.0-1]"), its description indented
/// below it.
pub fn parse_search(text: &str) -> Vec<Found> {
    plain(text)
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let name = words.next()?.strip_prefix("aur/")?;
            let version = words.next().unwrap_or_default();
            valid_name(name).then(|| Found {
                name: name.into(),
                id: name.into(),
                version: version.into(),
                catalog: CATALOG.into(),
                installed: line.contains("(Installed") || line.contains("[Installed"),
                remote: String::new(),
            })
        })
        .collect()
}

/// The packages and versions `pacman -Qm` printed ("name version").
pub fn parse_foreign(text: &str) -> Vec<(String, String)> {
    plain(text)
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let (name, version) = (words.next()?, words.next()?);
            valid_name(name).then(|| (name.to_string(), version.to_string()))
        })
        .collect()
}

/// The newer versions `paru -Qua` or `yay -Qua` printed
/// ("name old -> new").
pub fn parse_updates(text: &str) -> Vec<(String, String)> {
    plain(text)
        .lines()
        .filter_map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            match words.as_slice() {
                [name, _, "->", new, ..] if valid_name(name) => Some((name.to_string(), new.to_string())),
                _ => None,
            }
        })
        .collect()
}

/// The value of the `key : value` line of an info listing (`-Si`, `-Qi`).
fn info_field(text: &str, key: &str) -> Option<String> {
    plain(text).lines().find_map(|line| {
        let (k, v) = line.split_once(':')?;
        (k.trim() == key).then(|| v.trim().to_string())
    })
}

/// The packages a `-Si` dependency field lists ("None": none).
fn dependencies(text: &str, key: &str) -> Vec<String> {
    info_field(text, key).map(|v| v.split_whitespace().filter(|d| *d != "None").map(String::from).collect()).unwrap_or_default()
}

/// The package name of a dependency ("go>=1.26" gives "go"), when both it
/// and its version bound are well-formed.
fn dependency_name(dep: &str) -> Option<&str> {
    let at = dep.find(['<', '>', '=']).unwrap_or(dep.len());
    let (name, bound) = dep.split_at(at);
    let bound_ok = bound.chars().all(|c| c.is_ascii_alphanumeric() || "<>=.:~+_-".contains(c));
    (valid_name(name) && bound_ok).then_some(name)
}

/// The helper and version `paru --version` or `yay --version` printed
/// ("yay v13.1.0 - libalpm v16.0.1" gives "yay 13.1.0").
pub fn parse_helper_version(text: &str) -> Option<String> {
    let plain = plain(text);
    let mut words = plain.lines().next()?.split_whitespace();
    let (name, version) = (words.next()?, words.next()?);
    Some(format!("{name} {}", version.trim_start_matches('v')))
}

/// The AUR, through the installed helper.
pub struct Aur;

impl Aur {
    /// Runs `program` with `args` in the fixed locale (its output is
    /// parsed). `Err`: it did not start. `None`: stopped.
    fn ask(ctx: &AddonContext, program: &str, args: &[&str], stop: &AtomicBool) -> Option<Result<(i32, String), String>> {
        match readiness::ask(ctx, program, args, stop, Locale::Fixed)? {
            Answer::Exited(code, text) => Some(Ok((code, text))),
            Answer::NotStarted => Some(Err(tf("packageManager.source.didNotStart", &[("program", &program)]))),
        }
    }

    /// The AUR packages installed (pacman's foreign ones). Empty without
    /// a helper.
    fn installed(ctx: &AddonContext, stop: &AtomicBool) -> Option<Result<Vec<(String, String)>, String>> {
        if helper(ctx).is_none() {
            return Some(Ok(Vec::new()));
        }
        Some(match Self::ask(ctx, "pacman", &["-Qm"], stop)? {
            Ok((0, text)) => Ok(parse_foreign(&text)),
            // pacman exits with 1 when nothing is listed.
            Ok((1, text)) if text.trim().is_empty() => Ok(Vec::new()),
            Ok((code, text)) => Err(tf("packageManager.aur.listFailed", &[("code", &code), ("output", &text.trim())])),
            Err(e) => Err(e),
        })
    }

    /// The dependencies of a package (`info`, its `-Siia`) that only the
    /// AUR has and are not installed: they would be built unreviewed with
    /// it. `Err`: they could not be checked.
    fn aur_only_dependencies(ctx: &AddonContext, info: &str, stop: &AtomicBool) -> Option<Result<Vec<String>, String>> {
        let deps: Vec<String> = ["Depends On", "Make Deps", "Check Deps"].iter().flat_map(|key| dependencies(info, key)).collect();
        if deps.is_empty() {
            return Some(Ok(Vec::new()));
        }
        if let Some(bad) = deps.iter().find(|d| dependency_name(d).is_none()) {
            return Some(Err(tf("packageManager.aur.depUnchecked", &[("dependency", &bad)])));
        }
        // pacman -T prints the dependencies nothing installed satisfies
        // (versions and provided names included).
        let mut args = vec!["-T", "--"];
        args.extend(deps.iter().map(String::as_str));
        let missing: Vec<String> = match Self::ask(ctx, "pacman", &args, stop)? {
            Ok((0, _)) => return Some(Ok(Vec::new())),
            Ok((127, text)) => plain(&text).lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect(),
            Ok((code, text)) => return Some(Err(tf("packageManager.aur.depsFailed", &[("code", &code), ("output", &text.trim())]))),
            Err(e) => return Some(Err(e)),
        };
        let mut aur_only = Vec::new();
        for dep in &missing {
            let Some(name) = dependency_name(dep) else { return Some(Err(tf("packageManager.aur.depUnchecked", &[("dependency", &dep)]))) };
            // In the repositories, in a version its bound allows: the helper
            // installs it with pacman.
            match Self::ask(ctx, "pacman", &["-Si", "--", name], stop)? {
                Ok((0, text)) => {
                    if let Some(why) = Self::bound_unmet(ctx, dep, name, &text, stop)? {
                        return Some(Err(why));
                    }
                }
                _ if !aur_only.iter().any(|n| n == name) => aur_only.push(name.to_string()),
                _ => {}
            }
        }
        Some(Ok(aur_only))
    }

    /// Why the repositories' `name` (its `pacman -Si` output, `info`)
    /// does not meet the version bound of `dep` ("foo>=2"); None when it
    /// does or `dep` has no bound. Fail-closed: a version that can't be
    /// read or compared is not met. `None` outside: stopped.
    fn bound_unmet(ctx: &AddonContext, dep: &str, name: &str, info: &str, stop: &AtomicBool) -> Option<Option<String>> {
        let bound = &dep[name.len()..];
        let Some((op, wanted)) = ["<=", ">=", "=", "<", ">"].iter().find_map(|op| bound.strip_prefix(op).map(|v| (*op, v))) else { return Some(None) };
        let unmet = |have: &str| Some(Some(tf("packageManager.aur.depUnmet", &[("dependency", &dep), ("name", &name), ("version", &have)])));
        let Some(have) = info_field(info, "Version").filter(|v| !v.is_empty()) else { return Some(Some(tf("packageManager.aur.depNoVersion", &[("dependency", &dep), ("name", &name)]))) };
        // pacman's own version comparison: -1, 0 or 1.
        let order = match Self::ask(ctx, "vercmp", &[have.as_str(), wanted], stop)? {
            Ok((0, text)) => text.trim().parse::<i32>().ok(),
            _ => None,
        };
        let met = match (op, order.map(i32::signum)) {
            (">=", Some(o)) => o >= 0,
            ("<=", Some(o)) => o <= 0,
            ("=", Some(o)) => o == 0,
            (">", Some(o)) => o > 0,
            ("<", Some(o)) => o < 0,
            _ => false,
        };
        if met {
            Some(None)
        } else {
            unmet(&have)
        }
    }

    /// Why the helper's own settings would break a build through pkexec,
    /// if they would. `None`: stopped.
    fn settings_problem(ctx: &AddonContext, helper: &Helper, stop: &AtomicBool) -> Option<Option<String>> {
        let config = match Self::ask(ctx, &helper.path, &["-Pg"], stop)? {
            Ok((0, text)) => text,
            Ok((code, _)) => return Some(Some(tf("packageManager.aur.settingsFailed", &[("program", &helper.kind.program()), ("code", &code)]))),
            Err(e) => return Some(Some(e)),
        };
        Some(settings_refusal(helper.kind, &config))
    }

    /// Builds and installs (or updates) `target` with the helper, only
    /// inside the explicit confirmation of its review ([`confirmed`]) and
    /// only when no dependency would be built unreviewed with it.
    fn build(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        let name = target.id;
        if !valid_name(name) {
            return not_a_name(name);
        }
        let Some(helper) = helper(ctx) else { return Ran::NotStarted(tr(NO_HELPER).into()) };
        // The helper calls pkexec itself for its pacman steps.
        let pkexec = match root_pacman(ctx) {
            Ok(mut argv) => argv.swap_remove(0),
            Err(not_started) => return not_started,
        };
        let info = match Self::ask(ctx, &helper.path, &["-Siia", "--", name], stop) {
            None => return Ran::Stopped,
            Some(Err(e)) => return Ran::NotStarted(e),
            Some(Ok((0, text))) => text,
            Some(Ok(_)) => String::new(),
        };
        let Some(version) = info_field(&info, "Version").filter(|v| !v.is_empty()) else { return Ran::NotStarted(tf("packageManager.aur.notInAur", &[("name", &name)])) };
        match Self::aur_only_dependencies(ctx, &info, stop) {
            None => return Ran::Stopped,
            Some(Err(why)) => return Ran::NotStarted(why),
            Some(Ok(aur_only)) if !aur_only.is_empty() => {
                return Ran::NotStarted(tf("packageManager.aur.needsAurPackages", &[("names", &crate::platform::winget::join_names(&aur_only))]))
            }
            Some(Ok(_)) => {}
        }
        let review = Review {
            name: name.to_string(),
            version: version.clone(),
            last_modified: info_field(&info, "Last Modified").unwrap_or_default(),
            base: info_field(&info, "Package Base").filter(|b| valid_name(b)).unwrap_or_else(|| name.to_string()),
        };
        if !is_confirmed(&review) {
            ask_review(&review);
            on_line(&format!("Read the PKGBUILD of {name} {version} before it is built: {}", review.pkgbuild_link()));
            return Ran::NotStarted(review.text());
        }
        match Self::settings_problem(ctx, &helper, stop) {
            None => return Ran::Stopped,
            Some(Some(why)) => return Ran::NotStarted(why),
            Some(None) => {}
        }
        if let Some(pinned) = &target.pin.version {
            on_line(&format!("The AUR builds its current version {version}: the bundle's version {pinned} is not applied."));
        }
        // The prompts are off only here, for the PKGBUILD the user confirmed.
        let mut args = vec!["-S", "--aur", "--needed"];
        match helper.kind {
            HelperKind::Paru => args.extend(["--skipreview", "--noconfirm", "--nosudoloop", "--sudo", pkexec.as_str()]),
            HelperKind::Yay => args.extend(["--noconfirm", "--answerclean", "None", "--answerdiff", "None", "--answeredit", "None", "--sudo", pkexec.as_str(), "--sudoflags="]),
        }
        args.extend(["--", name]);
        let ran = ctx.run(&helper.path, &args, target.log, stop, on_line);
        if matches!(ran, Ran::Exited(_)) {
            PENDING.lock().unwrap_or_else(|e| e.into_inner()).retain(|r| r != &review);
        }
        ran
    }
}

impl PackageSource for Aur {
    fn name(&self) -> &'static str {
        "AUR"
    }
    fn catalogs(&self) -> &'static [&'static str] {
        CATALOGS
    }
    fn needs_admin(&self, _id: &str) -> Option<bool> {
        None
    }
    fn availability(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Readiness> {
        // Only asked while a helper is installed (the AUR is absent
        // otherwise); one whose version can't be read is named alone.
        let Some(helper) = helper(ctx) else { return Some(Readiness::AurMissing) };
        let named = match Self::ask(ctx, &helper.path, &["--version"], stop)? {
            Ok((0, text)) => parse_helper_version(&text),
            _ => None,
        };
        Some(Readiness::AurReady(named.unwrap_or_else(|| helper.kind.program().to_string())))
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
        let output = plain(output);
        let lines: Vec<&str> = output.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
        lines[lines.len().saturating_sub(n)..].join("\n")
    }
    fn refresh_catalogs(&self, _ctx: &AddonContext, _stop: &AtomicBool) -> Option<Result<(), String>> {
        // The helper asks the AUR afresh each time.
        Some(Ok(()))
    }
    fn inactive_catalogs(&self, _ctx: &AddonContext, _stop: &AtomicBool) -> Option<Vec<String>> {
        Some(Vec::new())
    }
    fn search(&self, ctx: &AddonContext, query: &str, _accept: bool, stop: &AtomicBool) -> Option<Result<Vec<Found>, String>> {
        let Some(helper) = helper(ctx) else { return Some(Ok(Vec::new())) };
        // "--" ends the options: a query starting with a dash is searched for.
        Some(match Self::ask(ctx, &helper.path, &["-Ssa", "--", query], stop)? {
            Ok((0, text)) => Ok(parse_search(&text)),
            // A helper may exit with 1 when nothing matched.
            Ok((1, text)) if parse_search(&text).is_empty() && !text.to_ascii_lowercase().contains("error") => Ok(Vec::new()),
            Ok((code, text)) => Err(tf("packageManager.source.searchFailed", &[("code", &code), ("output", &plain(&text).trim())])),
            Err(e) => Err(e),
        })
    }
    fn list_packages(&self, ctx: &AddonContext, _accept: bool, stop: &AtomicBool) -> Option<Result<(Vec<Package>, usize), String>> {
        let installed = match Self::installed(ctx, stop)? {
            Ok(installed) => installed,
            Err(e) => return Some(Err(e)),
        };
        let Some(helper) = helper(ctx).filter(|_| !installed.is_empty()) else { return Some(Ok((Vec::new(), 0))) };
        // Without the update listing the packages are still listed, none newer.
        let updates = match Self::ask(ctx, &helper.path, &["-Qua"], stop)? {
            Ok((0, text)) => parse_updates(&text),
            _ => Vec::new(),
        };
        let packages = installed
            .into_iter()
            .map(|(name, version)| {
                let available = updates.iter().find(|(n, _)| *n == name).map(|(_, v)| v.clone()).unwrap_or_default();
                Package { name: name.clone(), id: name, version, available, catalog: CATALOG.into() }
            })
            .collect();
        Some(Ok((packages, 0)))
    }
    fn list_installed(&self, ctx: &AddonContext, _accept: bool, stop: &AtomicBool) -> Option<Result<Vec<InstalledPackage>, String>> {
        Some(Self::installed(ctx, stop)?.map(|found| found.into_iter().map(|(id, version)| InstalledPackage { catalog: CATALOG.into(), id, version }).collect()))
    }
    fn installed_version(&self, ctx: &AddonContext, _catalog: &str, id: &str, _accept: bool, stop: &AtomicBool) -> Option<Option<String>> {
        match Self::installed(ctx, stop)? {
            Ok(found) => Some(found.into_iter().find(|(name, _)| name == id).map(|(_, version)| version)),
            Err(_) => None,
        }
    }
    fn local_id(&self, _ctx: &AddonContext, _catalog: &str, _id: &str, _accept: bool, _stop: &AtomicBool) -> Option<String> {
        None
    }
    fn install(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        self.build(ctx, target, stop, on_line)
    }
    fn update(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        // "--needed" with the AUR's newer version: it is rebuilt and updated.
        self.build(ctx, target, stop, on_line)
    }
    fn uninstall(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        let name = target.id;
        if !valid_name(name) {
            return not_a_name(name);
        }
        let mut command = match root_pacman(ctx) {
            Ok(argv) => argv,
            Err(not_started) => return not_started,
        };
        let required_by = match Self::ask(ctx, "pacman", &["-Qi", "--", name], stop) {
            None => return Ran::Stopped,
            Some(Err(e)) => return Ran::NotStarted(e),
            Some(Ok((0, text))) => info_field(&text, "Required By").unwrap_or_default(),
            Some(Ok(_)) => return Ran::NotStarted(tf("packageManager.source.notInstalled", &[("name", &name)])),
        };
        let others: Vec<String> = required_by.split_whitespace().filter(|w| *w != "None").map(String::from).collect();
        if !others.is_empty() {
            return Ran::NotStarted(tf("packageManager.source.dependents", &[("names", &crate::platform::winget::join_names(&others))]));
        }
        // pacman's -R without --cascade or --recursive: it never takes the
        // packages that depend on it, and refuses when there are some.
        command.extend(["-R", "--noconfirm", "--", name].map(String::from));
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
            Ran::Exited(code) if PkexecRefusal::of(code, &said) == Some(PkexecRefusal::NoAgent) => Ran::NotStarted(format!("{}.", PkexecRefusal::NoAgent.words())),
            ran => ran,
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
