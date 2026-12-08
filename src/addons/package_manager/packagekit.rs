//! PackageKit: the distribution's own packages (apt, dnf, zypper, pacman
//! and the others PackageKit serves) as a package source on Linux, with the
//! catalog name "packagekit" (PRD #181, native slice). It runs PackageKit's
//! command-line client `pkcon` through the add-on context, in a fixed,
//! untranslated locale, with plain (not animated) output. PackageKit asks
//! polkit for permission itself, so nothing here runs through pkexec. A PC
//! without `pkcon` has no native source: its searches and lists are empty,
//! never an error.

use std::sync::atomic::AtomicBool;

use crate::platform::{AddonContext, Ran};

use super::catalog::{ExitClass, Found, InstalledPackage, PackageSource, Target};
use super::installed::Package;
use super::readiness::{self, Answer, Locale, Readiness};

/// The catalog name PackageKit's packages carry.
pub const CATALOG: &str = "packagekit";
/// PackageKit's catalogs.
const CATALOGS: &[&str] = &[CATALOG];

/// `pkcon`'s exit code when there was nothing to do (no update, already
/// installed).
const NOTHING_USEFUL: i32 = 5;
/// `pkcon`'s exit code when it could not reach PackageKit.
const CANNOT_SETUP: i32 = 6;
/// `pkcon`'s exit code when the transaction failed (a refused permission
/// prompt among the causes).
const TRANSACTION_FAILED: i32 = 7;

/// The filter of the installed packages the page lists and bundles keep:
/// the installed applications, not every library they need.
const INSTALLED_APPS: &str = "--filter=installed;application";

/// PackageKit, through `pkcon`.
pub struct PackageKit;

/// What one `pkcon` run gave.
enum Asked {
    /// It exited with this code and printed this.
    Exited(i32, String),
    /// `pkcon` did not start: PackageKit is not on this PC.
    Absent,
}

impl PackageKit {
    /// Runs `pkcon --plain <args>` in the fixed locale (its output is
    /// parsed). `None`: stopped.
    fn ask(ctx: &AddonContext, args: &[&str], stop: &AtomicBool) -> Option<Asked> {
        let args: Vec<&str> = ["--plain"].into_iter().chain(args.iter().copied()).collect();
        Some(match readiness::ask(ctx, "pkcon", &args, stop, Locale::Fixed)? {
            Answer::Exited(code, text) => Asked::Exited(code, text),
            Answer::NotStarted => Asked::Absent,
        })
    }

    /// The rows `pkcon <args>` printed; exit code 5 (nothing found) gives
    /// none, and so does a PC without PackageKit. `what` names the work in
    /// the error of any other failure.
    fn rows(ctx: &AddonContext, args: &[&str], what: &str, stop: &AtomicBool) -> Option<Result<Vec<Row>, String>> {
        Some(match Self::ask(ctx, args, stop)? {
            Asked::Absent => Ok(Vec::new()),
            Asked::Exited(0, text) => Ok(parse_rows(&text)),
            Asked::Exited(NOTHING_USEFUL, _) => Ok(Vec::new()),
            Asked::Exited(code, text) => Err(format!("{what} failed (exit code {code}). {}", last_lines(&text, 3))),
        })
    }

    /// The installed applications, each name once.
    fn installed(ctx: &AddonContext, stop: &AtomicBool) -> Option<Result<Vec<Row>, String>> {
        let rows = Self::rows(ctx, &[INSTALLED_APPS, "get-packages"], "PackageKit's list of installed packages", stop)?;
        Some(rows.map(|rows| unique(rows.into_iter().filter(|r| r.info == "Installed"))))
    }

    /// Runs `pkcon --plain --noninteractive <verb> -- <name>` for the
    /// package of `target`, its output written to the package's log. The
    /// name is checked first and "--" ends the options, so it is never read
    /// as an option or a file.
    fn run_package(ctx: &AddonContext, verb: &str, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        if !valid_name(target.id) {
            return Ran::NotStarted(format!("\"{}\" is not a package name.", target.id));
        }
        ctx.run("pkcon", &["--plain", "--noninteractive", verb, "--", target.id], target.log, stop, on_line)
    }
}

/// Whether `name` is a package name PackageKit can be given: ASCII letters,
/// digits and `@ . _ + -`, not starting with a dash or a dot, 255 characters
/// at most. Nothing that could be read as an option, a package id (`;`), a
/// path (`/`) or a package file (`.deb`, `.rpm`, `.pkg.tar.*`) to install.
pub fn valid_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !name.is_empty()
        && name.len() <= 255
        && !name.starts_with(['-', '.'])
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "@._+-".contains(c))
        && ![".deb", ".rpm", ".eopkg"].iter().any(|file| lower.ends_with(file))
        && !lower.contains(".pkg.tar")
}

/// One package line of `pkcon --plain`: what it is (Installed, Available,
/// or an update's kind), its name, version, architecture and repository,
/// and its summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub info: String,
    pub name: String,
    pub version: String,
    pub arch: String,
    /// Where it comes from ("fedora", "updates"; "installed:" left out).
    pub repo: String,
    pub summary: String,
}

/// The words `pkcon` starts a package line with in the C locale; other
/// lines ("Transaction:", "Status:", "Results:") are left out.
const INFOS: &[&str] = &[
    "Installed", "Available", "Low", "Normal", "Important", "Security", "Bugfix", "Enhancement", "Blocked", "Downloading", "Updating", "Installing", "Removing", "Cleanup", "Obsoleting",
    "Reinstalling", "Downgrading", "Preparing", "Decompressing", "Finished", "Unknown", "Untrusted", "Trusted", "Unavailable",
];

/// The architectures a package's printable id may end with.
const ARCHES: &[&str] = &[
    "x86_64", "i386", "i486", "i586", "i686", "noarch", "amd64", "arm64", "aarch64", "armhf", "armel", "armv7h", "armv7hl", "all", "any", "ppc64le", "ppc64el", "s390x", "riscv64", "loongarch64",
];

/// The package lines of `pkcon --plain` output, each as
/// `<Info>  <name>-<version>.<arch> (<repository>)  <summary>`.
pub fn parse_rows(text: &str) -> Vec<Row> {
    text.lines().filter_map(parse_row).collect()
}

fn parse_row(line: &str) -> Option<Row> {
    let line = line.trim();
    let (info, rest) = line.split_once(char::is_whitespace)?;
    if !INFOS.contains(&info) {
        return None;
    }
    let rest = rest.trim_start();
    // The printable id ends with its repository in brackets when there is
    // one; the summary follows.
    let (printable, data, summary) = match rest.split_once(" (") {
        Some((printable, after)) if !printable.contains(char::is_whitespace) => {
            let (data, summary) = after.split_once(')')?;
            (printable, data, summary)
        }
        _ => match rest.split_once(char::is_whitespace) {
            Some((printable, summary)) => (printable, "", summary),
            None => (rest, "", ""),
        },
    };
    let (name, version, arch) = split_printable(printable);
    if name.is_empty() {
        return None;
    }
    let repo = data.strip_prefix("installed").map_or(data, |r| r.trim_start_matches(':'));
    Some(Row { info: info.into(), name, version, arch, repo: repo.into(), summary: summary.trim().into() })
}

/// `name-version.arch` split into its three parts: the name ends at the
/// first dash followed by a digit; the architecture is the last dotted part
/// when it names one.
fn split_printable(printable: &str) -> (String, String, String) {
    let bytes = printable.as_bytes();
    let dash = (1..bytes.len()).find(|&i| bytes[i - 1] == b'-' && bytes[i].is_ascii_digit()).map(|i| i - 1);
    let Some(dash) = dash else {
        return (printable.into(), String::new(), String::new());
    };
    let (name, versioned) = (&printable[..dash], &printable[dash + 1..]);
    match versioned.rsplit_once('.') {
        Some((version, arch)) if ARCHES.contains(&arch) => (name.into(), version.into(), arch.into()),
        _ => (name.into(), versioned.into(), String::new()),
    }
}

/// `rows` with each name kept once, the first.
fn unique(rows: impl Iterator<Item = Row>) -> Vec<Row> {
    let mut kept: Vec<Row> = Vec::new();
    for row in rows {
        if !kept.iter().any(|k| k.name == row.name) {
            kept.push(row);
        }
    }
    kept
}

/// The version `pkcon --version` printed ("1.2.8").
pub fn parse_version(text: &str) -> Option<String> {
    let first = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    first.starts_with(|c: char| c.is_ascii_digit()).then(|| first.split_whitespace().next().unwrap_or_default().to_string())
}

/// The last `n` lines worth showing: no blank lines, no progress lines.
fn last_lines(output: &str, n: usize) -> String {
    let lines: Vec<&str> = output.lines().map(str::trim_end).filter(|l| !l.trim().is_empty() && !l.starts_with("Percentage:") && !l.starts_with("Status:")).collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

impl PackageSource for PackageKit {
    fn name(&self) -> &'static str {
        "PackageKit"
    }
    fn catalogs(&self) -> &'static [&'static str] {
        CATALOGS
    }
    fn needs_admin(&self, _id: &str) -> Option<bool> {
        None
    }
    fn availability(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Readiness> {
        Some(match readiness::ask(ctx, "pkcon", &["--version"], stop, Locale::Fixed)? {
            Answer::Exited(0, text) => parse_version(&text).map_or(Readiness::PackageKitMissing, Readiness::PackageKitReady),
            _ => Readiness::PackageKitMissing,
        })
    }
    fn register(&self, _ctx: &AddonContext, _stop: &AtomicBool) -> Option<Result<(), String>> {
        Some(Ok(()))
    }
    fn classify(&self, code: i32) -> ExitClass {
        match code {
            0 => ExitClass::Installed,
            NOTHING_USEFUL => ExitClass::Skipped,
            _ => ExitClass::Failed,
        }
    }
    fn describe(&self, code: i32) -> String {
        match code {
            NOTHING_USEFUL => format!("there was nothing to do (exit code {code})"),
            CANNOT_SETUP => format!("PackageKit could not be reached (exit code {code})"),
            TRANSACTION_FAILED => format!("PackageKit could not do it or permission was not granted (exit code {code})"),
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
        last_lines(output, n)
    }
    fn refresh_catalogs(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Result<(), String>> {
        Some(match Self::ask(ctx, &["refresh"], stop)? {
            Asked::Absent | Asked::Exited(0, _) => Ok(()),
            Asked::Exited(code, text) => Err(format!("PackageKit could not update its package lists (exit code {code}). {}", last_lines(&text, 3))),
        })
    }
    fn inactive_catalogs(&self, _ctx: &AddonContext, _stop: &AtomicBool) -> Option<Vec<String>> {
        Some(Vec::new())
    }
    fn search(&self, ctx: &AddonContext, query: &str, _accept: bool, stop: &AtomicBool) -> Option<Result<Vec<Found>, String>> {
        // "--" ends the options: a query starting with a dash is searched for.
        let rows = Self::rows(ctx, &["search", "name", "--", query], "The search", stop)?;
        Some(rows.map(|rows| {
            unique(rows.into_iter().filter(|r| r.info == "Installed" || r.info == "Available"))
                .into_iter()
                .map(|r| Found { installed: r.info == "Installed", name: r.name.clone(), id: r.name, version: r.version, catalog: CATALOG.into(), remote: r.repo })
                .collect()
        }))
    }
    fn list_packages(&self, ctx: &AddonContext, _accept: bool, stop: &AtomicBool) -> Option<Result<(Vec<Package>, usize), String>> {
        let apps = match Self::installed(ctx, stop)? {
            Ok(apps) => apps,
            Err(e) => return Some(Err(e)),
        };
        if apps.is_empty() {
            return Some(Ok((Vec::new(), 0)));
        }
        // Without the update listing the packages are still listed, none newer.
        let updates = Self::rows(ctx, &["get-updates"], "PackageKit's list of updates", stop)?.unwrap_or_default();
        let packages = apps
            .into_iter()
            .map(|a| {
                let available = updates.iter().find(|u| u.name == a.name).map(|u| u.version.clone()).unwrap_or_default();
                Package { name: a.name.clone(), id: a.name, version: a.version, available, catalog: CATALOG.into() }
            })
            .collect();
        Some(Ok((packages, 0)))
    }
    fn list_installed(&self, ctx: &AddonContext, _accept: bool, stop: &AtomicBool) -> Option<Result<Vec<InstalledPackage>, String>> {
        Some(Self::installed(ctx, stop)?.map(|rows| rows.into_iter().map(|r| InstalledPackage { catalog: CATALOG.into(), id: r.name, version: r.version }).collect()))
    }
    fn installed_version(&self, ctx: &AddonContext, _catalog: &str, id: &str, _accept: bool, stop: &AtomicBool) -> Option<Option<String>> {
        if !valid_name(id) {
            return Some(None);
        }
        match Self::ask(ctx, &["--filter=installed", "resolve", "--", id], stop)? {
            Asked::Exited(0 | NOTHING_USEFUL, text) => Some(parse_rows(&text).into_iter().find(|r| r.info == "Installed" && r.name == id).map(|r| r.version)),
            _ => None,
        }
    }
    fn local_id(&self, _ctx: &AddonContext, _catalog: &str, _id: &str, _accept: bool, _stop: &AtomicBool) -> Option<String> {
        None
    }
    fn install(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        if valid_name(target.id) {
            if let Some(version) = &target.pin.version {
                on_line(&format!("PackageKit installs the newest version its repositories have: the bundle's version {version} is not applied."));
            }
        }
        Self::run_package(ctx, "install", target, stop, on_line)
    }
    fn update(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        Self::run_package(ctx, "update", target, stop, on_line)
    }
    fn uninstall(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        Self::run_package(ctx, "remove", target, stop, on_line)
    }
}

#[cfg(test)]
mod tests {
    use super::super::catalog::Pin;
    use super::*;
    use crate::platform::{Launch, When};

    fn never() -> AtomicBool {
        AtomicBool::new(false)
    }

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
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

    fn test_log() -> std::path::PathBuf {
        std::env::temp_dir().join("upcm-packagekit-test.log")
    }

    fn target<'a>(id: &'a str, pin: &'a Pin, log: &'a std::path::Path) -> Target<'a> {
        Target { catalog: CATALOG, id, log, accept_agreements: true, pin }
    }

    /// What `pkcon --plain search name vim` prints on Fedora (C locale).
    const SEARCH: &str = "Transaction:\tSearching by name\n\
Status:\tWaiting in queue\n\
Status:\tQuerying\n\
Results:\n\
Installed   \tvim-enhanced-2:9.1.825-1.fc41.x86_64 (installed:updates)\tA version of the VIM editor which includes recent enhancements\n\
Available   \tvim-X11-2:9.1.825-1.fc41.x86_64 (updates)\tThe VIM version of the vi editor for the X Window System - GVim\n\
Available   \tvim-X11-2:9.1.825-1.fc41.i686 (updates)\tThe VIM version of the vi editor for the X Window System - GVim\n\
Available   \tpython3-vim-plugin-0.4-3.fc41.noarch (fedora)\tÉditeur: a plugin with \u{e9}\n\
Status:\tFinished\n";

    #[test]
    fn package_lines_are_split_into_name_version_architecture_and_repository() {
        let rows = parse_rows(SEARCH);
        let parts: Vec<(&str, &str, &str, &str, &str)> = rows.iter().map(|r| (r.info.as_str(), r.name.as_str(), r.version.as_str(), r.arch.as_str(), r.repo.as_str())).collect();
        assert_eq!(
            parts,
            [
                ("Installed", "vim-enhanced", "2:9.1.825-1.fc41", "x86_64", "updates"),
                ("Available", "vim-X11", "2:9.1.825-1.fc41", "x86_64", "updates"),
                ("Available", "vim-X11", "2:9.1.825-1.fc41", "i686", "updates"),
                ("Available", "python3-vim-plugin", "0.4-3.fc41", "noarch", "fedora"),
            ]
        );
        assert_eq!(rows[3].summary, "Éditeur: a plugin with \u{e9}");
        // Debian's apt backend, plain spaces, no repository for an installed one.
        let apt = parse_rows("Available   htop-3.3.0-4.amd64 (debian-stable-main)  interactive processes viewer\nInstalled   libc6-2.36-9+deb12u9.amd64 (installed)  GNU C Library\n");
        assert_eq!((apt[0].name.as_str(), apt[0].version.as_str(), apt[0].repo.as_str(), apt[0].summary.as_str()), ("htop", "3.3.0-4", "debian-stable-main", "interactive processes viewer"));
        assert_eq!((apt[1].name.as_str(), apt[1].version.as_str(), apt[1].repo.as_str()), ("libc6", "2.36-9+deb12u9", ""));
    }

    #[test]
    fn a_search_marks_each_result_with_the_packagekit_catalog_and_its_repository() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("name".into()), 0, SEARCH);
        let found = PackageKit.search(&ctx, "-vim x", true, &never()).unwrap().unwrap();
        assert_eq!(runs(&runner), [("pkcon".into(), strings(&["--plain", "search", "name", "--", "-vim x"]), true)]);
        let rows: Vec<(&str, &str, &str, &str, &str, bool)> =
            found.iter().map(|f| (f.name.as_str(), f.id.as_str(), f.version.as_str(), f.catalog.as_str(), f.remote.as_str(), f.installed)).collect();
        assert_eq!(
            rows,
            [
                ("vim-enhanced", "vim-enhanced", "2:9.1.825-1.fc41", "packagekit", "updates", true),
                ("vim-X11", "vim-X11", "2:9.1.825-1.fc41", "packagekit", "updates", false),
                ("python3-vim-plugin", "python3-vim-plugin", "0.4-3.fc41", "packagekit", "fedora", false),
            ]
        );
        assert_eq!(found[1].origin(), "packagekit \u{b7} updates");
    }

    #[test]
    fn without_packagekit_the_source_is_absent_not_an_error() {
        let (ctx, _) = AddonContext::recording();
        assert_eq!(PackageKit.search(&ctx, "vim", true, &never()), Some(Ok(Vec::new())));
        assert_eq!(PackageKit.list_packages(&ctx, true, &never()), Some(Ok((Vec::new(), 0))));
        assert_eq!(PackageKit.list_installed(&ctx, true, &never()), Some(Ok(Vec::new())));
        let r = PackageKit.availability(&ctx, &never()).unwrap();
        assert_eq!(r, Readiness::PackageKitMissing);
        assert!(!r.is_ready());
    }

    #[test]
    fn with_packagekit_the_source_is_ready_with_its_version() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("--version".into()), 0, "1.2.8\n");
        let r = PackageKit.availability(&ctx, &never()).unwrap();
        assert_eq!(r, Readiness::PackageKitReady("1.2.8".into()));
        assert_eq!(r.headline(), "PackageKit 1.2.8 is ready");
        assert!(r.is_ready());
        assert_eq!(runs(&runner), [("pkcon".into(), strings(&["--version"]), true)]);
    }

    #[test]
    fn a_failing_search_says_why_and_nothing_found_is_no_result() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("name".into()), 6, "Status:\tFinished\nFailed to contact PackageKit: Could not connect\n");
        assert_eq!(PackageKit.search(&ctx, "vim", true, &never()), Some(Err("The search failed (exit code 6). Failed to contact PackageKit: Could not connect".into())));
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("name".into()), 5, "Results:\n");
        assert_eq!(PackageKit.search(&ctx, "zzz", true, &never()), Some(Ok(Vec::new())));
    }

    const INSTALLED: &str = "Results:\n\
Installed   \tfirefox-133.0-1.fc41.x86_64 (installed:updates)\tMozilla Firefox Web browser\n\
Installed   \tgimp-2:2.10.38-3.fc41.x86_64 (installed:fedora)\tGNU Image Manipulation Program\n\
Installed   \tgimp-2:2.10.38-3.fc41.i686 (installed:fedora)\tGNU Image Manipulation Program\n";

    #[test]
    fn the_installed_applications_are_listed_with_their_updates() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("get-packages".into()), 0, INSTALLED);
        runner.prepare(When::Arg("get-updates".into()), 0, "Results:\nNormal      \tfirefox-134.0-1.fc41.x86_64 (updates)\tMozilla Firefox Web browser\n");
        let (packages, shortened) = PackageKit.list_packages(&ctx, true, &never()).unwrap().unwrap();
        assert_eq!(
            runs(&runner),
            [
                ("pkcon".into(), strings(&["--plain", "--filter=installed;application", "get-packages"]), true),
                ("pkcon".into(), strings(&["--plain", "get-updates"]), true),
            ]
        );
        assert_eq!(shortened, 0);
        let rows: Vec<(&str, &str, &str, &str)> = packages.iter().map(|p| (p.id.as_str(), p.version.as_str(), p.available.as_str(), p.catalog.as_str())).collect();
        assert_eq!(rows, [("firefox", "133.0-1.fc41", "134.0-1.fc41", "packagekit"), ("gimp", "2:2.10.38-3.fc41", "", "packagekit")]);
    }

    #[test]
    fn no_update_leaves_every_package_current_and_a_failing_list_says_why() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("get-packages".into()), 0, INSTALLED);
        runner.prepare(When::Arg("get-updates".into()), 5, "There are no updates available at this time.\n");
        let (packages, _) = PackageKit.list_packages(&ctx, true, &never()).unwrap().unwrap();
        assert!(packages.iter().all(|p| p.available.is_empty()));
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("get-packages".into()), 7, "Fatal error: backend error\n");
        assert_eq!(PackageKit.list_installed(&ctx, true, &never()), Some(Err("PackageKit's list of installed packages failed (exit code 7). Fatal error: backend error".into())));
    }

    #[test]
    fn the_installed_version_is_resolved_by_name() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, "Installed   \tgimp-2:2.10.38-3.fc41.x86_64 (installed:fedora)\tGNU Image Manipulation Program\n");
        runner.prepare(When::Nth(1), 5, "");
        assert_eq!(PackageKit.installed_version(&ctx, CATALOG, "gimp", true, &never()), Some(Some("2:2.10.38-3.fc41".into())));
        assert_eq!(PackageKit.installed_version(&ctx, CATALOG, "inkscape", true, &never()), Some(None));
        assert_eq!(runs(&runner)[0].1, strings(&["--plain", "--filter=installed", "resolve", "--", "gimp"]));
    }

    #[test]
    fn install_update_and_remove_name_the_package_after_the_options_and_write_the_log() {
        let (ctx, runner) = AddonContext::recording();
        let (log, pin) = (test_log(), Pin::default());
        drop(PackageKit.install(&ctx, &target("htop", &pin, &log), &never(), &mut |_| {}));
        drop(PackageKit.update(&ctx, &target("htop", &pin, &log), &never(), &mut |_| {}));
        drop(PackageKit.uninstall(&ctx, &target("htop", &pin, &log), &never(), &mut |_| {}));
        let all: Vec<(String, Vec<String>)> = runs(&runner).into_iter().map(|(p, a, _)| (p, a)).collect();
        assert_eq!(
            all,
            [
                ("pkcon".to_string(), strings(&["--plain", "--noninteractive", "install", "--", "htop"])),
                ("pkcon".to_string(), strings(&["--plain", "--noninteractive", "update", "--", "htop"])),
                ("pkcon".to_string(), strings(&["--plain", "--noninteractive", "remove", "--", "htop"])),
            ]
        );
        let logged = runner.launches().iter().filter(|l| matches!(l, Launch::Run { output, .. } if *output == log)).count();
        assert_eq!(logged, 3, "each package's output goes to its log");
    }

    #[test]
    fn a_name_that_is_not_a_package_name_never_reaches_packagekit() {
        for id in ["-y", "--help", ".hidden", "foo;1.0;x86_64;fedora", "/tmp/evil.rpm", "evil.deb", "evil.rpm", "pkg-1.0-1-x86_64.pkg.tar.zst", "two words", ""] {
            let (ctx, runner) = AddonContext::recording();
            let (log, pin) = (test_log(), Pin { version: Some("1.0".into()), scope: None });
            let refused = Ran::NotStarted(format!("\"{id}\" is not a package name."));
            let mut said = Vec::new();
            assert_eq!(PackageKit.install(&ctx, &target(id, &pin, &log), &never(), &mut |l| said.push(l.to_string())), refused, "{id}");
            assert_eq!(PackageKit.update(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id}");
            assert_eq!(PackageKit.uninstall(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id}");
            assert!(runner.launches().is_empty(), "{id}: {:?}", runner.launches());
            assert!(said.is_empty(), "{id}: {said:?}");
        }
        for name in ["htop", "libc6", "g++", "python3.12", "lib32-glibc", "gtk+3.0", "font@x"] {
            assert!(valid_name(name), "{name}");
        }
    }

    #[test]
    fn a_version_pin_packagekit_cannot_apply_is_said_not_ignored() {
        let (ctx, runner) = AddonContext::recording();
        let pinned = Pin { version: Some("3.2.0".into()), ..Default::default() };
        let mut said = Vec::new();
        drop(PackageKit.install(&ctx, &target("htop", &pinned, &test_log()), &never(), &mut |l| said.push(l.to_string())));
        assert_eq!(said.first().map(String::as_str), Some("PackageKit installs the newest version its repositories have: the bundle's version 3.2.0 is not applied."));
        assert_eq!(runs(&runner).len(), 1, "it installs all the same");
    }

    #[test]
    fn exit_codes_are_classified_and_described() {
        assert_eq!(PackageKit.classify(0), ExitClass::Installed);
        assert_eq!(PackageKit.classify(5), ExitClass::Skipped);
        assert_eq!(PackageKit.classify(7), ExitClass::Failed);
        assert_eq!(PackageKit.describe(5), "there was nothing to do (exit code 5)");
        assert_eq!(PackageKit.describe(6), "PackageKit could not be reached (exit code 6)");
        assert_eq!(PackageKit.describe(7), "PackageKit could not do it or permission was not granted (exit code 7)");
        assert_eq!(PackageKit.describe(1), "exit code 1");
        assert_eq!(PackageKit.last_lines("Status:\tDownloading\nPercentage:\t40\nInstalling htop\n\nStatus:\tFinished\n", 1), "Installing htop");
    }
}
