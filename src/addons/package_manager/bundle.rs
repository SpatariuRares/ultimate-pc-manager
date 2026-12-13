//! Bundles: a list of programs in a file, to install them again on another
//! PC. A bundle is JSON (extension `.upmbundle`):
//!
//! ```json
//! {
//!   "schema_version": 1,
//!   "created": "2026-11-18T09:30:00Z",
//!   "entries": [
//!     { "catalog": "winget", "id": "VideoLAN.VLC", "version": "3.0.21", "scope": "machine", "name": "VLC" },
//!     { "manual": true, "name": "Some tool", "url": "https://example.com/download" }
//!   ]
//! }
//! ```
//!
//! - `schema_version` is an integer, 1 for this format; a higher one opens
//!   with only the entries this version knows.
//! - An entry is a package (`catalog` and `id`; `version`, `scope` and
//!   `name` optional) or a manual entry (`manual: true`, `name`, `url`), which
//!   no catalog installs: it is listed with its link.
//! - `id` and `version` hold only `A-Z a-z 0-9 . _ + -`, never start with
//!   `-` and have at most [`MAX_TOKEN_LEN`] characters; `scope` is `user` or
//!   `machine`; `url` is an `http` or `https` link.
//! - An entry of another system's catalog (a bundle made on Windows, macOS
//!   or Linux, opened on another of them) is matched through the curated
//!   table in [`super::equivalents`]: it installs as its equivalent here
//!   (latest version, default scope), or has "no equivalent on this system"
//!   and is not installed. A catalog no system serves leaves the entry
//!   "catalog not available". The file is unchanged.
//! - An invalid entry is reported and skipped; the rest of the file opens.
//! - Fields this version does not know are kept, in the file and in each
//!   entry, and written back.
//! - There is no field for installer arguments: only the id, the version
//!   and the scope ever reach the catalog.

use std::path::Path;

use egui::{RichText, Ui};
use serde_json::Value;

use crate::i18n::{t as tr, tf, tn};
use crate::platform::{lock_state, FileType, Job, JSON_FILE};

use super::batch::{Item, Status};
use super::catalog::{Found, InstalledPackage, Pin, Scope, Sources};
use super::equivalents;
use super::page::{cell_text, BUNDLE_COLS};
use super::{busy_line, on_picked, winget_file, Command, PackageManager, State};
use crate::theme::Theme;
use crate::widgets::{note, note_text, row_button, table_line, Tone};

/// The page's bundle: making, opening, editing, saving and installing one.
mod view;

pub(super) use view::{rows_of, say, untick_problems};

/// The format version this app writes.
pub const SCHEMA_VERSION: u64 = 1;

/// The longest id or version a bundle may hold.
pub const MAX_TOKEN_LEN: usize = 128;

/// Bundle files in the file dialogs.
pub const BUNDLE_FILE: FileType = FileType { name: "Package bundle", extension: "upmbundle" };

/// Fields kept as they were found.
pub type Rest = serde_json::Map<String, serde_json::Value>;

/// One entry of a bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A package a catalog installs.
    Package { catalog: String, id: String, pin: Pin, name: Option<String>, rest: Rest },
    /// A program no catalog knows: installed by hand from `url`.
    Manual { name: String, url: String, rest: Rest },
}

/// A bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bundle {
    pub schema_version: u64,
    /// When it was made (UTC, `YYYY-MM-DDTHH:MM:SSZ`).
    pub created: String,
    pub entries: Vec<Entry>,
    pub rest: Rest,
}

/// A bundle as read from a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub bundle: Bundle,
    /// Why each skipped entry was skipped.
    pub skipped: Vec<String>,
    /// A newer version of the app made it: only the known entries were read.
    pub newer: bool,
}

/// An entry on the page, ticked or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub entry: Entry,
    pub ticked: bool,
}

/// The bundle on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BundleView {
    /// Reading the installed packages to make one.
    Listing,
    /// Being made from the installed packages; `note` says what the last
    /// action did (saved where, a refused manual entry).
    Draft { rows: Vec<Row>, note: Option<String> },
    /// Opened from `path`; `notes` say what was skipped.
    Opened { path: std::path::PathBuf, rows: Vec<Row>, notes: Vec<String> },
    /// It could not be made or opened; why.
    Failed(String),
}

/// Reads a bundle from its text. Fails only when the text is not a bundle
/// at all; a bad entry is skipped and said why.
pub fn read(text: &str) -> Result<Opened, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| tf("packageManager.bundle.notABundleWhy", &[("why", &e)]))?;
    let Value::Object(mut rest) = value else { return Err(tr("packageManager.bundle.notABundle").into()) };
    let schema_version = rest.remove("schema_version").and_then(|v| v.as_u64()).filter(|v| *v >= 1).ok_or_else(|| tr("packageManager.bundle.noSchema").to_string())?;
    let Some(Value::Array(raw)) = rest.remove("entries") else { return Err(tr("packageManager.bundle.noEntries").into()) };
    let created = match rest.remove("created") {
        Some(Value::String(s)) => s,
        Some(other) => {
            rest.insert("created".into(), other);
            String::new()
        }
        None => String::new(),
    };
    let mut entries = Vec::new();
    let mut skipped = Vec::new();
    for (i, value) in raw.into_iter().enumerate() {
        match entry(value) {
            Ok(e) => entries.push(e),
            Err(why) => skipped.push(tf("packageManager.bundle.entrySkipped", &[("index", &(i + 1)), ("why", &why)])),
        }
    }
    let newer = schema_version > SCHEMA_VERSION;
    Ok(Opened { bundle: Bundle { schema_version, created, entries, rest }, skipped, newer })
}

/// One entry from its JSON, validated.
fn entry(value: Value) -> Result<Entry, String> {
    let Value::Object(mut rest) = value else { return Err(tr("packageManager.bundle.notAnEntry").into()) };
    let manual = match rest.remove("manual") {
        None => false,
        Some(Value::Bool(b)) => b,
        Some(_) => return Err(tr("packageManager.bundle.badManual").into()),
    };
    let mut text = |key: &str| -> Result<Option<String>, String> {
        match rest.remove(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s)),
            Some(_) => Err(tf("packageManager.bundle.notText", &[("field", &key)])),
        }
    };
    if manual {
        let name = text("name")?.ok_or_else(|| tr("packageManager.bundle.manualNeedsName").to_string())?;
        let url = text("url")?.ok_or_else(|| tr("packageManager.bundle.manualNeedsLink").to_string())?;
        let Entry::Manual { name, url, .. } = self::manual(&name, &url)? else { unreachable!("manual() makes manual entries") };
        return Ok(Entry::Manual { name, url, rest });
    }
    let catalog = text("catalog")?.filter(|c| !c.trim().is_empty()).ok_or_else(|| tr("packageManager.bundle.noCatalog").to_string())?;
    let id = text("id")?.ok_or_else(|| tr("packageManager.bundle.noId").to_string())?;
    check_token("id", &id)?;
    let version = text("version")?;
    if let Some(v) = &version {
        check_token("version", v)?;
    }
    let scope = match text("scope")? {
        None => None,
        Some(word) => Some(Scope::from_word(&word).ok_or_else(|| tf("packageManager.bundle.badScope", &[("scope", &word)]))?),
    };
    let name = text("name")?;
    Ok(Entry::Package { catalog, id, pin: Pin { version, scope }, name, rest })
}

/// The bundle's text (pretty JSON), unknown fields included; optional
/// fields left empty are not written.
pub fn write(bundle: &Bundle) -> String {
    let entries: Vec<Value> = bundle
        .entries
        .iter()
        .map(|e| {
            let mut out = Rest::new();
            match e {
                Entry::Package { catalog, id, pin, name, rest } => {
                    out.insert("catalog".into(), catalog.as_str().into());
                    out.insert("id".into(), id.as_str().into());
                    if let Some(v) = &pin.version {
                        out.insert("version".into(), v.as_str().into());
                    }
                    if let Some(s) = pin.scope {
                        out.insert("scope".into(), s.word().into());
                    }
                    if let Some(n) = name {
                        out.insert("name".into(), n.as_str().into());
                    }
                    out.extend(rest.clone());
                }
                Entry::Manual { name, url, rest } => {
                    out.insert("manual".into(), true.into());
                    out.insert("name".into(), name.as_str().into());
                    out.insert("url".into(), url.as_str().into());
                    out.extend(rest.clone());
                }
            }
            Value::Object(out)
        })
        .collect();
    let mut top = Rest::new();
    top.insert("schema_version".into(), bundle.schema_version.into());
    top.insert("created".into(), bundle.created.as_str().into());
    top.insert("entries".into(), Value::Array(entries));
    top.extend(bundle.rest.clone());
    serde_json::to_string_pretty(&Value::Object(top)).unwrap_or_default()
}

/// Whether `value` may be an id or a version (`what` names it in the
/// error): only `A-Z a-z 0-9 . _ + -`, not starting with `-`, at most
/// [`MAX_TOKEN_LEN`] characters.
pub fn check_token(what: &str, value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Err(tf("packageManager.bundle.emptyField", &[("field", &what)]));
    }
    if value.chars().count() > MAX_TOKEN_LEN {
        return Err(tf("packageManager.bundle.longField", &[("field", &what), ("max", &MAX_TOKEN_LEN)]));
    }
    if value.starts_with('-') || !value.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-')) {
        return Err(tf("packageManager.bundle.badField", &[("field", &what), ("value", &value)]));
    }
    Ok(())
}

/// A manual entry: a name and a web link (`http` or `https`), both trimmed.
pub fn manual(name: &str, url: &str) -> Result<Entry, String> {
    let (name, url) = (name.trim(), url.trim());
    if name.is_empty() {
        return Err(tr("packageManager.bundle.manualNeedsName").into());
    }
    let web = ["https://", "http://"].iter().any(|p| url.len() > p.len() && url.get(..p.len()).is_some_and(|s| s.eq_ignore_ascii_case(p)));
    if !web || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(tf("packageManager.bundle.notWeb", &[("url", &url)]));
    }
    Ok(Entry::Manual { name: name.into(), url: url.into(), rest: Rest::new() })
}

/// The entries of a bundle made from the installed packages (those whose id
/// a bundle may hold), without version or scope: the other PC gets the
/// latest version.
pub fn from_installed(installed: &[InstalledPackage]) -> Vec<Entry> {
    installed
        .iter()
        .filter(|p| check_token("id", &p.id).is_ok() && !p.catalog.is_empty())
        .map(|p| Entry::Package { catalog: p.catalog.clone(), id: p.id.clone(), pin: Pin::default(), name: None, rest: Rest::new() })
        .collect()
}

/// `secs` since 1970 as UTC `YYYY-MM-DDTHH:MM:SSZ`.
pub fn timestamp(secs: u64) -> String {
    let (days, rest) = ((secs / 86_400) as i64, secs % 86_400);
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rest / 3600, (rest % 3600) / 60, rest % 60)
}

/// Now, as [`timestamp`] writes it.
pub fn now() -> String {
    timestamp(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0))
}

impl Entry {
    /// Why it cannot be installed from its catalog, if it cannot: none of
    /// `sources` serves its catalog, or the catalog is among `inactive`
    /// (removed or disabled on this PC). An entry of another
    /// system's catalog is installed through its curated equivalent
    /// ([`equivalents`]); without one it has "no equivalent on this system".
    /// A manual entry says nothing: it is installed by hand.
    pub fn problem(&self, sources: Sources, inactive: &[String]) -> Option<String> {
        match self {
            Entry::Package { catalog, id, .. } if sources.of(catalog).is_none() && equivalents::of_a_system(catalog) => {
                equivalents::equivalent(catalog, id, sources, inactive).is_none().then(|| tr("packageManager.bundle.noEquivalent").into())
            }
            Entry::Package { catalog, .. } if sources.of(catalog).is_none() || inactive.iter().any(|c| c.eq_ignore_ascii_case(catalog)) => {
                Some(tr("packageManager.bundle.catalogUnavailable").into())
            }
            _ => None,
        }
    }

    /// The catalog and id it is installed with on this PC: its own when a
    /// source here serves its catalog, else its curated equivalent. None
    /// for a manual entry or one nothing here installs.
    pub fn installs_as(&self, sources: Sources, inactive: &[String]) -> Option<(&str, &str)> {
        match self {
            Entry::Package { catalog, id, .. } if sources.of(catalog).is_some() => Some((catalog, id)),
            Entry::Package { catalog, id, .. } => equivalents::equivalent(catalog, id, sources, inactive),
            Entry::Manual { .. } => None,
        }
    }

    /// The curated equivalent it is installed through, when that is not its
    /// own catalog and id.
    fn equivalent(&self, sources: Sources, inactive: &[String]) -> Option<(&str, &str)> {
        match self {
            Entry::Package { catalog, .. } if sources.of(catalog).is_none() => self.installs_as(sources, inactive),
            _ => None,
        }
    }

    /// The name to show: its own, else its id.
    pub fn name(&self) -> &str {
        match self {
            Entry::Package { name: Some(n), .. } if !n.trim().is_empty() => n,
            Entry::Package { id, .. } => id,
            Entry::Manual { name, .. } => name,
        }
    }
}

#[cfg(test)]
mod tests;
