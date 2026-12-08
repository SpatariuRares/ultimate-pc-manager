//! A system without a power profile switch: nothing is read, switched or
//! drawn.

use std::sync::Arc;

use crate::platform::ProcessRunner;

/// No reading of a power profile.
pub const PROFILE: Option<&str> = None;

/// No switch of the power profile.
#[derive(Clone, Default)]
pub struct Switcher;

impl Switcher {
    /// Nothing to switch: `false`, nothing launched.
    pub fn choose(&self, _: Arc<dyn ProcessRunner>, _: &str) -> bool {
        false
    }
}

/// Nothing is drawn and nothing is picked.
pub fn control(_: &mut egui::Ui, _: &str, _: &Switcher, _: bool) -> Option<String> {
    None
}
