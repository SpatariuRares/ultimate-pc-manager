//! The item actions of this system: their wording and the trash command.

/// The words of the action that shows an item in the system's file manager.
pub fn reveal_label() -> &'static str {
    "Show in File Explorer"
}

/// The words of the action that moves an item to the trash.
pub fn trash_label() -> &'static str {
    "Move to trash"
}

/// The program and arguments that move `path` to the Recycle Bin: the .NET
/// file operations (through PowerShell), so the item can be restored from
/// the Recycle Bin. The path is written as its UTF-16 character codes, so no
/// character of it is ever read as script.
pub fn trash_command(path: &std::path::Path) -> (&'static str, Vec<String>) {
    let codes: Vec<String> = path.display().to_string().encode_utf16().map(|c| c.to_string()).collect();
    let script = [
        "Add-Type -AssemblyName Microsoft.VisualBasic".to_string(),
        format!("$p = -join [char[]]({})", codes.join(",")),
        "$ui = [Microsoft.VisualBasic.FileIO.UIOption]::OnlyErrorDialogs".to_string(),
        "$bin = [Microsoft.VisualBasic.FileIO.RecycleOption]::SendToRecycleBin".to_string(),
        "if (Test-Path -LiteralPath $p -PathType Container) { [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($p, $ui, $bin) } else { [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($p, $ui, $bin) }".to_string(),
    ]
    .join("; ");
    ("powershell.exe", vec!["-NoProfile".into(), "-NonInteractive".into(), "-Command".into(), script])
}
