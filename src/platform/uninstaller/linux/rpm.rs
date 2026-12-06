//! The rpm database's packages are removed and updated by its installed
//! front end: dnf when present (Fedora, RHEL 8 and later), else yum (RHEL
//! and CentOS 7), else zypper (openSUSE). Which one is installed is told
//! by the folders only root writes, for the rows, the jobs and the update
//! check alike.

use std::sync::atomic::AtomicBool;

use super::super::PackageWork;
use super::{refuse_dependents, root_program};
use crate::addons::package_manager::readiness::run_reading_untranslated;
use crate::fs_root::FsRoot;
use crate::platform::{AddonContext, Ran};

/// The rpm database's front end on this PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrontEnd {
    Dnf,
    Yum,
    Zypper,
}

impl FrontEnd {
    /// The front end installed under `root`, by its full path in the
    /// folders only root writes ([`root_program`]): dnf, else yum, else
    /// zypper; none without them (its rows then offer no action).
    pub(crate) fn of(root: &FsRoot) -> Option<(FrontEnd, String)> {
        [FrontEnd::Dnf, FrontEnd::Yum, FrontEnd::Zypper].into_iter().find_map(|f| Some((f, root_program(root, f.program())?)))
    }

    pub(crate) fn program(self) -> &'static str {
        match self {
            FrontEnd::Dnf => "dnf",
            FrontEnd::Yum => "yum",
            FrontEnd::Zypper => "zypper",
        }
    }

    /// Its command for `work`, before the package ids.
    pub(super) fn command(self, work: PackageWork) -> Vec<&'static str> {
        match (self, work) {
            (FrontEnd::Dnf, PackageWork::Remove) => vec!["dnf", "remove", "-y"],
            (FrontEnd::Dnf, PackageWork::Update) => vec!["dnf", "upgrade", "-y"],
            (FrontEnd::Yum, PackageWork::Remove) => vec!["yum", "remove", "-y"],
            (FrontEnd::Yum, PackageWork::Update) => vec!["yum", "update", "-y"],
            (FrontEnd::Zypper, PackageWork::Remove) => vec!["zypper", "--non-interactive", "remove"],
            (FrontEnd::Zypper, PackageWork::Update) => vec!["zypper", "--non-interactive", "update"],
        }
    }

    /// Why it refused, in plain words, where it says something clearer than
    /// its last line: dnf's "removing the following protected packages:
    /// systemd".
    pub(super) fn refusal(self, name: &str, done: &str, said: &str) -> Option<String> {
        if self != FrontEnd::Dnf {
            return None;
        }
        let (_, protected) = said.lines().find_map(|l| l.split_once("the following protected packages:"))?;
        Some(format!("{name} was not {done}: the system protects {}.", protected.trim()))
    }
}

/// Asks rpm, without root, what removing `ids` would break: dnf, yum and
/// zypper remove the packages that need them too, so the removal is refused when
/// any other package needs one. rpm checks against the database it reads,
/// where dnf 4 asks for root before its own dry run. `name` names the
/// packages in the messages.
pub(super) fn check_removal(ctx: &AddonContext, ids: &[String], name: &str, stop: &AtomicBool) -> Result<(), String> {
    let mut args = vec!["--erase", "--test", "--"];
    args.extend(ids.iter().map(String::as_str));
    let (ran, said) = run_reading_untranslated(ctx, "rpm", &args, stop);
    match ran {
        Ran::Exited(0) => return Ok(()),
        Ran::Exited(_) => {}
        Ran::NotStarted(why) => return Err(format!("{name} was not uninstalled: rpm did not start ({why}).")),
        Ran::Stopped => return Err(format!("Stopped uninstalling {name}.")),
    }
    // "\tlibgtk-3.so.0()(64bit) is needed by (installed) gimp-2.10.38-1.fc41.x86_64"
    let needers: Vec<&str> = said.lines().filter_map(|l| l.split_once(" is needed by ")).map(|(_, by)| by.trim().trim_start_matches("(installed)").trim()).collect();
    if needers.is_empty() {
        let why = said.lines().map(str::trim).rev().find(|l| !l.is_empty()).unwrap_or("it could not check the removal");
        return Err(format!("rpm did not uninstall {name}: {}.", why.trim_start_matches("error:").trim().trim_end_matches('.')));
    }
    refuse_dependents(ids, name, needers.into_iter().map(|p| without_version(p).to_string()), str::to_string)
}

/// A package's name from its full name: "gimp-2.10.38-1.fc41.x86_64" is
/// gimp (its version and release hold no dash).
fn without_version(package: &str) -> &str {
    package.rsplitn(3, '-').nth(2).unwrap_or(package)
}
