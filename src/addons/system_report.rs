//! System report: a plain-text report of the system for support. The user
//! picks the sections and the personal data to remove, sees the exact
//! text, then saves it (Save dialog, dated name) or copies it. Its own
//! sections (System Info, the main sensors) come from the sources the
//! pages use; the other add-ons' sections come through the report-section
//! capability, only from the add-ons that are on. It reads nothing until
//! its page is drawn. The page follows the app's language; the report's
//! text stays English whatever it is (it is meant for support), and its
//! note in Settings › Add-ons says so.

use crate::addons::report::{self, Personal, Redaction, Row, Section};
use crate::addons::overview::Intensity;
use crate::addons::{read_settings, write_settings, Addon, Asked, Capability, Consumption, Declared, DiskReader, Requirements, Tier};
use crate::i18n::{t as tr, tf, tn};
use crate::platform::{Action, AddonContext, PageContext, TEXT_FILE};
use egui::RichText;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Its id, page and settings key.
pub const ID: &str = "system-report";

/// The title of the System Info section (in the report: English).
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
    /// Where the last report was saved.
    saved: Option<String>,
    /// The text last copied: Copy reads "Copied" while the report is still it.
    copied: Option<String>,
    /// Stands in for this system's own facts in tests, as System Info's
    /// `extra` does, so no test reports the machine it runs on.
    extra: Option<Vec<(&'static str, String)>>,
}

impl SystemReport {
    /// The report over `facts` in place of this system's own, field by field.
    #[cfg(test)]
    pub(crate) fn over(facts: Vec<(&'static str, String)>) -> Self {
        SystemReport { extra: Some(facts), ..Default::default() }
    }
}

/// Its System Info section lists the mounted drives when the sensors name
/// no physical disk (see `page_system::facts`), so the sampler lists them
/// while its page is shown.
impl DiskReader for SystemReport {
    fn reads_disks_in_background(&self) -> bool {
        false
    }

    fn shows_disks_on_summary(&self) -> bool {
        false
    }
}

impl Addon for SystemReport {
    fn id(&self) -> &'static str {
        ID
    }
    fn offers(&mut self, asked: Asked) -> Option<Capability<'_>> {
        match asked {
            Asked::DiskReader => Some(Capability::DiskReader(self)),
            _ => None,
        }
    }
    fn description(&self) -> &'static str {
        crate::i18n::t("systemReport.description")
    }
    /// Its note says the report stays English whatever the language.
    fn requirements(&self) -> Requirements {
        Requirements { note: Some(crate::i18n::t("systemReport.note")), ..Requirements::default() }
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: Declared::LOW, network: Declared::NONE, disk: Declared::new(Intensity::Low, "systemReport.use.disk"), when: "systemReport.use.when" }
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
        use crate::widgets::parts::{check_row, link_button, neutral_note, primary_button, secondary_button, text_well, titled_card, BandArea, Mark, StatusBand};
        let t = crate::theme::of_ui(ui);
        // The add-ons' sections are report text: read in English.
        let parts = crate::i18n::in_english(|| page.report_parts());
        let mut sections = vec![self.system_info(page), sensors(page)];
        sections.extend(parts.sections);
        let made_at = crate::platform::local_secs();
        let text = self.text(&sections, &parts.unavailable, made_at);
        let chosen: Vec<&Section> = sections.iter().filter(|s| !self.prefs.left_out.contains(&s.title)).collect();
        let any = !chosen.is_empty();
        let (mark, headline) = match chosen.len() {
            0 => (Mark::Dot(t.amber), tr("systemReport.page.pickOne").to_string()),
            n => (Mark::Dot(t.primary), tn("systemReport.page.ready", n as u64, &[])),
        };
        let sub = band_sub(removed(&chosen, self.prefs.redaction));
        let copied = self.copied.as_deref() == Some(text.as_str());
        StatusBand::new(mark, &headline).sub(&sub).actions_width(300.0).show(ui, |ui, area| match area {
            BandArea::Body | BandArea::Below => {}
            BandArea::Actions => {
                ui.horizontal(|ui| {
                    if primary_button(ui, tr("systemReport.page.save"), any).clicked() {
                        self.save(&text, made_at, &mut page.actions);
                    }
                    if secondary_button(ui, if copied { tr("systemReport.page.copied") } else { tr("systemReport.page.copy") }, any).clicked() {
                        page.actions.push(Action::Copy(text.clone()));
                        self.copied = Some(text.clone());
                    }
                });
            }
        });
        if let Some(why) = &self.failure {
            ui.add_space(8.0);
            ui.label(RichText::new(why).color(t.red));
        } else if let Some(path) = &self.saved {
            ui.add_space(8.0);
            neutral_note(ui, &tf("systemReport.page.savedTo", &[("path", path)]));
        }
        ui.add_space(16.0);
        ui.horizontal_top(|ui| {
            let left = (ui.available_width() * 0.4).clamp(280.0, 420.0);
            ui.vertical(|ui| {
                ui.set_width(left);
                titled_card(ui, tr("systemReport.page.whatGoesIn"), |ui| {
                    for section in &sections {
                        let mut on = !self.prefs.left_out.contains(&section.title);
                        let ink = if section.failure.is_some() { t.amber } else { t.label };
                        if check_row(ui, &mut on, shown_title(&section.title), section.summary(), ink, true).changed() {
                            self.choose(&section.title, on);
                        }
                    }
                    for u in &parts.unavailable {
                        let reason = tf("systemReport.page.addonOff", &[("name", &crate::addons::shown_name(u.addon))]);
                        check_row(ui, &mut false, shown_title(&u.title), &reason, t.faint, false);
                        ui.horizontal(|ui| {
                            ui.add_space(26.0);
                            if link_button(ui, tr("systemReport.page.turnOn")).clicked() {
                                page.actions.push(Action::ManageAddon(u.addon));
                            }
                        });
                    }
                });
                ui.add_space(16.0);
                titled_card(ui, tr("systemReport.page.removePersonal"), |ui| {
                    for kind in Personal::ALL {
                        let n: usize = chosen.iter().map(|s| s.count(kind)).sum();
                        let on = self.prefs.redaction.flag_mut(kind);
                        let (line, ink) = kind_line(n, *on);
                        let ink = match ink {
                            Ink::Faint => t.faint,
                            Ink::Label => t.label,
                            Ink::Amber => t.amber,
                        };
                        check_row(ui, on, kind.label(), &line, ink, true);
                    }
                });
            });
            ui.add_space(24.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(tr("systemReport.page.preview")).font(egui::FontId::new(17.0, crate::theme::display())).color(t.text));
                ui.label(RichText::new(tr("systemReport.page.previewSub")).font(t.fonts.label.clone()).color(t.label));
                ui.add_space(8.0);
                text_well(ui, "system-report-preview", &text, 760.0);
            });
        });
    }
}

/// The title of a report section as the page shows it, in the active
/// language (the report keeps its English title): the sections this page
/// and the add-ons give, else the title itself.
fn shown_title(title: &str) -> &str {
    match title {
        SYSTEM_INFO => tr("systemReport.sections.systemInfo"),
        SENSORS => tr("systemReport.sections.sensors"),
        "Drivers with problems" => tr("systemReport.sections.drivers"),
        "Installed apps" => tr("systemReport.sections.installedApps"),
        other => other,
    }
}

/// How a personal data kind's line is inked.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Ink {
    Faint,
    Label,
    Amber,
}

/// The line under a personal data kind: how many of its values the chosen
/// sections hold and whether they are removed (`on`) or shown.
fn kind_line(n: usize, on: bool) -> (String, Ink) {
    match (n, on) {
        (0, _) => (tr("systemReport.page.noneHere").into(), Ink::Faint),
        (_, true) => (tn("systemReport.page.valuesRemoved", n as u64, &[]), Ink::Label),
        (_, false) => (tn("systemReport.page.valuesShown", n as u64, &[]), Ink::Amber),
    }
}

/// How many personal values the chosen sections hold that are removed.
fn removed(chosen: &[&Section], redaction: Redaction) -> usize {
    Personal::ALL.into_iter().filter(|&k| redaction.removes(k)).map(|k| chosen.iter().map(|s| s.count(k)).sum::<usize>()).sum()
}

/// The status band's sub-line: how many personal values are removed.
fn band_sub(removed: usize) -> String {
    match removed {
        0 => tr("systemReport.page.noneRemoved").into(),
        n => tn("systemReport.page.removed", n as u64, &[]),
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
        crate::i18n::in_english(|| report::build(&report::Input { sections: &chosen, unavailable, redaction: self.prefs.redaction, made_at, version: env!("CARGO_PKG_VERSION") }))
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
                self.saved = Some(path.to_string());
                actions.push(Action::Say(tf("systemReport.page.saved", &[("path", &path)])));
            }
            Err(e) => {
                self.saved = None;
                self.failure = Some(tf("systemReport.page.saveFailed", &[("error", &e)]));
            }
        }
    }

    /// The System Info section: its facts as the page shows them, the
    /// computer name and the IP address tagged as personal data.
    fn system_info(&self, page: &PageContext) -> Section {
        let Some(context) = &self.context else {
            return Section::failed(SYSTEM_INFO, "The add-on has not started.");
        };
        // System Info's values follow the language on its page; the report's
        // are English.
        let rows = crate::i18n::in_english(|| system_info_rows(crate::page_system::facts(page.sample, context.availability(), self.extra.clone())));
        let about = tn("systemReport.page.facts", rows.len() as u64, &[]);
        Section::new(SYSTEM_INFO, rows).about(about)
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
    let rows = crate::i18n::in_english(|| {
        let mut rows = vec![Row::plain("CPU usage", format!("{:.0} %", s.cpu_total)), Row::plain("Memory in use", format!("{} of {}", crate::widgets::fmt_bytes(s.mem_used), crate::widgets::fmt_bytes(s.mem_total)))];
        if let Some(frame) = page.sensors().and_then(|sensors| sensors.latest()) {
            rows.extend(sensor_rows(&frame, page.settings.fahrenheit));
        }
        rows
    });
    Section::new(SENSORS, rows).about(tr("systemReport.page.sensorsAbout"))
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
    fn its_page_wants_the_mounted_drives_its_system_info_section_lists() {
        // The section falls back to the mounted drives when the sensors name
        // no physical disk, so the sampler must list them while it is shown.
        let (mut host, _) = crate::addons::AddonHost::for_tests(&serde_json::json!({}));
        let reads = host.disk_reads();
        assert!(reads.pages.contains(&ID), "its page reads them: {reads:?}");
        let (mut off, _) = crate::addons::AddonHost::for_tests(&serde_json::json!({ ID: { "enabled": false } }));
        assert!(!off.disk_reads().pages.contains(&ID), "not while it is off");
        let mut r = SystemReport::default();
        let Some(crate::addons::Capability::DiskReader(reader)) = r.offers(crate::addons::Asked::DiskReader) else { panic!("it reads the drives") };
        assert!(!reader.reads_disks_in_background() && !reader.shows_disks_on_summary(), "only on its page");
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

    #[test]
    fn each_personal_kind_says_how_many_values_it_removes_or_shows() {
        assert_eq!(kind_line(0, true), ("None in this report".into(), Ink::Faint));
        assert_eq!(kind_line(1, true), ("1 value removed".into(), Ink::Label));
        assert_eq!(kind_line(2, false), ("2 values shown".into(), Ink::Amber));
    }

    #[test]
    fn the_band_says_how_many_personal_values_are_removed() {
        let info = Section::new(SYSTEM_INFO, system_info_rows(vec![("Computer name", "pc".into()), ("Local IP", "10.0.0.2".into())]));
        let mut redaction = Redaction::default();
        assert_eq!(band_sub(removed(&[&info], redaction)), "2 personal values are removed. Read the preview before you share it.");
        *redaction.flag_mut(Personal::IpAddress) = false;
        assert_eq!(band_sub(removed(&[&info], redaction)), "1 personal value is removed. Read the preview before you share it.");
        assert_eq!(band_sub(removed(&[], redaction)), "No personal data is removed. Read the preview before you share it.");
    }

    #[test]
    fn with_italian_active_the_page_is_italian_and_the_report_stays_english() {
        let (mut r, _, _) = started();
        let (settings, snap) = (Settings::default(), Snapshot::default());
        let mut page = PageContext::new(&settings, &snap);
        crate::i18n::apply_choice("it");
        let shown = words(&mut r, &mut page);
        let text = r.text(&[r.system_info(&page), sensors(&page)], &[], 1_796_740_325);
        crate::i18n::apply_choice("");
        for italian in ["Salva rapporto…", "Cosa include", "Rimuovi i dati personali", "Anteprima", "Informazioni di sistema", "Sensori"] {
            assert!(shown.iter().any(|w| w == italian), "{italian} in {shown:?}");
        }
        assert!(text.starts_with("System report\nMade "), "{text}");
        assert!(text.contains("== System Info ==") && text.contains("== Sensors ==\nCould not be read: The sensors have not reported yet."), "{text}");
    }

    #[test]
    fn the_report_text_is_entirely_english_with_italian_active() {
        use crate::perfdata::{CpuInfo, GpuInfo, MemInfo, StaticInfo};
        let machine = StaticInfo {
            cpu: CpuInfo { cores: 6, l2: 6 << 20, base_mhz: 4_700, virtualization: Some(true), ..Default::default() },
            mem: MemInfo { speed_mts: Some(6_000), used_slots: 2, slots: 4, ..Default::default() },
            gpus: vec![GpuInfo { name: "GPU".into(), dedicated: 12 << 30, driver: "560.35".into(), ..Default::default() }],
            ..Default::default()
        };
        let snap = Snapshot { machine: Some(std::sync::Arc::new(machine)), seq: 1, cpu_total: 12.5, mem_used: 3 << 30, mem_total: 16 << 30, ..Snapshot::default() };
        let settings = Settings::default();
        let (ctx, _) = AddonContext::recording();
        let mut r = SystemReport::over(vec![("Kernel", "6.8".into())]);
        r.start(&ctx);
        let report = |code: &str| {
            crate::i18n::apply_choice(code);
            let page = PageContext::new(&settings, &snap);
            let text = r.text(&[r.system_info(&page), sensors(&page)], &[], 1_796_740_325);
            crate::i18n::apply_choice("");
            // The up time ticks between the two reports.
            text.lines().filter(|l| !l.starts_with("Up time:")).collect::<Vec<_>>().join("\n")
        };
        let english = report("en");
        assert!(english.contains("Virtualization: Enabled") && english.contains("Slots: 2 of 4 used") && english.contains("driver 560.35"), "{english}");
        assert_eq!(report("it"), english, "the same text whatever the language");
    }

    #[test]
    fn with_no_section_chosen_the_band_asks_for_one() {
        let (mut r, _, _) = started();
        r.choose(SYSTEM_INFO, false);
        r.choose(SENSORS, false);
        let (settings, snap) = (Settings::default(), Snapshot::default());
        let mut page = PageContext::new(&settings, &snap);
        let shown = words(&mut r, &mut page);
        assert!(shown.iter().any(|w| w == "Pick at least one section"), "{shown:?}");
    }
}
