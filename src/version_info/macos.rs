//! macOS: a program has no version resource; its description is the
//! display name of the bundle it runs from (CFBundleDisplayName, else
//! CFBundleName, localized as the Finder shows it). A program outside a
//! bundle (`/bin/ls`) has none.

use std::ffi::c_void;
use crate::availability::SystemFacility;

/// The system facilities this reader implements here: the display name of the
/// program's bundle.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::FileVersionInfo];

/// The bundle a program file runs from: the folder above its
/// `Contents/MacOS` (the innermost one, so a helper app inside another app
/// is its own bundle). None for a program outside a bundle.
pub fn bundle_of(exe: &str) -> Option<&str> {
    let at = exe.rfind("/Contents/MacOS/")?;
    let bundle = &exe[..at];
    let name = bundle.rsplit('/').next()?;
    (name.contains('.') && !name.starts_with('.')).then_some(bundle)
}

/// The display name of the bundle the program at `path` runs from.
pub fn description(path: &str) -> Option<String> {
    let bundle = bundle_of(path)?;
    display_name(bundle).filter(|n| !n.trim().is_empty())
}

type CfRef = *const c_void;
const UTF8: u32 = 0x0800_0100;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: CfRef);
    fn CFURLCreateFromFileSystemRepresentation(allocator: CfRef, buffer: *const u8, length: isize, directory: u8) -> CfRef;
    fn CFBundleCreate(allocator: CfRef, url: CfRef) -> CfRef;
    fn CFBundleGetValueForInfoDictionaryKey(bundle: CfRef, key: CfRef) -> CfRef;
    fn CFStringCreateWithCString(allocator: CfRef, text: *const std::ffi::c_char, encoding: u32) -> CfRef;
}

/// The bundle's localized display name, else its name.
fn display_name(bundle: &str) -> Option<String> {
    if bundle.contains('\0') {
        return None;
    }
    // SAFETY: the buffer is `bundle.len()` bytes; every Create result is
    // owned and released below; values read from the bundle are borrowed.
    unsafe {
        let url = CFURLCreateFromFileSystemRepresentation(std::ptr::null(), bundle.as_ptr(), bundle.len() as isize, 1);
        if url.is_null() {
            return None;
        }
        let handle = CFBundleCreate(std::ptr::null(), url);
        CFRelease(url);
        if handle.is_null() {
            return None;
        }
        let mut found = None;
        for key in [c"CFBundleDisplayName", c"CFBundleName"] {
            let key = CFStringCreateWithCString(std::ptr::null(), key.as_ptr(), UTF8);
            if key.is_null() {
                continue;
            }
            let value = CFBundleGetValueForInfoDictionaryKey(handle, key);
            CFRelease(key);
            if let Some(crate::platform::macos::iokit::Value::Text(t)) = (!value.is_null()).then(|| crate::platform::macos::iokit::convert(value)) {
                if !t.trim().is_empty() {
                    found = Some(t);
                    break;
                }
            }
        }
        CFRelease(handle);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_runs_from_the_innermost_bundle_above_its_contents_macos() {
        assert_eq!(bundle_of("/Applications/Safari.app/Contents/MacOS/Safari"), Some("/Applications/Safari.app"));
        let helper = "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Helpers/Google Chrome Helper (Renderer).app/Contents/MacOS/Google Chrome Helper (Renderer)";
        assert_eq!(bundle_of(helper), Some("/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Helpers/Google Chrome Helper (Renderer).app"));
        assert_eq!(bundle_of("/bin/ls"), None);
        assert_eq!(bundle_of("/opt/Contents/MacOS/tool"), None, "a folder that is not a bundle");
    }

    #[test]
    fn real_mac_an_apps_description_is_its_bundles_display_name() {
        let name = description("/System/Applications/Calculator.app/Contents/MacOS/Calculator").expect("Calculator has a display name");
        assert!(!name.is_empty() && !name.contains('/'), "{name}");
        assert_eq!(description("/bin/ls"), None, "outside a bundle");
        assert_eq!(description("/no/such/App.app/Contents/MacOS/App"), None, "no bundle there");
    }
}
