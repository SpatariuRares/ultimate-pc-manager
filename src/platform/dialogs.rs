//! File dialogs: the types of file the app offers (CSV, JSON, any file),
//! the dialog filter built from them, and the CSV Save dialog used by
//! pages without an add-on context.

use super::system;

/// Windows' Save dialog for a CSV file, offering `default_name` (None when
/// cancelled). Pages without an [`AddonContext`](super::AddonContext) use it through
/// [`Action::ExportCsv`](super::Action::ExportCsv).
pub fn pick_csv(default_name: &str) -> Option<String> {
    system::file_dialog(true, &file_filter(&[CSV_FILE]), CSV_FILE.extension, default_name, "")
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

/// The Win32 filter listing `kinds` ("CSV (*.csv)\0*.csv\0\0").
pub fn file_filter(kinds: &[FileType]) -> String {
    let mut filter: String = kinds.iter().map(|k| format!("{} (*.{1})\0*.{1}\0", k.name, k.extension)).collect();
    filter.push('\0');
    filter
}

#[cfg(test)]
mod file_dialog_tests {
    use super::*;

    #[test]
    fn the_file_dialog_filter_lists_each_type_by_extension() {
        assert_eq!(file_filter(&[CSV_FILE]), "CSV (*.csv)\0*.csv\0\0");
        assert_eq!(file_filter(&[JSON_FILE, ANY_FILE]), "JSON (*.json)\0*.json\0All files (*.*)\0*.*\0\0");
    }
}
