//! The item actions of this system: their wording and the trash command
//! (none on Windows).

use crate::availability::SystemFacility;

/// The system facilities the trash action implements on Windows: none, the
/// Recycle Bin belongs to File Explorer.
pub const FACILITIES: &[SystemFacility] = &[];

/// No reason to name.
pub const REASONS: &[(SystemFacility, &str)] = &[];

/// The actions' words on this system.
pub const WORDS: super::Words = super::Words { reveal: "diskSpace.actions.reveal.windows", trash: "diskSpace.actions.trash.windows" };

/// No trash command: Disk Space does not offer the trash on Windows (its
/// Recycle Bin belongs to File Explorer), see
/// [`SystemFacility::MoveToTrash`](crate::availability::SystemFacility::MoveToTrash).
pub fn trash_command(_path: &std::path::Path) -> Option<(&'static str, Vec<String>)> {
    None
}
