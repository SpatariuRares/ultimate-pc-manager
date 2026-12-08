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
//! The first install or update of a package at a version only says where to
//! review its script and builds nothing; choosing it again in the same
//! session, at the same version, builds it. The helper then runs as the
//! user (never as root), without its own questions, and calls pkexec for
//! the pacman steps only. Removal is pacman's, as root through pkexec, and
//! never takes the packages that depend on it.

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

/// pkexec's exit code when its permission prompt was dismissed.
const PROMPT_CLOSED: i32 = 126;
/// pkexec's exit code when permission was not granted.
const NOT_AUTHORISED: i32 = 127;

/// The AUR helpers the source drives, in the order they are preferred.
/// Found only on Linux.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub enum HelperKind {
    Paru,
    Yay,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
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

/// The AUR helper installed in the system's program folders (paru before
/// yay), never one the user's PATH finds first. None on other systems.
pub fn helper(ctx: &AddonContext) -> Option<Helper> {
    #[cfg(target_os = "linux")]
    {
        helper_in(&crate::platform::uninstaller::programs_root(ctx))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = ctx;
        None
    }
}

/// The AUR helper in the program folders under `root`.
#[cfg(target_os = "linux")]
fn helper_in(root: &crate::fs_root::FsRoot) -> Option<Helper> {
    [HelperKind::Paru, HelperKind::Yay]
        .into_iter()
        .find_map(|kind| crate::platform::uninstaller::root_program(root, kind.program()).map(|path| Helper { kind, path }))
}

/// Whether paru or yay is installed on this PC, so the AUR is a source
/// (in the app's tests, the fixture system's programs, which have neither).
pub fn helper_installed() -> bool {
    #[cfg(all(target_os = "linux", not(test)))]
    {
        helper_in(&crate::fs_root::FsRoot::system()).is_some()
    }
    #[cfg(all(target_os = "linux", test))]
    {
        helper_in(&crate::fs_root::fixture("root-programs")).is_some()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// pkexec's and pacman's full paths in the system's program folders.
fn root_programs(ctx: &AddonContext) -> (Option<String>, Option<String>) {
    #[cfg(target_os = "linux")]
    {
        let root = crate::platform::uninstaller::programs_root(ctx);
        (crate::platform::uninstaller::pkexec_path(&root).map(String::from), crate::platform::uninstaller::root_program(&root, "pacman"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = ctx;
        (None, None)
    }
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

/// The packages whose build script was pointed to for review, with the
/// version it builds: choosing one again at that version builds it.
static REVIEWED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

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

    /// Builds and installs (or updates) `target` with the helper, once its
    /// build script was pointed to for review at the version it builds.
    fn build(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        let name = target.id;
        if !valid_name(name) {
            return not_a_name(name);
        }
        let Some(helper) = helper(ctx) else { return Ran::NotStarted(NO_HELPER.into()) };
        let Some(pkexec) = root_programs(ctx).0 else {
            return Ran::NotStarted(crate::action_elevation::PKEXEC_MISSING.into());
        };
        let version = match Self::ask(ctx, &helper.path, &["-Sia", "--", name], stop) {
            None => return Ran::Stopped,
            Some(Err(e)) => return Ran::NotStarted(e),
            Some(Ok((0, text))) => info_field(&text, "Version").filter(|v| !v.is_empty()),
            Some(Ok(_)) => None,
        };
        let Some(version) = version else { return Ran::NotStarted(format!("{name} is not in the AUR.")) };
        if !take_review(name, &version) {
            on_line(&format!("Review the build script of {name} {version} before it is built: {PKGBUILD_PAGE}{name}"));
            return Ran::NotStarted(format!(
                "AUR packages are build scripts written by their maintainers, which nobody checks. Review it at {PACKAGE_PAGE}{name} \
                 (its build script: {PKGBUILD_PAGE}{name}), then choose it again to build version {version}."
            ));
        }
        if let Some(pinned) = &target.pin.version {
            on_line(&format!("The AUR builds its current version {version}: the bundle's version {pinned} is not applied."));
        }
        let mut args = vec!["-S", "--aur", "--needed"];
        match helper.kind {
            HelperKind::Paru => args.extend(["--skipreview", "--noconfirm"]),
            HelperKind::Yay => args.extend(["--noconfirm", "--answerclean", "None", "--answerdiff", "None", "--answeredit", "None"]),
        }
        args.extend(["--sudo", pkexec.as_str(), "--sudoflags=", "--", name]);
        ctx.run(&helper.path, &args, target.log, stop, on_line)
    }
}

/// Whether `name` at `version` was pointed to for review: then it is
/// cleared (one review, one build) and true; else it is recorded and false.
fn take_review(name: &str, version: &str) -> bool {
    let mut reviewed = REVIEWED.lock().unwrap_or_else(|e| e.into_inner());
    match reviewed.iter().position(|(n, v)| n == name && v == version) {
        Some(at) => {
            reviewed.remove(at);
            true
        }
        None => {
            reviewed.retain(|(n, _)| n != name);
            reviewed.push((name.to_string(), version.to_string()));
            false
        }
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
        // Never the primary source, so the page never shows its band: the
        // AUR's packages are pacman's, ready when the native source is.
        super::packagekit::PackageKit.availability(ctx, stop)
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
        let (pkexec, pacman) = root_programs(ctx);
        let Some(pkexec) = pkexec else { return Ran::NotStarted(crate::action_elevation::PKEXEC_MISSING.into()) };
        let Some(pacman) = pacman else { return Ran::NotStarted("pacman was not found in the system's program folders.".into()) };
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
        let args = [pacman.as_str(), "-R", "--noconfirm", "--", name];
        let mut said = String::new();
        let ran = ctx.run(&pkexec, &args, target.log, stop, &mut |line| {
            said.push_str(line);
            said.push('\n');
            on_line(line);
        });
        match ran {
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

    /// The first install points to the build script and builds nothing; the
    /// second, at the same version, builds with the helper as the user, its
    /// pacman steps through pkexec.
    #[test]
    fn install_builds_only_after_its_build_script_was_pointed_to_and_never_as_root() {
        let (ctx, runner) = with_helpers("install-yay", &["yay"]);
        let log = std::env::temp_dir().join("upcm-aur-install-yay.log");
        let pin = Pin::default();
        let info = "Repository : aur\nName : aurtest-yay\nVersion : 1.2-1\n";
        runner.prepare(When::Nth(0), 0, info);
        let mut lines = Vec::new();
        let first = Aur.install(&ctx, &target("aurtest-yay", &log, &pin), &never(), &mut |l| lines.push(l.to_string()));
        let Ran::NotStarted(why) = first else { panic!("the first install builds nothing: {first:?}") };
        assert!(why.contains("https://aur.archlinux.org/packages/aurtest-yay") && why.contains("1.2-1"), "{why}");
        assert_eq!(lines, ["Review the build script of aurtest-yay 1.2-1 before it is built: https://aur.archlinux.org/cgit/aur.git/tree/PKGBUILD?h=aurtest-yay"]);

        runner.prepare(When::Nth(1), 0, info);
        runner.prepare(When::Nth(2), 0, "");
        assert_eq!(Aur.install(&ctx, &target("aurtest-yay", &log, &pin), &never(), &mut |_| {}), Ran::Exited(0));
        let info_run = ("/usr/bin/yay".to_string(), strings(&["-Sia", "--", "aurtest-yay"]), true);
        let build = (
            "/usr/bin/yay".to_string(),
            strings(&["-S", "--aur", "--needed", "--noconfirm", "--answerclean", "None", "--answerdiff", "None", "--answeredit", "None", "--sudo", "/usr/bin/pkexec", "--sudoflags=", "--", "aurtest-yay"]),
            false,
        );
        assert_eq!(runs(&runner), [info_run.clone(), info_run, build]);
        assert!(runner.launches().iter().all(|l| matches!(l, Launch::Run { .. })), "nothing runs elevated: the helper calls pkexec itself");
    }

    #[test]
    fn a_new_version_since_the_review_asks_for_a_review_again() {
        let (ctx, runner) = with_helpers("install-newer", &["paru"]);
        let log = std::env::temp_dir().join("upcm-aur-install-newer.log");
        let pin = Pin::default();
        runner.prepare(When::Nth(0), 0, "Version : 1.0-1\n");
        runner.prepare(When::Nth(1), 0, "Version : 1.1-1\n");
        runner.prepare(When::Nth(2), 0, "Version : 1.1-1\n");
        runner.prepare(When::Nth(3), 0, "");
        assert!(matches!(Aur.install(&ctx, &target("aurtest-newer", &log, &pin), &never(), &mut |_| {}), Ran::NotStarted(_)));
        let second = Aur.update(&ctx, &target("aurtest-newer", &log, &pin), &never(), &mut |_| {});
        assert!(matches!(&second, Ran::NotStarted(why) if why.contains("1.1-1")), "a newer script is reviewed first: {second:?}");
        assert_eq!(Aur.update(&ctx, &target("aurtest-newer", &log, &pin), &never(), &mut |_| {}), Ran::Exited(0));
        let last = runs(&runner).pop().unwrap();
        assert_eq!(
            (last.0.as_str(), last.1),
            ("/usr/bin/paru", strings(&["-S", "--aur", "--needed", "--skipreview", "--noconfirm", "--sudo", "/usr/bin/pkexec", "--sudoflags=", "--", "aurtest-newer"]))
        );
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
