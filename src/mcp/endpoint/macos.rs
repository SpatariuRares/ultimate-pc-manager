//! The endpoint on macOS: the shared Unix socket, in the app's data folder.

use std::path::PathBuf;

pub use super::unix::{connect, Server};
#[cfg(test)]
pub use super::unix::{forget_test_address, test_address};

/// The app's data folder, in an `mcp` folder of its own.
pub fn address() -> Option<PathBuf> {
    super::unix::in_data_folder()
}
