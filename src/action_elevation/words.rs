//! The elevation concern's words on the running system (spec #204): the
//! error an elevated launch returns when the administrator prompt was
//! dismissed. Each supported system names its catalog key in its own
//! submodule, selected at compile time; a system without it does not
//! compile.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux::ELEVATION_CANCELLED_KEY;
#[cfg(target_os = "macos")]
use macos::ELEVATION_CANCELLED_KEY;
#[cfg(windows)]
use windows::ELEVATION_CANCELLED_KEY;

/// The error an elevated launch returns when the administrator prompt was
/// dismissed, in the active language (callers compare with it to tell
/// "nothing was changed" from a failure).
pub fn elevation_cancelled() -> &'static str {
    crate::i18n::t(ELEVATION_CANCELLED_KEY)
}

#[cfg(test)]
mod tests {
    use super::elevation_cancelled;

    #[cfg(windows)]
    #[test]
    fn on_windows_the_cancel_names_windows() {
        assert_eq!(elevation_cancelled(), "Cancelled: Windows did not get administrator permission.");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_cancel_names_macos() {
        assert_eq!(elevation_cancelled(), "Cancelled: macOS did not get administrator permission.");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_the_cancel_names_linux() {
        assert_eq!(elevation_cancelled(), "Cancelled: Linux did not get administrator permission.");
    }

    #[test]
    fn the_platform_cancel_is_this_systems_words() {
        assert_eq!(crate::platform::elevation_cancelled(), elevation_cancelled());
    }

    #[test]
    fn the_cancel_follows_the_language() {
        crate::i18n::apply_choice("it");
        let italian = elevation_cancelled();
        crate::i18n::apply_choice("");
        assert!(italian.starts_with("Annullato:"), "{italian}");
        assert!(elevation_cancelled().starts_with("Cancelled:"));
    }
}
