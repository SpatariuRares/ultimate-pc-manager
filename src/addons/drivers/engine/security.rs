//! The security settings band: what was read and what it says.

use super::*;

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
    &super::super::system::SECURITY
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
pub(super) fn security_view_with(w: &SecurityWords, reading: Option<&SecurityReading>) -> SecurityView {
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
