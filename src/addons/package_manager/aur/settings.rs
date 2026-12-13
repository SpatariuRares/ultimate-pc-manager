//! Whether the AUR helper's settings allow a build through pkexec
//! (fail-closed).

use super::*;

/// Why the helper's settings (`<helper> -Pg`, `config`) do not allow a
/// build through pkexec; `None` only when they were read and are clearly
/// safe. Fail-closed: empty or unrecognised settings refuse.
pub(super) fn settings_refusal(kind: HelperKind, config: &str) -> Option<String> {
    match kind {
        HelperKind::Yay => yay_refusal(config),
        HelperKind::Paru => paru_refusal(config),
    }
}

/// yay's settings are JSON: a build needs "sudoloop" there and false (its
/// loop runs `pkexec -v`, which fails, and no flag turns it off).
fn yay_refusal(config: &str) -> Option<String> {
    let value: serde_json::Value = match serde_json::from_str(config.trim()) {
        Ok(value) => value,
        Err(_) => return Some(tr("packageManager.aur.yayUnreadable").into()),
    };
    match value.get("sudoloop") {
        Some(serde_json::Value::Bool(false)) => None,
        Some(serde_json::Value::Bool(true)) => Some(tr("packageManager.aur.yaySudoloop").into()),
        _ => Some(tr("packageManager.aur.yayUnknown").into()),
    }
}

/// paru's settings, as an ini (`SudoFlags = …`) or its own listing
/// (`sudo_flags: […]`): recognised by a line naming one of its sudo
/// settings, and a build needs SudoFlags empty or absent (paru adds them
/// to pkexec's arguments).
fn paru_refusal(config: &str) -> Option<String> {
    const UNREADABLE: &str = "packageManager.aur.paruUnreadable";
    const EMPTY: [&str; 5] = ["", "[]", "\"\"", "None", "Some([])"];
    let (mut recognised, mut flags_set) = (false, false);
    for line in plain(config).lines() {
        let line = line.trim();
        if line == "[options]" {
            recognised = true;
            continue;
        }
        let at = line.find([':', '=']).unwrap_or(line.len());
        let key: String = line[..at].chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        if ["sudo", "sudobin", "sudoflags", "sudoloop"].contains(&key.as_str()) {
            recognised = true;
        }
        if key == "sudoflags" {
            let value = line.get(at + 1..).unwrap_or_default().trim().trim_end_matches(',').trim();
            flags_set |= !EMPTY.contains(&value);
        }
    }
    if !recognised {
        return Some(tr(UNREADABLE).into());
    }
    flags_set.then(|| tr("packageManager.aur.paruSudoFlags").into())
}
