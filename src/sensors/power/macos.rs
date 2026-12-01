//! macOS: the thermal state, from the system's thermal pressure
//! notification (`com.apple.system.thermalpressurelevel`, the notify(3)
//! name `OSThermalNotification.h` declares). Its level is read with
//! `notify_get_state` on each sample.
//!
//! A Mac publishes no ACPI thermal zones, and its temperatures, fans and
//! power need root or private interfaces, so the sample has none of them:
//! they stay hidden.

use std::ffi::{c_char, c_int, CStr};
use std::time::Instant;

use crate::availability::{unavailable_error, Feature};
use crate::sensors::model::{Device, Group, Reading, Unit};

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

/// One read of the thermal state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    /// The thermal pressure level; `None` when it could not be read.
    pub pressure_level: Option<u64>,
}

impl Sample {
    /// The readings of this sample: the thermal state under This PC.
    pub fn readings(&self, at: Instant) -> Vec<Reading> {
        let state = self.pressure_level.and_then(thermal_state).map(|s| s as f64);
        let r = Reading::measure("system.thermal_state", Device::this_pc(), Group::General, "Thermal State", Unit::State(THERMAL_STATES), THERMAL_STATE_SOURCE, at);
        vec![r.with(state, "macOS did not say").counter()]
    }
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
            None => Err(unavailable_error(Feature::HardwareSensors)),
        }
    }

    /// The thermal pressure level now.
    pub fn sample(&mut self) -> Sample {
        let pressure_level = self.token.and_then(|token| {
            let mut level: u64 = 0;
            (unsafe { notify_get_state(token, &mut level) } == NOTIFY_STATUS_OK).then_some(level)
        });
        Sample { pressure_level }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sensors::model::Frame;

    fn frame(s: &Sample) -> Frame {
        Frame::build(1, &[s.readings(Instant::now())], Vec::new())
    }

    fn state(level: u64) -> String {
        frame(&Sample { pressure_level: Some(level) }).reading("system.thermal_state").expect("the thermal state").text()
    }

    #[test]
    fn the_thermal_state_reads_as_macos_names_its_pressure_levels() {
        assert_eq!(state(0), "nominal");
        assert_eq!(state(1), "fair");
        assert_eq!(state(2), "serious");
        assert_eq!(state(3), "critical", "trapping");
        assert_eq!(state(4), "critical", "sleeping");
        let r = frame(&Sample { pressure_level: Some(0) }).reading("system.thermal_state").cloned().unwrap();
        assert_eq!((r.name.as_str(), r.source), ("Thermal State", "the macOS thermal pressure notification"));
    }

    #[test]
    fn an_unknown_or_unread_level_says_macos_did_not_say() {
        for s in [Sample { pressure_level: Some(9) }, Sample::default()] {
            let r = frame(&s).reading("system.thermal_state").cloned().unwrap();
            assert_eq!((r.value, r.text()), (None, "macOS did not say".to_string()));
        }
    }

    #[test]
    fn a_mac_shows_no_temperatures_fans_power_or_battery_rows_from_this_provider() {
        let f = frame(&Sample { pressure_level: Some(0) });
        let ids: Vec<&str> = f.readings().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["system.thermal_state"]);
    }

    #[test]
    fn real_mac_reads_its_thermal_state() {
        let mut reader = Reader::open();
        assert_eq!(reader.availability(), Ok(()));
        let level = reader.sample().pressure_level.expect("the level");
        assert!(thermal_state(level).is_some(), "level {level}");
    }
}
