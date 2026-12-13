//! File dialogs: the types of file the app offers (CSV, JSON, any file)
//! and the CSV Save dialog used by pages without an add-on context. Each
//! system's dialogs build their own form of a list of file types.

use super::system;

/// What a file dialog gave: `Ok(Some(path))` chosen, `Ok(None)` cancelled
/// by the person, `Err(reason)` when it could not be shown. A failure is
/// never a silent cancel: the caller shows [`not_shown`] with the reason.
pub type Picked = Result<Option<String>, String>;

/// What a caller shows when a file dialog could not be shown.
pub fn not_shown(reason: &str) -> String {
    crate::i18n::tf("shell.errors.fileDialog", &[("reason", &reason)])
}

/// The path `picked` chose; None when cancelled, and when the dialog could
/// not be shown, after saying why through `actions` (the app's status line).
pub fn chosen(picked: Picked, actions: &mut Vec<super::Action>) -> Option<String> {
    picked.unwrap_or_else(|why| {
        actions.push(super::Action::Say(not_shown(&why)));
        None
    })
}

/// The Save dialog for a CSV file, offering `default_name`. Pages without
/// an [`AddonContext`](super::AddonContext) use it through
/// [`Action::ExportCsv`](super::Action::ExportCsv).
pub fn pick_csv(default_name: &str) -> Picked {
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
/// Plain text files (the system report).
pub const TEXT_FILE: FileType = FileType { name: "Text", extension: "txt" };
/// Any file.
pub const ANY_FILE: FileType = FileType { name: "All files", extension: "*" };
