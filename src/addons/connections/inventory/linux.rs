//! Linux: the connection tables are not read yet.

use super::{assemble, Inventory, TableError};

/// Why the Local IPC scope is disabled, shown beside it.
pub const LOCAL_IPC_NOTE: &str = "not available on this system";
/// The last sentence of the screen-reader summary, on the same gap.
pub const LOCAL_IPC_SUMMARY: &str = "Local IPC inventory is not available on this system.";

/// Reads the four tables of this PC: none can be read yet.
pub fn read() -> Inventory {
    assemble([Err(TableError), Err(TableError), Err(TableError), Err(TableError)])
}
