//! The item actions of this system: their wording and the trash command.

use crate::availability::SystemFacility;

/// The system facilities the trash action implements on Linux: its part of
/// moving to the trash (`gio trash`, which also needs program launch).
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::MoveToTrash];

/// Why the trash is missing on Linux: the tool it is moved to with.
pub const REASONS: &[(SystemFacility, &str)] = &[(SystemFacility::MoveToTrash, "needs gio")];

/// The catalog key of the words of the action that shows an item in the system's file manager.
pub fn reveal_label() -> &'static str {
    "diskSpace.actions.reveal.linux"
}

/// The catalog key of the words of the action that moves an item to the trash.
pub fn trash_label() -> &'static str {
    "diskSpace.actions.trash.linux"
}

/// The program and arguments that move `path` to the trash. `gio trash`
/// follows the FreeDesktop trash rules (the trash of the item's own drive,
/// with the information needed to restore it), which a copy of them here
/// would only get partly right.
pub fn trash_command(path: &std::path::Path) -> Option<(&'static str, Vec<String>)> {
    Some(("gio", vec!["trash".into(), "--".into(), path.display().to_string()]))
}
