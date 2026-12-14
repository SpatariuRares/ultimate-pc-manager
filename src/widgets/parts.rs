//! Design A's shared parts, built only on the theme's tokens: the buttons
//! (primary, administrator, outlined, destructive), the scope group with
//! counts, the status band, the warm and neutral notes, the row fill with
//! its explaining line's colour and the side panel.

use egui::{vec2, Color32, CornerRadius, FontId, Painter, Pos2, Response, RichText, Stroke, Ui};

use crate::theme::{self, Theme};

mod buttons;
mod figures;
mod panels;
mod report;
mod scheduled;
mod settings;
mod tables;
mod telemetry;
#[cfg(test)]
mod tests;

pub use buttons::*;
pub use figures::*;
pub use panels::*;
pub use report::*;
pub use scheduled::*;
pub use settings::*;
pub use tables::*;
pub use telemetry::*;
