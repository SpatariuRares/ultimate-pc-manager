//! The endpoint on Linux: the shared Unix socket, in the user's runtime
//! folder.

use std::path::PathBuf;

pub use super::unix::{connect, Server};
#[cfg(test)]
pub use super::unix::{forget_test_address, test_address};

/// The user's runtime folder (`$XDG_RUNTIME_DIR`, already the user's alone
/// and emptied at log out), else the app's data folder, each in a folder of
/// its own.
pub fn address() -> Option<PathBuf> {
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute()) {
        return Some(runtime.join(crate::settings::DATA_FOLDER).join(super::unix::SOCKET));
    }
    super::unix::in_data_folder()
}
