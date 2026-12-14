//! What the engine lists: devices and their drivers, kernel drivers and their
//! scopes, kinds and figures, and the driver updates found.

use super::*;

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
pub(super) const RUNNING: &str = "drivers.state.running";
pub(super) const STOPPED: &str = "drivers.state.stopped";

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
    pub(super) fn from_index(i: u64) -> Self {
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
pub(super) const FILE_SYSTEM: &str = "drivers.kind.fileSystem";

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
