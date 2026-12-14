//! Paths, folder sizes and dates.

use super::*;

// ------------------------------------------------------------ paths, size

/// Strips quotes and an icon index: "\"C:\x\a.exe\",0" → "C:\x\a.exe".
pub fn clean_path(p: &str) -> String {
    let mut s = p.trim().to_string();
    if let Some(stripped) = s.strip_prefix('"') {
        s = stripped.split('"').next().unwrap_or("").to_string();
    } else if let Some(i) = s.rfind(',') {
        if s[i + 1..].trim().trim_start_matches('-').chars().all(|c| c.is_ascii_digit()) {
            s.truncate(i);
        }
    }
    expand_env(s.trim())
}


pub(super) fn parent_dir(p: &str) -> String {
    match p.rfind('\\') {
        Some(i) if p.to_lowercase().ends_with(".exe") || p.to_lowercase().ends_with(".ico") || p.to_lowercase().ends_with(".dll") => p[..i].to_string(),
        _ => String::new(),
    }
}

/// A folder that belongs to one app: not a drive, not Windows, not a
/// shared root like Program Files itself.
pub fn specific_folder(dir: &str) -> bool {
    let d = dir.trim_end_matches('\\').to_lowercase();
    if d.len() < 4 || !d.contains(":\\") {
        return false;
    }
    let env = |k: &str| std::env::var(k).map(|v| v.trim_end_matches('\\').to_lowercase()).unwrap_or_default();
    let windir = env("WINDIR");
    if !windir.is_empty() && (d == windir || d.starts_with(&format!("{windir}\\"))) {
        return false;
    }
    let roots = [
        env("ProgramW6432"),
        env("ProgramFiles"),
        env("ProgramFiles(x86)"),
        env("ProgramData"),
        env("LOCALAPPDATA"),
        env("APPDATA"),
        env("USERPROFILE"),
        format!("{}\\programs", env("LOCALAPPDATA")),
        format!("{}\\common files", env("ProgramFiles")),
        format!("{}\\common files", env("ProgramFiles(x86)")),
        format!("{}\\package cache", env("ProgramData")),
    ];
    if roots.iter().any(|r| !r.is_empty() && (d == *r)) {
        return false;
    }
    if d.contains("\\package cache\\") || d.contains("\\installer\\") || d.contains("\\installshield installation information") {
        return false;
    }
    // "C:\Games" is fine, "C:" is not.
    d.matches('\\').count() >= 1 && std::path::Path::new(dir).is_dir()
}

/// Other apps' folders inside `dir` (GOG Galaxy\Games\…): counted for
/// those apps, not twice. Lower case, no trailing backslash.
pub fn nested_folders(dir: &str, all: &[String]) -> Vec<String> {
    let base = format!("{}\\", dir.trim_end_matches('\\').to_lowercase());
    let mut v: Vec<String> = all.iter().map(|d| d.trim_end_matches('\\').to_lowercase()).filter(|d| d.starts_with(&base)).collect();
    v.sort();
    v.dedup();
    v
}

/// Total size of the files in a folder, not following links and skipping
/// the folders in `skip`; stops counting after a very large number of files.
pub fn folder_size(dir: &std::path::Path, skip: &[String]) -> u64 {
    let mut total = 0u64;
    let mut files = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if m.file_attributes() & 0x400 != 0 {
                    continue; // reparse point: a link to somewhere else
                }
            }
            if m.is_dir() {
                let p = e.path();
                if !skip.is_empty() && skip.contains(&p.to_string_lossy().trim_end_matches('\\').to_lowercase()) {
                    continue;
                }
                stack.push(p);
            } else {
                total += m.len();
                files += 1;
                if files > 600_000 {
                    return total;
                }
            }
        }
    }
    total
}

/// Unix seconds → "yyyy-mm-dd".
pub fn ymd(secs: i64) -> String {
    let (y, m, d) = civil(secs.div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}
