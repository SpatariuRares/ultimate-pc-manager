//! Firmware updates through fwupd: running `fwupdmgr` and reading what it says.

use super::*;

/// What the firmware update check and install say when fwupd's command is
/// not on the PC.
pub(super) const FWUPD_MISSING: &str = "drivers.linux.fwupdMissing";

// fwupd's error codes (FwupdError) and fwupdmgr's exit code the adapter
// tells apart.
/// FWUPD_ERROR_AUTH_FAILED: the permission prompt was dismissed or refused.
pub(super) const FWUPD_AUTH_FAILED: i64 = 4;
/// FWUPD_ERROR_NOTHING_TO_DO.
pub(super) const FWUPD_NOTHING_TO_DO: i64 = 9;
/// FWUPD_ERROR_PERMISSION_DENIED.
pub(super) const FWUPD_PERMISSION_DENIED: i64 = 13;
/// fwupdmgr's exit code when there was nothing to do.
pub(super) const EXIT_NOTHING_TO_DO: i32 = 2;

impl SystemAdapter {
    /// fwupdmgr's full path in a folder only root writes (never one the
    /// user's PATH finds first), or None when fwupd is not installed.
    pub(super) fn fwupdmgr(&self) -> Option<String> {
        uninstaller::root_program(&self.programs, "fwupdmgr")
    }
}

/// The JSON object fwupdmgr printed (`--json`), if any: what lies between
/// its first `{` and its last `}`.
pub(super) fn fwupd_json(said: &str) -> Option<serde_json::Value> {
    let (start, end) = (said.find('{')?, said.rfind('}')?);
    serde_json::from_str(said.get(start..=end)?).ok()
}

/// The error fwupdmgr reported: its code (when given as JSON) and message.
pub(super) fn fwupd_error(said: &str) -> Option<(Option<i64>, String)> {
    if let Some(error) = fwupd_json(said).as_ref().and_then(|j| j.get("Error")) {
        let message = error.get("Message").and_then(|m| m.as_str()).unwrap_or_default().trim().to_string();
        return Some((error.get("Code").and_then(|c| c.as_i64()), message));
    }
    said.lines().map(str::trim).rev().find(|l| !l.is_empty()).map(|l| (None, l.to_string()))
}

/// fwupdmgr's message as a sentence, when it said one.
pub(super) fn fwupd_message(said: &str) -> Option<String> {
    let (_, message) = fwupd_error(said)?;
    let message = message.trim_end_matches('.');
    (!message.is_empty()).then(|| format!("{message}."))
}

/// How a fwupdmgr run ended: Ok(true) when it did its work, Ok(false) when
/// there was nothing to do (its exit code or its error say so), or why it
/// failed (a refresh with nothing new to fetch has nothing to do).
pub(super) fn fwupd_end(ran: RunEnd, said: &str) -> Result<bool, String> {
    match ran {
        RunEnd::Exited(0) => Ok(true),
        RunEnd::Exited(EXIT_NOTHING_TO_DO) => Ok(false),
        RunEnd::Exited(_) if fwupd_error(said).is_some_and(|(code, _)| code == Some(FWUPD_NOTHING_TO_DO)) => Ok(false),
        RunEnd::Exited(code) => {
            Err(fwupd_message(said).unwrap_or_else(|| tf("drivers.linux.exitCode", &[("code", &code)])))
        }
        RunEnd::NotStarted(why) => Err(tf("drivers.linux.didNotStart", &[("why", &why)])),
        RunEnd::Stopped => Err(tr("drivers.linux.stopped").into()),
    }
}

/// Whether fwupd refused the install because its permission prompt was
/// dismissed or permission was not granted.
pub(super) fn permission_dismissed(said: &str) -> bool {
    match fwupd_error(said) {
        Some((Some(code), _)) => code == FWUPD_AUTH_FAILED || code == FWUPD_PERMISSION_DENIED,
        Some((None, message)) => message.contains("Failed to obtain auth") || message.contains("Not authorized"),
        None => false,
    }
}

/// A fwupd device id: hexadecimal digits (a SHA-1), or a GUID; never
/// anything fwupdmgr could take as an option.
pub(super) fn is_device_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f' | 'A'..='F' | '-')) && !id.starts_with('-')
}

// fwupd's update states (FwupdUpdateState) that show an install took.
/// FWUPD_UPDATE_STATE_PENDING: it will apply on the next start.
pub(super) const UPDATE_PENDING: i64 = 1;
/// FWUPD_UPDATE_STATE_SUCCESS.
pub(super) const UPDATE_SUCCESS: i64 = 2;
/// FWUPD_UPDATE_STATE_NEEDS_REBOOT.
pub(super) const UPDATE_NEEDS_REBOOT: i64 = 4;

/// Each device's update state in fwupdmgr's `--json` output (None when it
/// has none).
pub(super) fn update_states(said: &str) -> std::collections::HashMap<String, Option<i64>> {
    fwupd_devices(said).iter().filter_map(|d| Some((d.get("DeviceId")?.as_str()?.to_string(), d.get("UpdateState").and_then(|s| s.as_i64())))).collect()
}

/// The strings of the array `key` of the JSON object `v` (none when absent).
pub(super) fn strings<'a>(v: &'a serde_json::Value, key: &str) -> Vec<&'a str> {
    v.get(key).and_then(|f| f.as_array()).map(|f| f.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default()
}

/// The devices of fwupdmgr's `--json` output (`get-updates`, `get-devices`).
pub(super) fn fwupd_devices(said: &str) -> Vec<serde_json::Value> {
    fwupd_json(said).and_then(|j| j.get("Devices").and_then(|d| d.as_array()).cloned()).unwrap_or_default()
}

/// What the user can do about a problem fwupd reports for a device (its
/// FwupdDeviceProblem names), which keeps its update from installing now.
pub(super) fn problem_reason(problem: &str) -> String {
    let why = match problem {
        "require-ac-power" => "drivers.linux.problem.acPower",
        "system-power-too-low" | "power-too-low" => "drivers.linux.problem.battery",
        "lid-is-closed" => "drivers.linux.problem.lid",
        "update-pending" => "drivers.linux.problem.pending",
        "update-in-progress" => "drivers.linux.problem.inProgress",
        "in-use" => "drivers.linux.problem.inUse",
        "display-required" => "drivers.linux.problem.display",
        "unreachable" => "drivers.linux.problem.unreachable",
        "firmware-locked" => "drivers.linux.problem.locked",
        "insecure-platform" => "drivers.linux.problem.insecure",
        "lower-priority" => "drivers.linux.problem.lowerPriority",
        "missing-license" => "drivers.linux.problem.license",
        "is-emulated" => "drivers.linux.problem.emulated",
        other => return tf("drivers.linux.problem.other", &[("problem", &other)]),
    };
    tf("drivers.linux.problem.notNow", &[("why", &tr(why))])
}

/// The devices with a firmware update in `fwupdmgr get-updates --json`'s
/// output, each with its newest release (fwupd lists the newest first):
/// device, vendor, installed and new version, notes, date, size and what
/// the computer must do to finish. That output also lists devices that are
/// only supported: a device without a release or not updatable is left
/// out, and one with a problem is kept with the reason it cannot install
/// now (`fwupdmgr update` would skip it and still end well).
pub(super) fn firmware_updates(said: &str) -> Vec<DriverUpdate> {
    let text = |v: &serde_json::Value, key: &str| v.get(key).and_then(|t| t.as_str()).unwrap_or_default().trim().to_string();
    fwupd_devices(said)
        .iter()
        .filter_map(|device| {
            let release = device.get("Releases")?.as_array()?.first()?;
            let flags = strings(device, "Flags");
            if !flags.contains(&"updatable") {
                return None;
            }
            let blocked = strings(device, "Problems").first().map(|p| problem_reason(p));
            let after = if flags.contains(&"needs-shutdown") {
                AfterInstall::Shutdown
            } else if flags.contains(&"needs-reboot") {
                AfterInstall::Restart
            } else {
                AfterInstall::Nothing
            };
            let (name, version) = (text(device, "Name"), text(release, "Version"));
            let vendor = Some(text(device, "Vendor")).filter(|v| !v.is_empty()).unwrap_or_else(|| text(release, "Vendor"));
            Some(DriverUpdate {
                id: text(device, "DeviceId"),
                title: format!("{name} ({version})"),
                model: name,
                provider: vendor,
                date: release.get("Created").and_then(|c| c.as_i64()).map(crate::addons::installed_apps::apps::ymd).unwrap_or_default(),
                size: release.get("Size").and_then(|s| s.as_f64()).unwrap_or_default(),
                version,
                current_version: text(device, "Version"),
                notes: plain_notes(&text(release, "Description")),
                after,
                blocked,
                ..Default::default()
            })
        })
        .collect()
}

/// Release notes in fwupd's markup (AppStream: paragraphs and lists) as
/// plain text: one line per paragraph, list items marked with a bullet.
pub(super) fn plain_notes(markup: &str) -> String {
    let marked = markup.replace("<li>", "\n\u{2022} ").replace("</p>", "\n").replace("</li>", "\n");
    let mut text = String::new();
    let mut in_tag = false;
    for c in marked.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }
    let text = text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&");
    text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}
