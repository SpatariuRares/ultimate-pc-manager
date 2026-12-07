//! Linux: the system batteries of the kernel's power-supply class
//! (`/sys/class/power_supply`): charge, charging, charge / discharge rate
//! and condition (full capacity against design capacity).
//!
//! A battery reports either energy (`energy_*`, µWh, with `power_now` in
//! µW) or charge (`charge_*`, µAh, with `current_now` in µA and
//! `voltage_now` in µV); both are read. Batteries of peripherals (scope
//! `Device`: a wireless mouse) and absent ones are left out. A PC without
//! a system battery shows no battery rows.

use std::time::Instant;

use crate::fs_root::FsRoot;
use crate::sensors::model::{Device, DeviceKind, Group, Reading, Unit};
use crate::sensors::power::{decode_rate, NOT_REPORTED, NO_RATE};

/// The provider's name in "Sources on this PC" / "Read from".
pub const SOURCE: &str = "Power supplies (Linux)";
/// The power status is read here.
pub const READ_HERE: bool = true;

const CLASS: &str = "sys/class/power_supply";

/// One system battery as read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Battery {
    /// `model_name`, when the battery gives one.
    pub model: Option<String>,
    /// `status`: "Charging", "Discharging", "Not charging", "Full", "Unknown".
    pub status: Option<String>,
    /// Charge, % of the full charge.
    pub charge_pct: Option<f64>,
    /// Rate in µW, unsigned unless the driver signs it.
    pub rate_uw: Option<f64>,
    /// Full capacity, % of the design capacity.
    pub condition_pct: Option<f64>,
}

impl Battery {
    /// The battery in the power-supply folder `dir` (under [`CLASS`]).
    fn read(root: &FsRoot, dir: &str) -> Self {
        let text = |name: &str| root.read(&format!("{CLASS}/{dir}/{name}"));
        let number = |name: &str| text(name).and_then(|t| t.parse::<f64>().ok());
        let ratio = |now: f64, full: f64| (full > 0.0).then(|| (now * 100.0 / full).min(100.0));
        let charge_pct = number("capacity")
            .or_else(|| ratio(number("energy_now")?, number("energy_full")?))
            .or_else(|| ratio(number("charge_now")?, number("charge_full")?));
        let condition_pct = match (number("energy_full"), number("energy_full_design")) {
            (Some(full), Some(design)) if design > 0.0 && full > 0.0 => Some(full * 100.0 / design),
            _ => match (number("charge_full"), number("charge_full_design")) {
                (Some(full), Some(design)) if design > 0.0 && full > 0.0 => Some(full * 100.0 / design),
                _ => None,
            },
        };
        let rate_uw = number("power_now").or_else(|| Some(number("current_now")? * number("voltage_now")? / 1e6));
        Battery { model: text("model_name"), status: text("status"), charge_pct, rate_uw, condition_pct }
    }

    /// The rate in signed mW (+ charging, - draining), the sign taken from
    /// the status when it says.
    fn signed_rate_mw(&self) -> Option<i32> {
        let mw = self.rate_uw? / 1000.0;
        let signed = match self.status.as_deref() {
            Some("Charging") => mw.abs(),
            Some("Discharging") => -mw.abs(),
            Some("Full" | "Not charging") => 0.0,
            _ => mw,
        };
        Some(signed.round().clamp(f64::from(i32::MIN + 1), f64::from(i32::MAX)) as i32)
    }

    fn readings(&self, index: usize, at: Instant) -> Vec<Reading> {
        let name = self.model.as_deref().unwrap_or("Battery");
        let device = Device::new(DeviceKind::Battery, &format!("battery{index}"), name);
        let prefix = if index == 0 { "battery".to_string() } else { format!("battery{index}") };
        let row = |what: &str, name: &str, unit: Unit| Reading::measure(&format!("{prefix}.{what}"), device.clone(), Group::General, name, unit, SOURCE, at);
        let charging = match self.status.as_deref() {
            Some("Charging") => Some(1.0),
            Some("Discharging" | "Not charging" | "Full") => Some(0.0),
            _ => None,
        };
        let rate = row("rate_w", "Charge Rate", Unit::Watt);
        let rate = match self.signed_rate_mw().ok_or(NO_RATE).and_then(|mw| decode_rate(mw, false)) {
            Ok((watts, words)) => rate.with(Some(watts), NO_RATE).told_as(words),
            Err(why) => rate.with(None, why),
        };
        vec![
            row("charge_pct", "Battery Charge", Unit::Percent).with(self.charge_pct, NOT_REPORTED),
            row("charging", "Charging", Unit::YesNo { yes: "Yes", no: "No" }).with(charging, NOT_REPORTED).counter(),
            rate,
            row("condition_pct", "Condition", Unit::Percent).with(self.condition_pct, NOT_REPORTED).counter(),
        ]
    }
}

/// The system batteries under `root`, in folder order.
pub fn batteries(root: &FsRoot) -> Vec<Battery> {
    root.list_dir(CLASS)
        .into_iter()
        .filter(|dir| {
            let text = |name: &str| root.read(&format!("{CLASS}/{dir}/{name}"));
            text("type").as_deref() == Some("Battery") && text("scope").as_deref() != Some("Device") && text("present").as_deref() != Some("0")
        })
        .map(|dir| Battery::read(root, &dir))
        .collect()
}

/// One read of the power supplies.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub batteries: Vec<Battery>,
}

impl Sample {
    /// Each system battery's rows; none without a battery.
    pub fn readings(&self, at: Instant) -> Vec<Reading> {
        self.batteries.iter().enumerate().flat_map(|(i, b)| b.readings(i, at)).collect()
    }
}

/// The power provider's reads: the power-supply class under a root.
pub struct Reader {
    root: FsRoot,
}

impl Reader {
    pub fn open() -> Self {
        Reader::at(FsRoot::system())
    }

    pub fn at(root: FsRoot) -> Self {
        Reader { root }
    }

    pub fn availability(&self) -> Result<(), String> {
        Ok(())
    }

    /// The system batteries now.
    pub fn sample(&mut self) -> Sample {
        Sample { batteries: batteries(&self.root) }
    }
}
