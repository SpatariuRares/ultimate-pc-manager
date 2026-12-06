//! The user's own trash, for when gio is missing (no libglib2.0-bin on
//! Debian's KDE, no glib2-tools on a minimal openSUSE): a file is moved to
//! `$XDG_DATA_HOME/Trash` as the freedesktop.org trash specification says
//! (the file in `files`, how to restore it in `info`), so any desktop's
//! trash can put it back.

use std::ffi::OsString;
use std::fs::{DirBuilder, OpenOptions};
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

#[cfg(test)]
thread_local! {
    /// In tests: the folder standing in for the user's data folder
    /// (`XDG_DATA_HOME`) on this thread; none when unset.
    pub(super) static DATA_HOME: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// The user's environment variable `name`.
#[cfg(not(test))]
fn env(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

/// The test's environment: its data folder alone.
#[cfg(test)]
fn env(name: &str) -> Option<OsString> {
    DATA_HOME.with(|d| d.borrow().clone()).filter(|_| name == "XDG_DATA_HOME").map(std::path::PathBuf::into_os_string)
}

/// Moves `files` to the user's trash (`$XDG_DATA_HOME/Trash`, else
/// `~/.local/share/Trash`), one after another; `name` names them in the
/// messages. The files moved before one that could not be stay in the trash.
pub(super) fn move_to_users_trash(files: &[String], name: &str) -> Result<(), String> {
    let Some(trash) = crate::app_folders::xdg_data_home(&env).map(|data| data.join("Trash")) else {
        return Err(format!("{name} was not uninstalled: gio is missing and your trash folder is unknown (no HOME)."));
    };
    let deleted = crate::platform::iso_text(crate::platform::local_secs());
    for file in files {
        move_to(&trash, Path::new(file), &deleted).map_err(|why| format!("{name} was not uninstalled: {file} could not be moved to your trash ({why})."))?;
    }
    Ok(())
}

/// Moves the file `path` into the trash folder `trash`, deleted at the
/// local time `deleted` ("2026-11-17T21:12:05"): first its info file,
/// created only if no other has its name, then the file under that name.
fn move_to(trash: &Path, path: &Path, deleted: &str) -> std::io::Result<()> {
    let (files, info) = (trash.join("files"), trash.join("info"));
    // The trash is the user's alone.
    for dir in [&files, &info] {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let file_name = path.file_name().ok_or_else(|| std::io::Error::other("no file name"))?;
    let text = format!("[Trash Info]\nPath={}\nDeletionDate={deleted}\n", escaped(path));
    let mut n = 1;
    let (trashed, info_file) = loop {
        let candidate = numbered(file_name, n);
        let info_file = info.join(format!("{}.trashinfo", candidate.to_string_lossy()));
        // A file of that name may be in `files` without its info (left by
        // another program): the name is taken.
        if !files.join(&candidate).exists() {
            match OpenOptions::new().write(true).create_new(true).open(&info_file) {
                Ok(mut f) => {
                    f.write_all(text.as_bytes())?;
                    break (files.join(&candidate), info_file);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        n += 1;
    };
    let moved = std::fs::rename(path, &trashed).or_else(|e| if e.kind() == std::io::ErrorKind::CrossesDevices { copy_away(path, &trashed) } else { Err(e) });
    if moved.is_err() {
        let _ = std::fs::remove_file(&info_file);
    }
    moved
}

/// Moves `path` to `to` on another drive: a copy (a link stays a link),
/// then the original is removed.
fn copy_away(path: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(path)?.file_type().is_symlink() {
        std::os::unix::fs::symlink(std::fs::read_link(path)?, to)?;
    } else {
        std::fs::copy(path, to)?;
    }
    std::fs::remove_file(path).inspect_err(|_| {
        let _ = std::fs::remove_file(to);
    })
}

/// The `n`th name for `file_name` in the trash: itself, then "Some.2.AppImage".
fn numbered(file_name: &std::ffi::OsStr, n: u32) -> OsString {
    if n == 1 {
        return file_name.to_os_string();
    }
    let path = Path::new(file_name);
    match (path.file_stem(), path.extension()) {
        (Some(stem), Some(ext)) => format!("{}.{n}.{}", stem.to_string_lossy(), ext.to_string_lossy()).into(),
        _ => format!("{}.{n}", file_name.to_string_lossy()).into(),
    }
}

/// The absolute `path` as a trash info's Path key holds it: each byte but
/// letters, digits, "-._~" and "/" as %XX.
fn escaped(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str()
        .as_bytes()
        .iter()
        .map(|&b| if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_escaped_byte_by_byte() {
        assert_eq!(escaped(Path::new("/home/me/My Apps/Café%.AppImage")), "/home/me/My%20Apps/Caf%C3%A9%25.AppImage");
    }
}
