//! Installed applications: what is installed, how big it is, when it was
//! last opened, whether a newer version exists, and uninstalling, modifying,
//! repairing and updating it.
//!
//! - Classic programs and MSI products: the three uninstall registry views
//!   (64-bit, 32-bit and the current user's).
//! - Store apps (MSIX): Get-AppxPackage in a PowerShell child, display names
//!   from each package's manifest.
//! - Last opened: the shell's UserAssist counters (what Start, the taskbar
//!   and Explorer launched), matched to apps through their folders and the
//!   Start menu shortcuts. UserAssist needs no administrator rights,
//!   unlike SRUM.
//! - Size: the size the app reported, then the size measured in its folder.
//! - Updates: `winget list`, which also says which registry entry or package
//!   each winget package is.
//! - Uninstalling starts the app's own uninstaller (or removes a Store app
//!   for this account), waits for it and everything it started, then checks
//!   that the app is gone.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::i18n::{t as tr, tf, tn};
use crate::availability::SystemFacility;
use crate::platform::uninstaller::expand_env;
use crate::platform::uninstaller::{not_registered, Installation, PackageSource, Target, Uninstaller};
use crate::platform::winget::{describe, last_lines, match_rows, uninstall_summary, update_summary, InstalledEntry};
use crate::platform::winget::{parse_winget_table, WingetRow};
use crate::platform::install_queue::{Request, Work};
use crate::platform::series::{Run, Series};
use crate::platform::{AddonContext, Generation, Waited};

mod hub;
mod model;
mod paths;
mod usage;

pub use model::{App, Source};
pub use paths::*;
pub use usage::*;

/// Everything the Installed Apps page shows, filled by background threads.
#[derive(Default)]
pub struct State {
    pub apps: Vec<App>,
    pub listing: bool,
    pub listed_at: String,
    /// (measured, to measure) while folder sizes are being measured.
    pub measuring: Option<(usize, usize)>,
    /// None until winget has been asked.
    pub winget: Option<Vec<WingetRow>>,
    pub checked_at: String,
    /// The user pressed Check and winget answered (in this session).
    pub checked_by_hand: bool,
    /// A source of the list reported its newer versions itself (Linux:
    /// pacman through `checkupdates`), so the Updates group means something.
    pub sources_checked: bool,
    /// What is running now ("Checking winget…").
    pub busy: Option<String>,
    /// An uninstaller is running and the page offers "Stop waiting".
    pub waiting: bool,
    /// A package command runs as root through pkexec (Linux): a stop from
    /// this app can't end it, so the page says so instead of offering Stop.
    pub as_root: bool,
    /// Last outcome; the flag marks an error.
    pub message: Option<(String, bool)>,
    /// Output of the last winget run.
    pub output: String,
    /// The sources of the last read whose records could not be read: the
    /// list is incomplete without their rows.
    pub unread: Vec<Unread>,
    /// The sources of the list that could not check for newer versions,
    /// and why (Linux: pacman without pacman-contrib): their rows show no
    /// update even when there is one.
    pub unchecked: Vec<Unchecked>,
    /// The last read found no package source on this PC (Linux).
    pub no_source: bool,
}

/// What the system's reader listed: the rows, and what it could not read.
/// The one channel every source reports a read failure through.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub apps: Vec<App>,
    /// The sources whose records are there but could not be read.
    pub unread: Vec<Unread>,
    /// No package source was found on this PC (Linux): an empty list then
    /// says so, not that the sources list nothing.
    pub no_source: bool,
}

/// Every row read, nothing left unread (Windows, macOS, tests).
impl From<Vec<App>> for Listing {
    fn from(apps: Vec<App>) -> Self {
        Listing { apps, ..Default::default() }
    }
}

/// What the list's sources said of newer versions.
#[derive(Default)]
pub struct Checked {
    /// A source could check, so the Updates group means something.
    pub any: bool,
    /// The sources that could not check, and why (Linux).
    pub unchecked: Vec<Unchecked>,
}

/// A source whose records are on the PC but could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unread {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub source: Source,
    /// Why, in words that follow the source's label.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub why: String,
}

/// A source of the list that could not check for newer versions: its rows
/// show no update even when there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unchecked {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub source: Source,
    /// Why, in words that follow the source's label.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub why: String,
}

#[derive(Clone)]
pub struct Hub {
    st: Arc<Mutex<State>>,
    /// Every program (winget, PowerShell, setups) starts through the
    /// platform's executor.
    ctx: AddonContext,
    /// The platform's uninstaller, also for "Change" and "Repair" setups
    /// (its "Stop waiting" covers them).
    uninstaller: Uninstaller,
    /// Bumped by every refresh, so an older measuring pass stops.
    pass: Arc<AtomicU64>,
    sizes: Arc<Mutex<HashMap<String, u64>>>,
    /// Runs checks, updates, uninstalls and setups one at a time. Stopped
    /// once by [`Hub::stop`]: from then on its work stops early and
    /// publishes nothing; updates, uninstalls and setups are not cut short.
    series: Series<State>,
    /// Measures an app's folder ([`folder_size`]; a fake in tests).
    measure_folder: Arc<MeasureFolder>,
    /// Reads the uninstall registry views (a fake list in tests).
    list_registry: Arc<ListRegistry>,
    /// Names the signer of a macOS app's bundle (the code signature's
    /// publisher; a fake in tests).
    signer_of: Arc<SignerOf>,
}

/// The publisher a bundle's code signature names, if it is signed.
type SignerOf = dyn Fn(&str) -> Option<String> + Send + Sync;

/// The apps the uninstall registry views (or the system's sources) list.
type ListRegistry = dyn Fn() -> Listing + Send + Sync;

/// Bytes in a folder, skipping the nested folders given.
type MeasureFolder = dyn Fn(&std::path::Path, &[String]) -> u64 + Send + Sync;


/// This add-on's request for the app's install queue.
fn queue_request(work: Work, items: Vec<(String, String)>) -> Request {
    Request { addon: super::ID, name: crate::addons::shown_name(super::ID), work, items }
}

/// The apps to work on in turn: the rows of one Linux source and
/// installation together (their source takes several ids in one command),
/// every other app on its own.
fn batches(apps: &[App]) -> Vec<Vec<App>> {
    let mut out: Vec<Vec<App>> = Vec::new();
    for a in apps {
        if a.source.catalog().is_some() && a.uninstall_blocker().is_none() {
            if let Some(b) = out.iter_mut().find(|b| b[0].source == a.source && b[0].installation == a.installation && b[0].uninstall_blocker().is_none()) {
                b.push(a.clone());
                continue;
            }
        }
        out.push(vec![a.clone()]);
    }
    out
}

/// The label of the Linux source of a batch of its rows ("pacman").
fn package_source(batch: &[App]) -> Option<&'static str> {
    batch.first().filter(|a| a.source.catalog().is_some()).map(|a| a.source.english_label())
}

/// The names of a batch's apps: "A", "A and B".
fn batch_name(batch: &[App]) -> String {
    crate::platform::winget::join_names(&batch.iter().map(|a| a.name.clone()).collect::<Vec<_>>())
}

/// The target of a batch: one Linux source's rows, their ids together;
/// else its one app's own.
fn batch_target(batch: &[App]) -> Target {
    let a = &batch[0];
    match a.source.package_source() {
        Some(source) => Target::Package { source, ids: batch.iter().flat_map(App::package_ids).collect(), installation: a.installation.clone() },
        None => a.uninstall_target(),
    }
}

/// Tells the page while a batch's command runs: Stop for a command the
/// user's stop can end, else that it runs as root (a system-wide package,
/// through pkexec, whose root child a user's stop can't end).
fn follow_batch<'a>(hub: &'a Hub, batch: &[App]) -> impl FnMut(bool) + 'a {
    let as_root = batch[0].source.package_source().is_some() && !batch[0].installation.is_user();
    move |running| {
        let mut st = hub.follow();
        st.waiting = running && !as_root;
        st.as_root = running && as_root;
    }
}

/// Uninstalls a batch ([`batches`]): a macOS bundle or cask on its own,
/// else through the platform's uninstaller (one app's own uninstaller, or
/// the rows of one Linux source in one command), telling the page while it
/// is waited for; "Stop waiting" ends it.
fn uninstall_batch(hub: &Hub, batch: &[App]) -> Result<(), String> {
    let a = &batch[0];
    if let Some(why) = a.uninstall_blocker() {
        return Err(why);
    }
    match a.source {
        Source::Bundle | Source::AppStore => trash_bundle(hub, a),
        Source::Cask => uninstall_cask(hub, a),
        _ => hub.uninstaller.uninstall(&batch_name(batch), &batch_target(batch), follow_batch(hub, batch)),
    }
}

/// Moves a macOS bundle to the Trash (the Finder asks for an
/// administrator's password when the bundle is not the user's), then checks
/// that it is gone.
fn trash_bundle(hub: &Hub, a: &App) -> Result<(), String> {
    let path = std::path::Path::new(&a.location);
    crate::addons::disk_space::actions::move_to_trash(&hub.ctx, path)?;
    if path.exists() {
        return Err(tf("installedApps.message.stillIn", &[("name", &a.name), ("folder", &a.location)]));
    }
    Ok(())
}

/// Uninstalls a Homebrew cask with Homebrew (`brew uninstall --cask`);
/// "Stop waiting" ends it.
fn uninstall_cask(hub: &Hub, a: &App) -> Result<(), String> {
    use crate::addons::package_manager::catalog::{PackageSource, Pin, Target as Package};
    use crate::addons::package_manager::homebrew::{Homebrew, CASK};
    let log = crate::addons::package_manager::readiness::temp_output();
    let pin = Pin::default();
    let target = Package { catalog: CASK, id: &a.package, log: &log, accept_agreements: false, pin: &pin };
    let mut said = Vec::new();
    // The page's "Stop waiting" ends Homebrew, like the other long actions.
    hub.follow().waiting = true;
    let ran = Homebrew::located().uninstall(&hub.ctx, &target, hub.uninstaller.stop_signal(), &mut |l| said.push(l.to_string()));
    hub.follow().waiting = false;
    let _ = std::fs::remove_file(&log);
    match ran {
        crate::platform::Ran::Exited(0) => Ok(()),
        crate::platform::Ran::Exited(code) => {
            let why = said.iter().rev().find(|l| !l.trim().is_empty()).cloned().unwrap_or_default();
            Err(tf("installedApps.message.brewFailed", &[("name", &a.name), ("code", &code), ("why", &why)]).trim_end().to_string())
        }
        crate::platform::Ran::NotStarted(_) => Err(tf("installedApps.message.brewNotStarted", &[("name", &a.name)])),
        crate::platform::Ran::Stopped => Err(tf("installedApps.message.stoppedUninstalling", &[("name", &a.name)])),
    }
}

fn sort_apps(apps: &mut [App]) {
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.key.cmp(&b.key)));
}


// --------------------------------------------------------------- scripts

/// Store apps (with their display names from the manifest) and the Start
/// menu shortcuts (target and app id), in one PowerShell run.
#[cfg(windows)]
const INVENTORY_SCRIPT: &str = r#"param([string]$Out)
$ErrorActionPreference = 'Continue'
$res = [ordered]@{ ok = $false; error = ''; packages = @(); links = @() }
try {
  $pk = @()
  foreach ($p in Get-AppxPackage -PackageTypeFilter Main) {
    if ($p.IsFramework -or [string]$p.SignatureKind -eq 'System' -or -not $p.InstallLocation) { continue }
    $mf = Join-Path $p.InstallLocation 'AppxManifest.xml'
    if (-not (Test-Path -LiteralPath $mf)) { continue }
    try { [xml]$m = Get-Content -LiteralPath $mf -Raw -Encoding UTF8 } catch { continue }
    $apps = @($m.Package.Applications.Application)
    $listed = $false
    foreach ($a in $apps) {
      if ($a -eq $null) { continue }
      $ve = $a.VisualElements
      if ($ve -eq $null -or [string]$ve.AppListEntry -ne 'none') { $listed = $true }
    }
    if (-not $listed) { continue }
    $pk += [ordered]@{
      Name = [string]$m.Package.Properties.DisplayName; Publisher = [string]$m.Package.Properties.PublisherDisplayName
      Id = [string]$p.Name; FullName = [string]$p.PackageFullName; Family = [string]$p.PackageFamilyName
      Version = [string]$p.Version; Location = [string]$p.InstallLocation; NonRemovable = [bool]$p.NonRemovable
      Kind = [string]$p.SignatureKind; Arch = [string]$p.Architecture
    }
  }
  $res.packages = $pk
  $sh = New-Object -ComObject WScript.Shell
  $shell = New-Object -ComObject Shell.Application
  $ln = @()
  foreach ($d in @([Environment]::GetFolderPath('CommonPrograms'), [Environment]::GetFolderPath('Programs'))) {
    if (-not $d -or -not (Test-Path -LiteralPath $d)) { continue }
    foreach ($f in Get-ChildItem -LiteralPath $d -Recurse -Filter *.lnk -ErrorAction SilentlyContinue) {
      $t = ''; $id = ''
      try { $t = [string]$sh.CreateShortcut($f.FullName).TargetPath } catch {}
      try { $id = [string]$shell.Namespace($f.DirectoryName).ParseName($f.Name).ExtendedProperty('System.AppUserModel.ID') } catch {}
      $ln += [ordered]@{ Path = $f.FullName; Name = $f.BaseName; Target = $t; Aumid = $id }
    }
  }
  $res.links = $ln
  $res.ok = $true
} catch { $res.error = $_.Exception.Message }
ConvertTo-Json -InputObject $res -Depth 5 -Compress | Out-File -FilePath $Out -Encoding utf8
"#;

// -------------------------------------------------------------- platform

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;

/// The system facilities the installed programs' list implements on this
/// system, declared next to each system's reader (spec #202).
pub const FACILITIES: &[SystemFacility] = system::FACILITIES;
/// The system records when each app was opened and how often (the Last
/// opened column, the use notes and the Updates group's split by use).
pub const USE_RECORDED: bool = system::USE_RECORDED;
/// The list holds the packages of the system's own sources, libraries
/// among them: the page offers "desktop apps" or "all packages".
pub const PACKAGE_VIEW: bool = system::PACKAGE_VIEW;
/// The reasons it names for a missing system facility: none, on any system.
pub const REASONS: &[(crate::availability::SystemFacility, &str)] = &[];

#[cfg(test)]
mod tests;

/// The pure rules behind the actions and their outcomes (issue #76).
#[cfg(test)]
mod action_rules_tests;
