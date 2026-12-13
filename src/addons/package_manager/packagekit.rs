//! PackageKit: the distribution's own packages (apt, dnf, zypper, pacman
//! and the others PackageKit serves) as a package source on Linux, with the
//! catalog name "packagekit" (PRD #181, native slice).
//!
//! It talks to the PackageKit daemon over the system D-Bus ([`bus`]), one
//! transaction per question or change, and keeps PackageKit's exact package
//! ids (`name;version;arch;data`) end to end. Every transaction is
//! interactive, so polkit asks the user for permission when a change needs
//! it; changes only take packages signed by keys the system already trusts;
//! a signing key or licence to accept, a refused permission or a removal
//! that would take other packages changes nothing and says so. A PC without
//! PackageKit has no native source: its searches and lists are empty, never
//! an error.

use std::io::Write;
use std::sync::atomic::AtomicBool;

use crate::i18n::{t as tr, tf};
use crate::platform::{AddonContext, Ran};

use super::catalog::{ExitClass, Found, InstalledPackage, PackageSource, Target};
use super::installed::Package;
use super::readiness::Readiness;

use bus::{filter, flag, Call, Event, Reply};

pub mod bus;

/// The catalog name PackageKit's packages carry.
pub const CATALOG: &str = "packagekit";
/// PackageKit's catalogs.
const CATALOGS: &[&str] = &[CATALOG];

/// PackageKit's `PkExitEnum` values the source reads; they are also the
/// exit codes a change reports, success being 0.
pub mod exit {
    pub const SUCCESS: u32 = 1;
    pub const FAILED: u32 = 2;
    pub const CANCELLED: u32 = 3;
    pub const KEY_REQUIRED: u32 = 4;
    pub const EULA_REQUIRED: u32 = 5;
    pub const NEED_UNTRUSTED: u32 = 8;
    /// Nothing to do (PackageKit's "skip transaction").
    pub const SKIP: u32 = 10;
}

/// PackageKit's `PkInfoEnum` values the source reads.
mod info {
    pub const INSTALLED: u32 = 1;
    pub const AVAILABLE: u32 = 2;
    pub const BLOCKED: u32 = 9;
    pub const REMOVING: u32 = 13;
}

/// PackageKit's `PkErrorEnum` values the source reads.
mod error {
    pub const PACKAGE_ALREADY_INSTALLED: u32 = 9;
    pub const NO_PACKAGES_TO_UPDATE: u32 = 27;
    pub const ALL_PACKAGES_ALREADY_INSTALLED: u32 = 41;
    pub const NOT_AUTHORIZED: u32 = 48;
}

/// PackageKit, over the system D-Bus.
pub struct PackageKit;

/// A package PackageKit named: what it is, and its id's parts.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Named {
    info: u32,
    id: String,
    name: String,
    version: String,
    arch: String,
    /// Its repository ("installed:", "manual:" and "auto:" left out).
    repo: String,
}

impl Named {
    fn of(info: u32, id: &str) -> Option<Named> {
        let parts: Vec<&str> = id.split(';').collect();
        if !valid_id(id) {
            return None;
        }
        let data = parts[3];
        let repo = ["installed:", "manual:", "auto:"].iter().find_map(|p| data.strip_prefix(p)).unwrap_or(data);
        let repo = if ["installed", "manual", "auto", "local"].contains(&repo) { "" } else { repo };
        Some(Named { info, id: id.into(), name: parts[0].into(), version: parts[1].into(), arch: parts[2].into(), repo: repo.into() })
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

/// Whether `id` is a PackageKit package id: `name;version;arch;data` (a
/// fifth part, PackageKit 2's origin, allowed), its name a [`valid_name`],
/// its version not empty, no part holding a control character or a space.
pub fn valid_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split(';').collect();
    (4..=5).contains(&parts.len())
        && valid_name(parts[0])
        && !parts[1].is_empty()
        && parts[1].chars().all(|c| c.is_ascii_alphanumeric() || ".:~+_-^".contains(c))
        && parts[2].chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && parts[3..].iter().all(|p| !p.chars().any(|c| c.is_control() || c.is_whitespace()))
}

/// The refusal of something that is neither a package id nor a name.
fn not_a_package(id: &str) -> Ran {
    Ran::NotStarted(tf("packageManager.packageKit.notAName", &[("id", &id)]))
}

impl PackageKit {
    /// Asks `call` (a question: nothing changes). An empty answer on a PC
    /// without PackageKit; `Err` with PackageKit's words when it failed,
    /// `what` naming the question. `None`: stopped.
    fn ask(ctx: &AddonContext, call: Call, what: &str, stop: &AtomicBool) -> Option<Result<Vec<Named>, String>> {
        let (mut packages, mut errors) = (Vec::new(), Vec::new());
        let reply = bus::system().transaction(ctx, &call, stop, &mut |event| match event {
            Event::Package { info, id, .. } => packages.extend(Named::of(info, &id)),
            Event::Error { details, .. } => errors.push(details),
            _ => {}
        });
        Some(match reply {
            Reply::Stopped => return None,
            Reply::Absent => Ok(Vec::new()),
            Reply::Finished(exit::SUCCESS) => Ok(packages),
            Reply::Finished(code) if errors.is_empty() => Err(tf("packageManager.packageKit.ended", &[("what", &what), ("code", &code)])),
            Reply::Finished(_) => Err(tf("packageManager.packageKit.why", &[("what", &what), ("why", &errors.join(" "))])),
            Reply::Refused(why) | Reply::Failed(why) => Err(tf("packageManager.packageKit.why", &[("what", &what), ("why", &why)])),
        })
    }

    /// The installed applications.
    fn installed(ctx: &AddonContext, stop: &AtomicBool) -> Option<Result<Vec<Named>, String>> {
        let found = Self::ask(ctx, Call::GetPackages { filter: filter::INSTALLED | filter::APPLICATION }, tr("packageManager.packageKit.listFailed"), stop)?;
        Some(found.map(|all| all.into_iter().filter(|p| p.info == info::INSTALLED).collect()))
    }

    /// The available updates (blocked ones left out).
    fn updates(ctx: &AddonContext, stop: &AtomicBool) -> Option<Result<Vec<Named>, String>> {
        let found = Self::ask(ctx, Call::GetUpdates { filter: filter::NONE }, tr("packageManager.packageKit.updatesFailed"), stop)?;
        Some(found.map(|all| all.into_iter().filter(|p| p.info != info::BLOCKED).collect()))
    }

    /// Runs the change `call`, each package it touches and each error
    /// written to the log and given to `on_line`; never answers a signing
    /// key or licence on the user's behalf. Its exit code: 0 done, else a
    /// [`exit`] value.
    fn change(ctx: &AddonContext, call: Call, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        let mut log = std::fs::File::create(target.log).ok();
        let mut say = |line: &str| {
            if let Some(file) = log.as_mut() {
                let _ = writeln!(file, "{line}");
            }
            on_line(line);
        };
        let (mut confirm, mut errors) = (None, Vec::new());
        let reply = bus::system().transaction(ctx, &call, stop, &mut |event| match event {
            Event::Package { info, id, .. } => {
                if let (Some(p), Some(doing)) = (Named::of(info, &id), doing(info)) {
                    say(&format!("{doing} {} {} ({})", p.name, p.version, p.arch));
                }
            }
            Event::Error { code, details } => {
                say(&details);
                errors.push(code);
            }
            Event::RepoSignatureRequired { repo, .. } => {
                say(&format!("The signing key of the repository {repo} must be accepted first."));
                confirm = Some(exit::KEY_REQUIRED);
            }
            Event::EulaRequired { id } => {
                say(&format!("The licence of {} must be accepted first.", id.split(';').next().unwrap_or_default()));
                confirm = Some(exit::EULA_REQUIRED);
            }
        });
        let code = match reply {
            Reply::Stopped => return Ran::Stopped,
            Reply::Absent => return Ran::NotStarted(tf("packageManager.source.notInstalled", &[("name", &"PackageKit")])),
            Reply::Refused(why) => {
                say(&why);
                exit::CANCELLED
            }
            Reply::Failed(why) => {
                say(&why);
                exit::FAILED
            }
            Reply::Finished(exit::SUCCESS) => return Ran::Exited(0),
            Reply::Finished(code) => match confirm {
                Some(asked) => asked,
                None if errors.contains(&error::NOT_AUTHORIZED) => exit::CANCELLED,
                None if errors.iter().any(|e| [error::PACKAGE_ALREADY_INSTALLED, error::ALL_PACKAGES_ALREADY_INSTALLED, error::NO_PACKAGES_TO_UPDATE].contains(e)) => exit::SKIP,
                None if [exit::CANCELLED, exit::KEY_REQUIRED, exit::EULA_REQUIRED, exit::NEED_UNTRUSTED, exit::SKIP].contains(&code) => code,
                None => exit::FAILED,
            },
        };
        Ran::Exited(code as i32)
    }

    /// The installed package `id` names (an id, or a bare name), as an id.
    /// `Err`: why it cannot be acted on.
    fn installed_id(ctx: &AddonContext, id: &str, stop: &AtomicBool) -> Option<Result<String, Ran>> {
        if valid_id(id) {
            return Some(Ok(id.to_string()));
        }
        let found = Self::ask(ctx, Call::Resolve { filter: filter::INSTALLED, names: vec![id.to_string()] }, tr("packageManager.packageKit.notFound"), stop)?;
        Some(match found {
            Ok(found) => found.into_iter().find(|p| p.info == info::INSTALLED && p.name == id).map(|p| p.id).ok_or_else(|| Ran::NotStarted(tf("packageManager.source.notInstalled", &[("name", &id)]))),
            Err(why) => Err(Ran::NotStarted(why)),
        })
    }
}

/// The word a change's package line starts with (`PkInfoEnum`).
fn doing(info: u32) -> Option<&'static str> {
    Some(match info {
        10 => "Downloading",
        11 => "Updating",
        12 => "Installing",
        13 => "Removing",
        14 => "Cleaning up",
        15 => "Replacing",
        19 => "Reinstalling",
        20 => "Downgrading",
        _ => return None,
    })
}

/// The last `n` lines worth showing.
fn last_lines(output: &str, n: usize) -> String {
    let lines: Vec<&str> = output.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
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
        Some(bus::system().version(ctx, stop)?.map_or(Readiness::PackageKitMissing, Readiness::PackageKitReady))
    }
    fn register(&self, _ctx: &AddonContext, _stop: &AtomicBool) -> Option<Result<(), String>> {
        Some(Ok(()))
    }
    fn classify(&self, code: i32) -> ExitClass {
        match u32::try_from(code) {
            Ok(0) => ExitClass::Installed,
            Ok(exit::SKIP) => ExitClass::Skipped,
            Ok(exit::CANCELLED | exit::KEY_REQUIRED | exit::EULA_REQUIRED | exit::NEED_UNTRUSTED) => ExitClass::Cancelled,
            _ => ExitClass::Failed,
        }
    }
    fn describe(&self, code: i32) -> String {
        match u32::try_from(code) {
            Ok(exit::SKIP) => tf("packageManager.packageKit.nothingToDo", &[("code", &code)]),
            Ok(exit::CANCELLED) => tf("packageManager.packageKit.cancelled", &[("code", &code)]),
            Ok(exit::KEY_REQUIRED | exit::EULA_REQUIRED) => tf("packageManager.packageKit.needsConfirmation", &[("code", &code)]),
            Ok(exit::NEED_UNTRUSTED) => tf("packageManager.packageKit.untrusted", &[("code", &code)]),
            Ok(exit::FAILED) => tf("packageManager.packageKit.failed", &[("code", &code)]),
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
        last_lines(output, n)
    }
    fn refresh_catalogs(&self, _ctx: &AddonContext, _stop: &AtomicBool) -> Option<Result<(), String>> {
        // The system refreshes PackageKit's lists itself.
        Some(Ok(()))
    }
    fn inactive_catalogs(&self, _ctx: &AddonContext, _stop: &AtomicBool) -> Option<Vec<String>> {
        Some(Vec::new())
    }
    fn search(&self, ctx: &AddonContext, query: &str, _accept: bool, stop: &AtomicBool) -> Option<Result<Vec<Found>, String>> {
        let call = Call::SearchNames { filter: filter::NEWEST | filter::ARCH, query: query.to_string() };
        let found = Self::ask(ctx, call, tr("packageManager.packageKit.searchFailed"), stop)?;
        Some(found.map(|found| {
            let mut kept: Vec<Found> = Vec::new();
            for p in found.into_iter().filter(|p| p.info == info::INSTALLED || p.info == info::AVAILABLE) {
                if !kept.iter().any(|k| k.id == p.id) {
                    kept.push(Found { installed: p.info == info::INSTALLED, name: p.name, id: p.id, version: p.version, catalog: CATALOG.into(), remote: p.repo });
                }
            }
            kept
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
        let updates = Self::updates(ctx, stop)?.unwrap_or_default();
        let packages = apps
            .into_iter()
            .map(|a| {
                let available = updates.iter().find(|u| u.name == a.name && u.arch == a.arch).map(|u| u.version.clone()).unwrap_or_default();
                Package { name: a.name, id: a.id, version: a.version, available, catalog: CATALOG.into() }
            })
            .collect();
        Some(Ok((packages, 0)))
    }
    fn list_installed(&self, ctx: &AddonContext, _accept: bool, stop: &AtomicBool) -> Option<Result<Vec<InstalledPackage>, String>> {
        // By name: a bundle's entry installs the newest version on another PC.
        Some(Self::installed(ctx, stop)?.map(|apps| apps.into_iter().map(|a| InstalledPackage { catalog: CATALOG.into(), id: a.name, version: a.version }).collect()))
    }
    fn installed_version(&self, ctx: &AddonContext, _catalog: &str, id: &str, _accept: bool, stop: &AtomicBool) -> Option<Option<String>> {
        let name = id.split(';').next().unwrap_or_default();
        if !valid_name(name) {
            return Some(None);
        }
        match Self::ask(ctx, Call::Resolve { filter: filter::INSTALLED, names: vec![name.to_string()] }, tr("packageManager.packageKit.notFound"), stop)? {
            Ok(found) => Some(found.into_iter().find(|p| p.info == info::INSTALLED && p.name == name).map(|p| p.version)),
            Err(_) => None,
        }
    }
    fn local_id(&self, _ctx: &AddonContext, _catalog: &str, _id: &str, _accept: bool, _stop: &AtomicBool) -> Option<String> {
        None
    }
    fn install(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        let id = if valid_id(target.id) {
            target.id.to_string()
        } else if valid_name(target.id) {
            // A bundle's entry names the package: its newest available one.
            let call = Call::Resolve { filter: filter::NOT_INSTALLED | filter::NEWEST | filter::ARCH, names: vec![target.id.to_string()] };
            match Self::ask(ctx, call, tr("packageManager.packageKit.notFound"), stop) {
                None => return Ran::Stopped,
                Some(Err(why)) => return Ran::NotStarted(why),
                Some(Ok(found)) => match found.into_iter().find(|p| p.info == info::AVAILABLE && p.name == target.id) {
                    Some(p) => p.id,
                    None => return Ran::NotStarted(tf("packageManager.packageKit.notInRepos", &[("id", &target.id)])),
                },
            }
        } else {
            return not_a_package(target.id);
        };
        if let Some(version) = &target.pin.version {
            on_line(&format!("PackageKit installs the version its repositories have: the bundle's version {version} is not applied."));
        }
        Self::change(ctx, Call::InstallPackages { flags: flag::ONLY_TRUSTED, ids: vec![id] }, target, stop, on_line)
    }
    fn update(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        if !valid_id(target.id) && !valid_name(target.id) {
            return not_a_package(target.id);
        }
        let installed = Named::of(info::INSTALLED, target.id);
        let name = target.id.split(';').next().unwrap_or_default();
        let updates = match Self::updates(ctx, stop) {
            None => return Ran::Stopped,
            Some(Err(why)) => return Ran::NotStarted(why),
            Some(Ok(updates)) => updates,
        };
        let same = |u: &&Named| u.name == name && installed.as_ref().is_none_or(|i| i.arch == u.arch);
        let Some(update) = updates.iter().find(same) else { return Ran::Exited(exit::SKIP as i32) };
        Self::change(ctx, Call::UpdatePackages { flags: flag::ONLY_TRUSTED, ids: vec![update.id.clone()] }, target, stop, on_line)
    }
    fn uninstall(&self, ctx: &AddonContext, target: &Target, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        if !valid_id(target.id) && !valid_name(target.id) {
            return not_a_package(target.id);
        }
        let id = match Self::installed_id(ctx, target.id, stop) {
            None => return Ran::Stopped,
            Some(Err(ran)) => return ran,
            Some(Ok(id)) => id,
        };
        // What the removal would take with it, changing nothing.
        let simulate = Call::RemovePackages { flags: flag::ONLY_TRUSTED | flag::SIMULATE, ids: vec![id.clone()], allow_deps: true, autoremove: false };
        let name = id.split(';').next().unwrap_or_default().to_string();
        match Self::ask(ctx, simulate, tr("packageManager.packageKit.removalFailed"), stop) {
            None => return Ran::Stopped,
            Some(Ok(found)) => {
                let mut others: Vec<String> = found.into_iter().filter(|p| p.info == info::REMOVING && p.name != name).map(|p| p.name).collect();
                others.dedup();
                if !others.is_empty() {
                    return Ran::NotStarted(tf("packageManager.source.dependents", &[("names", &crate::platform::winget::join_names(&others))]));
                }
            }
            // The removal itself never takes other packages either.
            Some(Err(_)) => {}
        }
        Self::change(ctx, Call::RemovePackages { flags: flag::ONLY_TRUSTED, ids: vec![id], allow_deps: false, autoremove: false }, target, stop, on_line)
    }
}

#[cfg(test)]
mod tests {
    use super::super::catalog::Pin;
    use super::bus::recorded::PROGRAM;
    use super::*;
    use crate::platform::{Launch, When};

    fn never() -> AtomicBool {
        AtomicBool::new(false)
    }

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    /// The words of every recorded transaction, in order (each also ran in
    /// the fixed locale and named PackageKit's service).
    fn calls(runner: &crate::platform::RecordingRunner) -> Vec<Vec<String>> {
        runner
            .launches()
            .into_iter()
            .map(|l| match l {
                Launch::Run { program, args, untranslated, .. } => {
                    assert_eq!((program.as_str(), untranslated), (PROGRAM, true));
                    args
                }
                other => panic!("expected only transactions, got {other:?}"),
            })
            .collect()
    }

    /// A call's words: the method, the hints every transaction gets, then
    /// the rest.
    fn call(method: &str, rest: &[&str]) -> Vec<String> {
        let mut words = strings(&[method, "hints=interactive=true,locale=C"]);
        words.extend(strings(rest));
        words
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("upcm-packagekit-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("package.log")
    }

    fn target<'a>(id: &'a str, pin: &'a Pin, log: &'a std::path::Path) -> Target<'a> {
        Target { catalog: CATALOG, id, log, accept_agreements: true, pin }
    }

    /// A Package signal line of the recorded bus.
    fn package(info: u32, id: &str, summary: &str) -> String {
        format!("Package\t{info}\t{id}\t{summary}\n")
    }

    const INSTALLED: u32 = 1;
    const AVAILABLE: u32 = 2;
    const LOW: u32 = 3;
    const NORMAL: u32 = 5;
    const BUGFIX: u32 = 6;
    const BLOCKED: u32 = 9;
    const REMOVING: u32 = 13;

    #[test]
    fn a_search_keeps_each_packages_exact_id_and_marks_its_source_and_repository() {
        let (ctx, runner) = AddonContext::recording();
        let found = [
            package(INSTALLED, "gcc-13;13.2.0-25ubuntu1;amd64;installed:ubuntu-noble-main", "GNU C compiler"),
            package(AVAILABLE, "openjdk-17-jre;17.0.13+11-2;amd64;ubuntu-noble-updates", "OpenJDK Java runtime"),
            package(AVAILABLE, "llvm-17;1:17.0.6-9;amd64;ubuntu-noble-main", "Modular compiler"),
            package(AVAILABLE, "libgtk-3-0;3.24.41-4;amd64;ubuntu-noble-main", "GTK graphical user interface library"),
            package(AVAILABLE, "java-17-openjdk;1:17.0.13.0.11-3.fc41;x86_64;updates", "OpenJDK 17 Runtime Environment"),
            "Finished\t1\n".to_string(),
        ]
        .concat();
        runner.prepare(When::Arg("SearchNames".into()), 0, &found);
        let found = PackageKit.search(&ctx, "-17 x", true, &never()).unwrap().unwrap();
        assert_eq!(calls(&runner), [call("SearchNames", &["filter=newest,arch", "--", "-17 x"])]);
        let rows: Vec<(&str, &str, &str, &str, bool)> = found.iter().map(|f| (f.name.as_str(), f.id.as_str(), f.version.as_str(), f.remote.as_str(), f.installed)).collect();
        assert_eq!(
            rows,
            [
                ("gcc-13", "gcc-13;13.2.0-25ubuntu1;amd64;installed:ubuntu-noble-main", "13.2.0-25ubuntu1", "ubuntu-noble-main", true),
                ("openjdk-17-jre", "openjdk-17-jre;17.0.13+11-2;amd64;ubuntu-noble-updates", "17.0.13+11-2", "ubuntu-noble-updates", false),
                ("llvm-17", "llvm-17;1:17.0.6-9;amd64;ubuntu-noble-main", "1:17.0.6-9", "ubuntu-noble-main", false),
                ("libgtk-3-0", "libgtk-3-0;3.24.41-4;amd64;ubuntu-noble-main", "3.24.41-4", "ubuntu-noble-main", false),
                ("java-17-openjdk", "java-17-openjdk;1:17.0.13.0.11-3.fc41;x86_64;updates", "1:17.0.13.0.11-3.fc41", "updates", false),
            ]
        );
        assert!(found.iter().all(|f| f.catalog == "packagekit"));
        assert_eq!(found[1].origin(), "packagekit \u{b7} ubuntu-noble-updates");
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
        runner.prepare(When::Arg("Version".into()), 0, "1.2.8\n");
        let r = PackageKit.availability(&ctx, &never()).unwrap();
        assert_eq!(r, Readiness::PackageKitReady("1.2.8".into()));
        assert_eq!(r.headline(), "PackageKit 1.2.8 is ready");
        assert!(r.is_ready());
    }

    #[test]
    fn a_failing_search_gives_the_daemons_words() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("SearchNames".into()), 0, "ErrorCode\t18\tThe package cache is not present\nFinished\t2\n");
        assert_eq!(PackageKit.search(&ctx, "vim", true, &never()), Some(Err("The search failed: The package cache is not present".into())));
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("SearchNames".into()), 1, "org.freedesktop.DBus.Error.Timeout: no reply");
        assert_eq!(PackageKit.search(&ctx, "vim", true, &never()), Some(Err("The search failed: org.freedesktop.DBus.Error.Timeout: no reply".into())));
    }

    #[test]
    fn the_installed_applications_are_listed_with_every_kind_of_update_but_blocked_ones() {
        let (ctx, runner) = AddonContext::recording();
        let installed = [
            package(INSTALLED, "firefox;133.0-1.fc41;x86_64;installed:updates", "Web browser"),
            package(INSTALLED, "gimp;2:2.10.38-3.fc41;x86_64;installed:fedora", "Image editor"),
            package(INSTALLED, "gcc-13;13.2.0-25;x86_64;installed:fedora", "Compiler"),
            package(INSTALLED, "vlc;1:3.0.21-1.fc41;x86_64;installed:rpmfusion", "Media player"),
        ]
        .concat();
        runner.prepare(When::Arg("GetPackages".into()), 0, &installed);
        let updates = [
            package(NORMAL, "firefox;134.0-1.fc41;x86_64;updates", ""),
            package(LOW, "gimp;2:2.10.38-4.fc41;x86_64;updates", ""),
            package(BUGFIX, "gcc-13;13.2.0-26;x86_64;updates", ""),
            package(BLOCKED, "vlc;1:3.0.22-1.fc41;x86_64;rpmfusion", ""),
        ]
        .concat();
        runner.prepare(When::Arg("GetUpdates".into()), 0, &updates);
        let (packages, shortened) = PackageKit.list_packages(&ctx, true, &never()).unwrap().unwrap();
        assert_eq!(calls(&runner), [call("GetPackages", &["filter=installed,application", "--"]), call("GetUpdates", &["filter=none", "--"])]);
        assert_eq!(shortened, 0);
        let rows: Vec<(&str, &str, &str, &str)> = packages.iter().map(|p| (p.name.as_str(), p.version.as_str(), p.available.as_str(), p.catalog.as_str())).collect();
        assert_eq!(
            rows,
            [
                ("firefox", "133.0-1.fc41", "134.0-1.fc41", "packagekit"),
                ("gimp", "2:2.10.38-3.fc41", "2:2.10.38-4.fc41", "packagekit"),
                ("gcc-13", "13.2.0-25", "13.2.0-26", "packagekit"),
                ("vlc", "1:3.0.21-1.fc41", "", "packagekit"),
            ]
        );
        assert_eq!(packages[0].id, "firefox;133.0-1.fc41;x86_64;installed:updates");
    }

    #[test]
    fn the_installed_list_for_bundles_names_packages_portably_and_a_failing_one_says_why() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("GetPackages".into()), 0, &package(INSTALLED, "libgtk-3-0;3.24.41-4;amd64;installed:ubuntu-noble-main", ""));
        assert_eq!(PackageKit.list_installed(&ctx, true, &never()), Some(Ok(vec![InstalledPackage { catalog: CATALOG.into(), id: "libgtk-3-0".into(), version: "3.24.41-4".into() }])));
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("GetPackages".into()), 0, "ErrorCode\t4\tbackend crashed\nFinished\t2\n");
        assert_eq!(PackageKit.list_installed(&ctx, true, &never()), Some(Err("PackageKit could not list the installed packages: backend crashed".into())));
    }

    #[test]
    fn the_installed_version_is_resolved_by_name_from_an_id_or_a_name() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, &package(INSTALLED, "llvm-17;1:17.0.6-9;amd64;installed:ubuntu-noble-main", ""));
        runner.prepare(When::Nth(1), 0, "Finished\t1\n");
        assert_eq!(PackageKit.installed_version(&ctx, CATALOG, "llvm-17;1:17.0.6-9;amd64;ubuntu-noble-main", true, &never()), Some(Some("1:17.0.6-9".into())));
        assert_eq!(PackageKit.installed_version(&ctx, CATALOG, "inkscape", true, &never()), Some(None));
        assert_eq!(calls(&runner)[0], call("Resolve", &["filter=installed", "--", "llvm-17"]));
    }

    #[test]
    fn an_install_names_the_exact_package_only_trusted_and_logs_what_packagekit_did() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("InstallPackages".into()), 0, &[package(12, "gcc-13;13.2.0-25;amd64;ubuntu-noble-main", ""), "Finished\t1\n".into()].concat());
        let (log, pin) = (scratch("install"), Pin::default());
        let mut said = Vec::new();
        let ran = PackageKit.install(&ctx, &target("gcc-13;13.2.0-25;amd64;ubuntu-noble-main", &pin, &log), &never(), &mut |l| said.push(l.to_string()));
        assert_eq!(ran, Ran::Exited(0));
        assert_eq!(calls(&runner), [call("InstallPackages", &["flags=only-trusted", "--", "gcc-13;13.2.0-25;amd64;ubuntu-noble-main"])]);
        assert_eq!(said, ["Installing gcc-13 13.2.0-25 (amd64)"]);
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "Installing gcc-13 13.2.0-25 (amd64)\n");
        assert_eq!(PackageKit.classify(0), ExitClass::Installed);
    }

    #[test]
    fn a_bundles_package_name_is_resolved_to_the_newest_available_package_first() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, &package(AVAILABLE, "openjdk-17-jre;17.0.13+11-2;amd64;ubuntu-noble-updates", ""));
        runner.prepare(When::Nth(1), 0, "Finished\t1\n");
        let (log, pin) = (scratch("bundle"), Pin::default());
        assert_eq!(PackageKit.install(&ctx, &target("openjdk-17-jre", &pin, &log), &never(), &mut |_| {}), Ran::Exited(0));
        assert_eq!(
            calls(&runner),
            [
                call("Resolve", &["filter=not-installed,newest,arch", "--", "openjdk-17-jre"]),
                call("InstallPackages", &["flags=only-trusted", "--", "openjdk-17-jre;17.0.13+11-2;amd64;ubuntu-noble-updates"]),
            ]
        );
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, "Finished\t1\n");
        assert_eq!(PackageKit.install(&ctx, &target("nosuchpackage", &pin, &log), &never(), &mut |_| {}), Ran::NotStarted("nosuchpackage is not in your distribution's repositories.".into()));
        assert_eq!(calls(&runner).len(), 1);
    }

    #[test]
    fn an_update_installs_the_update_of_the_same_package_and_architecture() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(
            When::Nth(0),
            0,
            &[package(BUGFIX, "gcc-13;13.2.0-26;i386;updates", ""), package(LOW, "gcc-13;13.2.0-26;amd64;updates", ""), package(NORMAL, "gcc;4:13.2.0-7;amd64;updates", "")].concat(),
        );
        runner.prepare(When::Nth(1), 0, "Finished\t1\n");
        let (log, pin) = (scratch("update"), Pin::default());
        assert_eq!(PackageKit.update(&ctx, &target("gcc-13;13.2.0-25;amd64;installed:ubuntu-noble-main", &pin, &log), &never(), &mut |_| {}), Ran::Exited(0));
        assert_eq!(calls(&runner), [call("GetUpdates", &["filter=none", "--"]), call("UpdatePackages", &["flags=only-trusted", "--", "gcc-13;13.2.0-26;amd64;updates"])]);
        // No update for it: nothing to do.
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, "Finished\t1\n");
        let ran = PackageKit.update(&ctx, &target("gcc-13;13.2.0-25;amd64;installed:ubuntu-noble-main", &pin, &log), &never(), &mut |_| {});
        assert_eq!(ran, Ran::Exited(10));
        assert_eq!(PackageKit.classify(10), ExitClass::Skipped);
        assert_eq!(PackageKit.describe(10), "there was nothing to do (exit code 10)");
        assert_eq!(calls(&runner).len(), 1);
    }

    #[test]
    fn a_removal_is_simulated_first_and_never_takes_other_packages_with_it() {
        let id = "libgtk-3-0;3.24.41-4;amd64;installed:ubuntu-noble-main";
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, &[package(REMOVING, id, ""), "Finished\t1\n".into()].concat());
        runner.prepare(When::Nth(1), 0, "Finished\t1\n");
        let (log, pin) = (scratch("remove"), Pin::default());
        assert_eq!(PackageKit.uninstall(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), Ran::Exited(0));
        assert_eq!(
            calls(&runner),
            [
                call("RemovePackages", &["flags=only-trusted,simulate", "allow_deps=true", "autoremove=false", "--", id]),
                call("RemovePackages", &["flags=only-trusted", "allow_deps=false", "autoremove=false", "--", id]),
            ]
        );
        // Packages depend on it: they are named, and nothing is removed.
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(
            When::Nth(0),
            0,
            &[package(REMOVING, id, ""), package(REMOVING, "gimp;2.10.36-3;amd64;installed:ubuntu-noble-main", ""), package(REMOVING, "inkscape;1.2.2-2;amd64;installed:ubuntu-noble-main", "")].concat(),
        );
        let ran = PackageKit.uninstall(&ctx, &target(id, &pin, &log), &never(), &mut |_| {});
        assert_eq!(ran, Ran::NotStarted("other packages depend on it: gimp and inkscape. Nothing was changed.".into()));
        assert_eq!(calls(&runner).len(), 1, "only the simulation ran");
    }

    #[test]
    fn a_refused_or_dismissed_permission_changed_nothing() {
        let (log, pin) = (scratch("refused"), Pin::default());
        let id = "gcc-13;13.2.0-25;amd64;ubuntu-noble-main";
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, "ErrorCode\t48\tFailed to obtain authentication.\nFinished\t2\n");
        assert_eq!(PackageKit.install(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), Ran::Exited(3));
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 1, "refused: org.freedesktop.PackageKit.Transaction.RefusedByPolicy");
        assert_eq!(PackageKit.install(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), Ran::Exited(3));
        assert_eq!(PackageKit.classify(3), ExitClass::Cancelled);
        assert_eq!(PackageKit.describe(3), "permission was not given, nothing was changed (exit code 3)");
    }

    #[test]
    fn a_signing_key_or_licence_to_accept_is_never_answered_and_changes_nothing() {
        let (log, pin) = (scratch("confirm"), Pin::default());
        let id = "steam;1:1.0.0.81-2;i386;multiverse";
        for (signal, code) in [("RepoSignatureRequired\tsteam;1:1.0.0.81-2;i386;multiverse\tmultiverse\nFinished\t4\n", 4), ("EulaRequired\tsteam;1:1.0.0.81-2;i386;multiverse\nFinished\t5\n", 5)] {
            let (ctx, runner) = AddonContext::recording();
            runner.prepare(When::Nth(0), 0, signal);
            assert_eq!(PackageKit.install(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), Ran::Exited(code));
            assert_eq!(calls(&runner).len(), 1, "nothing is accepted on the user's behalf");
            assert_eq!(PackageKit.classify(code), ExitClass::Cancelled);
            assert_eq!(PackageKit.describe(code), format!("needs your confirmation in the system's software tool, nothing was changed (exit code {code})"));
        }
    }

    #[test]
    fn another_failure_gives_the_daemons_message() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, "ErrorCode\t13\tpackage libfoo-2 conflicts with libfoo-1\nFinished\t2\n");
        let (log, pin) = (scratch("failed"), Pin::default());
        let mut said = Vec::new();
        let ran = PackageKit.install(&ctx, &target("libfoo-2;2.0-1;amd64;main", &pin, &log), &never(), &mut |l| said.push(l.to_string()));
        assert_eq!(ran, Ran::Exited(2));
        assert_eq!(said, ["package libfoo-2 conflicts with libfoo-1"]);
        assert_eq!(PackageKit.classify(2), ExitClass::Failed);
        assert_eq!(PackageKit.describe(2), "PackageKit could not do it (exit code 2)");
        assert_eq!(PackageKit.last_lines("Installing a 1 (x)\npackage libfoo-2 conflicts with libfoo-1\n", 1), "package libfoo-2 conflicts with libfoo-1");
    }

    #[test]
    fn an_id_or_name_packagekit_cannot_take_never_reaches_it() {
        for id in ["-y", ".hidden", "/tmp/evil.rpm", "evil.deb", "two words", "", "a;b", "gcc;1.0;amd64;main\n", "gcc;;amd64;main", "-gcc;1.0;amd64;main", "gcc;1.0;amd64;main;extra;more"] {
            let (ctx, runner) = AddonContext::recording();
            let (log, pin) = (scratch("invalid"), Pin { version: Some("1.0".into()), scope: None });
            let refused = Ran::NotStarted(format!("\"{id}\" is not a package of your distribution."));
            assert_eq!(PackageKit.install(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id:?}");
            assert_eq!(PackageKit.update(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id:?}");
            assert_eq!(PackageKit.uninstall(&ctx, &target(id, &pin, &log), &never(), &mut |_| {}), refused, "{id:?}");
            assert!(runner.launches().is_empty(), "{id:?}: {:?}", runner.launches());
        }
        for name in ["htop", "gcc-13", "g++", "python3.12", "lib32-glibc", "libgtk-3-0", "font@x"] {
            assert!(valid_name(name), "{name}");
        }
    }

    #[test]
    fn a_version_pin_packagekit_cannot_apply_is_said_not_ignored() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(0), 0, "Finished\t1\n");
        let pinned = Pin { version: Some("3.2.0".into()), ..Default::default() };
        let mut said = Vec::new();
        drop(PackageKit.install(&ctx, &target("htop;3.3.0-4;amd64;main", &pinned, &scratch("pin")), &never(), &mut |l| said.push(l.to_string())));
        assert_eq!(said.first().map(String::as_str), Some("PackageKit installs the version its repositories have: the bundle's version 3.2.0 is not applied."));
        assert_eq!(calls(&runner).len(), 1, "it installs all the same");
    }
}
