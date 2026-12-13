//! The item actions of this system: their wording and the trash command
//! (none on Windows).

use crate::availability::SystemFacility;

/// The system facilities the trash action implements on Windows: none, the
/// Recycle Bin belongs to File Explorer.
pub const FACILITIES: &[SystemFacility] = &[];

/// No reason to name.
pub const REASONS: &[(SystemFacility, &str)] = &[];

/// The catalog key of the words of the action that shows an item in the system's file manager.
pub fn reveal_label() -> &'static str {
    "diskSpace.actions.reveal.windows"
}

/// The catalog key of the words of the action that moves an item to the trash.
pub fn trash_label() -> &'static str {
    "diskSpace.actions.trash.windows"
}

/// No trash command: Disk Space does not offer the trash on Windows (its
/// Recycle Bin belongs to File Explorer), see
/// [`SystemFacility::MoveToTrash`](crate::availability::SystemFacility::MoveToTrash).
pub fn trash_command(_path: &std::path::Path) -> Option<(&'static str, Vec<String>)> {
    None
}
