//! The scan history: every finished scan saved as a snapshot file with
//! fixed field names (id, rootPath, started, finished, totalBytes,
//! fileCount, categoryBytes, categoryCounts, unreadableCount, folders,
//! files), cut to stay under 16 MiB by keeping the upper levels and the
//! largest folders and files.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use crate::i18n::{t as tr, tn};

use super::kind::Category;
use super::tree::{SavedFolder, SpaceTree};

/// The most a snapshot file may take.
pub const LIMIT: usize = 16 * 1024 * 1024;

pub const TOO_BIG: &str = "diskSpace.history.tooBig";

/// A saved scan, as written in its file.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// The scan's id, shaped as a UUID (also its file name).
    pub id: String,
    /// The drive or folder measured ("All disks" for every drive).
    pub root_path: String,
    /// Local seconds since 1970 (written as ISO-8601 local time).
    #[serde(with = "iso")]
    pub started: i64,
    /// When it finished, as `started`.
    #[serde(with = "iso")]
    pub finished: i64,
    /// Bytes counted under the root.
    pub total_bytes: u64,
    /// Files counted under the root.
    pub file_count: u64,
    /// Bytes by category name.
    pub category_bytes: BTreeMap<String, u64>,
    /// Files by category name.
    pub category_counts: BTreeMap<String, u64>,
    /// Folders that could not be read; None when the file does not say
    /// (the note then says "Some items could not be read").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreadable_count: Option<u64>,
    /// Up to eight unreadable folders, for the skipped-items note.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreadable_examples: Vec<String>,
    /// Upper levels first, the largest first within a level.
    pub folders: Vec<FolderEntry>,
    /// The scan's largest files, then the largest of each folder kept.
    pub files: Vec<FileEntry>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FolderEntry {
    pub path: String,
    pub bytes: u64,
    pub depth: usize,
    /// Files and unreadable folders under it (0 when missing).
    #[serde(default)]
    pub files: u64,
    #[serde(default)]
    pub unreadable: u64,
    /// Bytes and files per category under it (empty when missing),
    /// so a loaded scan keeps each folder's prevalent type and legend.
    #[serde(rename = "categoryBytes", default, skip_serializing_if = "BTreeMap::is_empty")]
    pub category_bytes: BTreeMap<String, u64>,
    #[serde(rename = "categoryCounts", default, skip_serializing_if = "BTreeMap::is_empty")]
    pub category_counts: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub bytes: u64,
    pub category: String,
}

fn text(p: &std::path::Path) -> String {
    p.display().to_string()
}

/// The length an entry adds to the file (with its comma).
fn cost<T: serde::Serialize>(entry: &T) -> usize {
    serde_json::to_string(entry).map_or(usize::MAX / 4, |s| s.len() + 1)
}

impl Snapshot {
    /// The snapshot of a finished scan, cut to fit `limit` bytes: the
    /// scan's largest files first, then folder after folder by level
    /// (largest first) with their own largest files, until the next one
    /// would not fit.
    pub fn of(tree: &SpaceTree, id: &str, started: i64, finished: i64, limit: usize) -> Snapshot {
        let root = SpaceTree::ROOT;
        let mut s = Snapshot {
            id: id.into(),
            root_path: text(&tree.path(root)),
            started,
            finished,
            total_bytes: tree.bytes(root),
            file_count: tree.files(root),
            category_bytes: Category::ALL.iter().map(|&c| (c.name().to_string(), tree.category(root, c).0)).collect(),
            category_counts: Category::ALL.iter().map(|&c| (c.name().to_string(), tree.category(root, c).1)).collect(),
            unreadable_count: Some(tree.unreadable(root)),
            unreadable_examples: tree.unreadable_examples().iter().map(|p| text(p)).collect(),
            folders: Vec::new(),
            files: Vec::new(),
        };
        let mut left = limit.saturating_sub(cost(&s));
        let file = |(p, b): &(PathBuf, u64)| FileEntry { path: text(p), bytes: *b, category: Category::of(p).name().into() };
        let mut taken: HashSet<PathBuf> = HashSet::new();
        for f in tree.largest_files(root, usize::MAX) {
            let e = file(&f);
            let c = cost(&e);
            if c > left {
                break;
            }
            left -= c;
            taken.insert(f.0);
            s.files.push(e);
        }
        let mut order: Vec<(usize, SavedFolder)> = tree.saved_folders().into_iter().enumerate().collect();
        order.sort_by(|(_, a), (_, b)| a.depth.cmp(&b.depth).then(b.bytes.cmp(&a.bytes)));
        for (n, f) in order {
            let (category_bytes, category_counts) = kind_maps(&f.kinds);
            let entry = FolderEntry { path: text(&f.path), bytes: f.bytes, depth: f.depth, files: f.files, unreadable: f.unreadable, category_bytes, category_counts };
            let own: Vec<FileEntry> = tree.own_files(n).iter().filter(|f| !taken.contains(&f.0)).map(file).collect();
            let c = cost(&entry) + own.iter().map(cost).sum::<usize>();
            if c > left {
                break;
            }
            left -= c;
            s.folders.push(entry);
            s.files.extend(own);
        }
        s
    }

    /// The scan's tree, as far as it was saved, keeping `keep` items in
    /// its largest lists (the "list length" setting, as a live scan).
    pub fn tree(&self, keep: usize) -> SpaceTree {
        let folders: Vec<SavedFolder> = self
            .folders
            .iter()
            .map(|f| SavedFolder { path: PathBuf::from(&f.path), bytes: f.bytes, files: f.files, unreadable: f.unreadable, depth: f.depth, kinds: kind_array(&f.category_bytes, &f.category_counts) })
            .collect();
        let files: Vec<(PathBuf, u64)> = self.files.iter().map(|f| (PathBuf::from(&f.path), f.bytes)).collect();
        let kinds = kind_array(&self.category_bytes, &self.category_counts);
        let root = SavedFolder { path: PathBuf::from(&self.root_path), bytes: self.total_bytes, files: self.file_count, unreadable: self.unreadable_count.unwrap_or(0), depth: 0, kinds };
        let all: Vec<SavedFolder> = std::iter::once(root).chain(folders).collect();
        SpaceTree::restore(&self.root_path, keep, &all, &files, kinds, self.unreadable_examples.iter().map(PathBuf::from).collect())
    }
}

/// Per-category (bytes, files) from the saved maps, in `Category::ALL` order.
fn kind_array(bytes: &BTreeMap<String, u64>, counts: &BTreeMap<String, u64>) -> [(u64, u64); 7] {
    Category::ALL.map(|c| (bytes.get(c.name()).copied().unwrap_or(0), counts.get(c.name()).copied().unwrap_or(0)))
}

/// The saved maps of per-category (bytes, files), leaving out empty categories.
fn kind_maps(kinds: &[(u64, u64); 7]) -> (BTreeMap<String, u64>, BTreeMap<String, u64>) {
    let mut bytes = BTreeMap::new();
    let mut counts = BTreeMap::new();
    for (c, &(b, n)) in Category::ALL.iter().zip(kinds) {
        if b > 0 {
            bytes.insert(c.name().to_string(), b);
        }
        if n > 0 {
            counts.insert(c.name().to_string(), n);
        }
    }
    (bytes, counts)
}

/// The text of a snapshot file.
pub fn encode(s: &Snapshot) -> Result<String, String> {
    let text = serde_json::to_string(s).map_err(|e| e.to_string())?;
    if text.len() > LIMIT {
        return Err(tr(TOO_BIG).into());
    }
    Ok(text)
}

/// Reads a snapshot file; anything malformed or inconsistent is an error.
pub fn decode(text: &str) -> Result<Snapshot, String> {
    let s: Snapshot = serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))?;
    if let Some(f) = s.files.iter().find(|f| !Category::ALL.iter().any(|c| c.name() == f.category)) {
        return Err(format!("a file entry names the unknown category \"{}\"", f.category));
    }
    // A folder holding less than its sub-folders would make "this
    // folder" negative: such a file is not a scan we saved.
    if !s.tree(0).consistent() {
        return Err("a folder holds less than its sub-folders".into());
    }
    Ok(s)
}

// The errors History shows (catalog keys, translated where said).
pub const NO_FOLDER: &str = "diskSpace.history.noFolder";
pub const UNREADABLE_FOLDER: &str = "diskSpace.history.unreadableFolder";
pub const BAD_ID: &str = "diskSpace.history.badId";
pub const TOO_MANY: &str = "diskSpace.history.tooMany";
pub const NOT_WRITTEN: &str = "diskSpace.history.notWritten";
/// Where History is kept unless the "History folder" setting says otherwise,
/// as the setting shows it (the system's data folder names the place).
pub fn default_folder() -> String {
    default_folder_in(crate::app_folders::shown_data())
}

/// [`default_folder`] for the data folder `data` (none: the system names no
/// such folder, so the setting says so instead of showing a wrong place).
fn default_folder_in(data: Option<PathBuf>) -> String {
    data.map_or_else(|| tr(NO_FOLDER).to_string(), |d| d.join("DiskScans").display().to_string())
}
/// History's caption while it is empty.
pub const EMPTY: &str = "diskSpace.history.empty";
/// The note before a scan: what happens to it once it finishes.
pub const SAVED_NOTE: &str = "diskSpace.history.savedNote";
/// The note once the scan shown is in History.
pub const SAVED: &str = "diskSpace.history.saved";
pub const CLEAR_TITLE: &str = "diskSpace.history.clearTitle";

/// How many files the history folder may hold before saving stops.
const MAX_ENTRIES: usize = 10_000;

/// "%1 saved scans could not be read and were left out of History."
pub fn left_out(n: u64) -> String {
    tn("diskSpace.history.leftOut", n, &[])
}

/// The text of the Clear History confirmation.
pub fn clear_text(n: usize) -> String {
    tn("diskSpace.history.clearText", n as u64, &[])
}

/// What History lists of a saved scan (its small `.summary.json` file).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub id: String,
    pub root_path: String,
    #[serde(with = "iso")]
    pub started: i64,
    #[serde(with = "iso")]
    pub finished: i64,
    pub total_bytes: u64,
    pub file_count: u64,
    pub unreadable_count: u64,
}

impl Snapshot {
    pub fn summary(&self) -> Summary {
        Summary {
            id: self.id.clone(),
            root_path: self.root_path.clone(),
            started: self.started,
            finished: self.finished,
            total_bytes: self.total_bytes,
            file_count: self.file_count,
            unreadable_count: self.unreadable_count.unwrap_or(0),
        }
    }
}

/// The history as listed: the saved scans (newest first), how many could
/// not be read, and an error about the folder itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shelf {
    pub entries: Vec<Summary>,
    pub left_out: u64,
    pub error: Option<String>,
}

/// A new scan id, shaped as a UUID.
pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()) as u64;
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    let a = nanos ^ (u64::from(std::process::id()) << 32);
    let b = n.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ nanos.rotate_left(17);
    format!("{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}", a >> 32, (a >> 16) & 0xffff, a & 0xfff, 0x8000 | (b >> 48) & 0x3fff, b & 0xffff_ffff_ffff)
}

/// An id that is safe as a file name: 8-4-4-4-12 hex digits.
fn valid_id(id: &str) -> bool {
    id.len() == 36 && id.char_indices().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { c == '-' } else { c.is_ascii_hexdigit() })
}

/// The folder of saved scans: `<id>.json` (the snapshot) and
/// `<id>.summary.json` (what History lists) for each.
#[derive(Clone, Debug)]
pub struct Store {
    pub dir: PathBuf,
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Store { dir: dir.into() }
    }

    /// The app's history folder, beside its settings.
    #[cfg_attr(test, allow(dead_code))]
    pub fn app() -> Result<Store, String> {
        Store::in_data_folder(crate::app_folders::data())
    }

    /// The history folder inside the app's data folder `data` (none: the
    /// system names no such folder).
    fn in_data_folder(data: Option<PathBuf>) -> Result<Store, String> {
        let data = data.ok_or_else(|| tr(NO_FOLDER).to_string())?;
        Ok(Store::new(data.join("DiskScans")))
    }

    /// Writes a finished scan; gives what History lists of it.
    pub fn save(&self, s: &Snapshot) -> Result<Summary, String> {
        if !valid_id(&s.id) {
            return Err(tr(BAD_ID).into());
        }
        let text = encode(s)?;
        std::fs::create_dir_all(&self.dir).map_err(|_| tr(NOT_WRITTEN).to_string())?;
        if std::fs::read_dir(&self.dir).map_err(|_| tr(UNREADABLE_FOLDER).to_string())?.count() >= MAX_ENTRIES {
            return Err(tr(TOO_MANY).into());
        }
        let summary = s.summary();
        let write = |name: String, text: &str| -> std::io::Result<()> {
            let tmp = self.dir.join(format!("{name}.tmp"));
            std::fs::write(&tmp, text)?;
            std::fs::rename(&tmp, self.dir.join(name))
        };
        let small = serde_json::to_string(&summary).map_err(|_| tr(NOT_WRITTEN).to_string())?;
        write(format!("{}.json", s.id), &text).and_then(|_| write(format!("{}.summary.json", s.id), &small)).map_err(|_| tr(NOT_WRITTEN).to_string())?;
        Ok(summary)
    }

    /// The saved scans, newest first; a scan whose files cannot be read
    /// is counted and left out.
    pub fn list(&self) -> Shelf {
        let mut shelf = Shelf::default();
        let dir = match std::fs::read_dir(&self.dir) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return shelf,
            Err(_) => {
                shelf.error = Some(tr(UNREADABLE_FOLDER).into());
                return shelf;
            }
        };
        let names: HashSet<String> = dir.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect();
        let mut ids: Vec<&str> = names.iter().filter_map(|n| n.strip_suffix(".json")).map(|n| n.strip_suffix(".summary").unwrap_or(n)).collect();
        ids.sort_unstable();
        ids.dedup();
        for id in ids {
            let summary = std::fs::read_to_string(self.dir.join(format!("{id}.summary.json")))
                .ok()
                .and_then(|t| serde_json::from_str::<Summary>(&t).ok())
                .filter(|s| s.id == id && names.contains(&format!("{id}.json")));
            match summary {
                Some(s) => shelf.entries.push(s),
                None => shelf.left_out += 1,
            }
        }
        shelf.entries.sort_by(|a, b| b.finished.cmp(&a.finished).then_with(|| b.id.cmp(&a.id)));
        shelf
    }

    /// One saved scan, whole.
    pub fn load(&self, id: &str) -> Result<Snapshot, String> {
        if !valid_id(id) {
            return Err(tr(BAD_ID).into());
        }
        let text = std::fs::read_to_string(self.dir.join(format!("{id}.json"))).map_err(|e| e.to_string())?;
        decode(&text)
    }

    /// Removes the oldest saved scans past the newest `keep`.
    pub fn prune(&self, keep: usize) -> Result<(), String> {
        let shelf = self.list();
        if let Some(e) = shelf.error {
            return Err(e);
        }
        for old in shelf.entries.iter().skip(keep) {
            for name in [format!("{}.json", old.id), format!("{}.summary.json", old.id)] {
                std::fs::remove_file(self.dir.join(name)).map_err(|_| tr(UNREADABLE_FOLDER).to_string())?;
            }
        }
        Ok(())
    }

    /// Removes every saved scan.
    pub fn clear(&self) -> Result<(), String> {
        let dir = match std::fs::read_dir(&self.dir) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(tr(UNREADABLE_FOLDER).into()),
        };
        for e in dir.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".json") || name.ends_with(".tmp") {
                std::fs::remove_file(e.path()).map_err(|_| tr(UNREADABLE_FOLDER).to_string())?;
            }
        }
        Ok(())
    }
}

/// `started` / `finished` as ISO-8601 text.
mod iso {
    pub fn serialize<S: serde::Serializer>(secs: &i64, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&crate::platform::iso_text(*secs))
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
        let t: String = serde::Deserialize::deserialize(d)?;
        crate::platform::iso_secs(&t).ok_or_else(|| serde::de::Error::custom(format!("\"{t}\" is not an ISO-8601 date")))
    }
}

#[cfg(test)]
pub(crate) mod tests;
