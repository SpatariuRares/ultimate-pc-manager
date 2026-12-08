//! System report: a plain-text report of the system for support. The user
//! picks the sections and the personal data to remove, sees the exact
//! text, then saves it (Save dialog, dated name) or copies it. Its own
//! sections (System Info, the main sensors) come from the sources the
//! pages use; the other add-ons' sections come through the report-section
//! capability, only from the add-ons that are on. It reads nothing until
//! its page is drawn.

use crate::addons::report::{self, Personal, Redaction, Row, Section};
use crate::addons::{read_settings, write_settings, Addon, Consumption, Requirements, Tier};
use crate::platform::{Action, AddonContext, PageContext, TEXT_FILE};
use egui::RichText;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Its id, page and settings key.
pub const ID: &str = "system-report";

/// The title of the System Info section.
pub const SYSTEM_INFO: &str = "System Info";
/// The title of the main sensors' section.
pub const SENSORS: &str = "Sensors";

/// Said in the Sensors section before the sensors first report.
pub const SENSORS_WAITING: &str = "The sensors have not reported yet.";

/// What it keeps: the sections left out (by title, so a section that
/// appears later is in by default) and the redaction options.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Prefs {
    left_out: BTreeSet<String>,
    redaction: Redaction,
}

#[derive(Default)]
pub struct SystemReport {
    context: Option<AddonContext>,
    prefs: Prefs,
    /// The settings as last given: while the choices still match them, the
    /// host keeps the value it gave (keys this version does not know too).
    given: Prefs,
    /// Why the last save failed; the preview stays.
    failure: Option<String>,
}

impl Addon for SystemReport {
    fn id(&self) -> &'static str {
        ID
    }
    fn name(&self) -> &'static str {
        "System report"
    }
    fn description(&self) -> &'static str {
        "A plain-text report of this PC for support: you pick the sections and the personal data to remove, see the exact text, then save or copy it."
    }
    fn requirements(&self) -> Requirements {
        Requirements::default()
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: "Low", network: "None", disk: "On save", when: "While its page is open" }
    }
    fn tier(&self) -> Tier {
        Tier::Free
    }

    /// Cheap: keeps the context; nothing is read until the page is drawn.
    fn start(&mut self, context: &AddonContext) {
        self.context = Some(context.clone());
        self.failure = None;
    }

    fn stop(&mut self) {
        self.context = None;
    }

    /// `Null` until a choice changes, so the saved value is kept as it is.
    fn settings(&self) -> serde_json::Value {
        if self.prefs == self.given {
            return serde_json::Value::Null;
        }
        write_settings(&self.prefs)
    }

    fn load_settings(&mut self, settings: &serde_json::Value) {
        self.prefs = read_settings(settings);
        self.given = self.prefs.clone();
    }

    fn ui(&mut self, ui: &mut egui::Ui, page: &mut PageContext) {
        let parts = page.report_parts();
        let mut sections = vec![self.system_info(page), sensors(page)];
        sections.extend(parts.sections);
        let sub = page.sub_text();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.label(RichText::new("Sections").strong());
            for section in &sections {
                let mut on = !self.prefs.left_out.contains(&section.title);
                if ui.checkbox(&mut on, &section.title).changed() {
                    self.choose(&section.title, on);
                }
            }
            for u in &parts.unavailable {
                ui.horizontal(|ui| {
                    ui.add_enabled(false, egui::Checkbox::new(&mut false, &u.title));
                    ui.label(RichText::new(&u.reason).color(sub));
                });
            }
            ui.add_space(8.0);
            ui.label(RichText::new("Remove personal data").strong());
            for kind in Personal::ALL {
                ui.checkbox(self.prefs.redaction.flag_mut(kind), kind.label());
            }
            let made_at = crate::platform::local_secs();
            let text = self.text(&sections, &parts.unavailable, made_at);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Save…").clicked() {
                    self.save(&text, made_at, &mut page.actions);
                }
                if ui.button("Copy").clicked() {
                    page.actions.push(Action::Copy(text.clone()));
                }
            });
            if let Some(why) = &self.failure {
                ui.label(RichText::new(why).color(crate::theme::of_ui(ui).red));
            }
            ui.add_space(8.0);
            ui.label(RichText::new("Preview").strong());
            ui.label(RichText::new(&text).monospace());
        });
    }
}

impl SystemReport {
    /// Puts the section `title` in the report or leaves it out.
    fn choose(&mut self, title: &str, on: bool) {
        if on {
            self.prefs.left_out.remove(title);
        } else {
            self.prefs.left_out.insert(title.to_string());
        }
    }

    /// The report's text from `sections` (the ones chosen), made at
    /// `made_at`: what the preview shows, the file holds and Copy gives.
    fn text(&self, sections: &[Section], unavailable: &[report::Unavailable], made_at: i64) -> String {
        let chosen: Vec<Section> = sections.iter().filter(|s| !self.prefs.left_out.contains(&s.title)).cloned().collect();
        report::build(&report::Input { sections: &chosen, unavailable, redaction: self.prefs.redaction, made_at, version: env!("CARGO_PKG_VERSION") })
    }

    /// Offers the Save dialog on a dated name and writes `text` there; a
    /// failed write is shown and the preview stays.
    fn save(&mut self, text: &str, made_at: i64, actions: &mut Vec<Action>) {
        let Some(context) = &self.context else { return };
        let Some(path) = crate::platform::chosen(context.pick_save_as(&TEXT_FILE, &report::file_name(made_at)), actions) else {
            return;
        };
        self.write_to(&path, text, actions);
    }

    /// Writes `text` to `path`: saved, the status line says where; failed,
    /// the reason shows under the buttons.
    fn write_to(&mut self, path: &str, text: &str, actions: &mut Vec<Action>) {
        match std::fs::write(path, text) {
            Ok(()) => {
                self.failure = None;
                actions.push(Action::Say(format!("Saved {path}")));
            }
            Err(e) => self.failure = Some(format!("Could not save the report: {e}")),
        }
    }

    /// The System Info section: its facts as the page shows them, the
    /// computer name and the IP address tagged as personal data.
    fn system_info(&self, page: &PageContext) -> Section {
        let Some(context) = &self.context else {
            return Section::failed(SYSTEM_INFO, "The add-on has not started.");
        };
        Section::new(SYSTEM_INFO, system_info_rows(crate::page_system::facts(page.sample, context.availability())))
    }
}

/// System Info's facts as report rows, the personal ones tagged.
fn system_info_rows(facts: Vec<(&'static str, String)>) -> Vec<Row> {
    facts
        .into_iter()
        .map(|(label, value)| match label {
            "Computer name" => Row::personal(label, value, Personal::ComputerName),
            "Local IP" => Row::personal(label, value, Personal::IpAddress),
            _ => Row::plain(label, value),
        })
        .collect()
}

/// The readings of Summary's tiles that say how the PC is doing: CPU and
/// memory use, the CPU package's temperature and power, each GPU's
/// temperature and power, each disk's health.
fn is_main(id: &str) -> bool {
    use crate::sensors::{cpu, gpu};
    id == cpu::PACKAGE_TEMPERATURE || id == cpu::PACKAGE_POWER || id.ends_with(gpu::TEMPERATURE) || id.ends_with(gpu::BOARD_POWER) || id.ends_with(".smart.health")
}

/// The main sensors' section: CPU and memory use from the sample, the
/// main readings from the latest sensor frame.
fn sensors(page: &PageContext) -> Section {
    let s = page.sample;
    if s.seq == 0 {
        return Section::failed(SENSORS, SENSORS_WAITING);
    }
    let mut rows = vec![Row::plain("CPU usage", format!("{:.0} %", s.cpu_total)), Row::plain("Memory in use", format!("{} of {}", crate::widgets::fmt_bytes(s.mem_used), crate::widgets::fmt_bytes(s.mem_total)))];
    if let Some(frame) = page.sensors().and_then(|sensors| sensors.latest()) {
        rows.extend(sensor_rows(&frame, page.settings.fahrenheit));
    }
    Section::new(SENSORS, rows)
}

/// The main readings of `frame` that have a value, as "Device Reading" rows.
fn sensor_rows(frame: &crate::sensors::Frame, fahrenheit: bool) -> Vec<Row> {
    frame.readings().filter(|r| is_main(&r.id) && r.value.is_some()).map(|r| Row::plain(format!("{} {}", r.device.name, r.name), r.text_in(fahrenheit))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Dialog;
    use crate::sampler::Snapshot;
    use crate::settings::Settings;

    fn started() -> (SystemReport, AddonContext, std::sync::Arc<crate::platform::RecordingRunner>) {
        let (ctx, runner) = AddonContext::recording();
        let mut r = SystemReport::default();
        r.start(&ctx);
        (r, ctx, runner)
    }

    fn words(r: &mut SystemReport, page: &mut PageContext) -> Vec<String> {
        let ui = crate::test_ui::context(crate::theme::Mode::Dark);
        let out = crate::test_ui::run(&ui, (1000.0, 4000.0), vec![], |ui| r.ui(ui, page));
        crate::test_ui::texts(&out)
    }

    #[test]
    fn the_computer_name_and_ip_are_tagged_and_the_rest_is_plain() {
        let rows = system_info_rows(vec![("Computer name", "pc".into()), ("Local IP", "10.0.0.2".into()), ("Kernel", "6.8".into())]);
        assert_eq!(rows, [Row::personal("Computer name", "pc", Personal::ComputerName), Row::personal("Local IP", "10.0.0.2", Personal::IpAddress), Row::plain("Kernel", "6.8")]);
    }

    #[test]
    fn the_preview_is_the_text_saved_and_copied() {
        let (mut r, _, runner) = started();
        let (settings, snap) = (Settings::default(), Snapshot::default());
        let mut page = PageContext::new(&settings, &snap);
        let shown = words(&mut r, &mut page);
        let made_at = 1_796_740_325;
        let text = r.text(&[r.system_info(&page), sensors(&page)], &[], made_at);
        assert!(shown.iter().any(|w| w.starts_with("System report\nMade ")), "the preview shows the report: {shown:?}");
        // The dialogs-off context answers no path: nothing is written.
        r.save(&text, made_at, &mut page.actions);
        assert_eq!(runner.dialogs(), [Dialog::Save { types: vec![TEXT_FILE], default: "system-report_20261208_1432.txt".into() }]);
        assert!(r.failure.is_none());
    }

    #[test]
    fn a_save_writes_the_text_and_a_failed_one_says_why() {
        let dir = std::env::temp_dir().join(format!("upcm-report-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut r, _, _) = started();
        let file = dir.join("report.txt");
        r.write_to(&file.to_string_lossy(), "the text", &mut Vec::new());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "the text");
        r.write_to(&dir.join("missing").join("r.txt").to_string_lossy(), "the text", &mut Vec::new());
        assert!(r.failure.as_deref().is_some_and(|f| f.starts_with("Could not save the report: ")), "{:?}", r.failure);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_section_left_out_is_absent_and_the_choice_is_kept() {
        let (mut r, _, _) = started();
        r.choose(SENSORS, false);
        let text = r.text(&[Section::new(SYSTEM_INFO, vec![]), Section::new(SENSORS, vec![])], &[], 0);
        assert!(text.contains("== System Info ==") && !text.contains("== Sensors =="), "{text}");
        let saved = r.settings();
        let mut again = SystemReport::default();
        again.load_settings(&saved);
        assert_eq!(again.prefs.left_out, BTreeSet::from([SENSORS.to_string()]));
        assert_eq!(again.prefs.redaction, Redaction::default(), "every kind removed by default");
    }

    #[test]
    fn before_the_first_sample_the_sensors_say_they_have_not_reported() {
        let (settings, snap) = (Settings::default(), Snapshot::default());
        assert_eq!(sensors(&PageContext::new(&settings, &snap)), Section::failed(SENSORS, SENSORS_WAITING));
    }
}
