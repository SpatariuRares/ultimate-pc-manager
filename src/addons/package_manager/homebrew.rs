//! Homebrew: the package source on macOS. It serves two catalogs, its
//! formulae ("formula") and its casks ("cask"); every command names the
//! kind with `--formula` or `--cask`, so a formula and a cask with the same
//! name are never mixed up. Homebrew never runs as root.

use std::sync::atomic::AtomicBool;

use crate::i18n::tf;
use crate::platform::{AddonContext, Ran};

use super::catalog::{ExitClass, Found, InstalledPackage, PackageSource, Target};
use super::installed::Package;
use super::readiness::Readiness;

/// Homebrew, run as `program` (located on the PC when `None`).
pub struct Homebrew {
    program: Option<&'static str>,
}

/// The catalog of Homebrew's formulae (command-line tools and libraries).
pub const FORMULA: &str = "formula";
/// The catalog of Homebrew's casks (apps).
pub const CASK: &str = "cask";
/// Homebrew's catalogs.
const CATALOGS: &[&str] = &[FORMULA, CASK];

/// Where Homebrew installs itself on Apple Silicon and on Intel Macs. An
/// app opened from the Finder does not have them in its `PATH`.
const PLACES: [&str; 2] = ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"];

/// What `brew search` prints, with exit code 1, when nothing matches.
const NOTHING_FOUND: &str = "No formulae or casks found";

impl Homebrew {
    /// Homebrew found where it installs itself (else in the `PATH`).
    pub const fn located() -> Homebrew {
        Homebrew { program: None }
    }

    /// Homebrew run as `program`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub const fn at(program: &'static str) -> Homebrew {
        Homebrew { program: Some(program) }
    }

    fn program(&self) -> String {
        match self.program {
            Some(p) => p.to_string(),
            None => PLACES.iter().find(|p| std::path::Path::new(p).is_file()).unwrap_or(&"brew").to_string(),
        }
    }

    /// Runs brew with `args`, its output in a temporary file. `Err`: it
    /// did not start. `None`: stopped.
    fn ask(&self, ctx: &AddonContext, args: &[&str], stop: &AtomicBool) -> Option<Result<(i32, String), String>> {
        match super::readiness::ask(ctx, &self.program(), args, stop, super::readiness::Locale::User)? {
            super::readiness::Answer::Exited(code, text) => Some(Ok((code, text))),
            super::readiness::Answer::NotStarted => Some(Err(tf("packageManager.source.didNotStart", &[("program", &"Homebrew")]))),
        }
    }

    /// Runs brew for a package, its output written to the package's log.
    fn run_package(&self, ctx: &AddonContext, verb: &str, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        ctx.run(&self.program(), &[verb, kind_flag(target.catalog), target.id], target.log, stop, on_line)
    }

    /// The search of one kind (`--formula` or `--cask`).
    fn search_kind(&self, ctx: &AddonContext, catalog: &'static str, query: &str, stop: &AtomicBool) -> Option<Result<Vec<Found>, String>> {
        Some(match self.ask(ctx, &["search", kind_flag(catalog), query], stop)? {
            Ok((0, text)) => Ok(parse_search(&text, catalog)),
            Ok((_, text)) if text.contains(NOTHING_FOUND) => Ok(Vec::new()),
            Ok((code, text)) => Err(tf("packageManager.source.searchFailed", &[("code", &code), ("output", &text.trim())])),
            Err(e) => Err(e),
        })
    }

    /// The installed formulae and casks, from `brew info --json=v2 --installed`.
    fn installed(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Result<Vec<Package>, String>> {
        Some(match self.ask(ctx, &["info", "--json=v2", "--installed"], stop)? {
            Ok((0, text)) => parse_installed(&text),
            Ok((code, text)) => Err(tf("packageManager.homebrew.listFailed", &[("code", &code), ("output", &text.trim())])),
            Err(e) => Err(e),
        })
    }
}

/// The flag naming the kind of a catalog's packages.
fn kind_flag(catalog: &str) -> &'static str {
    if catalog == CASK {
        "--cask"
    } else {
        "--formula"
    }
}

/// The version `brew --version` printed ("Homebrew 4.4.12" gives "4.4.12").
pub fn parse_version(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.trim().strip_prefix("Homebrew ")?.split_whitespace().next().map(String::from))
}

/// The names `brew search` printed, one per line (headings such as
/// "==> Formulae" and empty lines left out).
pub fn parse_search(text: &str, catalog: &str) -> Vec<Found> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("==>") && !l.contains(' '))
        .map(|name| Found { name: name.to_string(), id: name.to_string(), version: String::new(), catalog: catalog.to_string(), installed: false, remote: String::new() })
        .collect()
}

/// The packages of `brew info --json=v2 --installed`: formulae and casks
/// with the version installed and the newer one when it is outdated.
pub fn parse_installed(json: &str) -> Result<Vec<Package>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| tf("packageManager.homebrew.listUnreadable", &[("error", &e)]))?;
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    let mut out = Vec::new();
    for f in v["formulae"].as_array().into_iter().flatten() {
        let installed = f["installed"].as_array().and_then(|i| i.last()).map(|i| text(&i["version"])).unwrap_or_default();
        let outdated = f["outdated"].as_bool().unwrap_or(false);
        let available = if outdated { text(&f["versions"]["stable"]) } else { String::new() };
        out.push(Package { name: text(&f["name"]), id: text(&f["name"]), version: installed, available, catalog: FORMULA.into() });
    }
    for c in v["casks"].as_array().into_iter().flatten() {
        let name = c["name"].as_array().and_then(|n| n.first()).map(text).unwrap_or_else(|| text(&c["token"]));
        let outdated = c["outdated"].as_bool().unwrap_or(false);
        let available = if outdated { text(&c["version"]) } else { String::new() };
        out.push(Package { name, id: text(&c["token"]), version: text(&c["installed"]), available, catalog: CASK.into() });
    }
    Ok(out)
}

impl PackageSource for Homebrew {
    fn name(&self) -> &'static str {
        "Homebrew"
    }
    fn catalogs(&self) -> &'static [&'static str] {
        CATALOGS
    }
    fn needs_admin(&self, _id: &str) -> Option<bool> {
        // Homebrew refuses to run as root; a cask's installer asks itself.
        Some(false)
    }
    fn availability(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Readiness> {
        Some(match self.ask(ctx, &["--version"], stop)? {
            Ok((0, text)) => parse_version(&text).map_or(Readiness::HomebrewMissing, Readiness::HomebrewReady),
            _ => Readiness::HomebrewMissing,
        })
    }
    fn register(&self, _ctx: &AddonContext, _stop: &AtomicBool) -> Option<Result<(), String>> {
        // Nothing to register: a missing Homebrew is installed from its website.
        Some(Ok(()))
    }
    fn classify(&self, code: i32) -> ExitClass {
        if code == 0 {
            ExitClass::Installed
        } else {
            ExitClass::Failed
        }
    }
    fn describe(&self, code: i32) -> String {
        super::exit_code(code)
    }
    fn uninstall_needs_admin(&self, _code: i32) -> bool {
        false
    }
    fn join_names(&self, names: &[String]) -> String {
        crate::platform::winget::join_names(names)
    }
    fn last_lines(&self, output: &str, n: usize) -> String {
        // Download progress lines start with '#'.
        let lines: Vec<&str> = output.lines().map(str::trim_end).filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')).collect();
        lines[lines.len().saturating_sub(n)..].join("\n")
    }
    fn refresh_catalogs(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Result<(), String>> {
        Some(match self.ask(ctx, &["update"], stop)? {
            Ok((0, _)) => Ok(()),
            Ok((code, text)) => Err(tf("packageManager.homebrew.updateFailed", &[("code", &code), ("output", &text.trim())])),
            Err(e) => Err(e),
        })
    }
    fn inactive_catalogs(&self, _ctx: &AddonContext, _stop: &AtomicBool) -> Option<Vec<String>> {
        Some(Vec::new())
    }
    fn search(&self, ctx: &AddonContext, query: &str, _accept: bool, stop: &AtomicBool) -> Option<Result<Vec<Found>, String>> {
        let formulae = self.search_kind(ctx, FORMULA, query, stop)?;
        let casks = self.search_kind(ctx, CASK, query, stop)?;
        Some(formulae.and_then(|mut f| {
            f.extend(casks?);
            Ok(f)
        }))
    }
    fn list_packages(&self, ctx: &AddonContext, _accept: bool, stop: &AtomicBool) -> Option<Result<(Vec<Package>, usize), String>> {
        Some(self.installed(ctx, stop)?.map(|p| (p, 0)))
    }
    fn list_installed(&self, ctx: &AddonContext, _accept: bool, stop: &AtomicBool) -> Option<Result<Vec<InstalledPackage>, String>> {
        Some(self.installed(ctx, stop)?.map(|p| p.into_iter().map(|p| InstalledPackage { catalog: p.catalog, id: p.id, version: p.version }).collect()))
    }
    fn installed_version(&self, ctx: &AddonContext, catalog: &str, id: &str, _accept: bool, stop: &AtomicBool) -> Option<Option<String>> {
        match self.ask(ctx, &["list", "--versions", kind_flag(catalog), id], stop)? {
            // "<id> <version>…": the newest version kept is the last.
            Ok((0, text)) => Some(text.lines().find_map(|l| {
                let mut words = l.split_whitespace();
                (words.next()? == id).then(|| words.last().unwrap_or_default().to_string())
            })),
            // Exit code 1 and no output: it is not installed.
            Ok((1, text)) if text.trim().is_empty() => Some(None),
            _ => None,
        }
    }
    fn local_id(&self, _ctx: &AddonContext, _catalog: &str, _id: &str, _accept: bool, _stop: &AtomicBool) -> Option<String> {
        None
    }
    fn install(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        self.run_package(ctx, "install", target, stop, on_line)
    }
    fn update(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        self.run_package(ctx, "upgrade", target, stop, on_line)
    }
    fn uninstall(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        self.run_package(ctx, "uninstall", target, stop, on_line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Launch, When};

    const BREW: Homebrew = Homebrew::at("brew");

    fn never() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn without_homebrew_the_source_says_it_is_needed_in_the_availability_wording() {
        let (ctx, runner) = AddonContext::recording();
        let r = BREW.availability(&ctx, &never()).unwrap();
        assert_eq!(r, Readiness::HomebrewMissing);
        assert_eq!(r.headline(), "Not available on this system: needs Homebrew.");
        assert!(r.repair().is_some(), "offers to get Homebrew");
        assert_eq!(brew_lines(&runner), [vec!["--version"]]);
    }

    #[test]
    fn with_homebrew_the_source_is_ready_with_its_version() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("--version".into()), 0, "Homebrew 4.4.12\nHomebrew/homebrew-core (git revision 1a2b)\n");
        let r = BREW.availability(&ctx, &never()).unwrap();
        assert_eq!(r, Readiness::HomebrewReady("4.4.12".into()));
        assert_eq!(r.headline(), "Homebrew 4.4.12 is ready");
        assert_eq!(r.repair(), None);
    }

    #[test]
    fn a_search_asks_for_formulae_then_casks_and_marks_each_with_its_catalog() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("--formula".into()), 0, "==> Formulae\nripgrep\nripgrep-all\n");
        runner.prepare(When::Arg("--cask".into()), 1, "Error: No formulae or casks found for \"ripgrep\".\n");
        let found = BREW.search(&ctx, "ripgrep", true, &never()).unwrap().unwrap();
        assert_eq!(brew_lines(&runner), [vec!["search", "--formula", "ripgrep"], vec!["search", "--cask", "ripgrep"]]);
        let named: Vec<(&str, &str)> = found.iter().map(|f| (f.id.as_str(), f.catalog.as_str())).collect();
        assert_eq!(named, [("ripgrep", "formula"), ("ripgrep-all", "formula")]);
    }

    #[test]
    fn a_failing_search_says_why() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("--formula".into()), 1, "Error: network down\n");
        assert_eq!(BREW.search(&ctx, "jq", true, &never()), Some(Err("The search failed (exit code 1). Error: network down".into())));
    }

    const INSTALLED: &str = r#"{
        "formulae": [
            { "name": "git", "versions": { "stable": "2.47.1" }, "outdated": true, "installed": [ { "version": "2.46.0" } ] },
            { "name": "jq", "versions": { "stable": "1.7.1" }, "outdated": false, "installed": [ { "version": "1.7.1" } ] }
        ],
        "casks": [
            { "token": "firefox", "name": ["Mozilla Firefox"], "version": "133.0", "installed": "132.0", "outdated": true }
        ]
    }"#;

    #[test]
    fn the_installed_formulae_and_casks_are_listed_with_installed_and_available_versions() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("info".into()), 0, INSTALLED);
        let (packages, shortened) = BREW.list_packages(&ctx, true, &never()).unwrap().unwrap();
        assert_eq!(brew_lines(&runner), [vec!["info", "--json=v2", "--installed"]]);
        assert_eq!(shortened, 0);
        let rows: Vec<(&str, &str, &str, &str, &str)> =
            packages.iter().map(|p| (p.name.as_str(), p.id.as_str(), p.version.as_str(), p.available.as_str(), p.catalog.as_str())).collect();
        assert_eq!(
            rows,
            [
                ("git", "git", "2.46.0", "2.47.1", "formula"),
                ("jq", "jq", "1.7.1", "", "formula"),
                ("Mozilla Firefox", "firefox", "132.0", "133.0", "cask"),
            ]
        );
        assert!(packages[0].has_update() && !packages[1].has_update());
    }

    #[test]
    fn the_installed_version_comes_from_brew_list_and_a_missing_package_is_none() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, "firefox 132.0\n");
        runner.prepare(When::Nth(1), 1, "");
        assert_eq!(BREW.installed_version(&ctx, CASK, "firefox", true, &never()), Some(Some("132.0".into())));
        assert_eq!(BREW.installed_version(&ctx, FORMULA, "jq", true, &never()), Some(None));
        assert_eq!(brew_lines(&runner), [vec!["list", "--versions", "--cask", "firefox"], vec!["list", "--versions", "--formula", "jq"]]);
    }

    #[test]
    fn install_upgrade_and_uninstall_name_the_kind_and_write_the_log() {
        let (ctx, runner) = AddonContext::recording();
        let log = std::env::temp_dir().join("upcm-brew-test.log");
        let target = Target { catalog: CASK, id: "firefox", log: &log, accept_agreements: true, pin: &super::super::catalog::Pin::default() };
        let formula = Target { catalog: FORMULA, ..target.clone() };
        drop(BREW.install(&ctx, &formula, &never(), &mut |_| {}));
        drop(BREW.update(&ctx, &target, &never(), &mut |_| {}));
        drop(BREW.uninstall(&ctx, &target, &never(), &mut |_| {}));
        assert_eq!(
            brew_lines(&runner),
            [vec!["install", "--formula", "firefox"], vec!["upgrade", "--cask", "firefox"], vec!["uninstall", "--cask", "firefox"]]
        );
        assert!(runner.launches().iter().all(|l| matches!(l, Launch::Run { output, .. } if *output == log)), "the output is the package's log");
    }

    #[test]
    fn refreshing_the_catalogs_is_brew_update() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("update".into()), 0, "Already up-to-date.");
        assert_eq!(BREW.refresh_catalogs(&ctx, &never()), Some(Ok(())));
        assert_eq!(brew_lines(&runner), [vec!["update"]]);
    }

    #[test]
    fn exit_code_zero_is_the_only_success() {
        assert_eq!(BREW.classify(0), ExitClass::Installed);
        assert_eq!(BREW.classify(1), ExitClass::Failed);
        assert_eq!(BREW.describe(1), "exit code 1");
    }

    /// On this Mac, read-only: Homebrew is ready with a version and lists
    /// what it installed, or says it is missing. Nothing is installed.
    #[cfg(target_os = "macos")]
    #[test]
    fn real_mac_homebrew_is_ready_and_lists_its_packages_or_is_missing() {
        let ctx = AddonContext::system(crate::availability::Availability::this_system());
        let brew = Homebrew::located();
        match brew.availability(&ctx, &never()).unwrap() {
            Readiness::HomebrewReady(v) => {
                assert!(!v.is_empty());
                let (packages, _) = brew.list_packages(&ctx, true, &never()).unwrap().expect("brew info --installed runs");
                assert!(packages.iter().all(|p| p.catalog == FORMULA || p.catalog == CASK));
            }
            other => assert_eq!(other, Readiness::HomebrewMissing),
        }
    }

    /// The arguments of every brew run, in order.
    fn brew_lines(runner: &crate::platform::RecordingRunner) -> Vec<Vec<String>> {
        runner
            .launches()
            .into_iter()
            .map(|l| match l {
                Launch::Run { program, args, .. } if program == "brew" => args,
                other => panic!("expected only brew runs, got {other:?}"),
            })
            .collect()
    }
}
