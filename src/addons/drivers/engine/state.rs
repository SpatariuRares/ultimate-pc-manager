//! The engine's state and the words, prompts and device actions around a job.

use super::*;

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
    pub filters: Option<Arc<super::super::filters::FilterRead>>,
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
    &super::super::system::ENGINE
}

/// A change's busy text: `what`, then the wait for the system's prompt.
pub(super) fn confirming(what: &str) -> String {
    format!("{what} \u{2014} {}\u{2026}", tr(words().confirm_prompt))
}

/// Said when a job is asked for while another one runs (one job at a time).
pub const BUSY_TEXT: &str = "drivers.engine.busy";
