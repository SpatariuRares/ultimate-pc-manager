//! The Performance page's words that differ per system (ADR-0001): each
//! system names its own catalog key, selected when the app is built, and
//! the page translates it where it draws it (see "Per-system keys" in the
//! catalog notes: `<group>.<name>.<system>`).

#[cfg(windows)]
pub use windows::*;

#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(windows)]
mod windows {
    /// The CPU panel's row of the handles the processes hold.
    pub const HANDLES: &str = "performance.cpu.handles.windows";
}

#[cfg(target_os = "linux")]
mod linux {
    /// The CPU panel's row of the handles the processes hold: on Linux, the
    /// file descriptors they have open.
    pub const HANDLES: &str = "performance.cpu.handles.linux";
}

#[cfg(target_os = "macos")]
mod macos {
    /// The CPU panel's row of the handles the processes hold. Never drawn on
    /// a Mac, which counts no handles (`SystemFacility::ProcessHandleCounts`).
    pub const HANDLES: &str = "performance.cpu.handles.macos";
}

#[cfg(test)]
mod tests {
    use super::HANDLES;
    use crate::i18n::t as tr;

    #[cfg(windows)]
    #[test]
    fn on_windows_the_handles_row_names_handles() {
        assert_eq!(tr(HANDLES), "Handles:");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_the_handles_row_names_file_descriptors() {
        assert_eq!(tr(HANDLES), "File descriptors:");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_handles_row_keeps_the_handles_word() {
        assert_eq!(tr(HANDLES), "Handles:");
    }

    #[test]
    fn the_handles_row_is_translated_on_every_system() {
        for system in ["windows", "linux", "macos"] {
            let key = format!("performance.cpu.handles.{system}");
            let (en, it) = (crate::i18n::catalogs().t("en", &key).to_string(), crate::i18n::catalogs().t("it", &key).to_string());
            assert_ne!(en, key, "{key} is in the English catalog");
            assert_ne!(it, en, "{key} is in the Italian catalog");
        }
    }
}
