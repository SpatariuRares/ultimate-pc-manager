//! Opening things on macOS: the file manager, the shell and System
//! Settings, each built as a launch (program and arguments) that
//! [`super::spawn`] starts.

/// The launch that shows the folder holding `path`.
fn file_manager_launch(path: &str) -> Vec<String> {
    let dir = std::path::Path::new(path).parent().map(|p| p.display().to_string()).unwrap_or_default();
    vec!["open".to_string(), dir]
}

/// The launch that starts `cmdline` through the shell.
fn shell_launch(cmdline: &str) -> Vec<String> {
    vec!["sh".to_string(), "-c".to_string(), cmdline.to_string()]
}

/// Opens the folder holding `path`.
pub fn show_file_location(path: &str) -> Result<(), String> {
    super::spawn(&file_manager_launch(path))
}

/// Opens the folder holding `path`.
pub fn reveal_in_explorer(path: &std::path::Path) -> Result<(), String> {
    super::open_file_location(&path.display().to_string())
}

/// The System Settings pane of the power settings, by its settings URL:
/// Battery on a Mac with a battery, Energy (Energy Saver) otherwise.
fn power_settings_url(has_battery: bool) -> &'static str {
    if has_battery {
        "x-apple.systempreferences:com.apple.Battery-Settings.extension"
    } else {
        "x-apple.systempreferences:com.apple.EnergySaver-Settings.extension"
    }
}

/// Whether this Mac has a battery (IOKit lists a power source).
fn has_battery() -> bool {
    type CFTypeRef = *const std::ffi::c_void;
    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
        fn IOPSCopyPowerSourcesList(blob: CFTypeRef) -> CFTypeRef;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFArrayGetCount(array: CFTypeRef) -> isize;
        fn CFRelease(cf: CFTypeRef);
    }
    // SAFETY: both copies follow the Create rule and are released once; a
    // null result (no power-source information) is never passed on.
    unsafe {
        let info = IOPSCopyPowerSourcesInfo();
        if info.is_null() {
            return false;
        }
        let list = IOPSCopyPowerSourcesList(info);
        let count = if list.is_null() { 0 } else { CFArrayGetCount(list) };
        if !list.is_null() {
            CFRelease(list);
        }
        CFRelease(info);
        count > 0
    }
}

/// Opens the power settings in System Settings.
pub fn open_power_options() -> Result<(), String> {
    super::spawn(&["open".to_string(), power_settings_url(has_battery()).to_string()])
}

/// Starts `cmdline` through the shell.
pub fn start_command(cmdline: &str) -> Result<(), String> {
    super::spawn(&shell_launch(cmdline))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_manager_is_asked_for_the_folder_of_the_file() {
        assert_eq!(file_manager_launch("/home/a/b.txt"), ["open", "/home/a"]);
    }

    #[test]
    fn the_power_settings_are_the_battery_pane_on_a_mac_with_a_battery_and_energy_otherwise() {
        assert_eq!(power_settings_url(true), "x-apple.systempreferences:com.apple.Battery-Settings.extension");
        assert_eq!(power_settings_url(false), "x-apple.systempreferences:com.apple.EnergySaver-Settings.extension");
    }

    #[test]
    fn the_power_settings_shortcut_opens_the_settings_url() {
        let (result, launches) = crate::run_open::recorded::launches(open_power_options);
        assert_eq!(result, Ok(()));
        assert_eq!(launches, [vec!["open".to_string(), power_settings_url(has_battery()).to_string()]]);
    }

    #[test]
    fn the_shell_gets_the_text_as_one_argument() {
        assert_eq!(shell_launch("gedit 'a b'; id"), ["sh", "-c", "gedit 'a b'; id"]);
    }
}
