//! File dialogs: the types of file the app offers (CSV, JSON, any file)
//! and the CSV Save dialog used by pages without an add-on context. Each
//! system's dialogs build their own form of a list of file types.

use super::system;

/// The Save dialog for a CSV file, offering `default_name` (None when
/// cancelled). Pages without an [`AddonContext`](super::AddonContext) use it through
/// [`Action::ExportCsv`](super::Action::ExportCsv).
pub fn pick_csv(default_name: &str) -> Option<String> {
    system::file_dialog(true, &[CSV_FILE], CSV_FILE.extension, default_name, "")
}

/// A type of file the file dialogs offer, by its extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileType {
    /// What the dialog calls it ("CSV").
    pub name: &'static str,
    /// Its extension without the dot ("csv"; "*" for any file).
    pub extension: &'static str,
}

/// CSV files (exports).
pub const CSV_FILE: FileType = FileType { name: "CSV", extension: "csv" };
/// JSON files.
pub const JSON_FILE: FileType = FileType { name: "JSON", extension: "json" };
/// Any file.
pub const ANY_FILE: FileType = FileType { name: "All files", extension: "*" };
