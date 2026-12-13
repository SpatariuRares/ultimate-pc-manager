//! What winget knows of each app, and when the shell last opened it.

use super::*;

// ------------------------------------------------------- winget matching

/// Tells each app what winget knows about it.
pub fn match_winget(apps: &mut [App], rows: &[WingetRow]) {
    for a in apps.iter_mut() {
        a.winget_id.clear();
        a.available.clear();
        a.winget_source.clear();
    }
    let listed: Vec<InstalledEntry> = apps.iter().map(|a| InstalledEntry { key: &a.key, name: &a.name, version: &a.version }).collect();
    let found = match_rows(&listed, rows);
    for (r, idx) in rows.iter().zip(found) {
        let Some(i) = idx else { continue };
        let a = &mut apps[i];
        // A Store app whose manifest name could not be read: winget's name.
        if a.source == Source::Msix && !r.name.is_empty() && !a.name.contains(' ') && a.name.contains('.') {
            a.name = r.name.clone();
        }
        if r.id.starts_with("ARP\\") || r.id.starts_with("MSIX\\") {
            continue;
        }
        a.winget_id = r.id.clone();
        a.winget_source = r.source.clone();
        a.available = r.available.clone();
    }
}

// ----------------------------------------------------------------- usage

/// A Start menu shortcut: where it points and the app id the shell gives it.
#[derive(Clone, Debug, Default)]
pub struct Link {
    pub path: String,
    pub name: String,
    pub target: String,
    pub aumid: String,
}

/// A UserAssist entry: what was opened, when (unix seconds), how often.
#[derive(Clone, Debug)]
pub struct Opened {
    pub what: String,
    pub when: i64,
    pub count: u32,
}

/// Gives each app the latest time any of its programs was opened.
pub fn apply_usage(apps: &mut [App], usage: &[Opened], links: &[Link]) {
    let by_path: HashMap<String, &Link> = links.iter().map(|l| (l.path.to_lowercase(), l)).collect();
    let mut by_aumid: HashMap<String, Vec<&Link>> = HashMap::new();
    for l in links.iter().filter(|l| !l.aumid.is_empty()) {
        by_aumid.entry(l.aumid.to_lowercase()).or_default().push(l);
    }
    // Every entry as (target path or package family, shortcut name).
    let mut seen: Vec<(String, String, i64, u32)> = Vec::new();
    for o in usage {
        let w = o.what.to_lowercase();
        if w.ends_with(".lnk") {
            if let Some(l) = by_path.get(&w) {
                seen.push((l.target.to_lowercase(), l.name.to_lowercase(), o.when, o.count));
            }
        } else if !w.contains('\\') {
            if let Some((family, _)) = w.split_once('!') {
                seen.push((format!("msix:{family}"), String::new(), o.when, o.count));
            } else if let Some(ls) = by_aumid.get(&w) {
                for l in ls {
                    seen.push((l.target.to_lowercase(), l.name.to_lowercase(), o.when, o.count));
                }
            }
        } else {
            seen.push((w, String::new(), o.when, o.count));
        }
    }
    for a in apps.iter_mut() {
        let family = format!("msix:{}", a.family.to_lowercase());
        let dir = a.folder().map(|d| format!("{}\\", d.trim_end_matches('\\').to_lowercase()));
        let name = a.name.trim().to_lowercase();
        let mut best: Option<i64> = None;
        let mut count = 0u32;
        for (target, link_name, when, n) in &seen {
            let hit = if a.source == Source::Msix {
                !a.family.is_empty() && *target == family
            } else {
                dir.as_ref().is_some_and(|d| target.starts_with(d.as_str()))
                    || (!link_name.is_empty() && (*link_name == name || name.strip_prefix(link_name.as_str()).is_some_and(|r| r.starts_with(' ') && r.trim_start().starts_with(|c: char| c.is_ascii_digit() || c == '('))))
            };
            if hit {
                best = Some(best.map_or(*when, |b| b.max(*when)));
                count += n;
            }
        }
        if best.is_some() {
            a.last_used = best;
            a.launches = count;
        }
    }
}

/// ROT13, the shell's way of hiding UserAssist names.
#[cfg(any(windows, test))]
pub fn rot13(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'a'..='z' => (((c as u8 - b'a' + 13) % 26) + b'a') as char,
            'A'..='Z' => (((c as u8 - b'A' + 13) % 26) + b'A') as char,
            _ => c,
        })
        .collect()
}

/// Known-folder ids UserAssist puts in front of paths.
#[cfg(windows)]
fn known_folder(guid: &str) -> Option<String> {
    let env = |k: &str| std::env::var(k).ok();
    let windir = crate::app_folders::windows_dir().to_string_lossy().into_owned();
    Some(match guid.to_uppercase().as_str() {
        "{6D809377-6AF0-444B-8957-A3773F02200E}" => env("ProgramW6432").or_else(|| env("ProgramFiles"))?,
        "{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}" => env("ProgramFiles(x86)")?,
        "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}" => format!(r"{windir}\System32"),
        "{D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27}" => format!(r"{windir}\SysWOW64"),
        "{F38BF404-1D43-42F2-9305-67DE0B28FC23}" => windir,
        "{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}" => env("LOCALAPPDATA")?,
        "{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}" => env("APPDATA")?,
        "{A77F5D77-2E2B-44C3-A6A2-ABA601054A51}" => format!(r"{}\Microsoft\Windows\Start Menu\Programs", env("APPDATA")?),
        "{0139D44E-6AFE-49F2-8690-3DAFCAE6FFB8}" => format!(r"{}\Microsoft\Windows\Start Menu\Programs", env("ProgramData")?),
        "{9E3995AB-1F9C-4F13-B827-48B24B6C7174}" => format!(r"{}\Microsoft\Internet Explorer\Quick Launch\User Pinned", env("APPDATA")?),
        "{62AB5D82-FDC1-4DC3-A9DD-070D1D495D97}" => env("ProgramData")?,
        "{5E6C858F-0E22-4760-9AFE-EA3317B67173}" => env("USERPROFILE")?,
        _ => return None,
    })
}

/// "{6D809377-…}\Git\git-bash.exe" → "C:\Program Files\Git\git-bash.exe".
#[cfg(windows)]
pub fn expand_known_folder(p: &str) -> String {
    if p.starts_with('{') {
        if let Some(end) = p.find('}') {
            if let Some(base) = known_folder(&p[..=end]) {
                return format!("{base}{}", &p[end + 1..]);
            }
        }
    }
    p.to_string()
}
