//! Helpers every add-on shares: its settings read and written as a type, the
//! Summary tile, and the tests' frame helpers.

use super::*;

/// An add-on's settings read as its type `T`: settings it cannot read (or
/// none saved) give `T::default()`, for this add-on only.
pub fn read_settings<T: serde::de::DeserializeOwned + Default>(settings: &serde_json::Value) -> T {
    T::deserialize(settings).unwrap_or_default()
}

/// An add-on's settings written from its type `T` (which leaves default
/// values out): `Null` when nothing is left, so an add-on nobody changed
/// saves nothing.
pub fn write_settings<T: serde::Serialize>(settings: &T) -> serde_json::Value {
    match serde_json::to_value(settings) {
        Ok(serde_json::Value::Object(map)) if map.is_empty() => serde_json::Value::Null,
        Ok(v) => v,
        Err(_) => serde_json::Value::Null,
    }
}

/// The value is its type's default (a field [`write_settings`] leaves
/// out, with `#[serde(skip_serializing_if = "is_default")]`).
pub fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

/// Whether a setting that is on by default is still on (to leave it out
/// of the saved settings, as [`is_default`] does for the others).
pub fn is_true(v: &bool) -> bool {
    *v
}


/// The lines of a Summary tile that tells the outcome of a check the user
/// made: what was found, then when ("Last checked at 14:03").
pub fn checked_tile_lines(found: String, checked_at: &str) -> Vec<String> {
    vec![found, crate::i18n::tf("addons.lastChecked", &[("time", &checked_at)])]
}

/// Draws an add-on's Summary tile: its `title`, then `lines` in the
/// secondary text colour.
pub fn summary_tile(ui: &mut egui::Ui, page: &PageContext, title: &str, lines: Vec<String>) {
    let sub = page.sub_text();
    ui.add_space(10.0);
    ui.label(egui::RichText::new(title).strong());
    for line in lines {
        ui.label(egui::RichText::new(line).color(sub));
    }
}

/// Waits (up to 20 s, then fails the test) until `done` is true.
#[cfg(test)]
pub fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !done() {
        assert!(std::time::Instant::now() < end, "timed out waiting: {what}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Draws the page `id` of `host` for one windowless frame over `sample`,
/// then ends the frame (what the app does every frame).
#[cfg(test)]
pub fn draw_page_with(host: &mut AddonHost, id: &str, sample: &crate::sampler::Snapshot) {
    let settings = crate::settings::Settings::default();
    let ctx = egui::Context::default();
    // The app's faces, as at start-up: pages draw in them.
    crate::theme::install_fonts(&ctx);
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            host.ui(id, ui, &mut PageContext::new(&settings, sample));
        });
    });
    host.end_frame();
}

/// Sensor threads alive in the shared service of `host`.
#[cfg(test)]
pub fn sensor_threads(host: &AddonHost) -> usize {
    host.context.sensors().threads()
}

/// The longest an add-on's [`Addon::on_sample`] may take (contract-tested).
#[cfg_attr(not(test), allow(dead_code))] // enforced by the contract tests
pub const SAMPLE_HOOK_BUDGET: std::time::Duration = std::time::Duration::from_millis(1);
