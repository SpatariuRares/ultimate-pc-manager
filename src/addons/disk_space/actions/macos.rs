//! The wording of the item actions on this system.

/// The words of the action that shows an item in the system's file manager.
pub fn reveal_label() -> &'static str {
    "Open location"
}

/// The program and arguments that move `path` to the Trash: the Finder's
/// own delete (through `osascript`), so the item can be put back from the
/// Trash. The path is the script's argument, never part of its text.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn trash_command(path: &std::path::Path) -> (&'static str, Vec<String>) {
    let script = ["on run argv", "tell application \"Finder\" to delete (POSIX file (item 1 of argv))", "end run"];
    let mut args: Vec<String> = script.iter().flat_map(|line| ["-e".to_string(), line.to_string()]).collect();
    args.push(path.display().to_string());
    ("osascript", args)
}
