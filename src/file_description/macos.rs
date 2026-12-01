//! File descriptions on macOS: no version resource; the display name of
//! the bundle the program runs from (the Processes page's reader).

/// The display name of the bundle the program at `path` runs from.
pub fn file_description(path: &str) -> Option<String> {
    crate::version_info::description(path)
}
