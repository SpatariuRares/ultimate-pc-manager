//! The page's words and numbers: sizes, ages, names, groups, notes and
//! the details text.

use super::*;

/// Apps not opened for this long count as unused.
pub(super) const UNUSED_DAYS: i64 = 180;
/// Rows of the "recent" group shown before "Show N more".
pub(super) const RECENT_ROWS: usize = 5;

pub(super) fn text(size: f32) -> FontId {
    FontId::proportional(size)
}

pub(super) fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub fn fmt_size(b: u64) -> String {
    if b == 0 {
        return String::new();
    }
    let mut v = b as f64;
    let mut unit = "B";
    for u in ["KB", "MB", "GB", "TB"] {
        if v < 1024.0 {
            break;
        }
        v /= 1024.0;
        unit = u;
    }
    if unit == "B" { format!("{v:.0} B") } else { format!("{v:.1} {unit}") }
}

/// How strongly to shade a Size cell, 0.0 to 1.0: the app's share of the
/// largest app shown. No size, no shade.
pub fn size_shade(size: u64, largest: u64) -> f32 {
    if size == 0 || largest == 0 {
        return 0.0;
    }
    (size as f64 / largest as f64).min(1.0) as f32
}

/// "Today", "Yesterday", "12 days ago", "5 months ago", "2 years ago".
pub fn ago(secs: i64, now: i64) -> String {
    match (now - secs).max(0) / 86_400 {
        0 => tr("installedApps.page.ago.today").into(),
        1 => tr("installedApps.page.ago.yesterday").into(),
        _ => tf("installedApps.page.ago.ago", &[("span", &span(secs, now))]),
    }
}

/// How long ago, from two days on: "12 days", "5 months", "2 years".
pub(super) fn span(secs: i64, now: i64) -> String {
    let days = (now - secs).max(0) / 86_400;
    match days {
        d if d <= 44 => tn("installedApps.page.ago.days", days as u64, &[]),
        45..=729 => tn("installedApps.page.ago.months", ((days + 15) / 30) as u64, &[]),
        _ => tn("installedApps.page.ago.years", (days / 365) as u64, &[]),
    }
}

pub(super) fn unused(a: &App, now: i64) -> bool {
    a.last_used.is_some_and(|t| now - t > UNUSED_DAYS * 86_400)
}

pub fn group_of(a: &App, now: i64) -> Group {
    match a.last_used {
        None => Group::Tools,
        Some(_) if unused(a, now) => Group::Unused,
        Some(_) => Group::Recent,
    }
}

/// The name without the version many installers append to it:
/// "Audacity 3.7.8" → "Audacity", "LocalSend versione 1.17.0" → "LocalSend".
pub fn display_name(name: &str, version: &str) -> String {
    let n = name.trim();
    let v = version.trim();
    if !v.is_empty() && n.len() > v.len() + 1 {
        for suffix in [format!(" {v}"), format!(" v{v}"), format!(" - {v}")] {
            if let Some(s) = n.strip_suffix(suffix.as_str()) {
                let s = s.trim_end();
                let s = s.strip_suffix(" versione").or_else(|| s.strip_suffix(" version")).unwrap_or(s);
                return s.trim_end().to_string();
            }
        }
    }
    n.to_string()
}

/// The name for a sentence: no version and no "(Python 3.13.5 64-bit)".
pub(super) fn short_name(name: &str, version: &str) -> String {
    let n = display_name(name, version);
    match n.find(" (") {
        Some(i) if i > 0 => n[..i].to_string(),
        _ => n,
    }
}

/// "4.0.2.263060742" → "4.0.2" for a button; short versions stay whole.
pub(super) fn short_version(v: &str) -> String {
    let parts: Vec<&str> = v.split('.').collect();
    if parts.len() > 3 && parts[3].len() > 4 {
        parts[..3].join(".")
    } else {
        v.to_string()
    }
}

/// "A, B, C and 4 more".
pub(super) fn name_list(names: &[String], show: usize) -> String {
    match names.len() {
        0 => String::new(),
        n if n <= show => match n {
            1 => names[0].clone(),
            _ => tf("installedApps.page.names.last", &[("names", &names[..n - 1].join(", ")), ("last", &names[n - 1])]),
        },
        n => tf("installedApps.page.names.more", &[("names", &names[..show].join(", ")), ("count", &(n - show))]),
    }
}

/// What the app list says besides its rows: a title and a detail line.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ListNote {
    /// Above the rows, which are from the last read.
    Above(&'static str, &'static str),
    /// In place of the rows: there are none to show.
    Instead(&'static str, Option<&'static str>),
}

/// What the list says while `shown` apps are listed. `total` counts every
/// app the system reported, before the group and the search; `no_source`:
/// the system found no source of software to read.
pub(super) fn list_note(listing: bool, shown: usize, total: usize, search: &str, group: ListGroup, no_source: bool) -> Option<ListNote> {
    let (scanning, reading) = (tr("installedApps.page.list.scanning"), tr("installedApps.page.list.reading"));
    let note = if listing {
        if shown > 0 {
            ListNote::Above(scanning, reading)
        } else {
            ListNote::Instead(scanning, Some(reading))
        }
    } else if shown > 0 {
        return None;
    } else if total == 0 {
        ListNote::Instead(tr("installedApps.page.list.noneReported"), WORDS.no_source.filter(|_| no_source).or(WORDS.nothing_reported).map(tr))
    } else if !search.trim().is_empty() {
        ListNote::Instead(tr("installedApps.page.list.noMatch"), None)
    } else if group == ListGroup::Updates {
        ListNote::Instead(tr("installedApps.page.list.noUpdate"), None)
    } else {
        ListNote::Instead(tr("installedApps.page.list.noApps"), None)
    };
    Some(note)
}

/// The rows the page lists: where the list holds the packages of the
/// system's sources, only the desktop apps unless `all_packages`; and how
/// many packages that hides.
pub(super) fn in_view(list: &[App], all_packages: bool) -> (Vec<App>, usize) {
    if !apps::PACKAGE_VIEW || all_packages {
        return (list.to_vec(), 0);
    }
    let shown: Vec<App> = list.iter().filter(|a| a.source.catalog().is_none() || a.desktop_app).cloned().collect();
    let hidden = list.len() - shown.len();
    (shown, hidden)
}

/// The row matches the search `q` (lowercase): by its name, its publisher,
/// or a Linux row's package id.
pub(super) fn matches_search(a: &App, q: &str) -> bool {
    a.name.to_lowercase().contains(q) || a.publisher.to_lowercase().contains(q) || (a.source.catalog().is_some() && a.package.to_lowercase().contains(q))
}

pub(super) fn kind_words(a: &App) -> &'static str {
    match a.source {
        Source::Msix => tr("installedApps.page.kind.msix"),
        Source::Msi => tr("installedApps.page.kind.msi"),
        Source::Registry => tr("installedApps.page.kind.registry"),
        Source::Bundle => tr("installedApps.page.kind.bundle"),
        Source::AppStore => tr("installedApps.page.kind.appStore"),
        Source::Cask => tr("installedApps.page.kind.cask"),
        Source::Pacman => tr("installedApps.page.kind.pacman"),
        Source::Dpkg => tr("installedApps.page.kind.dpkg"),
        Source::Rpm => tr("installedApps.page.kind.rpm"),
        Source::Flatpak => tr("installedApps.page.kind.flatpak"),
        Source::Snap => "Snap",
        Source::DesktopEntry => tr("installedApps.page.kind.desktopEntry"),
    }
}

/// What Copy details puts on the clipboard: the name, then a line per fact.
pub(super) fn details_text(a: &App) -> String {
    let newer = if a.has_update() { format!(" {}", tf("installedApps.page.details.onWinget", &[("version", &a.available)])) } else { String::new() };
    let mut lines = vec![
        a.name.clone(),
        format!("{}: {}", tr("installedApps.page.facts.publisher"), a.publisher),
        format!("{}: {}{newer}", tr("installedApps.page.facts.version"), a.version),
        format!("{}: {}", tr("installedApps.page.facts.installed"), a.installed),
        format!("{}: {}", tr("installedApps.page.facts.lastOpened"), a.last_used.map(apps::ymd).unwrap_or_else(|| tr("installedApps.page.details.notSeen").into())),
        format!("{}: {}", tr("installedApps.page.facts.size"), fmt_size(a.size())),
        format!("{}: {}", tr("installedApps.page.facts.scope"), a.scope_text()),
        format!("{}: {}", tr("installedApps.page.facts.source"), a.source.label()),
    ];
    // A Store app has no registry key: no line for it.
    if !a.registry_key().is_empty() {
        lines.push(format!("{}: {}", tr("installedApps.page.facts.registryKey"), a.registry_key()));
    }
    lines.push(format!("{}: {}", tr("installedApps.page.facts.folder"), a.folder().unwrap_or_default()));
    lines.push(format!("{}: {}", tr("installedApps.page.facts.wingetId"), a.winget_id));
    lines.push(format!("{}: {}", tr("installedApps.page.facts.uninstall"), a.uninstall_text()));
    lines.join("\n")
}
