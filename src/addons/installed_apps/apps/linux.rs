//! Linux: the uninstall registry, Store apps and the shell's usage counters: not available yet.

use super::*;

/// No uninstall registry on Linux yet.
pub const FACILITIES: &[SystemFacility] = &[];
pub fn list_registry() -> Vec<App> {
    Vec::new()
}
pub fn list_msix_and_links(_: &AddonContext) -> (Vec<App>, Vec<Link>) {
    (Vec::new(), Vec::new())
}
pub fn user_assist() -> Vec<Opened> {
    Vec::new()
}
pub fn last_opened(_: &AddonContext, _: &mut [App]) {}
