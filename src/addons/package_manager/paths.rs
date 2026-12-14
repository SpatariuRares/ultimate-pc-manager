//! Where its files go: install logs, the series' journals and bundles.

use super::*;

/// Where install logs go: %LOCALAPPDATA%\UltimatePCManager\package-manager\logs.
pub(super) fn default_logs() -> PathBuf {
    let app = crate::app_folders::cache().unwrap_or_else(|| std::env::temp_dir().join(crate::settings::DATA_FOLDER));
    app.join(ID).join("logs")
}

/// Where the series' journals go: the add-on's folder beside the app's
/// settings, %APPDATA%\UltimatePCManager\package-manager\journal. Tests get a
/// folder of their own, never the user's.
pub(super) fn default_journals() -> PathBuf {
    if cfg!(test) {
        return readiness::temp_output().with_extension("journal");
    }
    let app = crate::app_folders::data().unwrap_or_else(|| std::env::temp_dir().join(crate::settings::DATA_FOLDER));
    app.join(ID).join("journal")
}

/// The bundle folder when none was chosen: the user's Documents.
pub(super) fn default_bundle_folder() -> PathBuf {
    bundle_folder_in(crate::app_folders::documents())
}

/// [`default_bundle_folder`] for the Documents folder `documents` (none: the
/// system names no such folder, so a "Documents" folder in the temporary one).
pub(super) fn bundle_folder_in(documents: Option<PathBuf>) -> PathBuf {
    documents.unwrap_or_else(|| std::env::temp_dir().join("Documents"))
}

/// A new log file in `logs` for `verb` ("install", "update", "uninstall")
/// of `catalog`/`id`: "install-winget-VideoLAN.VLC-<millis>.log".
pub(super) fn log_path(logs: &Path, verb: &str, catalog: &str, id: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let id: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
    logs.join(format!("{verb}-{catalog}-{id}-{stamp}.log"))
}

