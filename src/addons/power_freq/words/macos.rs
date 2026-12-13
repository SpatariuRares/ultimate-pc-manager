//! Power & Freq's words on macOS (catalog keys, translated where drawn).

use crate::addons::Requirements;

/// No administrator, no internet, `pmset` for Low Power Mode; the figures
/// that need root stay hidden.
pub fn requirements() -> Requirements {
    Requirements {
        admin: false,
        network: false,
        programs: &["pmset"],
        note: Some(crate::i18n::t("powerFreq.words.note.macos")),
        ..Requirements::default()
    }
}

/// The link that opens the power settings.
pub const POWER_OPTIONS_LABEL: &str = "powerFreq.words.powerOptions.macos";

/// The warning shown before the user agrees to the Manual SMART Probe.
pub const SMART_PROBE_WARNING: &str = "powerFreq.words.smartProbeWarning.macos";

/// The Manual SMART Probe needs this app elevated: a copy restarts as
/// administrator.
pub const SMART_PROBE_IN_PLACE: bool = false;
