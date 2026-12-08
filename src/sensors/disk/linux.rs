//! Linux: each physical disk's activity and speed from `/proc/diskstats`,
//! its temperatures from the kernel's hardware-monitoring chip of the disk
//! (`nvme`, `drivetemp`), readable without root, and its full health
//! (NVMe health log or ATA attributes) from `smartctl`, run as root through
//! pkexec only when the user asks (Manual SMART Probe), never at a sample.
//!
//! Every file is read through an [`FsRoot`] and every program run through
//! the [`ProcessRunner`], so tests use fixture trees and prepared outputs.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::addons::package_manager::readiness::{ask_through, Answer, Locale};
use crate::availability::SystemFacility;
use crate::fs_root::FsRoot;
use crate::platform::{uninstaller, ProcessRunner};
use crate::sensors::disk::ata::{AtaSmart, Attribute};
use crate::sensors::disk::nvme::NvmeHealth;
use crate::sensors::disk::{DiskSample, DiskSmart, DriveTemperature, Probe};
use crate::sensors::disk_tally::{counter_sets, DiskSpan, Tally};
use crate::sensors::hwmon::{self, Kind};
use crate::sensors::model::{CounterSet, Instance};
use crate::sensors::system_counters::linux::disk::{physical_disks, read_tallies, DiskKind, PhysicalDisk};

/// The system facilities this reader implements on Linux: the disks'
/// counters (and their temperatures and health).
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::DiskCounters];

/// Why a disk's health is not read: `smartctl` is not installed.
pub const SMARTCTL_MISSING: &str = "the disk's health is read with smartctl: install the smartmontools package";
/// Why a disk's health is not read: pkexec, which runs smartctl as root, is not installed.
pub const PKEXEC_MISSING: &str = "the disk's health needs pkexec to run smartctl as administrator: install polkit";
/// Why a disk's health is not read: the password prompt was closed.
pub const PROMPT_CLOSED: &str = "the password prompt was closed";
/// Why a disk's health is not read: no authentication agent could ask for the password.
pub const NO_AGENT: &str = "no authentication agent could ask for the password";
/// Why a disk's health is not read: permission was not granted.
pub const NOT_GRANTED: &str = "permission was not granted";

/// Where pkexec and smartctl are on this PC, by their full paths.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Programs {
    pub pkexec: Option<String>,
    pub smartctl: Option<String>,
}

impl Programs {
    /// The programs under `root`: pkexec by its own full paths, smartctl
    /// only in the folders root owns (the shared lookup of Installed Apps).
    pub fn locate(root: &FsRoot) -> Self {
        Programs { pkexec: uninstaller::pkexec_path(root).map(str::to_string), smartctl: uninstaller::root_program(root, "smartctl") }
    }

    /// Why no health query can run, when one cannot.
    fn missing(&self) -> Option<&'static str> {
        match (&self.smartctl, &self.pkexec) {
            (None, _) => Some(SMARTCTL_MISSING),
            (_, None) => Some(PKEXEC_MISSING),
            _ => None,
        }
    }
}

/// The disks' health, shared with the thread that reads it.
#[derive(Default)]
struct Health {
    /// Each disk's last health read, by its kernel name.
    read: Mutex<Vec<(String, DiskSmart)>>,
    /// A probe is running.
    running: AtomicBool,
}

/// The disk counters, temperatures and health reader.
pub struct Counters {
    root: FsRoot,
    runner: Arc<dyn ProcessRunner>,
    /// The Manual SMART Probe requests; one probe runs per new request.
    requests: &'static AtomicU64,
    answered: u64,
    health: Arc<Health>,
    /// The tallies of the last read, and when.
    previous: Option<(Instant, Vec<(String, Tally)>)>,
}

impl Counters {
    pub fn open() -> Self {
        Self::at(FsRoot::system(), Arc::new(crate::platform::SystemRunner), super::probe_request_counter())
    }

    /// A reader of the disks under `root`, running smartctl through `runner`.
    pub fn at(root: FsRoot, runner: Arc<dyn ProcessRunner>, requests: &'static AtomicU64) -> Self {
        let answered = requests.load(Ordering::SeqCst);
        Counters { root, runner, requests, answered, health: Arc::default(), previous: None }
    }

    pub fn availability(&self) -> Result<(), String> {
        Ok(())
    }

    /// Every physical disk: activity and speed over the span since the
    /// last read; with `health`, its temperatures and last health read.
    pub fn sample(&mut self, _models: &[(u32, String)], _smart_disks: &mut super::SmartDisks, health: bool, _counted: &mut Vec<CounterSet>) -> Vec<DiskSample> {
        let disks = physical_disks(&self.root);
        let mut out: Vec<DiskSample> = disks.iter().map(|d| DiskSample { number: d.number, model: d.model.clone(), ..Default::default() }).collect();
        self.fill_rates(&disks, &mut out);
        if health {
            let programs = Programs::locate(&self.root);
            self.maybe_probe(&disks, &programs);
            let read = self.health.read.lock().unwrap_or_else(|e| e.into_inner()).clone();
            for (disk, sample) in disks.iter().zip(out.iter_mut()) {
                sample.temperatures = temperatures(&self.root, disk);
                let last = read.iter().find(|(name, _)| *name == disk.name).map(|(_, s)| s.clone());
                sample.smart = Some(last.unwrap_or_else(|| not_probed(disk.kind, programs.missing())));
            }
        }
        out
    }

    /// Activity and read and write speed, from the disk tallies.
    fn fill_rates(&mut self, disks: &[PhysicalDisk], out: &mut [DiskSample]) {
        let Some(tallies) = read_tallies(&self.root) else { return };
        let now = Instant::now();
        let Some((was_at, was)) = self.previous.replace((now, tallies.clone())) else { return };
        let find = |all: &[(String, Tally)], name: &str| all.iter().find(|t| t.0 == name).map(|t| t.1);
        let spans: Vec<DiskSpan> = disks.iter().filter_map(|d| Some(DiskSpan { number: d.number, name: &d.name, before: find(&was, &d.name)?, now: find(&tallies, &d.name)?, timed: true })).collect();
        let sets = counter_sets(&spans, now.saturating_duration_since(was_at).as_secs_f64());
        let setters: [fn(&mut DiskSample, f64); 3] = [|d, v| d.idle_percent = Some(v), |d, v| d.read_bytes_per_sec = Some(v), |d, v| d.write_bytes_per_sec = Some(v)];
        for (set, put) in sets.iter().zip(setters) {
            for Instance { name, value, .. } in &set.instances {
                if let Some(d) = super::disk_number(name).and_then(|n| out.iter_mut().find(|d| d.number == n)) {
                    put(d, *value);
                }
            }
        }
    }

    /// Starts one probe of every disk, on its own thread, when the user
    /// asked for one since the last.
    fn maybe_probe(&mut self, disks: &[PhysicalDisk], programs: &Programs) {
        let asked = self.requests.load(Ordering::SeqCst);
        if asked == self.answered || self.health.running.swap(true, Ordering::SeqCst) {
            return;
        }
        self.answered = asked;
        let (Some(pkexec), Some(smartctl)) = (programs.pkexec.clone(), programs.smartctl.clone()) else {
            self.health.running.store(false, Ordering::SeqCst);
            return;
        };
        let disks: Vec<(String, DiskKind)> = disks.iter().map(|d| (d.name.clone(), d.kind)).collect();
        let (runner, health) = (self.runner.clone(), self.health.clone());
        std::thread::spawn(move || {
            let mut refused: Option<&'static str> = None;
            for (name, kind) in disks {
                let smart = match refused {
                    Some(why) => failed(kind, why.to_string()),
                    None => {
                        let (smart, refusal) = probe(runner.as_ref(), &pkexec, &smartctl, &name, kind);
                        refused = refusal;
                        smart
                    }
                };
                let mut read = health.read.lock().unwrap_or_else(|e| e.into_inner());
                read.retain(|(n, _)| *n != name);
                read.push((name, smart));
            }
            health.running.store(false, Ordering::SeqCst);
        });
    }
}

/// A disk's health before any probe: why it is not read.
fn not_probed(kind: DiskKind, missing: Option<&str>) -> DiskSmart {
    match missing {
        Some(why) => failed(kind, why.to_string()),
        None if kind == DiskKind::Nvme => DiskSmart::Nvme(Probe::Off),
        None => DiskSmart::Ata(Probe::Off),
    }
}

fn failed(kind: DiskKind, why: String) -> DiskSmart {
    if kind == DiskKind::Nvme {
        DiskSmart::Nvme(Probe::Failed(why))
    } else {
        DiskSmart::Ata(Probe::Failed(why))
    }
}

/// The arguments smartctl runs with for the disk `name`: everything it
/// reads, as JSON. `None` for a name that is not a plain kernel disk name.
pub fn smartctl_args(name: &str) -> Option<[String; 3]> {
    let plain = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric());
    plain.then(|| ["--json".to_string(), "--all".to_string(), format!("/dev/{name}")])
}

/// Reads one disk's health with smartctl as root, and whether pkexec
/// refused (then the other disks are not asked for again).
fn probe(runner: &dyn ProcessRunner, pkexec: &str, smartctl: &str, name: &str, kind: DiskKind) -> (DiskSmart, Option<&'static str>) {
    let Some(args) = smartctl_args(name) else {
        return (failed(kind, "the disk's name cannot be passed to smartctl".into()), None);
    };
    let argv: Vec<&str> = std::iter::once(smartctl).chain(args.iter().map(String::as_str)).collect();
    match ask_through(runner, pkexec, &argv, &AtomicBool::new(false), Locale::Fixed) {
        Some(Answer::Exited(code, text)) => match (parse(&text, kind), code) {
            (Some(smart), _) => (smart, None),
            (None, 126) => (failed(kind, PROMPT_CLOSED.into()), Some(PROMPT_CLOSED)),
            (None, 127) if uninstaller::no_authentication_agent(&text) => (failed(kind, NO_AGENT.into()), Some(NO_AGENT)),
            (None, 127) => (failed(kind, NOT_GRANTED.into()), Some(NOT_GRANTED)),
            (None, code) => (failed(kind, said(&text).unwrap_or_else(|| format!("smartctl could not read the disk (exit code {code})"))), None),
        },
        Some(Answer::NotStarted) | None => (failed(kind, "pkexec did not start".into()), None),
    }
}

/// The disk's health in smartctl's JSON output; `None` when it holds none.
pub fn parse(text: &str, kind: DiskKind) -> Option<DiskSmart> {
    let json: serde_json::Value = serde_json::from_str(text).ok()?;
    if kind == DiskKind::Nvme {
        nvme_health(json.get("nvme_smart_health_information_log")?).map(|h| DiskSmart::Nvme(Probe::Read(h)))
    } else {
        ata_smart(json.get("ata_smart_attributes")?).map(|s| DiskSmart::Ata(Probe::Read(s)))
    }
}

/// smartctl's own first message (why it could not read), if it printed one.
fn said(text: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(text).ok()?;
    let message = json.pointer("/smartctl/messages/0/string")?.as_str()?;
    Some(format!("smartctl: {message}"))
}

/// The NVMe health log as smartctl gives it (temperatures in °C).
fn nvme_health(log: &serde_json::Value) -> Option<NvmeHealth> {
    let n = |key: &str| log.get(key).and_then(serde_json::Value::as_u64);
    let byte = |key: &str| n(key).map(|v| v.min(255) as u8);
    let big = |key: &str| u128::from(n(key).unwrap_or(0));
    let kelvin = |c: u64| (c + 273).min(u64::from(u16::MAX)) as u16;
    let mut sensors_kelvin = [0u16; 8];
    if let Some(sensors) = log.get("temperature_sensors").and_then(serde_json::Value::as_array) {
        for (slot, c) in sensors_kelvin.iter_mut().zip(sensors) {
            *slot = c.as_u64().map_or(0, kelvin);
        }
    }
    Some(NvmeHealth {
        critical_warning: byte("critical_warning")?,
        composite_kelvin: n("temperature").map_or(0, kelvin),
        available_spare: byte("available_spare").unwrap_or(0),
        spare_threshold: byte("available_spare_threshold").unwrap_or(0),
        percentage_used: byte("percentage_used").unwrap_or(0),
        data_units_read: big("data_units_read"),
        data_units_written: big("data_units_written"),
        host_read_commands: big("host_reads"),
        host_write_commands: big("host_writes"),
        controller_busy_minutes: big("controller_busy_time"),
        power_cycles: big("power_cycles"),
        power_on_hours: big("power_on_hours"),
        unsafe_shutdowns: big("unsafe_shutdowns"),
        media_errors: big("media_errors"),
        error_log_entries: big("num_err_log_entries"),
        sensors_kelvin,
    })
}

/// The ATA attributes as smartctl gives them.
fn ata_smart(attributes: &serde_json::Value) -> Option<AtaSmart> {
    let table = attributes.get("table")?.as_array()?;
    let attributes = table
        .iter()
        .filter_map(|a| {
            let n = |key: &str| a.get(key).and_then(serde_json::Value::as_u64);
            let byte = |key: &str| n(key).map(|v| v.min(255) as u8);
            Some(Attribute { id: byte("id")?, current: byte("value")?, worst: byte("worst").unwrap_or(0), raw: a.pointer("/raw/value").and_then(serde_json::Value::as_u64).unwrap_or(0), threshold: byte("thresh") })
        })
        .collect();
    Some(AtaSmart { attributes })
}

/// The temperatures of the hardware-monitoring chip of `disk`: the
/// controller's for an NVMe disk (`device/hwmonN`), drivetemp's for a SATA
/// one (`device/hwmon/hwmonN`). None when the disk has no chip.
fn temperatures(root: &FsRoot, disk: &PhysicalDisk) -> Vec<DriveTemperature> {
    let device = format!("sys/block/{}/device", disk.name);
    let mut dirs: Vec<String> = Vec::new();
    for entry in root.list_dir(&device) {
        if entry == "hwmon" {
            dirs.extend(root.list_dir(&format!("{device}/hwmon")).into_iter().filter(|d| d.starts_with("hwmon")).map(|d| format!("{device}/hwmon/{d}")));
        } else if entry.starts_with("hwmon") {
            dirs.push(format!("{device}/{entry}"));
        }
    }
    dirs.sort();
    let Some(chip) = dirs.iter().find_map(|d| hwmon::chip(root, d)) else { return Vec::new() };
    chip.sensors.iter().filter(|s| s.kind == Kind::Temperature).map(|s| row_of(&chip.name, s)).collect()
}

/// A chip temperature as a disk row: the same id as the S.M.A.R.T. row of
/// that temperature where there is one.
fn row_of(chip: &str, s: &hwmon::Sensor) -> DriveTemperature {
    let sensor = s.label.as_deref().and_then(|l| l.strip_prefix("Sensor ")).and_then(|n| n.parse::<u32>().ok());
    let (id, name) = match (s.label.as_deref(), sensor) {
        (Some("Composite"), _) => ("temperature.composite_c".to_string(), "Composite".to_string()),
        (_, Some(k)) => (format!("temperature.sensor{k}_c"), format!("Sensor {k}")),
        (None, _) if chip == "drivetemp" && s.index == 1 => ("temperature.drive_c".to_string(), "Drive Temperature".to_string()),
        (label, _) => (format!("temperature.{}_c", s.file), label.map_or_else(|| format!("Temperature {}", s.index), str::to_string)),
    };
    DriveTemperature { id, name, celsius: s.value }
}

#[cfg(test)]
mod tests;
