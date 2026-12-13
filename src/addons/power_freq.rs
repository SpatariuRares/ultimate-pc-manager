//! The Power & Freq add-on: the hardware sensor tree This PC › device ›
//! group › sensor with Sensor / Value / Min / Avg / Max, read from the shared
//! sensor service (`crate::sensors`) while its page is shown. Min/Max cover
//! the time since the add-on started and are forgotten when it stops.
//! Drawn in design A (#62): status band, AMD / administrator band, KPI
//! tiles, then the tree beside the side panel.

pub mod panel;
/// Threshold alerts and their evaluator.
pub mod alerts;
/// The alerts' watcher thread.
pub mod watch;
/// Alerts in Settings › Power & Freq and the add-on's alert commands.
mod alerts_ui;
/// Sensors pinned to the Summary tile.
mod pins;
/// Switching the power profile (Linux; nothing on the other systems).
mod power_mode;
/// Its [`Addon`] implementation.
mod addon;
/// The page's drawing.
mod page;
/// The sensor tree's rows and how they are shown.
mod sensor_tree;
#[cfg(test)]
pub use sensor_tree::tree;
pub use sensor_tree::{tree_view, View};
use sensor_tree::{device_glyph, group_look, stale_suffix};
#[cfg_attr(not(test), allow(unused_imports))] // the paths tests and other add-ons name
pub use pins::{pinned_lines, PIN, PINS_TIER_ID, UNPIN};

use egui::{vec2, Align, Color32, Layout, RichText, Ui};

use crate::addons::{read_settings, Addon, Consumption, Declared, Recording, Requirements, Tier};
use crate::i18n::{t as tr, tf, tn};
use crate::availability::{Availability, SystemFacility};
use crate::platform::{Action, AddonContext, PageContext};
use crate::sensors::cpu::{BASE_HZ, CORE_AVERAGE, LIMIT_REASONS, NO_LIMIT};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use crate::sensors::model::{Device, DeviceKind, DeviceNode, Group, Kind, Reading, Unit};
use crate::sensors::power_plan::GOVERNOR;

const REPORTED: &str = "cpu.package.frequency.average_reported_hz";
use crate::addons::leases::Sensors;
use crate::sensors::{Frame, Interest, Stats};
use crate::theme;
use crate::widgets::parts::{admin_button, kpi_tile, neutral_note, outline_button, primary_button, BandArea, Mark, StatusBand};
use crate::widgets::{display_font, dot, hue, meter_with_tick, search_field, sparkline, tree_header, tree_row, Glyph, Hue, RowLead, TreeRow};

/// The AMD SDK / administrator band.
pub mod notice;
/// Its words that depend on the system (requirements, power settings link).
mod words;

/// Shown until every provider answered once.
pub const WAITING: &str = "powerFreq.waiting";

/// A reading older than this many intervals is marked "(stale)".
pub const STALE_INTERVALS: u32 = 3;

/// One row of the tree, ready to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// 0 = This PC, 1 = device, 2 = group, 3 = sensor.
    pub depth: u8,
    pub sensor: String,
    pub value: String,
    pub min: String,
    /// The mean since the statistics epoch; empty for counters and states.
    pub avg: String,
    pub max: String,
    /// The value is missing (drawn grey, never as zero).
    pub unavailable: bool,
    /// Key to open/close this row ([`View::toggle`]); empty for sensors.
    pub key: String,
    /// `Some(open)` for This PC, devices and groups; `None` for sensors.
    pub expanded: Option<bool>,
    /// The group of a group row (its icon).
    pub group: Option<Group>,
    /// Older than [`STALE_INTERVALS`] intervals.
    pub stale: bool,
    /// The sensor's metric id (selects it in the side panel); empty on
    /// headings.
    pub id: String,
    /// The device of This PC and device headings (their icon).
    pub kind: Option<DeviceKind>,
    /// A device with nothing to read: one row saying why, nothing under it.
    pub empty: bool,
}

impl Row {
    fn heading(depth: u8, name: &str, key: String, expanded: bool) -> Self {
        Row { depth, sensor: name.into(), value: String::new(), min: String::new(), avg: String::new(), max: String::new(), unavailable: false, key, expanded: Some(expanded), group: None, stale: false, id: String::new(), kind: None, empty: false }
    }
}

/// The metric of the power source ("AC power, no battery"), read by the
/// battery / power source provider (#52).
pub const POWER_SOURCE: &str = "system.power.source";
/// The metric of the thermal state (nominal / elevated / ...), #52.
pub const THERMAL_STATE: &str = "system.thermal_state";
/// Why a metric no provider gives yet is missing.
const NOT_READ: &str = "powerFreq.details.notRead";

/// The sentence of the status band: "Cores run at 5.11 GHz, 9% above the
/// 4.70 GHz base" (or "below", or "at the ... base" when within 0.5 %).
/// Below the base, a known limit reason ("power") adds the cause:
/// "... below the 4.70 GHz base: power limit".
pub fn band(core_average_hz: Option<f64>, base_hz: Option<f64>, limit_reason: Option<&str>) -> String {
    let Some(avg) = core_average_hz else {
        return tr("powerFreq.band.noClock").into();
    };
    let clock = Unit::Hz.format(avg);
    match base_hz.filter(|b| *b > 0.0) {
        None => tf("powerFreq.band.noBase", &[("clock", &clock)]),
        Some(base) => {
            let pct = ((avg / base - 1.0) * 100.0).round();
            let (percent, base) = (format!("{:.0}", pct.abs()), Unit::Hz.format(base));
            match limit_reason {
                _ if pct > 0.0 => tf("powerFreq.band.above", &[("clock", &clock), ("percent", &percent), ("base", &base)]),
                _ if pct == 0.0 => tf("powerFreq.band.at", &[("clock", &clock), ("base", &base)]),
                Some(reason) => tf("powerFreq.band.belowLimited", &[("clock", &clock), ("percent", &percent), ("base", &base), ("reason", &reason)]),
                None => tf("powerFreq.band.below", &[("clock", &clock), ("percent", &percent), ("base", &base)]),
            }
        }
    }
}

/// The top of the page: the band, the line under it and the KPI tiles.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub band: String,
    /// Reported clock, parked logical processors, power plan, power source,
    /// and the package temperature when known.
    pub details: Vec<String>,
    /// (name, value or why it is missing).
    pub tiles: Vec<(&'static str, String)>,
    /// Per tile: the value is missing (the tile says why, in grey).
    pub missing: Vec<bool>,
}

/// The metrics of the KPI tiles, in their order.
const TILE_METRICS: [&str; 4] = [CORE_AVERAGE, BASE_HZ, POWER_SOURCE, THERMAL_STATE];

/// The small line under each KPI tile: Core Average's Min/Max, how many
/// logical processors, "No battery in this PC".
pub fn tile_notes(frame: &Frame, stats: &Stats) -> [Option<String>; 4] {
    let min_max = stats.min_max(CORE_AVERAGE).map(|(lo, hi)| tf("powerFreq.tiles.minMax", &[("min", &Unit::Hz.format(lo)), ("max", &Unit::Hz.format(hi))]));
    let cpus = frame.readings().filter(|r| r.id.ends_with(".parked")).count();
    let cpus = (cpus > 0).then(|| tn("powerFreq.tiles.logicalProcessors", cpus as u64, &[]));
    let battery = frame.reading("battery.present").filter(|r| r.value.is_none()).map(|r| r.text());
    [min_max, cpus, battery, None]
}

/// The reasons that hold the CPU back in this frame, from the Limits group;
/// `None` when unread or when nothing limits it.
fn limit_reason(frame: &Frame) -> Option<String> {
    frame.reading(LIMIT_REASONS).filter(|r| r.value.is_some()).map(|r| r.text()).filter(|t| t != NO_LIMIT)
}

/// The band, its details and the KPI tiles of a frame (temperatures in
/// °F when `fahrenheit`).
pub fn status(frame: &Frame, fahrenheit: bool) -> Status {
    let value = |id: &str| frame.reading(id).and_then(|r| r.value);
    let text = |id: &str| frame.reading(id).map_or_else(|| tr(NOT_READ).to_string(), |r| r.text());
    let missing = TILE_METRICS.iter().map(|id| value(id).is_none()).collect();
    let parked = frame.readings().filter(|r| r.id.ends_with(".parked") && r.value == Some(1.0)).count();
    let source = frame.reading(POWER_SOURCE);
    let package = frame.reading(PACKAGE_TEMPERATURE).filter(|r| r.value.is_some()).map(|r| tf("powerFreq.details.package", &[("temperature", &r.text_in(fahrenheit))]));
    Status {
        band: band(value(CORE_AVERAGE), value(BASE_HZ), limit_reason(frame).as_deref()),
        details: [
            tf("powerFreq.details.reported", &[("clock", &text(REPORTED))]),
            tn("powerFreq.details.parked", parked as u64, &[]),
            match frame.reading(GOVERNOR) {
                Some(r) if r.value.is_some() => r.text(),
                Some(r) => tf("powerFreq.details.powerPlan", &[("plan", &r.text())]),
                None => tf("powerFreq.details.powerPlan", &[("plan", &tr(NOT_READ))]),
            },
            match source {
                Some(r) if r.value.is_some() => r.text(),
                _ => tf("powerFreq.details.powerSource", &[("source", &text(POWER_SOURCE))]),
            },
        ]
        .into_iter()
        .chain(package)
        .collect(),
        tiles: vec![
            (tr("powerFreq.tiles.coreAverage"), text(CORE_AVERAGE)),
            (tr("powerFreq.tiles.baseFrequency"), text(BASE_HZ)),
            (tr("powerFreq.tiles.powerSource"), text(POWER_SOURCE)),
            (tr("powerFreq.tiles.thermalState"), text(THERMAL_STATE)),
        ],
        missing,
    }
}

/// The CPU package's power (Energy Meter, or a vendor SDK with the same id).
pub const PACKAGE_POWER: &str = crate::sensors::cpu::PACKAGE_POWER;
/// The CPU package's temperature (a vendor SDK; none reads it yet).
pub const PACKAGE_TEMPERATURE: &str = crate::sensors::cpu::PACKAGE_TEMPERATURE;

/// The words of a disk's S.M.A.R.T. Health row when nothing is wrong (as
/// the ATA and NVMe readers write them).
const HEALTHY: &str = "Healthy";

/// The Summary tile's lines for the whole PC, each only when this PC reads
/// its value (no grey placeholder lines): Core Average, the CPU package's
/// temperature and power, the power mode (Linux), one line per GPU with its Board Power and
/// temperature, then S.M.A.R.T. ("Healthy", or the first disk's problem).
/// Later lines (pinned sensors) are appended after these.
pub fn tile_lines(frame: &Frame, fahrenheit: bool) -> Vec<String> {
    let read = |id: &str| frame.reading(id).filter(|r| r.value.is_some()).map(|r| r.text_in(fahrenheit));
    let mut lines: Vec<String> = [("powerFreq.summary.coreAverage", CORE_AVERAGE), ("powerFreq.summary.packageTemperature", PACKAGE_TEMPERATURE), ("powerFreq.summary.packagePower", PACKAGE_POWER)]
        .into_iter()
        .filter_map(|(key, id)| read(id).map(|v| tf(key, &[("value", &v)])))
        .collect();
    // The power profile, where the system has a power mode switch and its
    // service answers.
    lines.extend(power_mode::PROFILE.and_then(read).map(|v| tf("powerFreq.summary.powerMode", &[("value", &v)])));
    for card in frame.devices.iter().filter(|d| d.device.kind == DeviceKind::Gpu) {
        let values: Vec<String> = [crate::sensors::gpu::BOARD_POWER, crate::sensors::gpu::TEMPERATURE].into_iter().filter_map(|what| read(&crate::sensors::gpu::metric(&card.device, what))).collect();
        if !values.is_empty() {
            lines.push(format!("{}: {}", card.device.name, values.join(", ")));
        }
    }
    lines.extend(smart_line(frame));
    lines
}

/// "S.M.A.R.T.: Healthy" when every disk read says so, else the first
/// disk's problem; `None` when no disk's health is read.
fn smart_line(frame: &Frame) -> Option<String> {
    let mut health = frame.readings().filter(|r| r.group == Group::Smart && r.id.ends_with(".smart.health") && r.value.is_some()).map(|r| r.text());
    let first = health.next()?;
    let problem = std::iter::once(first).chain(health).find(|t| t != HEALTHY);
    Some(format!("{}: {}", Group::Smart.name(), problem.as_deref().unwrap_or(HEALTHY)))
}

/// The warning shown before the user agrees to the Manual SMART Probe
/// (each system words its own).
pub use words::SMART_PROBE_WARNING;

/// The question under the warning.
pub const SMART_PROBE_QUESTION: &str = "powerFreq.probe.question";

/// Its choices in Settings (saved under its id, kept while it is off).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Its tile on Summary (keeps the sensors running while Summary shows).
    pub summary_tile: bool,
    /// Show the grey rows of readings that are not available.
    pub show_unavailable: bool,
    /// The user agreed to the Manual SMART Probe's warning.
    pub smart_probe: bool,
    /// The time the side panel's graph covers, in seconds.
    pub history_window_s: u64,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { summary_tile: false, show_unavailable: true, smart_probe: false, history_window_s: DEFAULT_HISTORY_WINDOW_S }
    }
}

/// The graph's time window unless the user picks another.
pub const DEFAULT_HISTORY_WINDOW_S: u64 = 60;

/// The graph windows offered in Settings (seconds).
const HISTORY_WINDOWS_S: [u64; 4] = [60, 120, 300, 600];

impl Prefs {
    /// The time the sensor service keeps of each metric (at least 1 s).
    pub fn history_window(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.history_window_s.max(1))
    }
}

/// Everything it saves under `addons.power-freq.settings`: the selected
/// sensor, the closed rows and its [`Prefs`], under their field names.
/// Settings it cannot read give the defaults ([`read_settings`]).
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Saved {
    #[serde(skip_serializing_if = "Option::is_none")]
    selected: Option<String>,
    collapsed: BTreeSet<String>,
    #[serde(flatten)]
    prefs: Prefs,
    /// Its alerts; the key is written only while one exists.
    #[serde(deserialize_with = "alerts::lenient", skip_serializing_if = "Vec::is_empty")]
    alerts: Vec<alerts::Rule>,
    /// Its pinned sensors in order; the key is written only while one exists.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pinned: Vec<String>,
}

/// The add-on. It holds an interest in the sensor service only while its
/// page or its Summary tile is shown.
#[derive(Default)]
pub struct PowerFreq {
    context: Option<AddonContext>,
    /// What the page reads sensors through, set only while it draws (the
    /// host owns the interest behind it).
    drawing: Option<Sensors>,
    /// Whether the page / the Summary tile were drawn and not yet hidden: the
    /// statistics reset when neither is.
    page_on: bool,
    tile_on: bool,
    /// The sensor service's statistics as of the last frame (the service
    /// owns them, so they survive this page while anyone holds interest).
    stats: std::sync::Arc<Stats>,
    /// Open rows and "Find": kept while the page is hidden and off.
    view: View,
    /// The sensor shown in the side panel (metric id), `None` = Core Average.
    selected: Option<String>,
    /// Its saved settings, kept as given (other fields survive).
    saved: serde_json::Value,
    prefs: Prefs,
    /// The Manual SMART Probe's warning is shown, waiting for an answer.
    probe_asking: bool,
    /// The alerts set in Settings (saved under `alerts`).
    alerts: Vec<alerts::Rule>,
    /// Runs while it is on and at least one alert exists, page open or
    /// not: it holds an interest in the sensor service.
    watcher: Option<watch::Watcher>,
    /// The sensors pinned to the Summary tile (saved under `pinned`).
    pinned: Vec<String>,
    /// Turned on (between [`Addon::start`] and [`Addon::stop`]).
    on: bool,
    /// The app's temperature unit as last drawn (for the notifications).
    fahrenheit: bool,
    /// What Flight Recorder can do now, told by the host before each draw.
    recording: Recording,
    /// Where its features' tiers are read ([`crate::addons::FEATURE_TIERS`]).
    tiers: Tiers,
    /// Switches of the power profile (page and Summary tile).
    power_mode: power_mode::Switcher,
}

/// Where the add-on reads its features' tiers: [`crate::addons::tier_of`]
/// (tests give another table).
#[derive(Clone, Copy)]
pub struct Tiers(pub fn(&str) -> Tier);

impl Default for Tiers {
    fn default() -> Self {
        Tiers(crate::addons::tier_of)
    }
}

/// Said where a feature whose [`crate::addons::FEATURE_TIERS`] line is not Free
/// would be: there is no way to buy one yet, so it is simply not offered.
pub const NOT_INCLUDED: &str = "powerFreq.alerts.notIncluded";

/// The page's "Record with Flight Recorder" button.
pub const RECORD_WITH_FLIGHT_RECORDER: &str = "powerFreq.record.button";

/// Why the button is off while Flight Recorder is off.
pub const FLIGHT_RECORDER_OFF: &str = "powerFreq.record.off";

/// Shown next to Stop while Flight Recorder records.
pub const RECORDING_NOW: &str = "powerFreq.record.recording";

/// "Record with Flight Recorder" as the page shows it, from Flight
/// Recorder's state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RecordAction {
    /// The button; off with the reason when it holds one.
    Record(Option<&'static str>),
    /// "Recording…" with Stop.
    Recording,
}

/// The action for Flight Recorder's state `recording`: off with the
/// reason while it is off or locked, Stop while it records.
pub fn record_action(recording: Recording) -> RecordAction {
    match recording {
        Recording::Off => RecordAction::Record(Some(tr(FLIGHT_RECORDER_OFF))),
        // Flight Recorder's reason: a catalog key, or a text shown as given.
        Recording::Locked(why) => RecordAction::Record(Some(tr(why))),
        Recording::Ready => RecordAction::Record(None),
        Recording::Running => RecordAction::Recording,
    }
}

impl PowerFreq {
    /// The system facilities it may offer: its context's. Never started:
    /// none, so it fails closed.
    fn availability(&self) -> Availability {
        self.context.as_ref().map_or(Availability::nothing(), AddonContext::availability)
    }

    /// "Restart as administrator": this app again, elevated, on this page.
    pub fn restart_as_administrator(&self) -> Result<(), String> {
        let ctx = self.context.as_ref().ok_or(tr("powerFreq.off"))?;
        ctx.restart_elevated(self.id())
    }

    /// "Manual SMART Probe", after the user accepted the warning: saves the
    /// consent, then reads the disks at once when elevated, or reopens
    /// this page elevated (the elevated copy finds the consent saved).
    /// On Linux the disk provider reads the health once, through pkexec,
    /// without restarting this app.
    pub fn manual_smart_probe(&mut self) -> Result<(), String> {
        self.prefs.smart_probe = true;
        self.share_probe_consent();
        if words::SMART_PROBE_IN_PLACE {
            crate::sensors::disk::request_probe();
            self.refresh();
            return Ok(());
        }
        let ctx = self.context.as_ref().ok_or(tr("powerFreq.off"))?;
        if !ctx.is_admin() {
            return self.restart_as_administrator();
        }
        self.refresh();
        Ok(())
    }

    /// Gives the disk provider the saved Manual SMART Probe consent.
    fn share_probe_consent(&self) {
        crate::sensors::disk::set_probe_consent(self.prefs.smart_probe);
    }

    /// "Get AMD's add-on": AMD's page of the Ryzen Master Monitoring SDK.
    pub fn get_amd_addon(&self) -> Result<(), String> {
        let ctx = self.context.as_ref().ok_or(tr("powerFreq.off"))?;
        ctx.open(crate::sensors::amd_addon::AMD_URL)
    }

    /// The metric id shown in the side panel.
    pub fn selected(&self) -> &str {
        self.selected.as_deref().unwrap_or(CORE_AVERAGE)
    }

    /// Shows this sensor in the side panel (remembered in its settings).
    pub fn select(&mut self, id: &str) {
        self.selected = Some(id.to_string());
    }

    /// What pressing "Record with Flight Recorder" (or its Stop) asks the
    /// app for now; None while the action is off.
    pub fn record_request(&self) -> Option<Action> {
        match record_action(self.recording) {
            RecordAction::Record(None) => Some(Action::RecordSensors(true)),
            RecordAction::Record(Some(_)) => None,
            RecordAction::Recording => Some(Action::RecordSensors(false)),
        }
    }

    /// "Copy reading" of the selected sensor, if this frame has it.
    pub fn copy_reading(&self, frame: &Frame) -> Option<Action> {
        panel::Detail::of(frame, &self.stats, self.view.fahrenheit, self.selected()).map(|d| Action::Copy(d.copy_text()))
    }

    /// "Reset statistics": the sensor service starts a new epoch now.
    pub fn reset_statistics(&mut self) {
        let held = self.context.as_ref().and_then(|c| c.leases().held_by(self.id()));
        if let Some(s) = self.drawing.as_ref().or(held.as_ref()) {
            s.reset_stats();
            self.stats = s.stats();
        }
    }

    /// The power mode and its switch, while it is on and the system's power
    /// profile service answers; nothing elsewhere (`at` tells the page's
    /// from the tile's).
    fn power_mode_control(&self, ui: &mut Ui, at: &str) {
        if let Some(profile) = power_mode::control(ui, at, &self.power_mode, self.on && self.context.is_some()) {
            self.choose_power_mode(&profile);
        }
    }

    /// Switches the power profile to `profile` through its context's runner
    /// (what picking it in the control does); `false` when nothing started
    /// (off, no service, or a switch already running).
    fn choose_power_mode(&self, profile: &str) -> bool {
        self.context.as_ref().filter(|_| self.on).is_some_and(|ctx| self.power_mode.choose(ctx.runner(), profile))
    }

    /// The latest frame (with the service's statistics) through what the
    /// host gave this draw (page or tile); asking is what makes the host keep
    /// the service running while it is drawn.
    fn frame(&mut self, interval_ms: u64) -> Option<std::sync::Arc<Frame>> {
        let sensors = self.drawing.as_ref()?;
        let frame = latest(sensors, interval_ms, self.prefs.history_window())?;
        if self.stats.seq() != Some(frame.seq) {
            self.stats = sensors.stats();
        }
        Some(frame)
    }
}

/// The latest frame of `sensors`, read at the app's update speed, keeping
/// `window` of history.
fn latest(sensors: &Interest, interval_ms: u64, window: std::time::Duration) -> Option<std::sync::Arc<Frame>> {
    sensors.set_interval_ms(interval_ms);
    sensors.set_history_window(window);
    sensors.latest()
}

#[cfg(test)]
mod tests;
