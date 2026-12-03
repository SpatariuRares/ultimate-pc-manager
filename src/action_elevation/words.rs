//! The elevation concern's words on the running system (spec #204): the
//! error an elevated launch returns when the administrator prompt was
//! dismissed. Each supported system states it in its own submodule,
//! selected at compile time; a system without it does not compile.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::ELEVATION_CANCELLED;
#[cfg(target_os = "macos")]
pub use macos::ELEVATION_CANCELLED;
#[cfg(windows)]
pub use windows::ELEVATION_CANCELLED;

#[cfg(test)]
mod tests {
    use super::ELEVATION_CANCELLED;

    #[cfg(windows)]
    #[test]
    fn on_windows_the_cancel_names_windows() {
        assert_eq!(ELEVATION_CANCELLED, "Cancelled: Windows did not get administrator permission.");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_cancel_names_macos() {
        assert_eq!(ELEVATION_CANCELLED, "Cancelled: macOS did not get administrator permission.");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_the_cancel_names_linux() {
        assert_eq!(ELEVATION_CANCELLED, "Cancelled: Linux did not get administrator permission.");
    }

    #[test]
    fn the_platform_cancel_is_this_systems_words() {
        assert_eq!(crate::platform::ELEVATION_CANCELLED, ELEVATION_CANCELLED);
    }
}
