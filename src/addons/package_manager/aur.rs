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
const NO_HELPER: &str = "no AUR helper (paru or yay) is installed.";

use crate::action_elevation::{PkexecRefusal, PKEXEC_NOT_AUTHORISED as NOT_AUTHORISED, PKEXEC_PROMPT_CLOSED as PROMPT_CLOSED};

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
    Ran::NotStarted(format!("\"{name}\" is not an AUR package name."))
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

/// What the user must have read before a package is built: its PKGBUILD as
/// the AUR has it now, told apart by version and "Last Modified" (a script
/// changed without a new version needs a new confirmation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    pub name: String,
    pub version: String,
    pub last_modified: String,
    /// Its package base, whose PKGBUILD it is (split packages share one).
    pub base: String,
}

impl Review {
    /// Its PKGBUILD on the AUR.
    pub fn pkgbuild_link(&self) -> String {
        format!("{PKGBUILD_PAGE}{}", self.base)
    }

    /// Its page on the AUR.
    pub fn page_link(&self) -> String {
        format!("{PACKAGE_PAGE}{}", self.name)
    }

    /// The only action that confirms it.
    pub fn confirm_label(&self) -> String {
        format!("I have read the PKGBUILD \u{2014} build {} {}", self.name, self.version)
    }

    /// Why it was not built, and how to build it.
    pub fn text(&self) -> String {
        format!(
            "needs review: AUR packages are build scripts written by their maintainers, which nobody checks. Read its PKGBUILD at {} \
             (its page: {}). Building it also imports the PGP keys its PKGBUILD names. Then choose \u{201c}{}\u{201d}; \
             installs and updates in a series never build it.",
            self.pkgbuild_link(),
            self.page_link(),
            self.confirm_label()
        )
    }
}

/// The reviews last asked for, one per package: what the page offers to
/// confirm. Holding one here never confirms it.
static PENDING: Mutex<Vec<Review>> = Mutex::new(Vec::new());

/// The review last asked for `name`, if any.
pub fn pending_review(name: &str) -> Option<Review> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|r| r.name == name).cloned()
}

/// Records `review` as the one asked for its package.
pub(crate) fn ask_review(review: &Review) {
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    pending.retain(|r| r.name != review.name);
    pending.push(review.clone());
}

std::thread_local! {
    /// The review the user confirmed for the action running on this thread.
    static CONFIRMED: std::cell::RefCell<Option<Review>> = const { std::cell::RefCell::new(None) };
}

/// Runs `work` (one explicit, per-package action) with `review` confirmed
/// on this thread: an install or update of exactly that package, at that
/// version and "Last Modified", builds it. Nothing else ever confirms.
pub fn confirmed<R>(review: &Review, work: impl FnOnce() -> R) -> R {
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            CONFIRMED.with(|c| c.borrow_mut().take());
        }
    }
    CONFIRMED.with(|c| *c.borrow_mut() = Some(review.clone()));
    let _clear = Clear;
    work()
}

/// Whether `review` is the one confirmed on this thread.
fn is_confirmed(review: &Review) -> bool {
    CONFIRMED.with(|c| c.borrow().as_ref() == Some(review))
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

/// Why the helper's settings (`<helper> -Pg`, `config`) do not allow a
/// build through pkexec; `None` only when they were read and are clearly
/// safe. Fail-closed: empty or unrecognised settings refuse.
fn settings_refusal(kind: HelperKind, config: &str) -> Option<String> {
    match kind {
        HelperKind::Yay => yay_refusal(config),
        HelperKind::Paru => paru_refusal(config),
    }
}

/// yay's settings are JSON: a build needs "sudoloop" there and false (its
/// loop runs `pkexec -v`, which fails, and no flag turns it off).
fn yay_refusal(config: &str) -> Option<String> {
    let value: serde_json::Value = match serde_json::from_str(config.trim()) {
        Ok(value) => value,
        Err(_) => return Some("yay's settings could not be read, so it is not known whether its sudoloop is off.".into()),
    };
    match value.get("sudoloop") {
        Some(serde_json::Value::Bool(false)) => None,
        Some(serde_json::Value::Bool(true)) => Some(
            "yay's settings turn sudoloop on, which runs \u{201c}pkexec -v\u{201d} and fails. Set \u{201c}sudoloop\u{201d} to false in yay's config.json, then build it again.".into(),
        ),
        _ => Some("yay's settings do not say whether its sudoloop is off.".into()),
    }
}

/// paru's settings, as an ini (`SudoFlags = …`) or its own listing
/// (`sudo_flags: […]`): recognised by a line naming one of its sudo
/// settings, and a build needs SudoFlags empty or absent (paru adds them
/// to pkexec's arguments).
fn paru_refusal(config: &str) -> Option<String> {
    const UNREADABLE: &str = "paru's settings could not be read, so it is not known whether SudoFlags is empty.";
    const EMPTY: [&str; 5] = ["", "[]", "\"\"", "None", "Some([])"];
    let (mut recognised, mut flags_set) = (false, false);
    for line in plain(config).lines() {
        let line = line.trim();
        if line == "[options]" {
            recognised = true;
            continue;
        }
        let at = line.find([':', '=']).unwrap_or(line.len());
        let key: String = line[..at].chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        if ["sudo", "sudobin", "sudoflags", "sudoloop"].contains(&key.as_str()) {
            recognised = true;
        }
        if key == "sudoflags" {
            let value = line.get(at + 1..).unwrap_or_default().trim().trim_end_matches(',').trim();
            flags_set |= !EMPTY.contains(&value);
        }
    }
    if !recognised {
        return Some(UNREADABLE.into());
    }
    flags_set.then(|| "paru's settings set SudoFlags, which paru would pass to pkexec. Clear SudoFlags in your paru.conf, then build it again.".into())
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
            Answer::NotStarted => Some(Err(format!("{program} did not start."))),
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
            Ok((code, text)) => Err(format!("pacman could not list the AUR packages (exit code {code}). {}", text.trim())),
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
            return Some(Err(format!("its dependency \u{201c}{bad}\u{201d} can't be checked.")));
        }
        // pacman -T prints the dependencies nothing installed satisfies
        // (versions and provided names included).
        let mut args = vec!["-T", "--"];
        args.extend(deps.iter().map(String::as_str));
        let missing: Vec<String> = match Self::ask(ctx, "pacman", &args, stop)? {
            Ok((0, _)) => return Some(Ok(Vec::new())),
            Ok((127, text)) => plain(&text).lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect(),
            Ok((code, text)) => return Some(Err(format!("pacman could not check its dependencies (exit code {code}). {}", text.trim()))),
            Err(e) => return Some(Err(e)),
        };
        let mut aur_only = Vec::new();
        for dep in &missing {
            let Some(name) = dependency_name(dep) else { return Some(Err(format!("its dependency \u{201c}{dep}\u{201d} can't be checked."))) };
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
        let unmet = |have: &str| Some(Some(format!("its dependency \u{201c}{dep}\u{201d} is not met: the repositories have {name} {have}.")));
        let Some(have) = info_field(info, "Version").filter(|v| !v.is_empty()) else { return Some(Some(format!("its dependency \u{201c}{dep}\u{201d} can't be checked: the repositories name no version of {name}."))) };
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
            Ok((code, _)) => return Some(Some(format!("{} could not show its settings (exit code {code}).", helper.kind.program()))),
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
        let Some(helper) = helper(ctx) else { return Ran::NotStarted(NO_HELPER.into()) };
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
        let Some(version) = info_field(&info, "Version").filter(|v| !v.is_empty()) else { return Ran::NotStarted(format!("{name} is not in the AUR.")) };
        match Self::aur_only_dependencies(ctx, &info, stop) {
            None => return Ran::Stopped,
            Some(Err(why)) => return Ran::NotStarted(why),
            Some(Ok(aur_only)) if !aur_only.is_empty() => {
                return Ran::NotStarted(format!(
                    "it needs these AUR packages, which are not installed: {}. Install each first through its own AUR install, then this one.",
                    crate::platform::winget::join_names(&aur_only)
                ))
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
            Ok((code, text)) => Err(format!("The search failed (exit code {code}). {}", plain(&text).trim())),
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
            Some(Ok(_)) => return Ran::NotStarted(format!("{name} is not installed.")),
        };
        let others: Vec<String> = required_by.split_whitespace().filter(|w| *w != "None").map(String::from).collect();
        if !others.is_empty() {
            return Ran::NotStarted(format!("other packages depend on it: {}. Nothing was changed.", crate::platform::winget::join_names(&others)));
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
mod tests {
    use super::super::catalog::Pin;
    use super::*;
    use crate::fs_root::FsRoot;
    use crate::platform::{Launch, When};

    fn never() -> AtomicBool {
        AtomicBool::new(false)
    }

    /// A system whose program folders hold pkexec, pacman and `helpers`
    /// (a scratch tree outside the repository, made afresh).
    fn system_with(tag: &str, helpers: &[&str]) -> FsRoot {
        let dir = std::env::temp_dir().join(format!("upcm-aur-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("usr/bin")).unwrap();
        for program in ["pkexec", "pacman"].iter().chain(helpers) {
            std::fs::write(dir.join("usr/bin").join(program), "").unwrap();
        }
        FsRoot::at(dir)
    }

    /// A recording context on a system with `helpers` installed.
    fn with_helpers(tag: &str, helpers: &[&str]) -> (AddonContext, std::sync::Arc<crate::platform::RecordingRunner>) {
        let (ctx, runner) = AddonContext::recording();
        (ctx.with_programs(system_with(tag, helpers)), runner)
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

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    fn target<'a>(id: &'a str, log: &'a std::path::Path, pin: &'a Pin) -> Target<'a> {
        Target { catalog: CATALOG, id, log, accept_agreements: true, pin }
    }

    const YAY_SEARCH: &str = "aur/google-chrome 158.0.8127.107-1 (+2379 7.94) [6d3h] (Installed)\n    The popular web browser by Google (Stable Channel)\n\
aur/lookout-bin 0.2.1-1 (+0 0.00) [9d22h] \n    A fast system monitor\n";

    #[test]
    fn search_shows_aur_results_marked_with_their_source_through_yay() {
        let (ctx, runner) = with_helpers("search-yay", &["yay"]);
        runner.prepare(When::Arg("-Ssa".into()), 0, YAY_SEARCH);
        let found = Aur.search(&ctx, "-chrome", true, &never()).unwrap().unwrap();
        let rows: Vec<_> = found.iter().map(|f| (f.name.as_str(), f.id.as_str(), f.version.as_str(), f.catalog.as_str(), f.installed, f.origin())).collect();
        assert_eq!(
            rows,
            [
                ("google-chrome", "google-chrome", "158.0.8127.107-1", "aur", true, "aur".to_string()),
                ("lookout-bin", "lookout-bin", "0.2.1-1", "aur", false, "aur".to_string())
            ]
        );
        assert_eq!(runs(&runner), [("/usr/bin/yay".into(), strings(&["-Ssa", "--", "-chrome"]), true)], "the query follows \"--\", in the fixed locale");
    }

    #[test]
    fn paru_is_preferred_and_its_bracketed_installed_mark_is_read() {
        let (ctx, runner) = with_helpers("search-paru", &["paru", "yay"]);
        runner.prepare(When::Arg("-Ssa".into()), 0, "\u{1b}[1maur/\u{1b}[0mparu-bin 2.0.4-1 [+330 ~5.12] [Installed: 2.0.3-1]\n    Feature packed AUR helper\n");
        let found = Aur.search(&ctx, "paru", true, &never()).unwrap().unwrap();
        assert_eq!(found.iter().map(|f| (f.id.as_str(), f.version.as_str(), f.installed)).collect::<Vec<_>>(), [("paru-bin", "2.0.4-1", true)]);
        assert_eq!(runs(&runner)[0].0, "/usr/bin/paru");
    }

    #[test]
    fn a_failing_search_says_why() {
        let (ctx, runner) = with_helpers("search-fails", &["yay"]);
        runner.prepare(When::Arg("-Ssa".into()), 1, "-> error: connection refused\n");
        assert_eq!(Aur.search(&ctx, "x", true, &never()).unwrap(), Err("The search failed (exit code 1). -> error: connection refused".into()));
    }

    #[test]
    fn without_paru_or_yay_the_source_is_absent_and_nothing_fails() {
        let (ctx, runner) = AddonContext::recording();
        assert_eq!(helper(&ctx), None);
        assert_eq!(Aur.search(&ctx, "chrome", true, &never()), Some(Ok(Vec::new())));
        assert_eq!(Aur.list_packages(&ctx, true, &never()), Some(Ok((Vec::new(), 0))));
        assert_eq!(Aur.list_installed(&ctx, true, &never()), Some(Ok(Vec::new())));
        assert_eq!(Aur.installed_version(&ctx, CATALOG, "google-chrome", true, &never()), Some(None));
        assert!(runs(&runner).is_empty(), "nothing is run without a helper");
        let log = std::env::temp_dir().join("upcm-aur-absent.log");
        assert_eq!(Aur.install(&ctx, &target("google-chrome", &log, &Pin::default()), &never(), &mut |_| {}), Ran::NotStarted(NO_HELPER.into()));
    }

    #[test]
    fn installed_aur_packages_are_pacmans_foreign_ones_with_the_helpers_newer_versions() {
        let (ctx, runner) = with_helpers("list", &["yay"]);
        runner.prepare(When::Arg("-Qm".into()), 0, "google-chrome 158.0.8127.107-1\nlocalsend-bin 1.19.0-3\n");
        runner.prepare(When::Arg("-Qua".into()), 0, "google-chrome 158.0.8127.107-1 -> 159.0.1-1\n");
        let (packages, left_out) = Aur.list_packages(&ctx, true, &never()).unwrap().unwrap();
        assert_eq!(left_out, 0);
        let rows: Vec<_> = packages.iter().map(|p| (p.id.as_str(), p.version.as_str(), p.available.as_str(), p.catalog.as_str())).collect();
        assert_eq!(rows, [("google-chrome", "158.0.8127.107-1", "159.0.1-1", "aur"), ("localsend-bin", "1.19.0-3", "", "aur")]);
        assert_eq!(runs(&runner), [("pacman".into(), strings(&["-Qm"]), true), ("/usr/bin/yay".into(), strings(&["-Qua"]), true)]);
    }

    #[test]
    fn no_foreign_package_is_an_empty_list_not_an_error() {
        let (ctx, runner) = with_helpers("list-none", &["yay"]);
        runner.prepare(When::Arg("-Qm".into()), 1, "");
        assert_eq!(Aur.list_installed(&ctx, true, &never()), Some(Ok(Vec::new())));
    }

    /// What `-Siia` prints for a package (`deps` and `make` "None" when empty).
    fn info(name: &str, base: &str, version: &str, modified: &str, deps: &str, make: &str) -> String {
        format!(
            "Repository                    : aur\nName                          : {name}\nVersion                       : {version}\n\
Depends On                    : {deps}\nMake Deps                     : {make}\nCheck Deps                    : None\n\
Last Modified                 : {modified}\nPackage Base                  : {base}\n"
        )
    }

    /// Whether any run was a build (`-S` first).
    fn built(runner: &crate::platform::RecordingRunner) -> bool {
        runs(runner).iter().any(|(_, args, _)| args.first().map(String::as_str) == Some("-S"))
    }

    /// Install, update, install again and update again (a bundle listing it
    /// twice, "Update all" twice, "Retry the failed ones"): none of them is
    /// a confirmation, so nothing is ever built; each says it needs review,
    /// with its PKGBUILD by its package base.
    #[test]
    fn unconfirmed_installs_and_updates_never_build_however_often_they_run() {
        let (ctx, runner) = with_helpers("unconfirmed", &["yay"]);
        let log = std::env::temp_dir().join("upcm-aur-unconfirmed.log");
        let pin = Pin::default();
        for attempt in 0..4 {
            runner.prepare(When::Arg("-Siia".into()), 0, &info("aurtest-unconfirmed", "aurtest-base", "1.2-1", "Wed 28 Oct 2026 03:15:22 PM CET", "None", "None"));
            let t = target("aurtest-unconfirmed", &log, &pin);
            let ran = if attempt % 2 == 0 { Aur.install(&ctx, &t, &never(), &mut |_| {}) } else { Aur.update(&ctx, &t, &never(), &mut |_| {}) };
            let Ran::NotStarted(why) = ran else { panic!("attempt {attempt} built: {ran:?}") };
            assert!(why.starts_with("needs review"), "{why}");
            assert!(why.contains("https://aur.archlinux.org/cgit/aur.git/tree/PKGBUILD?h=aurtest-base") && why.contains("PGP keys"), "{why}");
        }
        assert!(!built(&runner), "an unconfirmed package is never built");
        assert_eq!(
            pending_review("aurtest-unconfirmed"),
            Some(Review { name: "aurtest-unconfirmed".into(), version: "1.2-1".into(), last_modified: "Wed 28 Oct 2026 03:15:22 PM CET".into(), base: "aurtest-base".into() })
        );
    }

    /// Only the explicit confirmation of a package's review builds it: the
    /// helper as the user, its pacman steps through pkexec, its sudo loop
    /// checked off first.
    #[test]
    fn only_the_explicit_confirmation_builds_and_never_as_root() {
        let (ctx, runner) = with_helpers("confirmed", &["yay"]);
        let log = std::env::temp_dir().join("upcm-aur-confirmed.log");
        let pin = Pin::default();
        let text = info("aurtest-confirmed", "aurtest-confirmed", "1.2-1", "Mon 02 Nov 2026 10:00:00 AM CET", "None", "None");
        runner.prepare(When::Arg("-Siia".into()), 0, &text);
        assert!(matches!(Aur.install(&ctx, &target("aurtest-confirmed", &log, &pin), &never(), &mut |_| {}), Ran::NotStarted(_)));
        let review = pending_review("aurtest-confirmed").expect("a review to confirm");
        runner.prepare(When::Arg("-Siia".into()), 0, &text);
        runner.prepare(When::Arg("-Pg".into()), 0, "{\n\t\"sudoflags\": \"\",\n\t\"sudoloop\": false\n}\n");
        runner.prepare(When::Arg("-S".into()), 0, "");
        assert_eq!(confirmed(&review, || Aur.install(&ctx, &target("aurtest-confirmed", &log, &pin), &never(), &mut |_| {})), Ran::Exited(0));
        let all = runs(&runner);
        assert_eq!(all[2], ("/usr/bin/yay".to_string(), strings(&["-Pg"]), true));
        assert_eq!(
            all.last().unwrap(),
            &(
                "/usr/bin/yay".to_string(),
                strings(&["-S", "--aur", "--needed", "--noconfirm", "--answerclean", "None", "--answerdiff", "None", "--answeredit", "None", "--sudo", "/usr/bin/pkexec", "--sudoflags=", "--", "aurtest-confirmed"]),
                false
            )
        );
        assert!(runner.launches().iter().all(|l| matches!(l, Launch::Run { .. })), "nothing runs elevated: the helper calls pkexec itself");
        // Outside the confirmation, the same package is not built again.
        runner.prepare(When::Arg("-Siia".into()), 0, &text);
        assert!(matches!(Aur.update(&ctx, &target("aurtest-confirmed", &log, &pin), &never(), &mut |_| {}), Ran::NotStarted(_)));
        assert_eq!(runs(&runner).iter().filter(|(_, a, _)| a.first().map(String::as_str) == Some("-S")).count(), 1);
    }

    /// A PKGBUILD changed since it was read (same version, new "Last
    /// Modified") needs a new confirmation.
    #[test]
    fn a_confirmation_is_bound_to_the_version_and_the_last_modified_time() {
        let (ctx, runner) = with_helpers("stale", &["paru"]);
        let log = std::env::temp_dir().join("upcm-aur-stale.log");
        let read = Review { name: "aurtest-stale".into(), version: "1.0-1".into(), last_modified: "Mon 02 Nov 2026 10:00:00 AM CET".into(), base: "aurtest-stale".into() };
        runner.prepare(When::Arg("-Siia".into()), 0, &info("aurtest-stale", "aurtest-stale", "1.0-1", "Tue 03 Nov 2026 09:00:00 AM CET", "None", "None"));
        let ran = confirmed(&read, || Aur.install(&ctx, &target("aurtest-stale", &log, &Pin::default()), &never(), &mut |_| {}));
        assert!(matches!(&ran, Ran::NotStarted(why) if why.starts_with("needs review")), "{ran:?}");
        assert!(!built(&runner));
        assert_eq!(pending_review("aurtest-stale").map(|r| r.last_modified), Some("Tue 03 Nov 2026 09:00:00 AM CET".into()));
    }

    /// A dependency only the AUR has, not installed, is never built
    /// unreviewed with the package: the build is refused and names it.
    #[test]
    fn an_aur_only_dependency_not_installed_refuses_the_build_and_names_it() {
        let (ctx, runner) = with_helpers("deps", &["yay"]);
        let log = std::env::temp_dir().join("upcm-aur-deps.log");
        let text = info("aurtest-deps", "aurtest-deps", "1.0-1", "Mon 02 Nov 2026 10:00:00 AM CET", "git  aurdep-only>=1.0", "go>=1.26");
        runner.prepare(When::Arg("-Siia".into()), 0, &text);
        runner.prepare(When::Arg("-T".into()), 127, "aurdep-only>=1.0\ngo>=1.26\n");
        runner.prepare(When::Arg("aurdep-only".into()), 1, "error: package 'aurdep-only' was not found\n");
        runner.prepare(When::Arg("go".into()), 0, "Repository : extra\nName : go\nVersion : 2:1.26.1-1\n");
        runner.prepare(When::Arg("2:1.26.1-1".into()), 0, "1\n");
        let review = Review { name: "aurtest-deps".into(), version: "1.0-1".into(), last_modified: "Mon 02 Nov 2026 10:00:00 AM CET".into(), base: "aurtest-deps".into() };
        let ran = confirmed(&review, || Aur.install(&ctx, &target("aurtest-deps", &log, &Pin::default()), &never(), &mut |_| {}));
        assert_eq!(
            ran,
            Ran::NotStarted("it needs these AUR packages, which are not installed: aurdep-only. Install each first through its own AUR install, then this one.".into())
        );
        assert!(!built(&runner));
        assert_eq!(
            runs(&runner)[1..],
            [
                ("pacman".to_string(), strings(&["-T", "--", "git", "aurdep-only>=1.0", "go>=1.26"]), true),
                ("pacman".to_string(), strings(&["-Si", "--", "aurdep-only"]), true),
                ("pacman".to_string(), strings(&["-Si", "--", "go"]), true),
                ("vercmp".to_string(), strings(&["2:1.26.1-1", "1.26"]), true)
            ]
        );
    }

    /// A dependency whose version bound the repositories can't meet (they
    /// have an older one) is not met: nothing is built, and it is named.
    #[test]
    fn a_dependency_bound_the_repositories_cannot_meet_refuses_the_build_and_names_it() {
        let (ctx, runner) = with_helpers("deps-bound", &["yay"]);
        let log = std::env::temp_dir().join("upcm-aur-deps-bound.log");
        let text = info("aurtest-bound", "aurtest-bound", "1.0-1", "Mon 02 Nov 2026 10:00:00 AM CET", "foo>=2", "None");
        runner.prepare(When::Arg("-Siia".into()), 0, &text);
        runner.prepare(When::Arg("-T".into()), 127, "foo>=2\n");
        runner.prepare(When::Arg("foo".into()), 0, "Repository      : extra\nName            : foo\nVersion         : 1.4-1\n");
        runner.prepare(When::Arg("1.4-1".into()), 0, "-1\n");
        let review = Review { name: "aurtest-bound".into(), version: "1.0-1".into(), last_modified: "Mon 02 Nov 2026 10:00:00 AM CET".into(), base: "aurtest-bound".into() };
        let ran = confirmed(&review, || Aur.install(&ctx, &target("aurtest-bound", &log, &Pin::default()), &never(), &mut |_| {}));
        assert_eq!(ran, Ran::NotStarted("its dependency \u{201c}foo>=2\u{201d} is not met: the repositories have foo 1.4-1.".into()));
        assert!(!built(&runner));
        assert_eq!(runs(&runner).last(), Some(&("vercmp".to_string(), strings(&["1.4-1", "2"]), true)));
    }

    /// paru adds its configured SudoFlags to pkexec's: with some set, the
    /// build is refused; without, paru builds with its sudo loop off.
    #[test]
    fn paru_refuses_with_sudoflags_configured_and_builds_with_its_sudo_loop_off() {
        let (ctx, runner) = with_helpers("paru-config", &["paru"]);
        let log = std::env::temp_dir().join("upcm-aur-paru-config.log");
        let text = info("aurtest-paru", "aurtest-paru", "2.0-1", "Mon 02 Nov 2026 10:00:00 AM CET", "None", "None");
        let review = Review { name: "aurtest-paru".into(), version: "2.0-1".into(), last_modified: "Mon 02 Nov 2026 10:00:00 AM CET".into(), base: "aurtest-paru".into() };
        runner.prepare(When::Arg("-Siia".into()), 0, &text);
        runner.prepare(When::Arg("-Pg".into()), 0, "[options]\nSudo = sudo\nSudoFlags = -E\nSudoLoop\n");
        let ran = confirmed(&review, || Aur.install(&ctx, &target("aurtest-paru", &log, &Pin::default()), &never(), &mut |_| {}));
        assert!(matches!(&ran, Ran::NotStarted(why) if why.contains("SudoFlags") && why.contains("paru.conf")), "{ran:?}");
        assert!(!built(&runner));

        runner.prepare(When::Arg("-Siia".into()), 0, &text);
        runner.prepare(When::Arg("-Pg".into()), 0, "[options]\nSudo = sudo\n");
        runner.prepare(When::Arg("-S".into()), 0, "");
        assert_eq!(confirmed(&review, || Aur.install(&ctx, &target("aurtest-paru", &log, &Pin::default()), &never(), &mut |_| {})), Ran::Exited(0));
        assert_eq!(
            runs(&runner).last().unwrap(),
            &("/usr/bin/paru".to_string(), strings(&["-S", "--aur", "--needed", "--skipreview", "--noconfirm", "--nosudoloop", "--sudo", "/usr/bin/pkexec", "--", "aurtest-paru"]), false)
        );
    }

    /// yay has no flag to turn a configured sudo loop off (it would run
    /// `pkexec -v`, which fails): the build is refused while it is on.
    #[test]
    fn yay_with_its_sudo_loop_on_refuses_the_build() {
        let (ctx, runner) = with_helpers("yay-sudoloop", &["yay"]);
        let log = std::env::temp_dir().join("upcm-aur-yay-sudoloop.log");
        let review = Review { name: "aurtest-loop".into(), version: "1-1".into(), last_modified: "Mon 02 Nov 2026 10:00:00 AM CET".into(), base: "aurtest-loop".into() };
        runner.prepare(When::Arg("-Siia".into()), 0, &info("aurtest-loop", "aurtest-loop", "1-1", "Mon 02 Nov 2026 10:00:00 AM CET", "None", "None"));
        runner.prepare(When::Arg("-Pg".into()), 0, "{\n\t\"sudoflags\": \"\",\n\t\"sudoloop\": true\n}\n");
        let ran = confirmed(&review, || Aur.install(&ctx, &target("aurtest-loop", &log, &Pin::default()), &never(), &mut |_| {}));
        assert!(matches!(&ran, Ran::NotStarted(why) if why.contains("sudoloop")), "{ran:?}");
        assert!(!built(&runner));
        // On one line, empty or unreadable: refused all the same.
        for config in ["{\"sudoloop\":true}", "", "not json at all"] {
            runner.prepare(When::Arg("-Siia".into()), 0, &info("aurtest-loop", "aurtest-loop", "1-1", "Mon 02 Nov 2026 10:00:00 AM CET", "None", "None"));
            runner.prepare(When::Arg("-Pg".into()), 0, config);
            runner.prepare(When::Arg("-S".into()), 0, "");
            let ran = confirmed(&review, || Aur.install(&ctx, &target("aurtest-loop", &log, &Pin::default()), &never(), &mut |_| {}));
            assert!(matches!(ran, Ran::NotStarted(_)), "{config:?}: {ran:?}");
            assert!(!built(&runner), "{config:?}");
        }
    }

    /// paru's settings empty or not recognisable: the build is refused.
    #[test]
    fn paru_with_unreadable_settings_refuses_the_build() {
        let (ctx, runner) = with_helpers("paru-unreadable", &["paru"]);
        let log = std::env::temp_dir().join("upcm-aur-paru-unreadable.log");
        let review = Review { name: "aurtest-pu".into(), version: "1-1".into(), last_modified: "Mon 02 Nov 2026 10:00:00 AM CET".into(), base: "aurtest-pu".into() };
        for config in ["", "garbage\n"] {
            runner.prepare(When::Arg("-Siia".into()), 0, &info("aurtest-pu", "aurtest-pu", "1-1", "Mon 02 Nov 2026 10:00:00 AM CET", "None", "None"));
            runner.prepare(When::Arg("-Pg".into()), 0, config);
            runner.prepare(When::Arg("-S".into()), 0, "");
            let ran = confirmed(&review, || Aur.install(&ctx, &target("aurtest-pu", &log, &Pin::default()), &never(), &mut |_| {}));
            assert!(matches!(&ran, Ran::NotStarted(why) if why.contains("paru")), "{config:?}: {ran:?}");
            assert!(!built(&runner), "{config:?}");
        }
    }

    #[test]
    fn helper_settings_and_dependencies_are_read_in_their_own_words() {
        // Fail-closed: only settings read clearly as safe let a build go on.
        let refuses = |kind: HelperKind, config: &str| settings_refusal(kind, config).is_some();
        assert!(!refuses(HelperKind::Yay, "{\n\t\"sudoflags\": \"\",\n\t\"sudoloop\": false\n}\n"));
        assert!(!refuses(HelperKind::Yay, "{\"sudoloop\":false}"));
        for bad in ["{\"sudoloop\":true}", "{\n\t\"sudoloop\": true\n}", "", "garbage \"sudoloop\": false", "{\"sudobin\":\"sudo\"}", "{\"sudoloop\":\"false\"}", "[]"] {
            assert!(refuses(HelperKind::Yay, bad), "yay {bad:?}");
        }
        assert!(!refuses(HelperKind::Paru, "[options]\nSudo = sudo\nSudoLoop\n"));
        assert!(!refuses(HelperKind::Paru, "[options]\nSudoFlags =\n"));
        assert!(!refuses(HelperKind::Paru, "Config {\n    sudo_bin: \"sudo\",\n    sudo_flags: [],\n}\n"));
        for bad in ["SudoFlags = -E\n", "[options]\nSudoFlags = -E\n", "Config {\n    sudo_flags: [\"-E\"],\n}\n", "", "   \n", "garbage", "error: unknown option -g\n"] {
            assert!(refuses(HelperKind::Paru, bad), "paru {bad:?}");
        }
        assert_eq!(dependency_name("go>=1.26"), Some("go"));
        assert_eq!(dependency_name("pacman>6.1"), Some("pacman"));
        assert_eq!(dependency_name("x;rm"), None);
        assert_eq!(parse_helper_version("paru v2.0.4 - libalpm v15.0.0\n").as_deref(), Some("paru 2.0.4"));
    }

    #[test]
    fn the_band_shows_the_aur_through_its_helper_and_version() {
        let (ctx, runner) = with_helpers("version", &["yay"]);
        runner.prepare(When::Arg("--version".into()), 0, "yay v13.1.0 - libalpm v16.0.1\n");
        let r = Aur.availability(&ctx, &never()).unwrap();
        assert_eq!(r, Readiness::AurReady("yay 13.1.0".into()));
        assert_eq!(r.headline(), "AUR through yay 13.1.0 is ready");
        assert!(r.is_ready() && r.repair().is_none());
        assert_eq!(runs(&runner), [("/usr/bin/yay".to_string(), strings(&["--version"]), true)]);
    }

    #[test]
    fn a_package_the_aur_does_not_have_is_not_built() {
        let (ctx, runner) = with_helpers("install-unknown", &["yay"]);
        runner.prepare(When::Nth(0), 1, " -> No AUR package found for nope\n");
        let log = std::env::temp_dir().join("upcm-aur-install-unknown.log");
        assert_eq!(Aur.install(&ctx, &target("nope", &log, &Pin::default()), &never(), &mut |_| {}), Ran::NotStarted("nope is not in the AUR.".into()));
    }

    #[test]
    fn a_name_that_is_not_an_arch_package_name_never_reaches_the_helper() {
        let (ctx, runner) = with_helpers("install-bad", &["yay"]);
        let log = std::env::temp_dir().join("upcm-aur-install-bad.log");
        for bad in ["--overwrite=*", ".hidden", "Upper", "a b", "x;y", ""] {
            assert!(matches!(Aur.install(&ctx, &target(bad, &log, &Pin::default()), &never(), &mut |_| {}), Ran::NotStarted(_)), "{bad:?}");
            assert!(matches!(Aur.uninstall(&ctx, &target(bad, &log, &Pin::default()), &never(), &mut |_| {}), Ran::NotStarted(_)), "{bad:?}");
        }
        assert!(runs(&runner).is_empty());
        assert!(valid_name("lib32-glibc") && valid_name("c++utils") && valid_name("foo@bar_1.2"));
    }

    #[test]
    fn remove_runs_pacman_as_root_through_pkexec_and_never_takes_dependents() {
        let (ctx, runner) = with_helpers("remove", &["yay"]);
        let log = std::env::temp_dir().join("upcm-aur-remove.log");
        runner.prepare(When::Nth(0), 0, "Name : localsend-bin\nVersion : 1.19.0-3\nRequired By : None\n");
        runner.prepare(When::Nth(1), 0, "");
        assert_eq!(Aur.uninstall(&ctx, &target("localsend-bin", &log, &Pin::default()), &never(), &mut |_| {}), Ran::Exited(0));
        assert_eq!(
            runs(&runner),
            [
                ("pacman".to_string(), strings(&["-Qi", "--", "localsend-bin"]), true),
                ("/usr/bin/pkexec".to_string(), strings(&["/usr/bin/pacman", "-R", "--noconfirm", "--", "localsend-bin"]), false)
            ]
        );
    }

    #[test]
    fn remove_of_a_package_others_depend_on_changes_nothing_and_names_them() {
        let (ctx, runner) = with_helpers("remove-deps", &["yay"]);
        let log = std::env::temp_dir().join("upcm-aur-remove-deps.log");
        runner.prepare(When::Nth(0), 0, "Name : libfoo\nRequired By : bar  baz\n");
        assert_eq!(
            Aur.uninstall(&ctx, &target("libfoo", &log, &Pin::default()), &never(), &mut |_| {}),
            Ran::NotStarted("other packages depend on it: bar and baz. Nothing was changed.".into())
        );
        assert_eq!(runs(&runner).len(), 1, "only the question ran");
    }

    #[test]
    fn exit_codes_are_classified_and_described() {
        assert_eq!(Aur.classify(0), ExitClass::Installed);
        assert_eq!(Aur.classify(126), ExitClass::Cancelled);
        assert_eq!(Aur.classify(1), ExitClass::Failed);
        assert_eq!(Aur.describe(127), "permission was not granted (exit code 127)");
    }
}
