//! The rpm database's packages are removed and updated by its installed
//! front end: dnf when present (Fedora, RHEL), zypper otherwise (openSUSE).

use std::sync::atomic::AtomicBool;

use super::super::PackageWork;
use crate::addons::package_manager::readiness::run_reading;
use crate::platform::{AddonContext, Ran};

/// The rpm database's front end on this PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FrontEnd {
    Dnf,
    Zypper,
}

impl FrontEnd {
    /// dnf when it starts, else zypper.
    pub(super) fn of(ctx: &AddonContext, stop: &AtomicBool) -> Self {
        match run_reading(ctx, "dnf", &["--version"], stop) {
            (Ran::Exited(0), _) => FrontEnd::Dnf,
            _ => FrontEnd::Zypper,
        }
    }

    pub(super) fn program(self) -> &'static str {
        match self {
            FrontEnd::Dnf => "dnf",
            FrontEnd::Zypper => "zypper",
        }
    }

    /// Its command for `work`, before the package ids.
    pub(super) fn command(self, work: PackageWork) -> Vec<&'static str> {
        match (self, work) {
            (FrontEnd::Dnf, PackageWork::Remove) => vec!["dnf", "remove", "-y"],
            (FrontEnd::Dnf, PackageWork::Update) => vec!["dnf", "upgrade", "-y"],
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
