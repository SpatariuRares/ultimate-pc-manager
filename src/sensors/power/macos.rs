//! macOS: the thermal state, from the system's thermal pressure
//! notification (`com.apple.system.thermalpressurelevel`, the notify(3)
//! name `OSThermalNotification.h` declares). Its level is read with
//! `notify_get_state` on each sample.
//!
//! The power source and the battery come from I/O Kit's power sources
//! (`IOPSCopyPowerSourcesInfo`), the battery's cycle count and design
//! capacity from its `AppleSmartBattery` registry entry. A Mac without
//! battery lists no power source: its battery figures stay hidden.
//!
//! A Mac publishes no ACPI thermal zones, and its temperatures, fans and
//! power need root or private interfaces, so the sample has none of them:
//! they stay hidden.

use std::ffi::{c_char, c_int, CStr};
use std::time::Instant;

use crate::mac_iokit::{self, Dict, Value};
use crate::sensors::model::{Device, DeviceKind, Group, Reading, Unit};

/// The provider's name in "Sources on this PC" / "Read from".
pub const SOURCE: &str = "macOS power sources";
/// The power status is read here.
pub const READ_HERE: bool = true;

/// The words of the macOS thermal state, worst last (`NSProcessInfoThermalState`).
pub const THERMAL_STATES: &[&str] = &["nominal", "fair", "serious", "critical"];

/// "Read from" of the thermal state.
pub const THERMAL_STATE_SOURCE: &str = "the macOS thermal pressure notification";

const PRESSURE_LEVEL: &CStr = c"com.apple.system.thermalpressurelevel";
const NOTIFY_STATUS_OK: u32 = 0;

extern "C" {
    fn notify_register_check(name: *const c_char, out_token: *mut c_int) -> u32;
    fn notify_get_state(token: c_int, state: *mut u64) -> u32;
}

/// The thermal state (index into [`THERMAL_STATES`]) of a thermal pressure
/// level (`OSThermalPressureLevel`): nominal 0, moderate 1, heavy 2,
/// trapping 3 and sleeping 4, as `NSProcessInfo` maps them. `None` for a
/// level no header names.
pub fn thermal_state(pressure_level: u64) -> Option<usize> {
    match pressure_level {
        0 => Some(0),
        1 => Some(1),
        2 => Some(2),
        3 | 4 => Some(3),
        _ => None,
    }
}

/// The battery, as I/O Kit describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Battery {
    /// Charge, % of the full charge.
    pub charge_pct: Option<f64>,
    pub charging: Option<bool>,
    /// Minutes until empty; `None` while macOS estimates or on AC power.
    pub minutes_to_empty: Option<f64>,
    pub cycle_count: Option<f64>,
    /// Full-charge capacity, % of the design capacity.
    pub condition_pct: Option<f64>,
    /// macOS's word for the battery's health ("Good").
    pub health: Option<String>,
}

impl Battery {
    /// The battery of a power source description (`IOPSKeys.h` keys) and,
    /// when there is one, its `AppleSmartBattery` registry entry.
    pub fn from_registry(source: &Dict, smart: Option<&Dict>) -> Self {
        let number = |key| mac_iokit::number(source, key);
        let charge_pct = match (number("Current Capacity"), number("Max Capacity")) {
            (Some(now), Some(max)) if max > 0 && now >= 0 => Some((now as f64 * 100.0 / max as f64).min(100.0)),
            _ => None,
        };
        let charging = match source.get("Is Charging") {
            Some(Value::Bool(b)) => Some(*b),
            _ => None,
        };
        // IOPSKeys.h: -1 while macOS is still estimating; 0 on AC power.
        let minutes_to_empty = number("Time to Empty").filter(|m| *m > 0).map(|m| m as f64);
        let smart_number = |key| smart.and_then(|d| mac_iokit::number(d, key)).filter(|n| *n > 0);
        let cycle_count = smart_number("CycleCount").map(|c| c as f64);
        let condition_pct = match (smart_number("NominalChargeCapacity"), smart_number("DesignCapacity")) {
            (Some(full), Some(design)) => Some(full as f64 * 100.0 / design as f64),
            _ => None,
        };
        let health = mac_iokit::text(source, "BatteryHealth").filter(|h| !h.is_empty()).map(String::from);
        Battery { charge_pct, charging, minutes_to_empty, cycle_count, condition_pct, health }
    }
}

/// One read of the power source, the battery and the thermal state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    /// The thermal pressure level; `None` when it could not be read.
    pub pressure_level: Option<u64>,
    /// The type of the source providing power ("AC Power", "Battery Power").
    pub providing: Option<String>,
    /// The internal battery; `None` on a Mac without one.
    pub battery: Option<Battery>,
}

impl Sample {
    /// The readings of this sample: the power source and the thermal state
    /// under This PC, then the battery's figures (those macOS gives).
    pub fn readings(&self, at: Instant) -> Vec<Reading> {
        let mut out = Vec::new();
        let on_ac = match self.providing.as_deref() {
            Some("AC Power" | "UPS Power") => Some(1.0),
            Some("Battery Power") => Some(0.0),
            _ => None,
        };
        if self.providing.is_some() {
            let source = Unit::YesNo { yes: "AC Power", no: "Battery" };
            let r = Reading::measure("system.power.source", Device::this_pc(), Group::General, "Power Source", source, SOURCE, at);
            out.push(r.with(on_ac, "macOS did not say").counter());
        }
        let state = self.pressure_level.and_then(thermal_state).map(|s| s as f64);
        let r = Reading::measure("system.thermal_state", Device::this_pc(), Group::General, "Thermal State", Unit::State(THERMAL_STATES), THERMAL_STATE_SOURCE, at);
        out.push(r.with(state, "macOS did not say").counter());
        if let Some(b) = &self.battery {
            out.extend(battery_readings(b, on_ac == Some(1.0), at));
        }
        out
    }
}

fn battery_readings(b: &Battery, on_ac: bool, at: Instant) -> Vec<Reading> {
    let device = Device::new(DeviceKind::Battery, "battery0", "Internal Battery");
    let row = |id: &str, name: &str, unit: Unit, value: Option<f64>, why: &str| Reading::measure(id, device.clone(), Group::General, name, unit, SOURCE, at).with(value, why);
    let left_why = if on_ac { "on AC power" } else { "macOS is still estimating" };
    let mut out = vec![
        row("battery.charge_pct", "Battery Charge", Unit::Percent, b.charge_pct, "macOS did not say"),
        row("battery.charging", "Charging", Unit::YesNo { yes: "Yes", no: "No" }, b.charging.map(f64::from), "macOS did not say").counter(),
        row("battery.time_remaining_s", "Time Remaining", Unit::Seconds, b.minutes_to_empty.map(|m| m * 60.0), left_why).counter(),
    ];
    // Figures the registry does not give are left out, never shown empty.
    if let Some(c) = b.cycle_count {
        out.push(row("battery.cycle_count", "Cycle Count", Unit::Count, Some(c), "").counter());
    }
    if let Some(c) = b.condition_pct {
        out.push(row("battery.condition_pct", "Condition", Unit::Percent, Some(c), "").counter());
    }
    if let Some(h) = &b.health {
        out.push(Reading::state("battery.health", device.clone(), Group::General, "Health", SOURCE, at).with_text(Some(h.clone()), ""));
    }
    out
}

/// The power provider's reads: the registration of the thermal pressure
/// notification.
pub struct Reader {
    token: Option<c_int>,
}

impl Reader {
    pub fn open() -> Self {
        let mut token: c_int = 0;
        let status = unsafe { notify_register_check(PRESSURE_LEVEL.as_ptr(), &mut token) };
        Reader { token: (status == NOTIFY_STATUS_OK).then_some(token) }
    }

    pub fn availability(&self) -> Result<(), String> {
        match self.token {
            Some(_) => Ok(()),
            None => Err("the thermal state can't be read on this Mac".into()),
        }
    }

    /// The thermal pressure level, the power source and the battery now.
    pub fn sample(&mut self) -> Sample {
        let pressure_level = self.token.and_then(|token| {
            let mut level: u64 = 0;
            (unsafe { notify_get_state(token, &mut level) } == NOTIFY_STATUS_OK).then_some(level)
        });
        let (providing, sources) = mac_iokit::power_sources();
        let internal = sources.iter().find(|d| mac_iokit::text(d, "Type") == Some("InternalBattery") && !matches!(d.get("Is Present"), Some(Value::Bool(false))));
        let battery = internal.map(|d| {
            let smart = mac_iokit::services("AppleSmartBattery").first().and_then(|e| e.properties());
            Battery::from_registry(d, smart.as_ref())
        });
        Sample { pressure_level, providing, battery }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sensors::model::{DeviceKind, Frame};

    fn frame(s: &Sample) -> Frame {
        Frame::build(1, &[s.readings(Instant::now())], Vec::new())
    }

    fn state(level: u64) -> String {
        frame(&Sample { pressure_level: Some(level), ..Default::default() }).reading("system.thermal_state").expect("the thermal state").text()
    }

    #[test]
    fn the_thermal_state_reads_as_macos_names_its_pressure_levels() {
        assert_eq!(state(0), "nominal");
        assert_eq!(state(1), "fair");
        assert_eq!(state(2), "serious");
        assert_eq!(state(3), "critical", "trapping");
        assert_eq!(state(4), "critical", "sleeping");
        let r = frame(&Sample { pressure_level: Some(0), ..Default::default() }).reading("system.thermal_state").cloned().unwrap();
        assert_eq!((r.name.as_str(), r.source), ("Thermal State", "the macOS thermal pressure notification"));
    }

    #[test]
    fn an_unknown_or_unread_level_says_macos_did_not_say() {
        for s in [Sample { pressure_level: Some(9), ..Default::default() }, Sample::default()] {
            let r = frame(&s).reading("system.thermal_state").cloned().unwrap();
            assert_eq!((r.value, r.text()), (None, "macOS did not say".to_string()));
        }
    }

    #[test]
    fn a_mac_shows_no_temperatures_fans_or_power_rows_from_this_provider() {
        let f = frame(&Sample { pressure_level: Some(0), providing: Some("AC Power".into()), battery: None });
        let ids: Vec<&str> = f.readings().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["system.power.source", "system.thermal_state"]);
    }

    /// `IOPSGetPowerSourceDescription` of the internal battery (keys of IOPSKeys.h).
    fn power_source(charge: i64, charging: bool, to_empty: i64, to_full: i64) -> Dict {
        let mut d = Dict::new();
        d.insert("Type".into(), Value::Text("InternalBattery".into()));
        d.insert("Name".into(), Value::Text("InternalBattery-0".into()));
        d.insert("Is Present".into(), Value::Bool(true));
        d.insert("Current Capacity".into(), Value::Number(charge));
        d.insert("Max Capacity".into(), Value::Number(100));
        d.insert("Is Charging".into(), Value::Bool(charging));
        d.insert("Time to Empty".into(), Value::Number(to_empty));
        d.insert("Time to Full Charge".into(), Value::Number(to_full));
        d.insert("BatteryHealth".into(), Value::Text("Good".into()));
        d
    }

    /// The `AppleSmartBattery` registry entry's figures (as `ioreg -rc AppleSmartBattery` shows them).
    fn smart_battery() -> Dict {
        let mut d = Dict::new();
        d.insert("CycleCount".into(), Value::Number(74));
        d.insert("DesignCapacity".into(), Value::Number(4629));
        d.insert("NominalChargeCapacity".into(), Value::Number(4166));
        d
    }

    fn text(f: &Frame, id: &str) -> String {
        f.reading(id).unwrap_or_else(|| panic!("no reading {id}")).text()
    }

    #[test]
    fn a_mac_laptop_on_battery_shows_charge_health_cycles_source_and_time_remaining() {
        let battery = Battery::from_registry(&power_source(76, false, 90, -1), Some(&smart_battery()));
        let f = frame(&Sample { pressure_level: Some(0), providing: Some("Battery Power".into()), battery: Some(battery) });
        assert_eq!(text(&f, "system.power.source"), "Battery");
        assert_eq!(text(&f, "battery.charge_pct"), "76 %");
        assert_eq!(text(&f, "battery.charging"), "No");
        assert_eq!(text(&f, "battery.time_remaining_s"), "1 h 30 min");
        assert_eq!(text(&f, "battery.cycle_count"), "74");
        assert_eq!(text(&f, "battery.condition_pct"), "90 %");
        assert_eq!(text(&f, "battery.health"), "Good");
        let device = f.devices.iter().find(|d| d.device.kind == DeviceKind::Battery).expect("the battery device");
        assert_eq!(device.device.name, "Internal Battery");
        assert_eq!(f.reading("battery.charge_pct").unwrap().source, "macOS power sources");
    }

    #[test]
    fn on_ac_power_the_time_remaining_says_why_it_is_missing() {
        let battery = Battery::from_registry(&power_source(21, true, 0, 95), Some(&smart_battery()));
        let f = frame(&Sample { pressure_level: Some(0), providing: Some("AC Power".into()), battery: Some(battery) });
        assert_eq!(text(&f, "system.power.source"), "AC Power");
        assert_eq!(text(&f, "battery.charging"), "Yes");
        assert_eq!(text(&f, "battery.time_remaining_s"), "on AC power");
        let still = Battery::from_registry(&power_source(80, false, -1, -1), None);
        let f = frame(&Sample { pressure_level: Some(0), providing: Some("Battery Power".into()), battery: Some(still) });
        assert_eq!(text(&f, "battery.time_remaining_s"), "macOS is still estimating");
        assert_eq!(f.reading("battery.cycle_count"), None, "a figure the registry does not give is hidden, never a dash");
        assert_eq!(f.reading("battery.condition_pct"), None);
    }

    #[test]
    fn a_desktop_mac_without_battery_hides_the_battery_figures() {
        let f = frame(&Sample { pressure_level: Some(0), providing: Some("AC Power".into()), battery: None });
        assert_eq!(text(&f, "system.power.source"), "AC Power");
        assert!(f.devices.iter().all(|d| d.device.kind != DeviceKind::Battery), "no battery device");
        assert!(f.readings().all(|r| !r.id.starts_with("battery.")));
    }

    #[test]
    fn real_mac_reads_its_power_sources() {
        let mut reader = Reader::open();
        let s = reader.sample();
        assert!(matches!(s.providing.as_deref(), Some("AC Power" | "Battery Power" | "UPS Power")), "{:?}", s.providing);
        if let Some(b) = &s.battery {
            assert!(b.charge_pct.is_some_and(|c| (0.0..=100.0).contains(&c)), "{b:?}");
        }
        let f = frame(&s);
        for r in f.readings() {
            println!("{:<20} {:<20} {}", r.device.name, r.name, r.text());
        }
    }

    #[test]
    fn real_mac_reads_its_thermal_state() {
        let mut reader = Reader::open();
        assert_eq!(reader.availability(), Ok(()));
        let level = reader.sample().pressure_level.expect("the level");
        assert!(thermal_state(level).is_some(), "level {level}");
    }
}
