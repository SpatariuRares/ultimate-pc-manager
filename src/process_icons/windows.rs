//! Windows: no process icons are read yet.

use egui::ColorImage;

/// The icon of `key` (a program file) read at `size` pixels square.
pub fn icon(_key: &str, _size: u32) -> Option<ColorImage> {
    None
}
