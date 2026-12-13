//! Drivers: the shared engine behind the Drivers page, on every supported
//! system (ADR-0001).
//!
//! - It holds what the page shows: the devices and their drivers, the
//!   kernel drivers (kernel modules and extensions), the driver store, the
//!   filter drivers, the security settings, the signatures and the driver
//!   updates found.
//! - Everything is read through the system's Drivers adapter
//!   ([`DriversAdapter`]); a system without an adapter answers why, and the
//!   page shows it as unavailable, never as an empty list.
//! - Every change (installing updates or a driver package, removing or
//!   backing up store packages, the device actions, scanning for hardware
//!   changes and unloading a driver) is asked of the adapter ([`Hub::act`]),
//!   one job at a time, and its typed outcome goes into the state. The
//!   engine runs no program and no script of its own, and its words that
//!   depend on the system come from that system's module ([`words`]).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::i18n::{t as tr, tf, tn};
use crate::platform::install_queue::{Request, Work};
use crate::platform::series::{Run, Series};
use crate::platform::{AddonContext, Generation};

use super::action::{Outcome, PackageRuns, Search, Told, UpdatesInstalled};
use super::signature::{Signature, SignatureBook};
use super::store::{self, StorePackage};
use super::DriversAdapter;

#[derive(Clone, Debug, Default)]
pub struct DeviceDriver {
    pub instance_id: String,
    pub name: String,
    pub class: String,
    pub manufacturer: String,
    pub provider: String,
    pub version: String,
    /// yyyy-mm-dd
    pub date: String,
    /// "oem12.inf" or "usb.inf"
    pub inf: String,
    pub service: String,
    pub hardware_ids: Vec<String>,
    pub compatible_ids: Vec<String>,
    /// Plugged in now (the system's device manager may hide the others).
    pub present: bool,
    pub started: bool,
    /// Configuration manager problem code; 0 = working.
    pub problem: u32,
    /// Not shipped with the running system, as the Drivers adapter says
    /// (not Microsoft's on Windows, not Apple's on a Mac).
    pub third_party: bool,
}

impl DeviceDriver {
    /// Not shipped with the running system: the adapter's answer.
    pub fn third_party(&self) -> bool {
        self.third_party
    }
    /// Its state in the active language.
    pub fn status(&self) -> String {
        use crate::i18n::{t as tr, tf};
        if !self.present {
            tr("drivers.status.notConnected").into()
        } else if self.problem == 22 {
            tr("drivers.status.disabled").into()
        } else if self.problem != 0 {
            tf("drivers.status.problem", &[("code", &self.problem)])
        } else if self.started {
            tr("drivers.status.working").into()
        } else {
            tr("drivers.status.notStarted").into()
        }
    }
    /// Its state in English, for the CSV export.
    pub fn status_in_english(&self) -> String {
        crate::i18n::in_english(|| self.status())
    }
    pub fn inf_path(&self) -> String {
        let windir = crate::app_folders::windows_dir().to_string_lossy().into_owned();
        format!(r"{windir}\INF\{}", self.inf)
    }
    /// True when an update's hardware ID belongs to this device.
    pub fn matches(&self, hardware_id: &str) -> bool {
        let h = hardware_id.to_lowercase();
        !h.is_empty() && self.hardware_ids.iter().chain(self.compatible_ids.iter()).any(|i| i.to_lowercase() == h)
    }
}

#[derive(Clone, Debug, Default)]
pub struct KernelDriver {
    pub service: String,
    pub display: String,
    pub running: bool,
    pub start_type: &'static str,
    /// 0 boot, 1 system, 2 automatic, 3 manual, 4 disabled; `None` when the system did not return the configuration.
    pub start_code: Option<u32>,
    /// The SCM state code (1 stopped ... 7 paused); `None` when it was not read.
    pub state_code: Option<u32>,
    pub kind: KernelKind,
    pub path: String,
    pub version: String,
    pub vendor: String,
    pub group: String,
    pub image_size: Option<u64>,
    pub load_index: Option<u32>,
    /// The list of loaded kernel images could not be read, so `image_size`
    /// and `load_index` are unknown for this row (not absent).
    pub modules_unread: bool,
    /// Services this driver depends on (the configuration's dependency list).
    pub depends_services: Vec<String>,
    /// Load order groups this driver depends on.
    pub depends_groups: Vec<String>,
    /// The modules that use this one (Linux: the users the kernel lists).
    pub used_by: Vec<String>,
    /// Not shipped with the running system, as the Drivers adapter says
    /// (not Microsoft's on Windows, not Apple's on a Mac).
    pub third_party: bool,
    /// The adapter's own ruling on unloading this driver, where the system
    /// rules on it rather than its start type (Linux: use count, users and
    /// critical class): offered, or not offered and why. `None` leaves it to
    /// the start type (Windows, macOS).
    pub unload_verdict: Option<Result<(), &'static str>>,
}


/// The SCM state shown for a state code (its catalog key); `None` when the
/// state was not read.
pub fn service_state_name(code: Option<u32>) -> Option<&'static str> {
    match code? {
        1 => Some(STOPPED),
        2 => Some("drivers.state.startPending"),
        3 => Some("drivers.state.stopPending"),
        4 => Some(RUNNING),
        5 => Some("drivers.state.continuePending"),
        6 => Some("drivers.state.pausePending"),
        7 => Some("drivers.state.paused"),
        _ => None,
    }
}

/// The Running and Stopped states' keys.
const RUNNING: &str = "drivers.state.running";
const STOPPED: &str = "drivers.state.stopped";

impl KernelDriver {
    /// The state label's catalog key: the SCM state when read (pending
    /// states included), else Running/Stopped.
    pub fn state_label(&self) -> &'static str {
        service_state_name(self.state_code).unwrap_or(if self.running { RUNNING } else { STOPPED })
    }
    /// The services then the groups this driver depends on, comma-separated; empty when none.
    pub fn depends_on_text(&self) -> String {
        let groups = self.depends_groups.iter().map(|g| tf("drivers.kernel.group", &[("group", g)]));
        self.depends_services.iter().cloned().chain(groups).collect::<Vec<_>>().join(", ")
    }
    /// Loaded: the service is not Stopped, so the pending states count.
    /// Without a read state, only a running service is loaded.
    pub fn is_loaded(&self) -> bool {
        match self.state_code {
            Some(code) => code != 1,
            None => self.running,
        }
    }
    /// Not shipped with the running system: the adapter's answer.
    pub fn third_party(&self) -> bool {
        self.third_party
    }
    /// Whether "Unload" is offered and, if not, why.
    pub fn unload_note(&self, admin: bool) -> (bool, &'static str) {
        let (offered, key) = if !self.is_loaded() {
            (false, "drivers.unload.notLoaded")
        } else if let Some(verdict) = self.unload_verdict {
            match verdict {
                Err(why) => (false, why),
                Ok(()) if admin => (true, "drivers.unload.offered"),
                Ok(()) => (true, words().unload_asks_rights),
            }
        } else if self.start_code.is_none() {
            (false, "drivers.unload.unreadable")
        } else if self.start_code <= Some(1) {
            (false, words().started_at_boot)
        } else if !admin {
            (true, words().unload_asks_rights)
        } else {
            (true, "drivers.unload.mostRefuse")
        };
        (offered, tr(key))
    }
}

/// The five scopes of the kernel module list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum KernelScope {
    #[default]
    All,
    Loaded,
    NotLoaded,
    ThirdParty,
    FileSystem,
    /// Modules whose signature check found no signature (a failed check
    /// does not count, and nor does one not done yet).
    Unsigned,
}

impl KernelScope {
    /// The scopes saved by older versions, in their order (a saved index
    /// points here); the command line's error lists these.
    pub const ALL: [KernelScope; 5] = [Self::All, Self::Loaded, Self::NotLoaded, Self::ThirdParty, Self::FileSystem];

    /// The scopes the page offers, in display order: [`KernelScope::ALL`]
    /// then Unsigned.
    pub const SHOWN: [KernelScope; 6] = [Self::All, Self::Loaded, Self::NotLoaded, Self::ThirdParty, Self::FileSystem, Self::Unsigned];

    /// The scope saved by older versions as an index into
    /// [`KernelScope::ALL`]; All when unknown.
    fn from_index(i: u64) -> Self {
        usize::try_from(i).ok().and_then(|i| Self::ALL.get(i)).copied().unwrap_or_default()
    }

    /// Its name in the settings and on the command line (`--drivers-scope`).
    pub fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Loaded => "loaded",
            Self::NotLoaded => "not-loaded",
            Self::ThirdParty => "third-party",
            Self::FileSystem => "file-system",
            Self::Unsigned => "unsigned",
        }
    }

    /// The scope named `name` (case does not matter); None when unknown.
    pub fn parse(name: &str) -> Option<Self> {
        Self::SHOWN.into_iter().find(|s| s.name().eq_ignore_ascii_case(name.trim()))
    }

    /// The scope a `--drivers-scope` value names: only the five of
    /// [`KernelScope::ALL`] (the page also offers Unsigned).
    pub fn parse_command_line(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name().eq_ignore_ascii_case(name.trim()))
    }

    /// Its label's catalog key.
    pub fn key(self) -> &'static str {
        match self {
            Self::All => "drivers.scope.all",
            Self::Loaded => "drivers.scope.loaded",
            Self::NotLoaded => "drivers.scope.notLoaded",
            Self::ThirdParty => "drivers.scope.thirdParty",
            Self::FileSystem => FILE_SYSTEM,
            Self::Unsigned => "drivers.scope.unsigned",
        }
    }

    /// Its label, in the active language.
    pub fn label(self) -> &'static str {
        crate::i18n::t(self.key())
    }

    /// `signature` is what the signature check found for this driver's file.
    pub fn matches(self, d: &KernelDriver, signature: Option<&Signature>) -> bool {
        match self {
            Self::All => true,
            Self::Loaded => d.is_loaded(),
            Self::NotLoaded => !d.is_loaded(),
            Self::ThirdParty => d.third_party(),
            Self::FileSystem => d.kind == KernelKind::FileSystem,
            Self::Unsigned => matches!(signature, Some(Signature::Unsigned)),
        }
    }

    /// How many drivers of the list fall in this scope.
    pub fn count(self, list: &[KernelDriver], signatures: &SignatureBook) -> usize {
        list.iter().filter(|d| self.matches(d, signatures.of(&d.path))).count()
    }
}

/// Saved by its [`KernelScope::name`].
impl serde::Serialize for KernelScope {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

/// Read by its name, or by the index older versions saved; All when unknown.
impl<'de> serde::Deserialize<'de> for KernelScope {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Saved {
            Index(u64),
            Name(String),
        }
        Ok(match Saved::deserialize(d)? {
            Saved::Index(i) => Self::from_index(i),
            Saved::Name(n) => Self::parse(&n).unwrap_or_default(),
        })
    }
}

/// The type of a kernel driver service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum KernelKind {
    #[default]
    Kernel,
    FileSystem,
    /// A kind only one system has, by its label's catalog key (such as a
    /// file system recognizer or adapter driver).
    #[cfg_attr(not(windows), allow(dead_code))] // only one system's adapter reports such kinds today
    Other(&'static str),
}

impl KernelKind {
    /// Its label's catalog key.
    pub fn key(self) -> &'static str {
        match self {
            Self::Kernel => "drivers.kind.kernel",
            Self::FileSystem => FILE_SYSTEM,
            Self::Other(label) => label,
        }
    }

    /// Its label, in the active language.
    pub fn label(self) -> &'static str {
        crate::i18n::t(self.key())
    }
}

/// "File system": a kernel scope and a kind.
const FILE_SYSTEM: &str = "drivers.kind.fileSystem";

/// The four figures above the kernel module list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct KernelFigures {
    /// Known to the system.
    pub drivers: usize,
    /// Linked into the kernel now.
    pub loaded: usize,
    /// Not shipped with the system.
    pub third_party: usize,
    /// Bytes held by the loaded driver images, each file once; None
    /// ("an unknown amount") when the loaded-module list could not be read.
    pub memory: Option<u64>,
}

impl KernelFigures {
    /// The figures of these rows (the ones matching the text filter,
    /// whatever the scope).
    pub fn of<'a>(rows: impl IntoIterator<Item = &'a KernelDriver>) -> Self {
        let mut f = Self { memory: Some(0), ..Self::default() };
        let mut images = std::collections::HashSet::new();
        for d in rows {
            f.drivers += 1;
            if KernelScope::Loaded.matches(d, None) {
                f.loaded += 1;
                if d.modules_unread {
                    f.memory = None;
                } else if let (Some(size), Some(total)) = (d.image_size, f.memory.as_mut()) {
                    let file = if d.path.is_empty() { d.service.to_lowercase() } else { d.path.to_lowercase() };
                    if images.insert(file) {
                        *total += size;
                    }
                }
            }
            f.third_party += KernelScope::ThirdParty.matches(d, None) as usize;
        }
        f
    }
}

/// A driver update the system's update search offers for this PC.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct DriverUpdate {
    pub id: String,
    pub title: String,
    pub hardware_id: String,
    pub model: String,
    pub provider: String,
    pub class: String,
    pub date: String,
    pub size: f64,
    /// An optional update (one the user has to pick).
    pub browse_only: bool,
    pub downloaded: bool,
    /// Version read from the title, e.g. "ASIX Net Driver Update (4.20.2.0)".
    #[serde(skip)]
    pub version: String,
    /// Instance ID of the device it is for, when one matches.
    #[serde(skip)]
    pub device: Option<String>,
    /// Compared with the installed driver: Some(true) newer, Some(false)
    /// the same or older (the search can offer an older one), None when
    /// there is nothing to compare with.
    #[serde(skip)]
    pub newer: Option<bool>,
    /// The version installed now, when the search tells it (a firmware
    /// update; a driver's comes from its device).
    #[serde(skip)]
    pub current_version: String,
    /// The release notes, as plain text (empty when none are given).
    #[serde(skip)]
    pub notes: String,
    /// What the computer must do for the update to finish.
    #[serde(skip)]
    pub after: AfterInstall,
    /// Why it cannot be installed now (a firmware device's problem, such
    /// as running on battery): shown, never offered.
    #[serde(skip)]
    pub blocked: Option<String>,
}

/// What the computer must do for an installed update to finish.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AfterInstall {
    /// Nothing: the update is done once installed.
    #[default]
    Nothing,
    /// Restart.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Restart,
    /// Shut down and start again (a restart is not enough).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Shutdown,
}

impl DriverUpdate {
    /// Worth installing: newer than what is installed, or not comparable,
    /// and nothing keeps it from installing now.
    pub fn worth_installing(&self) -> bool {
        self.newer != Some(false) && self.blocked.is_none()
    }
}

/// The outcome of a check the user made by hand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandCheck {
    /// How many offered updates were worth installing.
    pub newer: usize,
    /// When it ended ("14:03").
    pub at: String,
}

/// Everything the Drivers page shows, filled by background threads.
#[derive(Default)]
pub struct State {
    /// The lists are shared snapshots: the page takes a handle, never a
    /// copy, and a new read replaces the whole snapshot.
    pub devices: Arc<[DeviceDriver]>,
    pub kernel: Arc<[KernelDriver]>,
    pub listed_at: String,
    pub listing: bool,
    /// Why the last read of the devices failed (then `devices` is empty).
    pub devices_error: Option<String>,
    /// Why the last read of the driver services failed (then `kernel` is empty).
    pub kernel_error: Option<String>,
    /// The driver packages the system keeps (the Driver store tab).
    pub store: Arc<[StorePackage]>,
    /// Why the last read of the driver store failed (then `store` is empty).
    pub store_error: Option<String>,
    /// The driver store is being read (it follows the listing).
    pub store_reading: bool,
    /// None until the first check.
    pub updates: Option<Arc<[DriverUpdate]>>,
    pub checked_at: String,
    /// The last check the user made by pressing Check in this session,
    /// shown on Summary (a check made when the page opened does not count).
    pub hand_check: Option<HandCheck>,
    /// What is running now (the search's or a change's busy text).
    pub busy: Option<String>,
    /// Last outcome; the flag marks an error.
    pub message: Option<(String, bool)>,
    /// A job was asked for while another one runs and was refused: the page
    /// says [`BUSY_TEXT`] while that job runs. Cleared when the next job
    /// starts.
    pub busy_refused: bool,
    /// The text the last tool action reported.
    pub output: String,
    pub reboot_required: bool,
    /// The last read of the security settings; `None` until the first
    /// listing has read them.
    pub security: Option<SecurityReading>,
    /// The SHA-256 of a kernel module's file, waiting for the page to take it.
    pub hashed: Option<Hashed>,
    /// The last read of the loaded filters; `None` until the first listing
    /// has read them.
    pub filters: Option<Arc<super::filters::FilterRead>>,
    /// What the signature checks found so far, by file path. A snapshot
    /// replaced as results arrive, so the page can tell when it changed.
    pub signatures: Arc<SignatureBook>,
    /// A restore point could not be created, so the change did not run: the
    /// page asks whether to continue without one.
    pub restore_prompt: Option<RestorePrompt>,
}


/// What a file's SHA-256 is wanted for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HashFor {
    /// "Copy SHA-256".
    Copy,
    /// "Look up on VirusTotal".
    VirusTotal,
}

/// The outcome of hashing a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hashed {
    pub purpose: HashFor,
    /// The lowercase hex SHA-256, or why the file could not be read.
    pub result: Result<String, String>,
}

/// The VirusTotal page of a file, by its SHA-256 (64 hex digits). Only the
/// hash is part of the address: the file never leaves the PC.
pub fn virustotal_url(sha256: &str) -> Option<String> {
    let valid = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
    valid.then(|| format!("https://www.virustotal.com/gui/file/{}", sha256.to_ascii_lowercase()))
}

/// What waits for the user's answer after a restore point failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestorePrompt {
    /// Why there is no restore point (one of the honest messages).
    pub reason: String,
    /// The change to run again, without a restore point, on "Continue".
    pub redo: Redo,
}

/// A change that can be run again without its restore point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Redo {
    Updates(Vec<String>),
    Inf(String),
    /// Driver store packages (their published names) and whether `/force`
    /// was chosen for the single one.
    Remove { names: Vec<String>, force: bool },
    /// A device action on the device with this instance ID.
    Device(DeviceAction, String),
}

/// What a device can be asked to do, with its instance ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceAction {
    Disable,
    Enable,
    Restart,
    /// Back to the previous driver the system keeps for the device.
    Rollback,
}

impl DeviceAction {
    /// The button and menu label's catalog key.
    pub fn key(self) -> &'static str {
        match self {
            DeviceAction::Disable => "drivers.device.disable",
            DeviceAction::Enable => "drivers.device.enable",
            DeviceAction::Restart => "drivers.device.restart",
            DeviceAction::Rollback => "drivers.device.rollback",
        }
    }

    /// Its label, in the active language.
    pub fn label(self) -> &'static str {
        crate::i18n::t(self.key())
    }

    /// The confirm dialog's title's catalog key (`{name}`: the device).
    pub fn ask_key(self) -> &'static str {
        match self {
            DeviceAction::Disable => "drivers.device.askDisable",
            DeviceAction::Enable => "drivers.device.askEnable",
            DeviceAction::Restart => "drivers.device.askRestart",
            DeviceAction::Rollback => "drivers.device.askRollback",
        }
    }

    /// What the confirm dialog says will happen: its catalog key.
    pub fn consequence(self) -> &'static str {
        match self {
            DeviceAction::Disable => "drivers.device.disableConsequence",
            DeviceAction::Enable => words().enable_consequence,
            DeviceAction::Restart => "drivers.device.restartConsequence",
            DeviceAction::Rollback => words().rollback_consequence,
        }
    }

    /// Enabling is never risky; disabling or restarting a protected device is.
    pub fn needs_strong_warning(self) -> bool {
        self != DeviceAction::Enable
    }

    /// Disable or Enable: a disabled device (problem code 22) is offered Enable.
    pub fn toggle_for(d: &DeviceDriver) -> DeviceAction {
        if d.problem == 22 {
            DeviceAction::Enable
        } else {
            DeviceAction::Disable
        }
    }
}

/// The kind of protected device a class belongs to (its catalog key): disk drives and storage
/// controllers, display adapters and system devices. These get the stronger
/// warning (the boot disk and its controller are in the storage group).
pub fn protected_kind(class: &str) -> Option<&'static str> {
    match class.to_ascii_lowercase().as_str() {
        "diskdrive" | "scmdisk" | "scsiadapter" | "hdc" | "volume" | "volumesnapshot" => Some("drivers.device.storage"),
        "display" => Some("drivers.device.display"),
        "system" | "processor" | "computer" | "firmware" => Some("drivers.device.system"),
        _ => None,
    }
}

/// The stronger warning the user must tick before `action` runs on a device
/// of `class`; `None` when the action needs no more than the ordinary question.
pub fn strong_warning(action: DeviceAction, class: &str) -> Option<String> {
    let kind = protected_kind(class).filter(|_| action.needs_strong_warning())?;
    Some(tf("drivers.device.strongWarning", &[("kind", &tr(kind)), ("restart", &tr(words().system_restarts))]))
}

#[derive(Clone)]
pub struct Hub {
    st: Arc<Mutex<State>>,
    /// The add-on's context: the app's install queue.
    ctx: AddonContext,
    /// Where the devices and kernel drivers are read from.
    adapter: Arc<dyn DriversAdapter>,
    /// Runs the listing, the search and the installs one at a time.
    /// Stopped once by [`Hub::stop`]: from then on its work publishes
    /// nothing and no new work starts; driver installs are not cut short.
    series: Series<State>,
    /// Set by [`Hub::stop`]: ends a running update search at once.
    halt: Arc<AtomicBool>,
    /// The signature checks: their cache and whether a pass is running.
    signing: Arc<Signing>,
}

/// How many results the signature pass publishes at a time.
const SIGNATURE_BATCH: usize = 16;

/// A file as the signature cache knows it: its path, size and modification
/// time. A file that changed is checked again.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Stamp {
    path: String,
    size: u64,
    modified: Option<std::time::SystemTime>,
}

impl Stamp {
    fn of(path: &str) -> Stamp {
        let meta = std::fs::metadata(path).ok();
        Stamp { path: path.trim().to_lowercase(), size: meta.as_ref().map_or(0, |m| m.len()), modified: meta.and_then(|m| m.modified().ok()) }
    }
}

#[derive(Default)]
struct Signing {
    /// The results worth keeping; a failed check is tried again later.
    cache: Mutex<HashMap<Stamp, Signature>>,
    /// A pass runs on its background thread.
    running: AtomicBool,
}

/// The driver files whose signature the page shows: each kernel driver's
/// image and each device's INF, once each.
fn signed_files(st: &State) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let kernel = st.kernel.iter().map(|d| d.path.clone());
    let devices = st.devices.iter().filter(|d| !d.inf.is_empty()).map(|d| d.inf_path());
    kernel.chain(devices).filter(|p| !p.trim().is_empty() && seen.insert(p.trim().to_lowercase())).collect()
}

/// What the engine says that depends on the system: each system's adapter
/// module states its own (`ENGINE`), and the running system's is compiled
/// in (ADR-0001). Words of an action family a system does not offer are
/// never shown there, but they still name no other system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineWords {
    /// What the page says while the update search runs.
    pub searching: &'static str,
    /// The start of the message of a search that failed (": why" follows).
    pub search_failed: &'static str,
    /// What the page asks of the user while a change waits for the
    /// system's administrator prompt.
    pub confirm_prompt: &'static str,
    /// Why "Unload" is not offered for a driver loaded at boot.
    pub started_at_boot: &'static str,
    /// "Unload" offered without administrator rights.
    pub unload_asks_rights: &'static str,
    /// What enabling a device does.
    pub enable_consequence: &'static str,
    /// What rolling back a device's driver does.
    pub rollback_consequence: &'static str,
    /// What restarts in the stronger warning ("… until {it}.").
    pub system_restarts: &'static str,
    /// Why a driver store package of the system's own is not removed.
    pub ships_with_system: &'static str,
}

/// The engine's words on the system the app runs on.
pub fn words() -> &'static EngineWords {
    &super::system::ENGINE
}

/// A change's busy text: `what`, then the wait for the system's prompt.
fn confirming(what: &str) -> String {
    format!("{what} \u{2014} {}\u{2026}", tr(words().confirm_prompt))
}

/// Said when a job is asked for while another one runs (one job at a time).
pub const BUSY_TEXT: &str = "drivers.engine.busy";

impl Hub {
    pub fn new(ctx: AddonContext, adapter: Arc<dyn DriversAdapter>) -> Self {
        let st = Arc::new(Mutex::new(State::default()));
        let series = Series::new(&st, &Generation::default(), |s: &mut State| &mut s.busy);
        Hub { st, ctx, adapter, series, halt: Default::default(), signing: Default::default() }
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What the adapter offers: the page shows exactly these actions,
    /// tabs, settings and columns.
    pub fn offers(&self) -> super::action::Offered {
        self.adapter.offers()
    }

    /// The state to publish into, unless the hub was stopped (checked under
    /// the lock, so nothing lands after `stop`).
    fn live(&self) -> Option<MutexGuard<'_, State>> {
        let st = self.lock();
        (!self.series.stopped()).then_some(st)
    }

    /// The state a driver install reports into: also after [`Hub::stop`],
    /// so the page that stays open while the add-on waits to turn off can
    /// follow the install to its end.
    fn follow(&self) -> MutexGuard<'_, State> {
        self.lock()
    }

    /// The state an operation publishes into: [`Hub::follow`] for one that
    /// is not cut short, [`Hub::live`] otherwise.
    fn outcome(&self, uninterruptible: bool) -> Option<MutexGuard<'_, State>> {
        if uninterruptible {
            Some(self.follow())
        } else {
            self.live()
        }
    }

    /// The add-on was turned off: every later result of what can be
    /// stopped is dropped and no new work starts. With nothing else running
    /// the state is forgotten; a running driver install goes on (see
    /// [`Hub::running`]) and keeps reporting into the state.
    pub fn stop(&self) {
        self.series.stop(|st| {
            st.listing = false;
            st.store_reading = false;
        });
        self.halt.store(true, Ordering::SeqCst);
    }

    /// A driver install (updates or a driver package) is running.
    pub fn running(&self) -> bool {
        self.series.running()
    }

    /// Runs `job` in a thread unless the hub was stopped or another job
    /// holds the busy text (see [`Series::start`]). An uninterruptible job
    /// counts in [`Hub::running`] until it ends. This is the one place the
    /// one-job-at-a-time rule is kept: a job refused because another one
    /// runs says [`BUSY_TEXT`] (see [`Hub::start_job`]).
    fn spawn(&self, busy: Option<String>, uninterruptible: bool, job: impl FnOnce(&Hub, &Run<State>) + Send + 'static) -> bool {
        self.start_job(busy, uninterruptible, true, job)
    }

    /// [`Hub::spawn`]; `announce` tells whether a refusal for a busy hub
    /// says [`BUSY_TEXT`]: a job the user did not ask for stays silent.
    fn start_job(&self, busy: Option<String>, uninterruptible: bool, announce: bool, job: impl FnOnce(&Hub, &Run<State>) + Send + 'static) -> bool {
        let hub = self.clone();
        let claims = busy.is_some();
        let started = self.series.start_with(
            busy,
            uninterruptible,
            // A refusal told while the last job ran is old by now.
            |st| st.busy_refused = false,
            move |run| job(&hub, run),
        );
        if !started && announce && claims {
            if let Some(mut st) = self.live() {
                if st.busy.is_some() {
                    st.busy_refused = true;
                }
            }
        }
        started
    }

    /// Re-reads devices and kernel drivers.
    pub fn refresh(&self) {
        {
            let Some(mut st) = self.live() else { return };
            if st.listing || st.store_reading {
                return;
            }
            // A system without an adapter says so through its adapter: each
            // read answers why, and no list reads as empty.
            st.listing = true;
            st.store_reading = true;
        }
        self.spawn(None, false, |hub, _| hub.refresh_now());
    }

    fn refresh_now(&self) {
        if self.live().is_none() {
            return;
        }
        let devices = self.adapter.devices();
        let kernel = self.adapter.kernel();
        // Read-only and with normal rights; skipped once the hub was stopped.
        if self.live().is_none() {
            return;
        }
        let security = self.adapter.security();
        if self.live().is_none() {
            return;
        }
        let filters = self.adapter.filters();
        let Some(mut st) = self.live() else { return };
        publish_listing(&mut st, devices, kernel);
        st.security = Some(security);
        st.filters = Some(Arc::new(filters));
        st.listed_at = crate::platform::clock_now();
        drop(st);
        // The signature check runs on its own thread.
        self.check_signatures();
        // The driver store comes last: its tool takes a moment, and the
        // other tabs need not wait for it. Read-only and with normal rights.
        if self.live().is_none() {
            return;
        }
        let store = self.adapter.store();
        let Some(mut st) = self.live() else { return };
        publish_store(&mut st, store);
    }

    /// Checks the signatures of the listed driver files on a background
    /// thread, after the list is shown. Each file is checked with normal
    /// rights, at most once while its path, size and modification time stay
    /// the same. Nothing starts once the hub was stopped, and a running pass
    /// ends before its next file.
    fn check_signatures(&self) {
        if self.series.stopped() || self.signing.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let hub = self.clone();
        if std::thread::Builder::new().name("driver-signatures".into()).spawn(move || hub.signature_pass()).is_err() {
            self.signing.running.store(false, Ordering::SeqCst);
        }
    }

    /// The files of the current list not checked yet, with their stamps.
    fn unchecked(&self) -> Option<Vec<(String, Stamp)>> {
        let files = signed_files(&*self.live()?);
        let cache = self.signing.cache.lock().unwrap_or_else(|e| e.into_inner());
        Some(files.into_iter().map(|f| { let stamp = Stamp::of(&f); (f, stamp) }).filter(|(_, stamp)| !cache.contains_key(stamp)).collect())
    }

    fn signature_pass(&self) {
        let mut tried = std::collections::HashSet::new();
        loop {
            let todo: Vec<(String, Stamp)> = self.unchecked().unwrap_or_default().into_iter().filter(|(f, _)| !tried.contains(f)).collect();
            if todo.is_empty() {
                self.signing.running.store(false, Ordering::SeqCst);
                // A list may have landed while the last look was being made.
                let more = self.unchecked().is_some_and(|t| t.iter().any(|(f, _)| !tried.contains(f)));
                if more && !self.signing.running.swap(true, Ordering::SeqCst) {
                    continue;
                }
                return;
            }
            for batch in todo.chunks(SIGNATURE_BATCH) {
                let mut found = Vec::new();
                for (file, stamp) in batch {
                    if self.series.stopped() {
                        self.signing.running.store(false, Ordering::SeqCst);
                        return;
                    }
                    tried.insert(file.clone());
                    let signature = self.adapter.signature(file);
                    if !matches!(signature, Signature::CouldNotCheck(_)) {
                        self.signing.cache.lock().unwrap_or_else(|e| e.into_inner()).insert(stamp.clone(), signature.clone());
                    }
                    found.push((file.clone(), signature));
                }
                let Some(mut st) = self.live() else {
                    self.signing.running.store(false, Ordering::SeqCst);
                    return;
                };
                let mut book = (*st.signatures).clone();
                for (file, signature) in found {
                    book.insert(&file, signature);
                }
                st.signatures = Arc::new(book);
            }
        }
    }

    /// Asks the adapter to search for driver updates (it can take a minute).
    /// The user pressed Check: its outcome can be shown on Summary.
    pub fn check_updates(&self) {
        self.check(true);
    }

    /// The search the update check on opening the page asks for:
    /// its outcome stays on the page.
    pub fn check_updates_on_open(&self) {
        self.check(false);
    }

    fn check(&self, by_hand: bool) {
        // A search the page starts by itself never tells the user it was refused.
        self.start_job(Some(tr(words().searching).into()), false, by_hand, move |hub, run| {
            // Turning the add-on off sets `halt`, which ends the search at once.
            let found = match hub.adapter.search_updates(&hub.halt) {
                Search::Found(list) => Some(Ok(list)),
                Search::Failed(e) => Some(Err(e)),
                Search::Unsupported => None,
            };
            let Some(mut st) = hub.live() else { return };
            run.release(&mut st);
            if let Some(found) = found {
                publish_check(&mut st, found, by_hand, &crate::platform::clock_now());
            }
        });
    }

    /// Asks the adapter to install the given driver updates.
    #[cfg(test)]
    pub fn install(&self, ids: Vec<String>) {
        self.install_with(ids, false);
    }

    /// Like [`Hub::install`]; `restore_point` asks the adapter for a
    /// restore point first. It waits for its install-queue turn.
    pub fn install_with(&self, ids: Vec<String>, restore_point: bool) {
        if ids.is_empty() {
            return;
        }
        let busy = confirming(&crate::i18n::tn(super::system::WORDS.installing, ids.len() as u64, &[]));
        let items = update_queue_items(&ids);
        let job = ActionJob { busy, uninterruptible: true, queue: Some(items), redo: Some(Redo::Updates(ids.clone())) };
        self.act(job, move |adapter| adapter.install_updates(&ids, restore_point), |done: UpdatesInstalled| {
            let UpdatesInstalled { installed, message, error } = done;
            // Only an install that happened changes the lists.
            let refresh = !installed.is_empty();
            let edit = move |st: &mut State| {
                if let Some(u) = &st.updates {
                    let left: Vec<DriverUpdate> = u.iter().filter(|x| !installed.contains(&x.id)).cloned().collect();
                    st.updates = Some(left.into());
                }
            };
            Finish { message: (message, error), reboot: false, output: None, refresh, edit: Some(Box::new(edit)) }
        });
    }

    /// Asks the adapter to add a driver package and install it on matching
    /// devices. A folder installs every package in it.
    #[cfg(test)]
    pub fn install_inf(&self, path: String) {
        self.install_inf_with(path, false);
    }

    /// Like [`Hub::install_inf`]; `restore_point` asks the adapter for a
    /// restore point first. It waits for its install-queue turn and ends
    /// before the add-on turns off.
    pub fn install_inf_with(&self, path: String, restore_point: bool) {
        let busy = confirming(tr("drivers.engine.installingPackage"));
        let job = ActionJob { busy, uninterruptible: true, queue: Some(vec![("inf".to_string(), path.clone())]), redo: Some(Redo::Inf(path.clone())) };
        self.act(job, move |adapter| adapter.install_package(&path, restore_point), told);
    }

    /// Asks the adapter to remove the driver store packages `names`, never
    /// forced; a package in use, one that ships with the system or an
    /// unknown one is refused before asking and told in the outcome.
    /// `restore_point` asks the adapter for a restore point first.
    pub fn remove_packages(&self, names: Vec<String>, restore_point: bool) {
        self.remove_with(names, false, restore_point);
    }

    /// "Remove old packages": the packages the store flags Old that no device
    /// uses (see [`store::old_removable`]).
    pub fn remove_old(&self, restore_point: bool) {
        let names = store::old_removable(&self.lock().store);
        self.remove_with(names, false, restore_point);
    }

    /// "Remove even if in use": one package, forced.
    pub fn remove_forced(&self, name: String, restore_point: bool) {
        self.remove_with(vec![name], true, restore_point);
    }

    fn remove_with(&self, names: Vec<String>, force: bool, restore_point: bool) {
        let (plan, sizes) = {
            let Some(st) = self.live() else { return };
            let plan = store::plan_removal(&st.store, &names, force);
            let sizes: HashMap<String, Option<u64>> = st.store.iter().map(|p| (p.published.clone(), p.size)).collect();
            (plan, sizes)
        };
        let force = force && names.len() == 1;
        if plan.run.is_empty() {
            // Nothing to hand to the adapter: the refusals are the outcome.
            if names.is_empty() {
                return;
            }
            let Some(mut st) = self.live() else { return };
            st.message = Some(store::removal_outcome(&plan.refused, &[], |_| None).message);
            return;
        }
        let busy = confirming(&tn("drivers.engine.removing", plan.run.len() as u64, &[]));
        // The change is uninterruptible: it ends before the add-on turns off.
        let job = ActionJob { busy, uninterruptible: true, queue: None, redo: Some(Redo::Remove { names, force }) };
        let store::RemovalPlan { run, refused } = plan;
        self.act(job, move |adapter| adapter.remove_packages(&run, force, restore_point), move |runs: PackageRuns| {
            let outcome = match runs {
                Ok(runs) => store::removal_outcome(&refused, &runs, |n| sizes.get(n).copied().flatten()),
                Err(e) => store::RemovalOutcome { message: (tf("drivers.engine.removalFailed", &[("error", &e)]), true), removed: 0 },
            };
            // Only a removal that happened changes what the store holds.
            Finish { message: outcome.message, reboot: false, output: None, refresh: outcome.removed > 0, edit: None }
        });
    }

    /// Exports the driver store packages `names` (all the third-party ones
    /// when `None`) into `folder`, which the adapter creates. A backup
    /// changes nothing, so it makes no restore point.
    pub fn back_up(&self, names: Option<Vec<String>>, folder: String) {
        let names = {
            let Some(st) = self.live() else { return };
            let third = store::third_party(&st.store);
            match names {
                None => third,
                Some(wanted) => third.into_iter().filter(|n| wanted.contains(n)).collect(),
            }
        };
        if names.is_empty() {
            if let Some(mut st) = self.live() {
                st.message = Some((tr("drivers.engine.nothingToBackUp").into(), true));
            }
            return;
        }
        let busy = confirming(&tn("drivers.engine.backingUp", names.len() as u64, &[]));
        let job = ActionJob { busy, uninterruptible: true, queue: None, redo: None };
        let into = folder.clone();
        self.act(job, move |adapter| adapter.export_packages(&names, &into), move |runs: PackageRuns| {
            let message = match runs {
                Ok(runs) => store::backup_outcome(&folder, &runs),
                Err(e) => (tf("drivers.engine.backupFailed", &[("error", &e)]), true),
            };
            Finish { message, reboot: false, output: None, refresh: false, edit: None }
        });
    }

    /// The engine's path for an action the adapter performs: one job at a
    /// time (a second one is refused with [`BUSY_TEXT`]), the optional
    /// install-queue turn, then the adapter's typed outcome goes into the
    /// state. A refused restore point asks whether to go on (`redo` asks
    /// again without one); a dismissed prompt, an action that could not
    /// start or one this system lacks changes nothing and reads nothing
    /// again; one that ran shows its restore note and restart and what
    /// `finish` makes of its value. `action` runs on the job's thread.
    fn act<T: 'static>(&self, job: ActionJob, action: impl FnOnce(&dyn DriversAdapter) -> Outcome<T> + Send + 'static, finish: impl FnOnce(T) -> Finish + Send + 'static) {
        let ActionJob { busy, uninterruptible, queue, redo } = job;
        self.spawn(Some(busy), uninterruptible, move |hub, run| {
            let turn = match queue {
                Some(items) => match run.queue(hub.ctx.install_queue(), queue_request(items)) {
                    Some(turn) => Some(turn),
                    None => return,
                },
                None => None,
            };
            let outcome = action(hub.adapter.as_ref());
            drop(turn);
            let done = match outcome {
                Outcome::Ran(ran) => {
                    let mut done = finish(ran.value);
                    done.message.0 = with_note(ran.restore_note, done.message.0);
                    done.reboot |= ran.restart;
                    done
                }
                Outcome::RestoreRefused(reason) => return hub.restore_refused(run, uninterruptible, reason, redo),
                Outcome::Failed(why) => Finish::unchanged((why, true)),
                Outcome::Cancelled(text) => Finish::unchanged((text, false)),
                Outcome::Unsupported => Finish::unchanged((tr(UNSUPPORTED_TEXT).into(), true)),
            };
            hub.publish(run, uninterruptible, done);
        });
    }

    /// A finished job's outcome goes into the state (also after
    /// [`Hub::stop`] for an uninterruptible one), then the lists are read
    /// again when the change may have happened.
    fn publish(&self, run: &Run<State>, uninterruptible: bool, done: Finish) {
        {
            let Some(mut st) = self.outcome(uninterruptible) else { return };
            run.release(&mut st);
            if done.reboot {
                st.reboot_required = true;
            }
            if let Some(output) = done.output {
                st.output = output;
            }
            st.message = Some(done.message);
            if let Some(edit) = done.edit {
                edit(&mut st);
            }
        }
        if done.refresh {
            self.refresh_now();
        }
    }

    /// The restore point was refused, so the change did not run: with a
    /// `redo` the page asks whether to go on without one.
    fn restore_refused(&self, run: &Run<State>, uninterruptible: bool, reason: String, redo: Option<Redo>) {
        match redo {
            Some(redo) => self.refuse(run, reason, redo),
            None => {
                if let Some(mut st) = self.outcome(uninterruptible) {
                    run.release(&mut st);
                }
            }
        }
    }

    /// The job stopped before its change: the page asks what to do.
    fn refuse(&self, run: &Run<State>, reason: String, redo: Redo) {
        let mut st = self.follow();
        run.release(&mut st);
        st.restore_prompt = Some(RestorePrompt { reason, redo });
    }

    /// "Continue" after a restore point failed: the change runs again
    /// without one. The system asks again, because the first job ended before
    /// it changed anything.
    pub fn continue_without_restore(&self) {
        let prompt = self.follow().restore_prompt.take();
        match prompt.map(|p| p.redo) {
            Some(Redo::Updates(ids)) => self.install_with(ids, false),
            Some(Redo::Inf(path)) => self.install_inf_with(path, false),
            Some(Redo::Remove { names, force }) => self.remove_with(names, force, false),
            Some(Redo::Device(action, id)) => self.device_action_with(action, id, false),
            None => {}
        }
    }

    /// "Cancel" after a restore point failed: nothing was changed.
    pub fn cancel_restore(&self) {
        let mut st = self.follow();
        if st.restore_prompt.take().is_some() {
            st.message = Some((tr("drivers.engine.cancelled").into(), false));
        }
    }

    /// Asks the adapter to disable, enable, restart or roll back the device
    /// with this instance ID. `restore_point` asks for a restore point
    /// first; one job at a time, like every other, and it ends before the
    /// add-on turns off.
    pub fn device_action_with(&self, action: DeviceAction, instance_id: String, restore_point: bool) {
        let busy = match action {
            DeviceAction::Disable => tr("drivers.engine.disabling"),
            DeviceAction::Enable => tr("drivers.engine.enabling"),
            DeviceAction::Restart => tr("drivers.engine.restarting"),
            DeviceAction::Rollback => tr("drivers.engine.rollingBack"),
        };
        let job = ActionJob { busy: confirming(busy), uninterruptible: true, queue: None, redo: Some(Redo::Device(action, instance_id.clone())) };
        self.act(job, move |adapter| adapter.device_action(action, &instance_id, restore_point), told);
    }

    /// Asks the adapter to look for new or removed hardware. Its outcome is
    /// dropped when the add-on is turned off meanwhile.
    pub fn scan(&self) {
        let job = ActionJob { busy: confirming(tr("drivers.engine.scanning")), uninterruptible: false, queue: None, redo: None };
        self.act(job, |adapter| adapter.scan_hardware(), told);
    }

    /// Asks the adapter to unload (stop) a kernel driver service. Its
    /// outcome is dropped when the add-on is turned off meanwhile.
    pub fn unload(&self, service: String) {
        let job = ActionJob { busy: confirming(tr("drivers.engine.unloading")), uninterruptible: false, queue: None, redo: None };
        self.act(job, move |adapter| adapter.unload(&service), told);
    }

    /// Reads the file at `path` in pieces and hashes it with SHA-256 (no
    /// network, no administrator rights). Hashing is a read, not a change:
    /// it runs on its own thread and neither takes the one-job-at-a-time
    /// slot nor waits for it. The outcome lands in [`State::hashed`]; it is
    /// dropped (and the read stops) when the add-on is turned off meanwhile.
    pub fn hash_file(&self, path: String, purpose: HashFor) {
        if self.series.stopped() {
            return;
        }
        let hub = self.clone();
        let _ = std::thread::Builder::new().name("driver-hash".into()).spawn(move || {
            let Some(result) = hub.sha256_of(&path) else { return };
            let Some(mut st) = hub.live() else { return };
            st.hashed = Some(Hashed { purpose, result });
        });
    }

    /// The SHA-256 of the file, streamed; `None` once the hub was stopped.
    fn sha256_of(&self, path: &str) -> Option<Result<String, String>> {
        use std::io::Read;
        let cannot = |e: std::io::Error| tf("drivers.engine.cannotRead", &[("path", &path), ("error", &e)]);
        let mut file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(e) => return Some(Err(cannot(e))),
        };
        let mut hash = crate::platform::Sha256::new();
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            if self.series.stopped() {
                return None;
            }
            match file.read(&mut buffer) {
                Ok(0) => return Some(Ok(hash.finish())),
                Ok(n) => hash.update(&buffer[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Some(Err(cannot(e))),
            }
        }
    }

    /// The finished hash, once: the page takes it and acts on it.
    pub fn take_hashed(&self) -> Option<Hashed> {
        self.lock().hashed.take()
    }
}

/// One job asking the adapter for an action (see [`Hub::act`]).
struct ActionJob {
    /// What the page shows while it runs.
    busy: String,
    /// It ends before the add-on turns off (see [`Hub::spawn`]).
    uninterruptible: bool,
    /// Asks the app's install queue for a turn first (an install).
    queue: Option<Vec<(String, String)>>,
    /// What "Continue" runs again when the restore point was refused; none
    /// for an action that makes no restore point.
    redo: Option<Redo>,
}

/// What a finished job puts into the state.
struct Finish {
    message: (String, bool),
    reboot: bool,
    /// The tool's text; `None` keeps the last one.
    output: Option<String>,
    /// The change may have happened: the lists are read again (never after
    /// a dismissed prompt).
    refresh: bool,
    /// Anything else the outcome changes in the state.
    edit: Option<Box<dyn FnOnce(&mut State) + Send>>,
}

impl Finish {
    /// An outcome that changed nothing: only its message is shown.
    fn unchanged(message: (String, bool)) -> Finish {
        Finish { message, reboot: false, output: None, refresh: false, edit: None }
    }
}

/// What a tool action that ran (a package install, a device action, a scan
/// or an unload) puts into the state: its verdict and its text, and the
/// lists are read again, since the change may have happened even when the
/// tool reports a failure.
fn told(told: Told) -> Finish {
    Finish { message: (told.message, told.error), reboot: false, output: Some(told.output), refresh: true, edit: None }
}

/// The restore point's note in front of the change's own message.
fn with_note(note: Option<String>, message: String) -> String {
    match note {
        Some(note) => format!("{note} {message}"),
        None => message,
    }
}

/// Where this system's driver updates come from, as the install queue's
/// items name it: fwupd on Linux, Windows Update elsewhere (a Mac offers
/// none).
#[cfg(target_os = "linux")]
const UPDATE_SOURCE: &str = "fwupd";
#[cfg(not(target_os = "linux"))]
const UPDATE_SOURCE: &str = "windows-update";

/// The install queue's items for installing the updates `ids`.
pub(super) fn update_queue_items(ids: &[String]) -> Vec<(String, String)> {
    ids.iter().map(|id| (UPDATE_SOURCE.to_string(), id.clone())).collect()
}

/// This add-on's install request for the app's install queue.
fn queue_request(items: Vec<(String, String)>) -> Request {
    Request { addon: super::ID, name: crate::addons::shown_name(super::ID), work: Work::Install, items }
}

/// Said when this system's adapter has no such action.
const UNSUPPORTED_TEXT: &str = "drivers.engine.unsupported";

fn match_updates(devices: &[DeviceDriver], updates: &mut [DriverUpdate]) {
    for u in updates {
        let dev = devices
            .iter()
            .filter(|d| d.matches(&u.hardware_id))
            // Prefer a device that is plugged in.
            .max_by_key(|d| d.present);
        u.device = dev.map(|d| d.instance_id.clone());
        u.newer = dev.and_then(|d| compare_driver(&u.version, &u.date, &d.version, &d.date));
    }
}

/// "4.22.1.0" -> [4, 22, 1, 0]; None when it is not a dotted version.
pub(super) fn parse_version(v: &str) -> Option<Vec<u64>> {
    let parts: Option<Vec<u64>> = v.trim().split('.').map(|p| p.parse().ok()).collect();
    parts.filter(|p| !p.is_empty())
}

/// Is the offered driver newer than the installed one? Versions first
/// (missing parts count as 0); dates when a version is missing.
pub fn compare_driver(new_ver: &str, new_date: &str, old_ver: &str, old_date: &str) -> Option<bool> {
    if let (Some(mut a), Some(mut b)) = (parse_version(new_ver), parse_version(old_ver)) {
        let n = a.len().max(b.len());
        a.resize(n, 0);
        b.resize(n, 0);
        return Some(a > b);
    }
    if !new_date.is_empty() && !old_date.is_empty() {
        return Some(new_date > old_date);
    }
    None
}

/// Driver packages in the open dialog.
pub const INF_FILE: crate::platform::FileType = crate::platform::FileType { name: "Driver package", extension: "inf" };

/// One value of the security band, as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reading {
    /// The DWORD the value holds (a missing one is filled in by the
    /// system's adapter with that system's default). No Linux adapter reads
    /// a value yet.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    Value(u32),
    /// The read failed (access denied, a value of another type): why.
    Failed(String),
}

/// The two settings the Security band shows, as the adapter read them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecurityReading {
    /// The first setting: what keeps unsafe code out of the kernel (Memory
    /// integrity on Windows, System Integrity Protection on macOS).
    pub kernel_isolation: Reading,
    /// The second setting: what decides which drivers or code may load (the
    /// vulnerable driver blocklist on Windows, Gatekeeper on macOS).
    pub signing_policy: Reading,
}

impl SecurityReading {
    /// Both settings could not be read, for `why`.
    #[cfg(any(target_os = "linux", test))]
    pub fn unreadable(why: &str) -> Self {
        SecurityReading { kernel_isolation: Reading::Failed(why.into()), signing_policy: Reading::Failed(why.into()) }
    }
}

/// What the band says about one setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    On,
    Off,
    /// The value could not be read (or holds something unexpected).
    Unreadable,
}

impl Setting {
    /// The word shown after the setting's name: its catalog key.
    pub fn text(self) -> &'static str {
        match self {
            Setting::On => "drivers.setting.on",
            Setting::Off => "drivers.setting.off",
            Setting::Unreadable => "drivers.setting.unreadable",
        }
    }
}

/// A value read becomes a state: 1 is on, 0 is off, and a failed read, a
/// missing value no rule fills in or any other number is unreadable (never
/// "off"). The band shows only On, Off or "could not be read".
pub fn setting_of(reading: &Reading) -> Setting {
    match reading {
        Reading::Value(1) => Setting::On,
        Reading::Value(0) => Setting::Off,
        Reading::Value(_) | Reading::Failed(_) => Setting::Unreadable,
    }
}

/// The words of the Security band on one system: the two settings it reads
/// (Memory integrity and the blocklist on Windows; System Integrity
/// Protection and Gatekeeper on macOS), what an off or unreadable one
/// means, and where they are changed. Each system's are in its own
/// submodule (`SECURITY`).
#[derive(Debug, PartialEq, Eq)]
pub struct SecurityWords {
    pub first: &'static str,
    pub second: &'static str,
    pub both_unreadable: &'static str,
    pub first_unreadable: &'static str,
    pub second_unreadable: &'static str,
    pub first_off: &'static str,
    pub second_off: &'static str,
    /// The link's text and where it opens; none where the band has no
    /// settings page to send to.
    pub link: Option<(&'static str, &'static str)>,
    pub read_only: &'static str,
}

/// The band's words on the system the app runs on.
pub fn security_words() -> &'static SecurityWords {
    &super::system::SECURITY
}

/// What the Security band shows: both settings and one explaining line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecurityView {
    /// (name, state) in display order; no state while nothing was read yet.
    pub items: [(&'static str, Option<Setting>); 2],
    /// Explains anything that is not plainly on; empty when all is on.
    pub note: String,
}

/// The band for a reading on the system the app runs on (`None` while it
/// has not been read yet).
pub fn security_view(reading: Option<&SecurityReading>) -> SecurityView {
    security_view_with(security_words(), reading)
}

/// The band for a reading, in the words `w`.
fn security_view_with(w: &SecurityWords, reading: Option<&SecurityReading>) -> SecurityView {
    let Some(r) = reading else {
        return SecurityView { items: [(tr(w.first), None), (tr(w.second), None)], note: tr("drivers.engine.readingSecurity").into() };
    };
    // A value left missing is filled in by the system's adapter with that
    // system's default before it gets here.
    let (first, second) = (setting_of(&r.kernel_isolation), setting_of(&r.signing_policy));
    let mut notes: Vec<&'static str> = Vec::new();
    match (first, second) {
        (Setting::Unreadable, Setting::Unreadable) => notes.push(w.both_unreadable),
        (Setting::Unreadable, _) => notes.push(w.first_unreadable),
        (_, Setting::Unreadable) => notes.push(w.second_unreadable),
        _ => {}
    }
    if first == Setting::Off {
        notes.push(w.first_off);
    }
    if second == Setting::Off {
        notes.push(w.second_off);
    }
    SecurityView { items: [(tr(w.first), Some(first)), (tr(w.second), Some(second))], note: notes.into_iter().map(tr).collect::<Vec<_>>().join(" ") }
}

/// Puts the outcome of a read of devices and driver services into `st`: a
/// failed read leaves its list empty and keeps the reason, so the page can
/// tell an error from the system reporting nothing.
fn publish_listing(st: &mut State, devices: Result<Vec<DeviceDriver>, String>, kernel: Result<Vec<KernelDriver>, String>) {
    /// A read's rows and why it failed: no rows on failure.
    fn split<T>(read: Result<Vec<T>, String>) -> (Vec<T>, Option<String>) {
        read.map_or_else(|e| (Vec::new(), Some(e)), |list| (list, None))
    }
    let (devices, devices_error) = split(devices);
    let (kernel, kernel_error) = split(kernel);
    (st.devices, st.devices_error) = (devices.into(), devices_error);
    (st.kernel, st.kernel_error) = (kernel.into(), kernel_error);
    st.listing = false;
    let State { devices, updates, .. } = st;
    if let Some(u) = updates {
        let mut list = u.to_vec();
        match_updates(devices, &mut list);
        *u = list.into();
    }
}

/// Puts a driver store read into `st`: no rows on failure.
fn publish_store(st: &mut State, read: Result<Vec<StorePackage>, String>) {
    match read {
        Ok(list) => (st.store, st.store_error) = (list.into(), None),
        Err(e) => (st.store, st.store_error) = (Vec::new().into(), Some(e)),
    }
    st.store_reading = false;
}

/// Puts the outcome of an update search that ended at `at` into
/// `st`. Only a search the user asked for `by_hand` is kept for Summary.
fn publish_check(st: &mut State, found: Result<Vec<DriverUpdate>, String>, by_hand: bool, at: &str) {
    match found {
        Ok(mut list) => {
            match_updates(&st.devices, &mut list);
            // The page's status band tells the outcome; clear any older
            // message so it does not repeat or contradict it.
            st.message = None;
            st.checked_at = at.to_string();
            if by_hand {
                let newer = list.iter().filter(|u| u.worth_installing()).count();
                st.hand_check = Some(HandCheck { newer, at: at.to_string() });
            }
            st.updates = Some(list.into());
        }
        Err(e) => st.message = Some((format!("{}: {e}", tr(words().search_failed)), true)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::drivers::action::{Outcome, PackageRuns, Ran, UpdatesInstalled};
    use crate::addons::drivers::store::PackageRun;
    use crate::addons::drivers::fake::Asked;
    use crate::addons::drivers::SystemAdapter;

    /// What an adapter says for a prompt the user dismissed.
    const CANCELLED_TEXT: &str = "Cancelled at the prompt: nothing was changed.";

    #[test]
    fn hardware_id_match_ignores_case() {
        let d = DeviceDriver { hardware_ids: vec![r"USB\VID_0B95&PID_1790&REV_0200".into()], ..Default::default() };
        assert!(d.matches(r"usb\vid_0b95&pid_1790&rev_0200"));
        assert!(!d.matches(""));
    }

    #[test]
    fn compares_versions_then_dates() {
        assert_eq!(compare_driver("4.20.2.0", "", "4.22.1.0", ""), Some(false));
        assert_eq!(compare_driver("1.0.4.55794", "", "1.0.4.7057", ""), Some(true));
        assert_eq!(compare_driver("10.1", "", "10.1.0.0", ""), Some(false));
        assert_eq!(compare_driver("", "2026-10-12", "", "2025-01-01"), Some(true));
        assert_eq!(compare_driver("", "", "1.0", ""), None);
    }

    fn wait_until_idle(hub: &Hub) {
        for _ in 0..1000 {
            let st = hub.lock();
            if st.busy.is_none() && !st.listing {
                return;
            }
            drop(st);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the job did not finish");
    }

    // ------------------------------------------- tool actions (#212)

    const ID: &str = r"PCI\VEN_10DE&DEV_2504\4&1A2B3C&0&0008";

    /// What the adapter answers for a tool action that ran.
    fn told(message: &str, error: bool, output: &str, restart: bool, restore_note: Option<&str>) -> Outcome<Told> {
        let value = Told { message: message.into(), error, output: output.into() };
        Outcome::Ran(Ran { restore_note: restore_note.map(str::to_string), restart, value })
    }

    fn asked_device(action: DeviceAction, restore_point: bool) -> Asked {
        Asked::DeviceAction { action, instance_id: ID.into(), restore_point }
    }

    /// Sets what every tool action answers.
    fn answer_every_tool(adapter: &Counting, outcome: Outcome<Told>) {
        adapter.actions.answer_install_package(outcome.clone());
        adapter.actions.answer_device_action(outcome.clone());
        adapter.actions.answer_scan_hardware(outcome.clone());
        adapter.actions.answer_unload(outcome);
    }

    /// Every tool action, each by its own entry point, and what it asks.
    fn every_tool_action() -> Vec<(&'static str, fn(&Hub), Asked)> {
        vec![
            ("package install", |h| h.install_inf_with(r"C:\pkg\a.inf".into(), true), Asked::InstallPackage { path: r"C:\pkg\a.inf".into(), restore_point: true }),
            ("disable", |h| h.device_action_with(DeviceAction::Disable, ID.into(), false), asked_device(DeviceAction::Disable, false)),
            ("enable", |h| h.device_action_with(DeviceAction::Enable, ID.into(), true), asked_device(DeviceAction::Enable, true)),
            ("restart", |h| h.device_action_with(DeviceAction::Restart, ID.into(), true), asked_device(DeviceAction::Restart, true)),
            ("rollback", |h| h.device_action_with(DeviceAction::Rollback, ID.into(), true), asked_device(DeviceAction::Rollback, true)),
            ("scan", |h| h.scan(), Asked::ScanHardware),
            ("unload", |h| h.unload("beep".into()), Asked::Unload { service: "beep".into() }),
        ]
    }

    #[test]
    fn each_tool_action_asks_the_adapter_for_its_family_and_target_and_shows_what_it_told() {
        for (name, start, asked) in every_tool_action() {
            let (hub, runner, adapter) = install_hub();
            let before = reads(&adapter);
            answer_every_tool(&adapter, told("Done.", false, "pnputil said ok", false, None));
            start(&hub);
            wait_until_idle(&hub);
            assert_eq!(adapter.actions.asked(), [asked], "{name}");
            assert!(runner.launches().is_empty(), "{name}: the engine runs no script of its own");
            let st = hub.lock();
            assert_eq!(st.message, Some(("Done.".to_string(), false)), "{name}");
            assert_eq!(st.output, "pnputil said ok", "{name}: the tool's text is shown");
            assert!(!st.reboot_required, "{name}");
            drop(st);
            crate::addons::until("the list is read again", || reads(&adapter) == before + 1);
        }
    }

    #[test]
    fn a_tool_action_that_ran_shows_its_restore_note_and_a_needed_restart() {
        let (hub, _, adapter) = install_hub();
        adapter.actions.answer_device_action(told("Restart Windows to finish.", false, "", true, Some("Restore point created.")));
        hub.device_action_with(DeviceAction::Restart, ID.into(), true);
        wait_until_idle(&hub);
        let st = hub.lock();
        assert_eq!(st.message, Some(("Restore point created. Restart Windows to finish.".to_string(), false)));
        assert!(st.reboot_required, "the restart the adapter asked for is shown");
        assert!(st.restore_prompt.is_none());
    }

    #[test]
    fn a_refused_device_action_says_why_and_still_reads_the_list_again() {
        let (hub, _, adapter) = install_hub();
        let before = reads(&adapter);
        adapter.actions.answer_device_action(told("Windows refused: Access is denied.", true, "Access is denied.", false, None));
        hub.device_action_with(DeviceAction::Disable, ID.into(), false);
        wait_until_idle(&hub);
        assert_eq!(hub.lock().message, Some(("Windows refused: Access is denied.".to_string(), true)));
        assert_eq!(hub.lock().output, "Access is denied.");
        crate::addons::until("the list is read again", || reads(&adapter) == before + 1);
    }

    #[test]
    fn a_rollback_without_a_previous_driver_says_so_and_reads_the_list_again() {
        let (hub, _, adapter) = install_hub();
        let before = reads(&adapter);
        adapter.actions.answer_device_action(told("No previous driver is kept for this device.", true, "No more data is available.", false, None));
        hub.device_action_with(DeviceAction::Rollback, ID.into(), false);
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [asked_device(DeviceAction::Rollback, false)]);
        assert_eq!(hub.lock().message, Some(("No previous driver is kept for this device.".to_string(), true)));
        crate::addons::until("the list is read again", || reads(&adapter) == before + 1);
    }

    #[test]
    fn a_tool_action_that_could_not_start_a_dismissed_prompt_or_no_such_action_changes_nothing() {
        for (outcome, message) in [
            (Outcome::Failed("PowerShell finished without a result.".into()), ("PowerShell finished without a result.", true)),
            (Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()), (crate::i18n::t(CANCELLED_TEXT), false)),
            (Outcome::Unsupported, (crate::i18n::t(UNSUPPORTED_TEXT), true)),
        ] {
            for (name, start, _) in every_tool_action() {
                let (hub, _, adapter) = install_hub();
                hub.lock().output = "the last tool text".into();
                let before = reads(&adapter);
                answer_every_tool(&adapter, outcome.clone());
                start(&hub);
                wait_until_idle(&hub);
                let st = hub.lock();
                assert_eq!(st.message, Some((message.0.to_string(), message.1)), "{name}: {outcome:?}");
                assert_eq!(st.output, "the last tool text", "{name}: {outcome:?}: the last output stays");
                assert!(!st.reboot_required && st.restore_prompt.is_none(), "{name}: {outcome:?}");
                drop(st);
                std::thread::sleep(std::time::Duration::from_millis(30));
                assert_eq!(reads(&adapter), before, "{name}: {outcome:?}: nothing changed, so no re-read");
            }
        }
    }

    #[test]
    fn a_refused_restore_point_stops_a_package_install_or_device_action_and_continuing_asks_again_without_one() {
        type Start = fn(&Hub);
        let jobs: Vec<(&str, Start, Redo, Asked, Asked)> = vec![
            (
                "package install",
                |h| h.install_inf_with(r"C:\pkg\a.inf".into(), true),
                Redo::Inf(r"C:\pkg\a.inf".into()),
                Asked::InstallPackage { path: r"C:\pkg\a.inf".into(), restore_point: true },
                Asked::InstallPackage { path: r"C:\pkg\a.inf".into(), restore_point: false },
            ),
            ("restart", |h| h.device_action_with(DeviceAction::Restart, ID.into(), true), Redo::Device(DeviceAction::Restart, ID.into()), asked_device(DeviceAction::Restart, true), asked_device(DeviceAction::Restart, false)),
            ("rollback", |h| h.device_action_with(DeviceAction::Rollback, ID.into(), true), Redo::Device(DeviceAction::Rollback, ID.into()), asked_device(DeviceAction::Rollback, true), asked_device(DeviceAction::Rollback, false)),
        ];
        for (name, start, redo, first, again) in jobs {
            let (hub, _, adapter) = install_hub();
            let before = reads(&adapter);
            answer_every_tool(&adapter, Outcome::RestoreRefused("Windows already created a restore point in the last 24 hours.".into()));
            start(&hub);
            wait_until_idle(&hub);
            {
                let st = hub.lock();
                assert_eq!(st.restore_prompt, Some(RestorePrompt { reason: "Windows already created a restore point in the last 24 hours.".into(), redo }), "{name}");
                assert_eq!(st.message, None, "{name}: the change did not run, so no outcome");
            }
            assert_eq!(reads(&adapter), before, "{name}: nothing changed, so no re-read");

            answer_every_tool(&adapter, told("Done.", false, "", false, None));
            hub.continue_without_restore();
            wait_until_idle(&hub);
            assert_eq!(adapter.actions.asked(), [first, again], "{name}");
            assert!(hub.lock().restore_prompt.is_none(), "{name}");
            assert_eq!(hub.lock().message, Some(("Done.".to_string(), false)), "{name}");
        }
    }

    #[test]
    fn cancelling_after_a_refused_restore_point_for_a_package_install_asks_nothing_more() {
        let (hub, _, adapter) = install_hub();
        adapter.actions.answer_install_package(Outcome::RestoreRefused("System Restore is off on drive C:.".into()));
        hub.install_inf_with(r"C:\pkg\a.inf".into(), true);
        wait_until_idle(&hub);
        assert!(hub.lock().restore_prompt.is_some());
        hub.cancel_restore();
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked().len(), 1, "no second ask");
        let st = hub.lock();
        assert!(st.restore_prompt.is_none());
        assert_eq!(st.message, Some(("Cancelled: nothing was changed.".to_string(), false)));
    }

    /// Every job a user can start, each by its own entry point; the flag
    /// tells whether it launches the elevated runner.
    fn every_job() -> Vec<(&'static str, fn(&Hub), bool)> {
        vec![
            ("install", |h| h.install(vec!["id-1".into()]), true),
            ("install from an INF file", |h| h.install_inf(r"C:\d\a.inf".into()), true),
            ("scan", |h| h.scan(), true),
            ("unload", |h| h.unload("beep".into()), true),
            ("remove", |h| h.remove_packages(vec!["oem1.inf".into()], false), true),
            ("remove old", |h| h.remove_old(false), true),
            ("remove forced", |h| h.remove_forced("oem3.inf".into(), false), true),
            ("backup", |h| h.back_up(None, r"D:\B\Drivers".into()), true),
            ("device action", |h| h.device_action_with(DeviceAction::Disable, ID.into(), false), true),
            ("rollback", |h| h.device_action_with(DeviceAction::Rollback, ID.into(), false), true),
            ("hash", |h| h.hash_file(r"C:\no\such\file.sys".into(), HashFor::VirusTotal), false),
        ]
    }

    #[test]
    fn a_rollback_gets_the_same_stronger_warning_as_a_disable_on_protected_classes() {
        for class in ["DiskDrive", "Display", "System"] {
            assert_eq!(strong_warning(DeviceAction::Rollback, class), strong_warning(DeviceAction::Disable, class), "{class}");
            assert!(strong_warning(DeviceAction::Rollback, class).is_some());
        }
        assert_eq!(strong_warning(DeviceAction::Rollback, "Net"), None);
    }


    #[test]
    fn a_dismissed_prompt_reads_the_list_again_for_no_elevated_job() {
        for (name, start, elevated) in every_job().into_iter().filter(|j| j.2) {
            let (hub, runner, adapter) = store_hub();
            let before = reads(&adapter);
            runner.answer(crate::platform::elevation_cancelled());
            adapter.actions.answer_install_updates(Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()));
            adapter.actions.answer_remove_packages(Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()));
            adapter.actions.answer_export_packages(Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()));
            answer_every_tool(&adapter, Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()));
            start(&hub);
            wait_until_idle(&hub);
            assert!(elevated && started(&runner, &adapter), "{name}: it asked for the prompt");
            assert_eq!(reads(&adapter), before, "{name}: the list is not read again");
            assert_eq!(hub.lock().message, Some((crate::i18n::t(CANCELLED_TEXT).to_string(), false)), "{name}: told as cancelled, not as a failure");
        }
    }

    #[test]
    fn a_pending_service_state_is_not_told_as_not_loaded() {
        for code in 2..=7u32 {
            let d = KernelDriver { running: false, state_code: Some(code), start_code: Some(3), ..Default::default() };
            assert_ne!(d.unload_note(true).1, "Not loaded.", "state {code}");
        }
        let stopped = KernelDriver { running: false, state_code: Some(1), start_code: Some(3), ..Default::default() };
        assert_eq!(stopped.unload_note(true), (false, "Not loaded."));
        let unread = KernelDriver { running: false, state_code: None, ..Default::default() };
        assert_eq!(unread.unload_note(true), (false, "Not loaded."), "no state read: only a running service is loaded");
    }

    #[test]
    fn a_second_job_while_one_runs_starts_nothing_and_says_so() {
        for (name, start, _) in every_job().into_iter().filter(|j| j.2) {
            let (hub, runner, adapter) = store_hub();
            hub.lock().busy = Some("Installing\u{2026}".into());
            start(&hub);
            std::thread::sleep(std::time::Duration::from_millis(30));
            assert!(!started(&runner, &adapter), "{name}: nothing starts while another job holds the page");
            let st = hub.lock();
            assert!(st.busy_refused, "{name}: the user is told");
            assert_eq!(st.message, None, "{name}: the last outcome is kept");
            assert_eq!(st.busy.as_deref(), Some("Installing\u{2026}"), "{name}: the running job is not affected");
        }
        assert_eq!(crate::i18n::t(BUSY_TEXT), "Another driver job is running. Wait for it to finish.");
    }

    /// A file of `size` zero bytes in the temp folder, and its SHA-256.
    fn zero_file(name: &str, size: usize) -> String {
        let path = std::env::temp_dir().join(format!("upcm-tfix-{}-{name}", std::process::id()));
        std::fs::write(&path, vec![0u8; size]).unwrap();
        path.to_string_lossy().to_string()
    }

    fn hashed_within_a_few_seconds(hub: &Hub) -> Option<Hashed> {
        for _ in 0..200 {
            if let Some(h) = hub.take_hashed() {
                return Some(h);
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        None
    }

    #[test]
    fn hashing_a_file_is_not_a_job_it_neither_waits_for_one_nor_blocks_one() {
        // Not blocked by a running job, and it does not say another job runs.
        let (hub, runner, _) = install_hub();
        hub.lock().busy = Some("Installing\u{2026}".into());
        hub.hash_file(zero_file("while-busy", 10), HashFor::Copy);
        let hashed = hashed_within_a_few_seconds(&hub).expect("hashed while a job runs");
        assert!(hashed.result.is_ok(), "{hashed:?}");
        assert_eq!(hub.lock().busy.as_deref(), Some("Installing\u{2026}"), "the running job is not affected");
        assert_eq!(hub.lock().message, None, "no refusal is told");
        assert!(runner.launches().is_empty());

        // Not blocking: a job asked for while a big file is hashed starts.
        let (hub, _, adapter) = install_hub();
        hub.hash_file(zero_file("big", 16 * 1024 * 1024), HashFor::VirusTotal);
        assert_eq!(hub.lock().busy, None, "hashing does not hold the page");
        hub.scan();
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [Asked::ScanHardware], "the scan started");
        assert!(!hub.lock().busy_refused, "and was not refused");
        assert!(hashed_within_a_few_seconds(&hub).is_some());
    }

    #[test]
    fn a_streamed_hash_is_the_hash_of_the_whole_file() {
        let (hub, _, _) = install_hub();
        let path = zero_file("abc", 0);
        std::fs::write(&path, b"abc").unwrap();
        hub.hash_file(path, HashFor::Copy);
        let hashed = hashed_within_a_few_seconds(&hub).unwrap();
        assert_eq!(hashed.result, Ok("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".to_string()));
        // More than one 64 KiB piece, and a size that is no multiple of a block.
        let path = zero_file("long", 200_000);
        hub.hash_file(path, HashFor::Copy);
        let streamed = hashed_within_a_few_seconds(&hub).unwrap().result.unwrap();
        assert_eq!(streamed, crate::platform::sha256_hex(&vec![0u8; 200_000]));
        hub.hash_file(r"C:\no\such\file.sys".into(), HashFor::Copy);
        let missing = hashed_within_a_few_seconds(&hub).unwrap().result.unwrap_err();
        assert!(missing.starts_with(r"Could not read C:\no\such\file.sys: "), "{missing}");
    }

    #[test]
    fn continuing_without_a_restore_point_is_a_job_too() {
        let (hub, runner, adapter) = install_hub();
        hub.lock().restore_prompt = Some(RestorePrompt { reason: "x".into(), redo: Redo::Updates(vec!["id-1".into()]) });
        hub.lock().busy = Some("Installing\u{2026}".into());
        hub.continue_without_restore();
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!(!started(&runner, &adapter));
        assert!(hub.lock().busy_refused);
    }

    #[test]
    fn every_job_still_starts_when_nothing_runs_and_the_busy_notice_goes() {
        for (name, start, launches) in every_job() {
            let (hub, runner, adapter) = store_hub();
            hub.lock().busy_refused = true;
            start(&hub);
            wait_until_idle(&hub);
            // Hashing is not a job: it leaves the refusal alone.
            assert_eq!(hub.lock().busy_refused, !launches, "{name}: an old refusal is not shown for a job that runs");
            assert_eq!(started(&runner, &adapter), launches, "{name}");
        }
    }

    #[test]
    fn protected_classes_are_disk_storage_display_and_system() {
        for class in ["DiskDrive", "SCSIAdapter", "hdc", "Volume", "Display", "System", "Processor"] {
            assert!(protected_kind(class).is_some(), "{class}");
        }
        for class in ["Net", "Mouse", "USB", "Media", "Bluetooth", ""] {
            assert!(protected_kind(class).is_none(), "{class}");
        }
    }

    #[test]
    fn the_stronger_warning_covers_disable_and_restart_but_not_enable() {
        assert_eq!(
            strong_warning(DeviceAction::Disable, "Display").as_deref(),
            Some(format!("This is a display adapter: you may lose your screen or your boot disk until {}.", crate::i18n::t(words().system_restarts))).as_deref()
        );
        assert!(strong_warning(DeviceAction::Restart, "DiskDrive").unwrap().contains("storage device"));
        assert!(strong_warning(DeviceAction::Restart, "System").unwrap().contains("system device"));
        assert_eq!(strong_warning(DeviceAction::Enable, "Display"), None);
        assert_eq!(strong_warning(DeviceAction::Disable, "Net"), None);
    }

    #[test]
    fn a_disabled_device_is_offered_enable_and_the_others_disable() {
        let off = DeviceDriver { problem: 22, ..Default::default() };
        assert_eq!(DeviceAction::toggle_for(&off), DeviceAction::Enable);
        assert_eq!(DeviceAction::toggle_for(&DeviceDriver::default()), DeviceAction::Disable);
    }

    /// An adapter that only counts its reads, and records the actions asked
    /// of it (answering the outcomes a test sets).
    #[derive(Default)]
    struct Counting {
        reads: std::sync::atomic::AtomicUsize,
        actions: crate::addons::drivers::fake::FakeActions,
    }

    impl crate::addons::drivers::DriversAdapter for Counting {
        fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
            self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(Vec::new())
        }
        fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
            Ok(Vec::new())
        }
        fn security(&self) -> crate::addons::drivers::engine::SecurityReading {
            crate::addons::drivers::engine::SecurityReading::unreadable("this adapter does not read the security settings")
        }
        fn store(&self) -> Result<Vec<crate::addons::drivers::store::StorePackage>, String> {
            Err("this adapter does not read the driver store".into())
        }
        fn filters(&self) -> crate::addons::drivers::filters::FilterRead {
            crate::addons::drivers::filters::FilterRead::Failed("this adapter does not list filters".into())
        }
        fn signature(&self, _path: &str) -> crate::addons::drivers::signature::Signature {
            crate::addons::drivers::signature::Signature::CouldNotCheck("this adapter does not check signatures".into())
        }
        crate::addons::drivers::fake::fake_actions!(actions);
    }

    fn install_hub() -> (Hub, Arc<crate::platform::RecordingRunner>, Arc<Counting>) {
        let (ctx, runner) = AddonContext::recording();
        let adapter = Arc::new(Counting::default());
        let hub = Hub::new(ctx, adapter.clone());
        wait_until_idle(&hub);
        (hub, runner, adapter)
    }

    /// A job started: it launched a script or asked the adapter for an action.
    fn started(runner: &crate::platform::RecordingRunner, adapter: &Counting) -> bool {
        !runner.launches().is_empty() || !adapter.actions.asked().is_empty()
    }

    fn reads(adapter: &Counting) -> usize {
        adapter.reads.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn offers(ids: &[&str]) -> Option<Arc<[DriverUpdate]>> {
        Some(ids.iter().map(|id| DriverUpdate { id: id.to_string(), ..Default::default() }).collect())
    }

    fn offer_ids(hub: &Hub) -> Vec<String> {
        hub.lock().updates.as_ref().map(|u| u.iter().map(|x| x.id.clone()).collect()).unwrap_or_default()
    }

    /// What the adapter answers for an install that ran.
    fn installed(ids: &[&str], message: &str, error: bool, restart: bool, restore_note: Option<&str>) -> Outcome<UpdatesInstalled> {
        let value = UpdatesInstalled { installed: ids.iter().map(|id| id.to_string()).collect(), message: message.into(), error };
        Outcome::Ran(Ran { restore_note: restore_note.map(str::to_string), restart, value })
    }

    fn asked_install(ids: &[&str], restore_point: bool) -> Asked {
        Asked::InstallUpdates { ids: ids.iter().map(|id| id.to_string()).collect(), restore_point }
    }

    #[test]
    fn installing_asks_the_adapter_for_every_clicked_offer_and_drops_the_installed_ones() {
        let (hub, runner, adapter) = install_hub();
        hub.lock().updates = offers(&["id-1", "id-2", "id-3"]);
        let before = reads(&adapter);
        adapter.actions.answer_install_updates(installed(&["id-1", "id-2"], "Installed 2 driver updates.", false, false, None));
        hub.install(vec!["id-1".into(), "id-2".into()]);
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [asked_install(&["id-1", "id-2"], false)]);
        assert!(runner.launches().is_empty(), "the engine runs no script of its own");
        assert_eq!(hub.lock().message, Some(("Installed 2 driver updates.".to_string(), false)));
        assert_eq!(offer_ids(&hub), ["id-3"], "the installed offers leave the list");
        assert!(!hub.lock().reboot_required);
        crate::addons::until("the list is read again", || reads(&adapter) == before + 1);
    }

    #[test]
    fn an_install_with_a_restore_point_tells_its_note_and_a_needed_restart() {
        let (hub, _, adapter) = install_hub();
        adapter.actions.answer_install_updates(installed(&["id-1"], "Installed 1 driver update.", false, true, Some("Restore point created.")));
        hub.install_with(vec!["id-1".into()], true);
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [asked_install(&["id-1"], true)]);
        let st = hub.lock();
        assert_eq!(st.message, Some(("Restore point created. Installed 1 driver update.".to_string(), false)));
        assert!(st.reboot_required, "the restart the adapter asked for is shown");
        assert!(st.restore_prompt.is_none());
    }

    #[test]
    fn an_install_that_installed_nothing_says_why_and_reads_nothing_again() {
        let (hub, _, adapter) = install_hub();
        hub.lock().updates = offers(&["id-1"]);
        let before = reads(&adapter);
        adapter.actions.answer_install_updates(installed(&[], "Install failed: Windows Update no longer offers the selected updates.", true, false, None));
        hub.install(vec!["id-1".into()]);
        wait_until_idle(&hub);
        assert_eq!(hub.lock().message, Some(("Install failed: Windows Update no longer offers the selected updates.".to_string(), true)));
        assert_eq!(offer_ids(&hub), ["id-1"]);
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert_eq!(reads(&adapter), before, "nothing changed, so no re-read");
    }

    #[test]
    fn an_install_that_could_not_start_a_dismissed_prompt_or_no_such_action_changes_nothing() {
        for (outcome, message) in [
            (Outcome::Failed("PowerShell finished without a result.".into()), ("PowerShell finished without a result.", true)),
            (Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()), (crate::i18n::t(CANCELLED_TEXT), false)),
            (Outcome::Unsupported, (crate::i18n::t(UNSUPPORTED_TEXT), true)),
        ] {
            let (hub, _, adapter) = install_hub();
            hub.lock().updates = offers(&["id-1"]);
            let before = reads(&adapter);
            adapter.actions.answer_install_updates(outcome.clone());
            hub.install(vec!["id-1".into()]);
            wait_until_idle(&hub);
            let st = hub.lock();
            assert_eq!(st.message, Some((message.0.to_string(), message.1)), "{outcome:?}");
            assert!(!st.reboot_required && st.restore_prompt.is_none(), "{outcome:?}");
            drop(st);
            assert_eq!(offer_ids(&hub), ["id-1"], "{outcome:?}");
            std::thread::sleep(std::time::Duration::from_millis(30));
            assert_eq!(reads(&adapter), before, "{outcome:?}: nothing changed, so no re-read");
        }
    }

    #[test]
    fn a_refused_restore_point_asks_and_continuing_asks_the_adapter_again_without_one() {
        let (hub, _, adapter) = install_hub();
        let before = reads(&adapter);
        adapter.actions.answer_install_updates(Outcome::RestoreRefused("System Restore is off on drive C:.".into()));
        hub.install_with(vec!["id-1".into()], true);
        wait_until_idle(&hub);
        {
            let st = hub.lock();
            assert_eq!(st.restore_prompt, Some(RestorePrompt { reason: "System Restore is off on drive C:.".into(), redo: Redo::Updates(vec!["id-1".into()]) }));
            assert_eq!(st.message, None, "the change did not run, so no outcome");
        }
        assert_eq!(reads(&adapter), before, "nothing changed, so no re-read");

        adapter.actions.answer_install_updates(installed(&["id-1"], "Installed 1 driver update.", false, false, None));
        hub.continue_without_restore();
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [asked_install(&["id-1"], true), asked_install(&["id-1"], false)]);
        assert!(hub.lock().restore_prompt.is_none());
        assert_eq!(hub.lock().message, Some(("Installed 1 driver update.".to_string(), false)));
    }

    #[test]
    fn cancelling_after_a_refused_restore_point_asks_nothing_more() {
        let (hub, _, adapter) = install_hub();
        adapter.actions.answer_install_updates(Outcome::RestoreRefused("Windows already created a restore point in the last 24 hours.".into()));
        hub.install_with(vec!["id-1".into()], true);
        wait_until_idle(&hub);
        hub.cancel_restore();
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [asked_install(&["id-1"], true)], "no second ask");
        let st = hub.lock();
        assert!(st.restore_prompt.is_none());
        assert_eq!(st.message, Some(("Cancelled: nothing was changed.".to_string(), false)));
    }

    fn store_pkg(published: &str, original: &str, version: &str, devices: usize) -> StorePackage {
        StorePackage {
            published: published.into(),
            original: original.into(),
            provider: "Acme".into(),
            third_party: true,
            version: version.into(),
            devices: (0..devices).map(|i| super::store::StoreDevice { instance_id: format!("D{i}"), name: format!("Device {i}") }).collect(),
            size: Some(1_048_576),
            ..Default::default()
        }
    }

    /// oem1 old, oem2 its newer one, oem3 in use, oem4 a package the
    /// adapter says ships with the system.
    fn store_hub() -> (Hub, Arc<crate::platform::RecordingRunner>, Arc<Counting>) {
        let (hub, runner, adapter) = install_hub();
        let mut ms = store_pkg("oem4.inf", "m.inf", "1.0", 0);
        ms.provider = "Microsoft".into();
        ms.third_party = false;
        hub.lock().store = vec![store_pkg("oem1.inf", "a.inf", "1.0", 0), store_pkg("oem2.inf", "a.inf", "2.0", 0), store_pkg("oem3.inf", "b.inf", "1.0", 1), ms].into();
        (hub, runner, adapter)
    }

    fn asked_remove(names: &[&str], force: bool, restore_point: bool) -> Asked {
        Asked::RemovePackages { names: names.iter().map(|n| n.to_string()).collect(), force, restore_point }
    }

    fn asked_export(names: &[&str], folder: &str) -> Asked {
        Asked::ExportPackages { names: names.iter().map(|n| n.to_string()).collect(), folder: folder.into() }
    }

    /// What the adapter answers for a store job that ran: each package done
    /// (`None`) or not, with the system's reason.
    fn package_runs(runs: &[(&str, Option<&str>)], restart: bool, restore_note: Option<&str>) -> Outcome<PackageRuns> {
        let value = runs.iter().map(|(name, why)| PackageRun { name: name.to_string(), result: why.map_or(Ok(()), |w| Err(w.to_string())) }).collect();
        Outcome::Ran(Ran { restore_note: restore_note.map(str::to_string), restart, value: Ok(value) })
    }

    #[test]
    fn removing_asks_the_adapter_without_force_and_reads_the_store_again() {
        let (hub, runner, adapter) = store_hub();
        let before = reads(&adapter);
        adapter.actions.answer_remove_packages(package_runs(&[("oem1.inf", None)], false, None));
        hub.remove_packages(vec!["oem1.inf".into()], false);
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [asked_remove(&["oem1.inf"], false, false)]);
        assert!(runner.launches().is_empty(), "the engine runs no script of its own");
        assert_eq!(hub.lock().message, Some(("Removed 1 package, freed 1.0 MB.".to_string(), false)));
        assert!(!hub.lock().reboot_required);
        crate::addons::until("the store is read again", || reads(&adapter) == before + 1);
    }

    #[test]
    fn removing_with_a_restore_point_hands_the_choice_over_and_tells_the_note_and_a_restart() {
        let (hub, _, adapter) = store_hub();
        adapter.actions.answer_remove_packages(package_runs(&[("oem1.inf", None)], true, Some("Restore point created.")));
        hub.remove_packages(vec!["oem1.inf".into()], true);
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [asked_remove(&["oem1.inf"], false, true)]);
        assert_eq!(hub.lock().message, Some(("Restore point created. Removed 1 package, freed 1.0 MB.".to_string(), false)));
        assert!(hub.lock().reboot_required, "the restart the adapter asked for is shown");
    }

    #[test]
    fn a_package_in_use_a_system_one_and_an_unknown_one_are_refused_without_asking_the_adapter() {
        let (hub, _, adapter) = store_hub();
        let before = reads(&adapter);
        hub.remove_packages(vec!["oem3.inf".into(), "oem4.inf".into(), "oem9.inf".into()], true);
        wait_until_idle(&hub);
        assert!(adapter.actions.asked().is_empty(), "nothing to remove, so nothing is asked");
        let (text, error) = hub.lock().message.clone().unwrap();
        assert!(error);
        let system = crate::i18n::t(words().ships_with_system);
        assert_eq!(text, format!("Not removed: oem3.inf (a device uses it)\nNot removed: oem4.inf ({system})\nNot removed: oem9.inf (it is not in the driver store)"));
        assert_eq!(reads(&adapter), before);
    }

    #[test]
    fn what_is_in_use_or_ships_with_the_system_is_left_out_and_named_in_the_outcome() {
        let (hub, _, adapter) = store_hub();
        adapter.actions.answer_remove_packages(package_runs(&[("oem1.inf", None)], false, None));
        hub.remove_packages(vec!["oem1.inf".into(), "oem3.inf".into(), "oem4.inf".into()], false);
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [asked_remove(&["oem1.inf"], false, false)]);
        let system = crate::i18n::t(words().ships_with_system);
        assert_eq!(hub.lock().message, Some((format!("Removed 1 package, freed 1.0 MB.\nNot removed: oem3.inf (a device uses it)\nNot removed: oem4.inf ({system})"), false)));
    }

    #[test]
    fn only_the_explicit_single_package_option_uses_force() {
        let (hub, _, adapter) = store_hub();
        adapter.actions.answer_remove_packages(package_runs(&[("oem3.inf", None)], false, None));
        hub.remove_forced("oem3.inf".into(), false);
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [asked_remove(&["oem3.inf"], true, false)]);

        let (hub, _, adapter) = store_hub();
        hub.remove_packages(vec!["oem3.inf".into()], false);
        wait_until_idle(&hub);
        assert!(adapter.actions.asked().is_empty(), "a plain removal of a package in use never reaches the adapter");

        let (hub, _, adapter) = store_hub();
        hub.remove_forced("oem4.inf".into(), false);
        wait_until_idle(&hub);
        assert!(adapter.actions.asked().is_empty(), "not even forced is a system package handed over");
    }

    #[test]
    fn remove_old_asks_only_for_the_old_packages_no_device_uses() {
        let (hub, _, adapter) = store_hub();
        adapter.actions.answer_remove_packages(package_runs(&[("oem1.inf", None)], false, None));
        hub.remove_old(false);
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [asked_remove(&["oem1.inf"], false, false)]);

        let (hub, _, adapter) = store_hub();
        hub.lock().store = vec![store_pkg("oem2.inf", "a.inf", "2.0", 0)].into();
        hub.remove_old(false);
        wait_until_idle(&hub);
        assert!(adapter.actions.asked().is_empty(), "nothing is old");
    }

    #[test]
    fn a_failed_package_is_named_with_the_systems_reason_and_nothing_is_read_again() {
        let (hub, _, adapter) = store_hub();
        let before = reads(&adapter);
        adapter.actions.answer_remove_packages(package_runs(&[("oem1.inf", Some("Access is denied"))], false, None));
        hub.remove_packages(vec!["oem1.inf".into()], false);
        wait_until_idle(&hub);
        assert_eq!(hub.lock().message, Some(("Not removed: oem1.inf (Access is denied)".to_string(), true)));
        assert_eq!(reads(&adapter), before, "nothing was removed, so no re-read");
    }

    #[test]
    fn a_removal_whose_result_is_unreadable_a_cancelled_one_a_failed_one_and_an_unsupported_one_change_nothing() {
        let cases = [
            (Outcome::Ran(Ran { restore_note: None, restart: false, value: Err("Unknown mode".into()) }), ("Removal failed: Unknown mode", true)),
            (Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()), (crate::i18n::t(CANCELLED_TEXT), false)),
            (Outcome::Failed("Could not start PowerShell.".into()), ("Could not start PowerShell.", true)),
            (Outcome::Unsupported, (crate::i18n::t(UNSUPPORTED_TEXT), true)),
        ];
        for (outcome, (text, error)) in cases {
            let (hub, _, adapter) = store_hub();
            let before = reads(&adapter);
            adapter.actions.answer_remove_packages(outcome.clone());
            hub.remove_packages(vec!["oem1.inf".into()], true);
            wait_until_idle(&hub);
            assert_eq!(hub.lock().message, Some((text.to_string(), error)), "{outcome:?}");
            assert!(hub.lock().restore_prompt.is_none());
            assert_eq!(reads(&adapter), before, "{outcome:?}: nothing is read again");
        }
    }

    #[test]
    fn a_refused_restore_point_stops_the_removal_and_continuing_asks_again_without_one() {
        let (hub, _, adapter) = store_hub();
        adapter.actions.answer_remove_packages(Outcome::RestoreRefused("Windows already created a restore point in the last 24 hours.".into()));
        hub.remove_forced("oem3.inf".into(), true);
        wait_until_idle(&hub);
        assert_eq!(hub.lock().restore_prompt.as_ref().map(|p| p.reason.as_str()), Some("Windows already created a restore point in the last 24 hours."));
        assert_eq!(hub.lock().restore_prompt.as_ref().map(|p| p.redo.clone()), Some(Redo::Remove { names: vec!["oem3.inf".into()], force: true }));
        adapter.actions.answer_remove_packages(package_runs(&[("oem3.inf", None)], false, None));
        hub.continue_without_restore();
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [asked_remove(&["oem3.inf"], true, true), asked_remove(&["oem3.inf"], true, false)]);
        assert_eq!(hub.lock().message, Some(("Removed 1 package, freed 1.0 MB.".to_string(), false)));
    }

    #[test]
    fn a_stopped_hub_asks_for_no_removal_and_no_backup() {
        let (hub, _, adapter) = store_hub();
        hub.stop();
        hub.remove_packages(vec!["oem1.inf".into()], false);
        hub.back_up(None, r"D:\B\Drivers 2026-11-23".into());
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(adapter.actions.asked().is_empty());
    }

    #[test]
    fn backing_up_everything_exports_every_third_party_package_into_the_folder() {
        let (hub, runner, adapter) = store_hub();
        let before = reads(&adapter);
        let folder = r"D:\B\Drivers 2026-11-23";
        adapter.actions.answer_export_packages(package_runs(&[("oem1.inf", None), ("oem2.inf", None), ("oem3.inf", None)], false, None));
        hub.back_up(None, folder.into());
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [asked_export(&["oem1.inf", "oem2.inf", "oem3.inf"], folder)], "the system package is not exported");
        assert!(runner.launches().is_empty());
        assert_eq!(hub.lock().message, Some((format!("Backed up 3 driver packages to {folder}."), false)));
        assert_eq!(reads(&adapter), before, "a backup changes nothing, so no re-read");
    }

    #[test]
    fn backing_up_the_selected_exports_only_those_and_lists_failures() {
        let (hub, _, adapter) = store_hub();
        let folder = r"D:\B\Drivers 2026-11-23";
        adapter.actions.answer_export_packages(package_runs(&[("oem2.inf", None), ("oem3.inf", Some("Not found"))], false, None));
        hub.back_up(Some(vec!["oem3.inf".into(), "oem2.inf".into(), "oem4.inf".into()]), folder.into());
        wait_until_idle(&hub);
        assert_eq!(adapter.actions.asked(), [asked_export(&["oem2.inf", "oem3.inf"], folder)], "the system package is dropped");
        assert_eq!(hub.lock().message, Some((format!("Backed up 1 driver package to {folder}.\nNot backed up: oem3.inf (Not found)"), false)));
    }

    #[test]
    fn a_backup_with_nothing_third_party_asks_nothing_and_says_so() {
        let (hub, _, adapter) = store_hub();
        hub.back_up(Some(vec!["oem4.inf".into()]), r"D:\B".into());
        wait_until_idle(&hub);
        assert!(adapter.actions.asked().is_empty());
        assert_eq!(hub.lock().message, Some(("There is no third-party driver package to back up.".to_string(), true)));
    }

    #[test]
    fn a_backup_that_could_not_run_says_why_and_a_dismissed_prompt_is_a_cancel() {
        let cases = [
            (Outcome::Ran(Ran { restore_note: None, restart: false, value: Err("Access to the path is denied.".into()) }), ("Backup failed: Access to the path is denied.", true)),
            (Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()), (crate::i18n::t(CANCELLED_TEXT), false)),
            (Outcome::Failed("Could not start PowerShell.".into()), ("Could not start PowerShell.", true)),
            (Outcome::Unsupported, (crate::i18n::t(UNSUPPORTED_TEXT), true)),
        ];
        for (outcome, (text, error)) in cases {
            let (hub, _, adapter) = store_hub();
            adapter.actions.answer_export_packages(outcome.clone());
            hub.back_up(None, r"D:\B".into());
            wait_until_idle(&hub);
            assert_eq!(adapter.actions.asked(), [asked_export(&["oem1.inf", "oem2.inf", "oem3.inf"], r"D:\B")], "a backup makes no restore point");
            assert_eq!(hub.lock().message, Some((text.to_string(), error)), "{outcome:?}");
        }
    }

    #[test]
    #[ignore]
    fn lists_this_pc() {
        let devices = SystemAdapter::from_context(&AddonContext::system(crate::availability::Availability::this_system())).devices().expect("devices listed");
        let kernel = SystemAdapter::from_context(&AddonContext::system(crate::availability::Availability::this_system())).kernel().expect("driver services listed");
        let present = devices.iter().filter(|d| d.present).count();
        println!("devices with a driver: {} ({} present)", devices.len(), present);
        for d in devices.iter().filter(|d| d.present && d.third_party()).take(12) {
            println!("  {:<45} {:<12} {:<22} {} {}", d.name, d.class, d.provider, d.version, d.date);
        }
        let loaded = kernel.iter().filter(|k| k.running).count();
        let sized = kernel.iter().filter(|k| k.image_size.is_some()).count();
        let mem: u64 = kernel.iter().filter_map(|k| k.image_size).sum();
        println!("kernel drivers: {} ({} loaded, {} with size, {} MB)", kernel.len(), loaded, sized, mem / 1_048_576);
        for k in kernel.iter().filter(|k| k.running).take(5) {
            println!("  {:<40} {:<10} {:<8} {:<14} {:<22} idx={:?} size={:?}", k.display, k.service, k.start_type, k.version, k.vendor, k.load_index, k.image_size);
        }
        assert!(present > 10);
        assert!(loaded > 10);
    }

    /// Asks this system's adapter for updates (Windows Update: 10–60 s):
    /// `cargo test -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn checks_windows_update() {
        let devices = SystemAdapter::from_context(&AddonContext::system(crate::availability::Availability::this_system())).devices().expect("devices listed");
        let adapter = SystemAdapter::from_context(&AddonContext::system(crate::availability::Availability::this_system()));
        let crate::addons::drivers::action::Search::Found(mut list) = adapter.search_updates(&AtomicBool::new(false)) else { panic!("search ok") };
        match_updates(&devices, &mut list);
        println!("updates: {}", list.len());
        for u in &list {
            let dev = u.device.as_ref().and_then(|id| devices.iter().find(|d| &d.instance_id == id));
            println!("  {} | offered {} | device {:?} installed {:?} | newer {:?}", u.title, u.version, dev.map(|d| &d.name), dev.map(|d| &d.version), u.newer);
        }
    }
}

#[cfg(test)]
mod kernel_scope_tests {
    use super::*;

    fn sample() -> Vec<KernelDriver> {
        let k = |service: &str, running: bool, vendor: &str, kind: KernelKind, size: Option<u64>| KernelDriver {
            service: service.into(),
            running,
            // As the Windows adapter reads them.
            third_party: crate::addons::drivers::windows_listing::third_party_on_windows(vendor),
            vendor: vendor.into(),
            kind,
            image_size: size,
            ..Default::default()
        };
        vec![
            k("ntfs", true, "Microsoft Corporation", KernelKind::FileSystem, Some(3_000_000)),
            k("disk", true, "Microsoft Corporation", KernelKind::Kernel, Some(100_000)),
            k("nvlddmkm", true, "NVIDIA Corporation", KernelKind::Kernel, Some(40_000_000)),
            k("vbox", false, "Oracle Corporation", KernelKind::Kernel, None),
            k("fastfat", false, "Microsoft Corporation", KernelKind::FileSystem, None),
            k("beep", false, "", KernelKind::Kernel, None),
        ]
    }

    fn services(scope: KernelScope, list: &[KernelDriver]) -> Vec<&str> {
        list.iter().filter(|d| scope.matches(d, None)).map(|d| d.service.as_str()).collect()
    }

    #[test]
    fn scopes_filter_the_list() {
        let list = sample();
        assert_eq!(services(KernelScope::All, &list).len(), 6);
        assert_eq!(services(KernelScope::Loaded, &list), ["ntfs", "disk", "nvlddmkm"]);
        assert_eq!(services(KernelScope::NotLoaded, &list), ["vbox", "fastfat", "beep"]);
        assert_eq!(services(KernelScope::ThirdParty, &list), ["nvlddmkm", "vbox"]);
        assert_eq!(services(KernelScope::FileSystem, &list), ["ntfs", "fastfat"]);
    }

    #[test]
    fn scopes_keep_a_fixed_order_and_labels() {
        let labels: Vec<&str> = KernelScope::ALL.iter().map(|s| s.label()).collect();
        assert_eq!(labels, ["All", "Loaded", "Not loaded", "Third-party", "File system"]);
        assert_eq!(KernelScope::default(), KernelScope::All);
    }

    #[test]
    fn scope_counts_match_the_sample() {
        let list = sample();
        let counts: Vec<usize> = KernelScope::ALL.iter().map(|s| s.count(&list, &SignatureBook::default())).collect();
        assert_eq!(counts, [6, 3, 3, 2, 2]);
    }

    #[test]
    fn four_figures_of_the_sample() {
        let f = KernelFigures::of(&sample());
        assert_eq!(f, KernelFigures { drivers: 6, loaded: 3, third_party: 2, memory: Some(43_100_000) });
    }

    #[test]
    fn kernel_memory_counts_only_loaded_images() {
        let mut list = sample();
        list[3].image_size = Some(9_999);
        assert_eq!(KernelFigures::of(&list).memory, Some(43_100_000));
    }

    fn on_disk(service: &str, path: &str, size: u64) -> KernelDriver {
        KernelDriver { service: service.into(), running: true, path: path.into(), image_size: Some(size), ..Default::default() }
    }

    #[test]
    fn a_service_in_a_pending_state_counts_as_loaded() {
        for code in [2, 3, 4, 5, 6, 7] {
            let d = KernelDriver { running: code == 4, state_code: Some(code), ..Default::default() };
            assert!(KernelScope::Loaded.matches(&d, None), "state {code}");
            assert!(!KernelScope::NotLoaded.matches(&d, None), "state {code}");
        }
        let stopped = KernelDriver { state_code: Some(1), ..Default::default() };
        assert!(KernelScope::NotLoaded.matches(&stopped, None) && !KernelScope::Loaded.matches(&stopped, None));
    }

    #[test]
    fn two_services_on_one_file_add_its_size_once() {
        let rows = [on_disk("a", r"C:\Windows\System32\drivers\x.sys", 500), on_disk("b", r"c:\windows\system32\DRIVERS\X.SYS", 500), on_disk("c", r"C:\y.sys", 7)];
        assert_eq!(KernelFigures::of(&rows).memory, Some(507));
    }

    #[test]
    fn an_unreadable_module_list_makes_memory_unknown_not_zero() {
        let mut rows = [on_disk("a", r"C:\x.sys", 0)];
        rows[0].image_size = None;
        rows[0].modules_unread = true;
        let f = KernelFigures::of(&rows);
        assert_eq!(f.memory, None);
        assert_eq!(f.loaded, 1);
    }

    #[test]
    fn four_figures_of_an_empty_list() {
        assert_eq!(KernelFigures::of(&[]), KernelFigures { memory: Some(0), ..Default::default() });
    }

    #[test]
    fn a_saved_index_picks_the_scope_and_an_unknown_one_falls_back_to_all() {
        let read = |v: serde_json::Value| serde_json::from_value::<KernelScope>(v).unwrap();
        assert_eq!(read(serde_json::json!(3)), KernelScope::ThirdParty);
        assert_eq!(read(serde_json::json!(4)), KernelScope::FileSystem);
        assert_eq!(read(serde_json::json!(9)), KernelScope::All);
        assert_eq!(read(serde_json::json!("everything")), KernelScope::All);
    }

    #[test]
    fn a_scope_is_saved_and_read_by_its_command_line_name() {
        let names: Vec<serde_json::Value> = KernelScope::ALL.iter().map(|s| serde_json::to_value(s).unwrap()).collect();
        assert_eq!(names, ["all", "loaded", "not-loaded", "third-party", "file-system"]);
        for scope in KernelScope::ALL {
            assert_eq!(serde_json::from_value::<KernelScope>(serde_json::to_value(scope).unwrap()).unwrap(), scope);
        }
        assert_eq!(KernelScope::parse("Not-Loaded"), Some(KernelScope::NotLoaded), "case does not matter");
        assert_eq!(KernelScope::parse("kernel"), None);
    }

    #[test]
    fn the_file_system_scope_follows_the_service_type_not_its_label() {
        let fs = KernelDriver { kind: KernelKind::FileSystem, ..Default::default() };
        assert!(KernelScope::FileSystem.matches(&fs, None));
        assert_eq!(KernelKind::FileSystem.label(), "File system");
        assert!(!KernelScope::FileSystem.matches(&KernelDriver::default(), None), "a plain kernel driver");
    }

    #[test]
    fn the_unsigned_scope_lists_only_modules_whose_check_found_no_signature() {
        let mut list = sample();
        let mut book = SignatureBook::default();
        for d in list.iter_mut() {
            d.path = format!(r"C:\drivers\{}.sys", d.service);
        }
        book.insert(r"C:\drivers\nvlddmkm.sys", Signature::Whql { signer: "x".into() });
        book.insert(r"C:\DRIVERS\vbox.sys", Signature::Unsigned);
        book.insert(r"C:\drivers\beep.sys", Signature::CouldNotCheck("busy".into()));
        // ntfs, disk and fastfat were not checked yet.
        let unsigned: Vec<&str> = list.iter().filter(|d| KernelScope::Unsigned.matches(d, book.of(&d.path))).map(|d| d.service.as_str()).collect();
        assert_eq!(unsigned, ["vbox"], "not checked and could not check are not unsigned");
        assert_eq!(KernelScope::Unsigned.count(&list, &book), 1);
        assert_eq!(KernelScope::SHOWN.map(|s| s.label()), ["All", "Loaded", "Not loaded", "Third-party", "File system", "Unsigned"]);
        assert_eq!(KernelScope::Unsigned.count(&list, &SignatureBook::default()), 0, "nothing is unsigned before a check says so");
        assert_eq!(KernelScope::parse("Unsigned"), Some(KernelScope::Unsigned));
        assert_eq!(serde_json::to_value(KernelScope::Unsigned).unwrap(), "unsigned");
        assert_eq!(serde_json::from_value::<KernelScope>(serde_json::json!("unsigned")).unwrap(), KernelScope::Unsigned, "it is saved by its name");
        assert_eq!(KernelScope::from_index(4), KernelScope::FileSystem, "saved indexes keep their meaning");
    }
}

/// Signature checks in the hub (#25): background, cached and stopped with
/// the add-on.
#[cfg(test)]
mod signature_tests {
    use super::*;
    use crate::addons::until;
    use std::sync::atomic::AtomicUsize;

    /// An adapter of two kernel drivers and one device, whose signature
    /// checks are counted and can be held.
    struct KernelAdapter {
        kernel: Vec<KernelDriver>,
        devices: Vec<DeviceDriver>,
        checks: AtomicUsize,
        gate: Mutex<()>,
        verdict: fn(&str) -> Signature,
    }

    impl DriversAdapter for KernelAdapter {
        fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
            Ok(self.devices.clone())
        }
        fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
            Ok(self.kernel.clone())
        }
        fn signature(&self, path: &str) -> Signature {
            let _held = self.gate.lock().unwrap();
            self.checks.fetch_add(1, Ordering::SeqCst);
            (self.verdict)(path)
        }
        fn security(&self) -> crate::addons::drivers::engine::SecurityReading {
            crate::addons::drivers::engine::SecurityReading::unreadable("this adapter does not read the security settings")
        }
        fn store(&self) -> Result<Vec<crate::addons::drivers::store::StorePackage>, String> {
            Err("this adapter does not read the driver store".into())
        }
        fn filters(&self) -> crate::addons::drivers::filters::FilterRead {
            crate::addons::drivers::filters::FilterRead::Failed("this adapter does not list filters".into())
        }
        crate::addons::drivers::fake::fake_actions!();
    }

    fn driver(service: &str, path: &str) -> KernelDriver {
        KernelDriver { service: service.into(), path: path.into(), ..Default::default() }
    }

    fn by_name(path: &str) -> Signature {
        if path.ends_with("bad.sys") {
            Signature::Unsigned
        } else if path.ends_with("camo.inf") {
            Signature::Signed { signer: "Reincubate Ltd".into() }
        } else {
            Signature::Whql { signer: crate::addons::drivers::signature::WHQL_PUBLISHER.into() }
        }
    }

    fn adapter(kernel: &[(&str, &str)], verdict: fn(&str) -> Signature) -> Arc<KernelAdapter> {
        Arc::new(KernelAdapter {
            kernel: kernel.iter().map(|(s, p)| driver(s, p)).collect(),
            devices: vec![DeviceDriver { inf: "camo.inf".into(), ..Default::default() }],
            checks: AtomicUsize::new(0),
            gate: Mutex::new(()),
            verdict,
        })
    }

    fn hub(adapter: &Arc<KernelAdapter>) -> Hub {
        let (ctx, _) = AddonContext::recording();
        Hub::new(ctx, adapter.clone())
    }

    fn settled(hub: &Hub) {
        until("the signature pass ends", || !hub.signing.running.load(Ordering::SeqCst));
    }

    #[test]
    fn the_list_is_shown_before_the_signatures_are_known_and_they_arrive_later() {
        let r = adapter(&[("good", r"C:\d\good.sys"), ("bad", r"C:\d\bad.sys")], by_name);
        let hub = hub(&r);
        let held = r.gate.lock().unwrap();
        hub.refresh_now();
        assert_eq!(hub.lock().kernel.len(), 2, "the list is there");
        assert!(hub.lock().signatures.is_empty(), "no signature while the check is held");
        drop(held);
        until("the signatures arrive", || hub.lock().signatures.len() == 3);
        let st = hub.lock();
        assert!(matches!(st.signatures.of(r"C:\d\good.sys"), Some(Signature::Whql { .. })));
        assert_eq!(st.signatures.of(r"c:\d\BAD.sys"), Some(&Signature::Unsigned));
        let inf = st.devices[0].inf_path();
        assert!(matches!(st.signatures.of(&inf), Some(Signature::Signed { .. })), "a device's driver is its INF");
    }

    #[test]
    fn a_file_is_checked_once_while_its_path_size_and_time_stay_the_same() {
        let dir = std::env::temp_dir().join(format!("upm-sig-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("one.sys");
        std::fs::write(&file, b"v1").unwrap();
        let path = file.to_string_lossy().to_string();
        let r = adapter(&[("one", &path)], by_name);
        let hub = hub(&r);

        hub.refresh_now();
        settled(&hub);
        let first = r.checks.load(Ordering::SeqCst);
        assert_eq!(first, 2, "the driver and the device's INF");
        hub.refresh_now();
        settled(&hub);
        assert_eq!(r.checks.load(Ordering::SeqCst), first, "a second listing asks nothing again");

        std::fs::write(&file, b"version two").unwrap();
        hub.refresh_now();
        settled(&hub);
        assert_eq!(r.checks.load(Ordering::SeqCst), first + 1, "a changed file is checked again, the INF is not");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_failed_check_is_told_and_tried_again_on_the_next_listing() {
        let r = adapter(&[("busy", r"C:\d\busy.sys")], |p| if p.ends_with("busy.sys") { Signature::CouldNotCheck("in use".into()) } else { Signature::Unsigned });
        let hub = hub(&r);
        hub.refresh_now();
        settled(&hub);
        assert_eq!(hub.lock().signatures.of(r"C:\d\busy.sys"), Some(&Signature::CouldNotCheck("in use".into())));
        let before = r.checks.load(Ordering::SeqCst);
        hub.refresh_now();
        settled(&hub);
        assert_eq!(r.checks.load(Ordering::SeqCst), before + 1, "only the failed one is tried again");
    }

    #[test]
    fn turning_the_add_on_off_ends_the_pass_and_starts_nothing() {
        let many: Vec<(String, String)> = (0..40).map(|i| (format!("s{i}"), format!(r"C:\d\s{i}.sys"))).collect();
        let pairs: Vec<(&str, &str)> = many.iter().map(|(s, p)| (s.as_str(), p.as_str())).collect();
        let r = adapter(&pairs, by_name);
        let hub = hub(&r);
        let held = r.gate.lock().unwrap();
        hub.refresh_now();
        until("the first check waits at the gate", || !hub.signing.running.load(Ordering::SeqCst) || r.checks.load(Ordering::SeqCst) == 0);
        hub.stop();
        drop(held);
        settled(&hub);
        let done = r.checks.load(Ordering::SeqCst);
        assert!(done <= 1, "at most the check under way ends, not the other {} files: {done}", pairs.len());
        assert!(hub.lock().signatures.is_empty(), "nothing is published once off");

        hub.refresh();
        hub.refresh_now();
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(r.checks.load(Ordering::SeqCst), done, "no new check starts while off");
        assert!(!hub.signing.running.load(Ordering::SeqCst));
    }

    #[test]
    fn checking_signatures_runs_no_program_and_asks_for_no_elevation() {
        let r = adapter(&[("good", r"C:\d\good.sys")], by_name);
        let (ctx, runner) = AddonContext::recording();
        let hub = Hub::new(ctx, r.clone());
        hub.refresh_now();
        settled(&hub);
        assert_eq!(hub.lock().signatures.len(), 2);
        assert!(runner.launches().is_empty(), "WinVerifyTrust is called in the app: no PowerShell, no UAC");
    }
}

/// Searching for driver updates, by hand and when the page opens, through
/// the adapter fake.
#[cfg(test)]
mod search_tests {
    use super::*;
    use crate::addons::drivers::action::Search;
    use crate::addons::drivers::fake::{Asked, FakeAdapter};

    /// A hub over the fake, its listing done, with one device at driver
    /// version 2.0.0.0 for hardware PCI\X.
    fn hub() -> (Hub, Arc<FakeAdapter>, Arc<crate::platform::RecordingRunner>) {
        let (ctx, runner) = AddonContext::recording();
        let fake = Arc::new(FakeAdapter::default());
        let hub = Hub::new(ctx, fake.clone());
        idle(&hub);
        let dev = DeviceDriver { instance_id: "dev".into(), hardware_ids: vec!["PCI\\X".into()], version: "2.0.0.0".into(), present: true, ..Default::default() };
        hub.lock().devices = vec![dev].into();
        (hub, fake, runner)
    }

    fn idle(hub: &Hub) {
        crate::addons::until("the hub is idle", || {
            let st = hub.lock();
            st.busy.is_none() && !st.listing
        });
    }

    /// An update for PCI\X at `version`.
    fn offer(id: &str, version: &str) -> DriverUpdate {
        DriverUpdate { id: id.into(), title: format!("Acme ({version})"), hardware_id: "PCI\\X".into(), version: version.into(), ..Default::default() }
    }

    #[test]
    fn a_search_by_hand_asks_the_adapter_and_shows_the_updates_matched_to_the_listed_drivers() {
        let (hub, fake, runner) = hub();
        fake.actions.answer_search(Search::Found(vec![offer("u1", "3.0.0.0"), offer("u2", "1.0.0.0")]));
        hub.check_updates();
        idle(&hub);
        assert_eq!(fake.actions.asked(), [Asked::SearchUpdates]);
        assert!(runner.launches().is_empty(), "the engine runs no program of its own");
        let st = hub.lock();
        let updates = st.updates.as_ref().expect("the updates are shown");
        let seen: Vec<_> = updates.iter().map(|u| (u.id.as_str(), u.device.as_deref(), u.newer)).collect();
        assert_eq!(seen, [("u1", Some("dev"), Some(true)), ("u2", Some("dev"), Some(false))]);
        assert!(!st.checked_at.is_empty(), "the page says when it checked");
        assert_eq!(st.hand_check.as_ref().map(|c| c.newer), Some(1), "Summary counts the one newer driver");
        assert_eq!(st.message, None);
    }

    #[test]
    fn a_search_when_the_page_opens_shows_its_updates_but_is_not_kept_for_summary() {
        let (hub, fake, _) = hub();
        fake.actions.answer_search(Search::Found(vec![offer("u1", "3.0.0.0")]));
        hub.check_updates_on_open();
        idle(&hub);
        assert_eq!(fake.actions.asked(), [Asked::SearchUpdates]);
        let st = hub.lock();
        assert_eq!(st.updates.as_ref().map(|u| u.len()), Some(1));
        assert_eq!(st.hand_check, None);
    }

    #[test]
    fn a_search_that_finds_nothing_shows_an_empty_list_and_no_newer_driver() {
        let (hub, fake, _) = hub();
        fake.actions.answer_search(Search::Found(Vec::new()));
        hub.check_updates();
        idle(&hub);
        let st = hub.lock();
        assert_eq!(st.updates.as_ref().map(|u| u.len()), Some(0));
        assert_eq!(st.hand_check.as_ref().map(|c| c.newer), Some(0));
        assert_eq!(st.message, None);
    }

    #[test]
    fn a_failed_search_says_why_and_keeps_the_last_updates_and_summary() {
        let (hub, fake, _) = hub();
        fake.actions.answer_search(Search::Found(vec![offer("u1", "3.0.0.0")]));
        hub.check_updates();
        idle(&hub);
        fake.actions.answer_search(Search::Failed("0x8024402c".into()));
        hub.check_updates();
        idle(&hub);
        let st = hub.lock();
        assert_eq!(st.message, Some((format!("{}: 0x8024402c", crate::i18n::t(words().search_failed)), true)));
        assert_eq!(st.updates.as_ref().map(|u| u.len()), Some(1), "the last updates stay");
        assert_eq!(st.hand_check.as_ref().map(|c| c.newer), Some(1), "Summary keeps the last check");
    }

    #[test]
    fn a_system_without_an_update_search_changes_nothing_on_the_page() {
        let (hub, fake, _) = hub();
        hub.check_updates();
        idle(&hub);
        assert_eq!(fake.actions.asked(), [Asked::SearchUpdates]);
        let st = hub.lock();
        assert!(st.updates.is_none() && st.hand_check.is_none() && st.message.is_none() && st.checked_at.is_empty());
    }

    #[test]
    fn a_search_by_hand_while_another_job_runs_is_refused_and_says_so() {
        let (hub, fake, _) = hub();
        hub.lock().busy = Some("Installing\u{2026}".into());
        hub.check_updates();
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!(fake.actions.asked().is_empty(), "no search starts");
        let st = hub.lock();
        assert!(st.busy_refused, "the user is told");
        assert_eq!(st.busy.as_deref(), Some("Installing\u{2026}"), "the running job is not affected");
    }

    #[test]
    fn a_search_the_page_starts_by_itself_is_refused_silently() {
        let (hub, fake, _) = hub();
        hub.lock().busy = Some("Installing\u{2026}".into());
        hub.check_updates_on_open();
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!(fake.actions.asked().is_empty());
        let st = hub.lock();
        assert!(!st.busy_refused);
        assert_eq!(st.message, None);
    }

    #[test]
    fn a_search_that_runs_clears_an_old_refusal() {
        let (hub, fake, _) = hub();
        hub.lock().busy_refused = true;
        fake.actions.answer_search(Search::Found(Vec::new()));
        hub.check_updates();
        idle(&hub);
        assert!(!hub.lock().busy_refused);
    }

    #[test]
    fn stopping_the_hub_halts_a_slow_search_at_once_and_drops_its_outcome() {
        let (hub, fake, _) = hub();
        fake.actions.hold_search();
        hub.check_updates();
        crate::addons::until("the search is asked", || fake.actions.asked() == [Asked::SearchUpdates]);
        hub.stop();
        crate::addons::until("the search is halted", || fake.actions.searches_halted() == 1);
        std::thread::sleep(std::time::Duration::from_millis(30));
        let st = hub.lock();
        assert!(st.updates.is_none() && st.message.is_none(), "its outcome is dropped");
    }
}

#[cfg(test)]
mod check_tests {
    use super::*;

    /// Updates for the one device of [`state`] at these versions (empty:
    /// for no known device).
    fn found(versions: &[&str]) -> Result<Vec<DriverUpdate>, String> {
        Ok(versions
            .iter()
            .enumerate()
            .map(|(i, v)| DriverUpdate { id: format!("u{i}"), version: v.to_string(), hardware_id: if v.is_empty() { String::new() } else { "PCI\\X".into() }, ..Default::default() })
            .collect())
    }

    /// A state with one device at driver version 2.0.0.0.
    fn state() -> State {
        let dev = DeviceDriver { instance_id: "dev".into(), hardware_ids: vec!["PCI\\X".into()], version: "2.0.0.0".into(), present: true, ..Default::default() };
        State { devices: vec![dev].into(), ..Default::default() }
    }

    #[test]
    fn only_a_check_by_hand_is_kept_for_summary() {
        let mut st = state();
        publish_check(&mut st, found(&["3.0.0.0"]), false, "09:00");
        assert_eq!(st.hand_check, None, "a check made when the page opened does not count");
        assert_eq!(st.checked_at, "09:00", "the page still shows it");

        publish_check(&mut st, found(&["3.0.0.0", "", "1.0.0.0"]), true, "14:03");
        assert_eq!(st.hand_check, Some(HandCheck { newer: 2, at: "14:03".into() }));

        publish_check(&mut st, found(&[]), false, "15:00");
        assert_eq!(st.hand_check, Some(HandCheck { newer: 2, at: "14:03".into() }), "a later automatic check changes nothing on Summary");
        assert_eq!(st.updates.as_ref().map(|u| u.len()), Some(0), "but the page shows its outcome");
    }

    #[test]
    fn a_failed_check_keeps_the_last_one() {
        let mut st = state();
        publish_check(&mut st, found(&[""]), true, "14:03");
        publish_check(&mut st, Err("offline".into()), true, "14:10");
        assert_eq!(st.hand_check, Some(HandCheck { newer: 1, at: "14:03".into() }));
        assert_eq!(st.message, Some((format!("{}: offline", crate::i18n::t(words().search_failed)), true)));
    }
}

#[cfg(test)]
mod listing_tests {
    use super::*;

    #[test]
    fn a_failed_read_reaches_the_state_with_its_reason_not_as_an_empty_list() {
        let mut st = State { listing: true, ..Default::default() };
        publish_listing(&mut st, Err("the configuration manager answered 0x1f".into()), Err("access is denied".into()));
        assert!(!st.listing);
        assert_eq!(st.devices_error.as_deref(), Some("the configuration manager answered 0x1f"));
        assert_eq!(st.kernel_error.as_deref(), Some("access is denied"));
    }

    #[test]
    fn a_successful_read_clears_the_last_error() {
        let mut st = State { devices_error: Some("old".into()), kernel_error: Some("old".into()), ..Default::default() };
        let kernel = vec![KernelDriver { service: "disk".into(), ..Default::default() }];
        publish_listing(&mut st, Ok(vec![]), Ok(kernel));
        assert_eq!(st.devices_error, None);
        assert_eq!(st.kernel_error, None);
        assert_eq!(st.kernel.len(), 1);
        assert!(st.devices.is_empty());
    }

    #[test]
    fn a_failed_read_drops_the_rows_of_the_last_one() {
        let mut st = State { kernel: vec![KernelDriver::default()].into(), ..Default::default() };
        publish_listing(&mut st, Ok(vec![]), Err("gone".into()));
        assert!(st.kernel.is_empty(), "rows of an older read do not pass for this one");
    }
}

/// What the page offers for unloading a kernel driver, and its states.
#[cfg(test)]
mod outcome_tests {
    use super::*;

    fn kernel(running: bool, start_code: u32) -> KernelDriver {
        KernelDriver { running, start_code: Some(start_code), ..Default::default() }
    }

    #[test]
    fn unload_is_not_offered_for_a_driver_that_is_not_loaded() {
        assert_eq!(kernel(false, 3).unload_note(true), (false, "Not loaded."));
        assert_eq!(kernel(false, 0).unload_note(false), (false, "Not loaded."));
    }

    #[test]
    fn an_unread_configuration_offers_no_unload() {
        let unread = KernelDriver { running: true, start_code: None, ..Default::default() };
        let note = (false, "Not offered: its configuration could not be read.");
        assert_eq!(unread.unload_note(true), note);
        assert_eq!(unread.unload_note(false), note);
        assert_eq!(KernelDriver::default().unload_note(true), (false, "Not loaded."));
    }

    #[test]
    fn every_service_state_has_its_own_label() {
        let names: Vec<_> = (1..=7).map(|c| crate::i18n::t(service_state_name(Some(c)).unwrap())).collect();
        assert_eq!(names, ["Stopped", "Start pending", "Stop pending", "Running", "Continue pending", "Pause pending", "Paused"]);
        assert_eq!(service_state_name(None), None);
        assert_eq!(service_state_name(Some(0)), None);
        assert_eq!(crate::i18n::t(KernelDriver { running: true, ..Default::default() }.state_label()), "Running");
        assert_eq!(crate::i18n::t(KernelDriver { running: false, ..Default::default() }.state_label()), "Stopped");
        assert_eq!(crate::i18n::t(KernelDriver { running: false, state_code: Some(3), ..Default::default() }.state_label()), "Stop pending");
    }

    #[test]
    fn depends_on_text_lists_services_then_groups() {
        let d = KernelDriver { depends_services: vec!["Tcpip".into(), "Ndis".into()], depends_groups: vec!["Base".into()], ..Default::default() };
        assert_eq!(d.depends_on_text(), "Tcpip, Ndis, Base (group)");
        assert_eq!(KernelDriver::default().depends_on_text(), "");
    }

    #[test]
    fn unload_is_not_offered_for_a_boot_or_system_start_driver() {
        let note = crate::i18n::t(words().started_at_boot);
        assert_eq!(kernel(true, 0).unload_note(true), (false, note));
        assert_eq!(kernel(true, 1).unload_note(false), (false, note));
    }

    #[test]
    fn unload_without_administrator_rights_says_the_system_will_ask() {
        assert_eq!(kernel(true, 3).unload_note(false), (true, crate::i18n::t(words().unload_asks_rights)));
    }

    #[test]
    fn unload_with_administrator_rights_is_offered() {
        assert_eq!(kernel(true, 2).unload_note(true), (true, "Offered: most drivers refuse the request while the system runs."));
    }
}

/// The Security band: which state a value shows, what the band says, and
/// the read through the hub (#32).
#[cfg(test)]
mod security_tests {
    use super::*;
    use crate::addons::drivers::filters::{FilterDriver, FilterRead, NEEDS_ADMIN};
    use crate::addons::drivers::SystemAdapter;
    use crate::addons::until;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn a_value_shows_as_on_off_or_unreadable() {
        assert_eq!(setting_of(&Reading::Value(1)), Setting::On);
        assert_eq!(setting_of(&Reading::Value(0)), Setting::Off);
        assert_eq!(setting_of(&Reading::Failed("access is denied".into())), Setting::Unreadable);
        assert_eq!(setting_of(&Reading::Value(7)), Setting::Unreadable, "an unexpected number is not guessed as off");
    }

    #[test]
    fn every_state_has_its_own_text() {
        let texts = [Setting::On, Setting::Off, Setting::Unreadable].map(Setting::text);
        assert_eq!(texts.map(crate::i18n::t), ["On", "Off", "could not be read"]);
    }

    fn reading(memory: Reading, blocklist: Reading) -> SecurityReading {
        SecurityReading { kernel_isolation: memory, signing_policy: blocklist }
    }

    /// Words that name no system, so the band's rules are checked on every
    /// system; each system's own words are checked in its submodule.
    const WORDS: SecurityWords = SecurityWords {
        first: "First",
        second: "Second",
        both_unreadable: "both unreadable",
        first_unreadable: "first unreadable",
        second_unreadable: "second unreadable",
        first_off: "first off",
        second_off: "second off",
        link: None,
        read_only: "read only",
    };

    fn view(memory: Reading, blocklist: Reading) -> SecurityView {
        security_view_with(&WORDS, Some(&reading(memory, blocklist)))
    }

    #[test]
    fn both_on_has_nothing_to_explain() {
        let v = view(Reading::Value(1), Reading::Value(1));
        assert_eq!(v.items, [("First", Some(Setting::On)), ("Second", Some(Setting::On))]);
        assert_eq!(v.note, "");
    }

    #[test]
    fn an_off_setting_says_what_it_means() {
        let v = view(Reading::Value(1), Reading::Value(0));
        assert_eq!(v.items[1], ("Second", Some(Setting::Off)));
        assert_eq!(v.note, "second off");
        assert_eq!(view(Reading::Value(0), Reading::Value(1)).note, "first off");
        assert_eq!(view(Reading::Value(0), Reading::Value(0)).note, "first off second off");
    }

    #[test]
    fn an_unreadable_value_says_so_and_is_not_called_off() {
        let denied = || Reading::Failed("access is denied".into());
        let both = view(denied(), denied());
        assert_eq!(both.items, [("First", Some(Setting::Unreadable)), ("Second", Some(Setting::Unreadable))]);
        assert_eq!(both.note, "both unreadable");
        let one = view(Reading::Value(1), denied());
        assert_eq!(one.items[0].1, Some(Setting::On), "the other value is still shown");
        assert_eq!(one.note, "second unreadable");
        assert_eq!(view(denied(), Reading::Value(0)).note, "first unreadable second off");
    }

    #[test]
    fn before_the_first_read_nothing_is_claimed() {
        let v = security_view_with(&WORDS, None);
        assert_eq!(v.items, [("First", None), ("Second", None)]);
        assert_eq!(v.note, "Reading the security settings\u{2026}");
    }

    /// An adapter that answers the security band from a script, counts how
    /// often it was asked and can hold the kernel read until released.
    struct Fake {
        security: SecurityReading,
        asked: AtomicUsize,
        in_kernel: AtomicBool,
        release: AtomicBool,
        hold: bool,
        filters: FilterRead,
        filters_asked: AtomicUsize,
    }

    impl Fake {
        fn new(security: SecurityReading, hold: bool) -> Arc<Fake> {
            Fake::with_filters(security, hold, FilterRead::Filters(Vec::new()))
        }
        fn with_filters(security: SecurityReading, hold: bool, filters: FilterRead) -> Arc<Fake> {
            Arc::new(Fake {
                security,
                asked: AtomicUsize::new(0),
                in_kernel: AtomicBool::new(false),
                release: AtomicBool::new(!hold),
                hold,
                filters,
                filters_asked: AtomicUsize::new(0),
            })
        }
    }

    impl DriversAdapter for Fake {
        fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
            Ok(Vec::new())
        }
        fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
            self.in_kernel.store(true, Ordering::SeqCst);
            while self.hold && !self.release.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Ok(Vec::new())
        }
        fn security(&self) -> SecurityReading {
            self.asked.fetch_add(1, Ordering::SeqCst);
            self.security.clone()
        }
        fn filters(&self) -> FilterRead {
            self.filters_asked.fetch_add(1, Ordering::SeqCst);
            self.filters.clone()
        }
        fn store(&self) -> Result<Vec<crate::addons::drivers::store::StorePackage>, String> {
            Err("this adapter does not read the driver store".into())
        }
        fn signature(&self, _path: &str) -> crate::addons::drivers::signature::Signature {
            crate::addons::drivers::signature::Signature::CouldNotCheck("this adapter does not check signatures".into())
        }
        crate::addons::drivers::fake::fake_actions!();
    }

    fn minifilter(name: &str) -> FilterDriver {
        FilterDriver { name: name.into(), altitude: "328010".into(), instances: 3, frame: 0 }
    }

    #[test]
    fn a_listing_reads_the_loaded_filters_with_normal_rights_and_starts_nothing_elevated() {
        let (ctx, runner) = AddonContext::recording();
        let list = FilterRead::Filters(vec![minifilter("WdFilter")]);
        let fake = Fake::with_filters(reading(Reading::Value(1), Reading::Value(1)), false, list.clone());
        let hub = Hub::new(ctx, fake.clone());
        assert!(hub.lock().filters.is_none(), "nothing is read before the page asks");
        hub.refresh();
        until("the filters are read", || hub.lock().filters.is_some());
        assert_eq!(hub.lock().filters.as_deref(), Some(&list));
        assert_eq!(fake.filters_asked.load(Ordering::SeqCst), 1);
        assert!(runner.launches().is_empty(), "no PowerShell, no elevation prompt");
    }

    #[test]
    fn filters_that_need_administrator_rights_say_so_and_nothing_is_started() {
        let (ctx, runner) = AddonContext::recording();
        let fake = Fake::with_filters(reading(Reading::Value(1), Reading::Value(1)), false, FilterRead::NeedsAdmin);
        let hub = Hub::new(ctx, fake);
        hub.refresh();
        until("the outcome is published", || hub.lock().filters.is_some());
        assert_eq!(hub.lock().filters.as_deref(), Some(&FilterRead::NeedsAdmin));
        assert!(runner.launches().is_empty(), "the page never asks for rights on its own");
    }

    #[test]
    fn turning_off_while_the_listing_runs_drops_the_filter_read() {
        let (ctx, _) = AddonContext::recording();
        let fake = Fake::with_filters(reading(Reading::Value(1), Reading::Value(1)), true, FilterRead::Filters(vec![minifilter("WdFilter")]));
        let hub = Hub::new(ctx, fake.clone());
        hub.refresh();
        until("the listing is running", || fake.in_kernel.load(Ordering::SeqCst));
        hub.stop();
        fake.release.store(true, Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(fake.filters_asked.load(Ordering::SeqCst), 0, "the filters are not read once the add-on is off");
        assert!(hub.lock().filters.is_none(), "and nothing is published");
    }

    #[test]
    fn a_hub_that_was_stopped_starts_no_filter_read() {
        let (ctx, _) = AddonContext::recording();
        let fake = Fake::new(reading(Reading::Value(1), Reading::Value(1)), false);
        let hub = Hub::new(ctx, fake.clone());
        hub.stop();
        hub.refresh();
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(fake.filters_asked.load(Ordering::SeqCst), 0);
    }

    /// Reads this PC's loaded filters (run with `--ignored --nocapture`, and
    /// again as administrator: without rights it says so).
    #[test]
    #[ignore]
    fn reads_the_loaded_filters_of_this_pc() {
        let read = SystemAdapter::from_context(&AddonContext::system(crate::availability::Availability::this_system())).filters();
        println!("{read:?}");
        match read {
            FilterRead::Filters(list) => assert!(list.iter().any(|f| !f.name.is_empty() && f.altitude.parse::<f64>().is_ok()), "{list:?}"),
            FilterRead::NeedsAdmin => println!("{}", crate::i18n::t(NEEDS_ADMIN)),
            FilterRead::Failed(why) => panic!("the read failed: {why}"),
        }
    }

    #[test]
    fn a_listing_reads_the_security_band_with_normal_rights_and_starts_nothing_elevated() {
        let (ctx, runner) = AddonContext::recording();
        let fake = Fake::new(reading(Reading::Value(1), Reading::Value(0)), false);
        let hub = Hub::new(ctx, fake.clone());
        assert!(hub.lock().security.is_none(), "nothing is read before the page asks");
        hub.refresh();
        until("the band is read", || hub.lock().security.is_some());
        assert_eq!(hub.lock().security, Some(reading(Reading::Value(1), Reading::Value(0))));
        assert_eq!(fake.asked.load(Ordering::SeqCst), 1);
        assert!(runner.launches().is_empty(), "no PowerShell, no elevation: the registry is read in process");
    }

    #[test]
    fn a_hub_that_was_stopped_reads_nothing_and_publishes_nothing() {
        let (ctx, _) = AddonContext::recording();
        let fake = Fake::new(reading(Reading::Value(1), Reading::Value(1)), false);
        let hub = Hub::new(ctx, fake.clone());
        hub.stop();
        hub.refresh();
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(fake.asked.load(Ordering::SeqCst), 0, "nothing starts while off");
        assert!(hub.lock().security.is_none());
    }

    #[test]
    fn turning_off_while_the_listing_runs_drops_the_security_read() {
        let (ctx, _) = AddonContext::recording();
        let fake = Fake::new(reading(Reading::Value(1), Reading::Value(1)), true);
        let hub = Hub::new(ctx, fake.clone());
        hub.refresh();
        until("the listing is running", || fake.in_kernel.load(Ordering::SeqCst));
        hub.stop();
        fake.release.store(true, Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(fake.asked.load(Ordering::SeqCst), 0, "the band is not read once the add-on is off");
        assert!(hub.lock().security.is_none(), "and nothing is published");
    }

    /// Reads this PC's two values (run with `--ignored --nocapture`).
    #[test]
    #[ignore]
    fn reads_the_security_values_of_this_pc() {
        let r = SystemAdapter::from_context(&AddonContext::system(crate::availability::Availability::this_system())).security();
        println!("memory integrity: {:?} -> {:?}", r.kernel_isolation, setting_of(&r.kernel_isolation));
        println!("blocklist: {:?} -> {:?}", r.signing_policy, setting_of(&r.signing_policy));
        println!("{:?}", security_view(Some(&r)));
        assert!(!matches!(r.kernel_isolation, Reading::Failed(_)), "read with normal rights: {:?}", r.kernel_isolation);
        assert!(!matches!(r.signing_policy, Reading::Failed(_)), "read with normal rights: {:?}", r.signing_policy);
    }
}

/// The driver store is read with the listing, with normal rights (#26).
#[cfg(test)]
mod store_tests {
    use super::*;
    use crate::addons::drivers::store::StoreDevice;
    use crate::addons::until;
    use std::sync::atomic::AtomicUsize;

    /// An adapter whose store read answers from a value and can be held.
    struct Store {
        answer: Result<Vec<StorePackage>, String>,
        hold: bool,
        asked: AtomicUsize,
        in_read: AtomicBool,
        release: AtomicBool,
    }

    impl Store {
        fn new(answer: Result<Vec<StorePackage>, String>, hold: bool) -> Arc<Store> {
            Arc::new(Store { answer, hold, asked: AtomicUsize::new(0), in_read: AtomicBool::new(false), release: AtomicBool::new(false) })
        }
    }

    impl DriversAdapter for Store {
        fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
            Ok(Vec::new())
        }
        fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
            Ok(Vec::new())
        }
        fn store(&self) -> Result<Vec<StorePackage>, String> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            self.in_read.store(true, Ordering::SeqCst);
            while self.hold && !self.release.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            self.answer.clone()
        }
        fn security(&self) -> crate::addons::drivers::engine::SecurityReading {
            crate::addons::drivers::engine::SecurityReading::unreadable("this adapter does not read the security settings")
        }
        fn filters(&self) -> crate::addons::drivers::filters::FilterRead {
            crate::addons::drivers::filters::FilterRead::Failed("this adapter does not list filters".into())
        }
        fn signature(&self, _path: &str) -> crate::addons::drivers::signature::Signature {
            crate::addons::drivers::signature::Signature::CouldNotCheck("this adapter does not check signatures".into())
        }
        crate::addons::drivers::fake::fake_actions!();
    }

    fn package(name: &str) -> StorePackage {
        StorePackage {
            published: name.into(),
            original: "x.inf".into(),
            devices: vec![StoreDevice { instance_id: "ROOT\\X\\0".into(), name: "X".into() }],
            ..Default::default()
        }
    }

    #[test]
    fn a_listing_reads_the_driver_store_with_normal_rights_and_starts_nothing_elevated() {
        let (ctx, runner) = AddonContext::recording();
        let adapter = Store::new(Ok(vec![package("oem1.inf"), package("oem2.inf")]), false);
        let hub = Hub::new(ctx, adapter.clone());
        assert!(hub.lock().store.is_empty() && !hub.lock().store_reading, "nothing is read before the page asks");
        hub.refresh();
        until("the store is read", || hub.lock().store.len() == 2);
        let st = hub.lock();
        assert!(!st.store_reading && st.store_error.is_none());
        drop(st);
        assert_eq!(adapter.asked.load(Ordering::SeqCst), 1);
        assert!(runner.launches().is_empty(), "no PowerShell, no elevation, no UAC prompt");
    }

    #[test]
    fn a_failed_store_read_keeps_its_reason_and_no_rows() {
        let (ctx, _) = AddonContext::recording();
        let hub = Hub::new(ctx, Store::new(Err("pnputil is missing".into()), false));
        hub.refresh();
        until("the read ends", || !hub.lock().store_reading && hub.lock().store_error.is_some());
        assert_eq!(hub.lock().store_error.as_deref(), Some("pnputil is missing"));
        assert!(hub.lock().store.is_empty());
    }

    #[test]
    fn the_store_is_read_after_the_other_lists_which_do_not_wait_for_it() {
        let (ctx, _) = AddonContext::recording();
        let adapter = Store::new(Ok(vec![package("oem1.inf")]), true);
        let hub = Hub::new(ctx, adapter.clone());
        hub.refresh();
        until("the store read starts", || adapter.in_read.load(Ordering::SeqCst));
        assert!(!hub.lock().listing, "the devices and kernel drivers are already published");
        assert!(hub.lock().store_reading, "and the store is still being read");
        adapter.release.store(true, Ordering::SeqCst);
        until("the store is shown", || hub.lock().store.len() == 1);
    }

    #[test]
    fn a_hub_that_was_stopped_reads_no_store() {
        let (ctx, _) = AddonContext::recording();
        let adapter = Store::new(Ok(vec![package("oem1.inf")]), false);
        let hub = Hub::new(ctx, adapter.clone());
        hub.stop();
        hub.refresh();
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(adapter.asked.load(Ordering::SeqCst), 0, "nothing starts while off");
        assert!(hub.lock().store.is_empty());
    }

    #[test]
    fn turning_off_while_the_store_is_read_drops_its_result() {
        let (ctx, _) = AddonContext::recording();
        let adapter = Store::new(Ok(vec![package("oem1.inf")]), true);
        let hub = Hub::new(ctx, adapter.clone());
        hub.refresh();
        until("the store read is running", || adapter.in_read.load(Ordering::SeqCst));
        hub.stop();
        adapter.release.store(true, Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(100));
        let st = hub.lock();
        assert!(st.store.is_empty() && st.store_error.is_none(), "nothing is published");
        assert!(!st.store_reading, "and the page is not left reading");
    }

    #[test]
    fn a_store_read_replaces_the_last_one_and_a_failure_drops_the_rows() {
        let mut st = State::default();
        publish_store(&mut st, Err("no drivers here".into()));
        assert_eq!(st.store_error.as_deref(), Some("no drivers here"));
        publish_store(&mut st, Ok(vec![package("oem1.inf")]));
        assert!(st.store_error.is_none() && st.store.len() == 1, "a good read clears the error");
        publish_store(&mut st, Err("again".into()));
        assert!(st.store.is_empty(), "a failed read drops the old rows");
    }

    /// Reads this PC's driver store (run with `--ignored --nocapture`).
    #[test]
    #[ignore]
    fn reads_the_driver_store_of_this_pc() {
        use crate::addons::drivers::store::{classify, StoreFigures};
        let started = std::time::Instant::now();
        let list = crate::addons::drivers::SystemAdapter::from_context(&AddonContext::system(crate::availability::Availability::this_system())).store().expect("the store is read with normal rights");
        println!("{} packages in {:?}", list.len(), started.elapsed());
        let measured = list.iter().filter(|p| p.size.is_some()).count();
        println!("{measured} with a size");
        println!("{:?}", StoreFigures::of(&list, &classify(&list)));
        assert!(!list.is_empty());
        assert!(measured * 10 >= list.len() * 9, "the packages' folders are found: {measured} of {}", list.len());
    }
}
