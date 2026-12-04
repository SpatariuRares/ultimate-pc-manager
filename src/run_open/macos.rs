//! Opening things on macOS: the file manager, the shell and System
//! Settings, each built as a launch (program and arguments) that
//! [`super::spawn`] starts.

/// The system facilities the openers implement on macOS: the power settings,
/// in System Settings.
pub const FACILITIES: &[crate::availability::SystemFacility] = &[crate::availability::SystemFacility::PowerOptionsPanel];

/// The reasons the openers state for these facilities on this system.
pub const REASONS: &[(crate::availability::SystemFacility, &str)] = &[];

/// The launch that shows `path` selected in a Finder window of its folder.
fn file_manager_launch(path: &str) -> Vec<String> {
    vec!["open".to_string(), "-R".to_string(), path.to_string()]
}

/// The outermost app bundle holding `path` when there is one (the app the
/// user knows, not a folder inside it), otherwise `path` itself.
fn bundle_or_self(path: &str) -> &str {
    path.find(".app/").map_or(path, |end| &path[..end + ".app".len()])
}

/// The launch that starts `cmdline` through the shell.
fn shell_launch(cmdline: &str) -> Vec<String> {
    vec!["sh".to_string(), "-c".to_string(), cmdline.to_string()]
}

/// Open file location: shows the program at `path`, or the app bundle
/// holding it, selected in the Finder.
pub fn show_file_location(path: &str) -> Result<(), String> {
    super::spawn(&file_manager_launch(bundle_or_self(path)))
}

/// Shows the item at `path` itself selected in the Finder, even inside a bundle.
pub fn reveal_in_explorer(path: &std::path::Path) -> Result<(), String> {
    super::spawn(&file_manager_launch(&path.display().to_string()))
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
    fn the_finder_reveals_the_item_itself() {
        assert_eq!(file_manager_launch("/Users/a/b.txt"), ["open", "-R", "/Users/a/b.txt"]);
    }

    #[test]
    fn open_file_location_reveals_the_program_itself_in_finder() {
        let (result, launches) = crate::run_open::recorded::launches(|| show_file_location("/usr/local/bin/tool"));
        assert_eq!(result, Ok(()));
        assert_eq!(launches, [["open", "-R", "/usr/local/bin/tool"]]);
    }

    #[test]
    fn open_file_location_reveals_the_app_bundle_holding_the_executable() {
        let (_, launches) = crate::run_open::recorded::launches(|| show_file_location("/Applications/Safari.app/Contents/MacOS/Safari"));
        assert_eq!(launches, [["open", "-R", "/Applications/Safari.app"]]);
        assert_eq!(
            bundle_or_self("/Applications/Google Chrome.app/Contents/Frameworks/G.framework/Helpers/Helper.app/Contents/MacOS/Helper"),
            "/Applications/Google Chrome.app",
            "a helper app inside an app reveals the app the user knows"
        );
        assert_eq!(bundle_or_self("/Users/me/Library/LaunchAgents/x.app.plist"), "/Users/me/Library/LaunchAgents/x.app.plist", "only a folder named .app is a bundle");
    }

    #[test]
    fn revealing_an_item_inside_a_bundle_shows_the_item_not_the_bundle() {
        let path = std::path::Path::new("/Applications/Big.app/Contents/Resources/huge.bin");
        let (_, launches) = crate::run_open::recorded::launches(|| reveal_in_explorer(path));
        assert_eq!(launches, [["open", "-R", "/Applications/Big.app/Contents/Resources/huge.bin"]]);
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
