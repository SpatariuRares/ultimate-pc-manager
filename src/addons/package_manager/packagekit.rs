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
mod tests;
