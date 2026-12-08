//! The disk provider ("Disk counters"): one device per physical disk, with
//! Utilization (activity) and Speed (read and write) from the PDH
//! `PhysicalDisk(*)` counters; NVMe and SATA disks add Temperatures and
//! S.M.A.R.T. (source [`SMART_SOURCE`]), read every [`SMART_PERIOD`]: the
//! NVMe health log whenever the app is elevated, the SATA attributes only
//! after the Manual SMART Probe consent too ([`blocked`]). On Linux the
//! counters come from `/proc/diskstats`, the temperatures from the disk's
//! hardware-monitoring chip, and the health from `smartctl` through pkexec
//! once per Manual SMART Probe ([`request_probe`]).

use std::time::Instant;
#[cfg(any(windows, test))]
use std::time::Duration;

use super::model::{CounterSet, Device, DeviceKind, Group, Reading, Unit};
use super::provider::Provider;

/// NVMe S.M.A.R.T.: the health log and its readings.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))] // only Windows and Linux query the disks
pub mod nvme;

/// ATA (SATA) S.M.A.R.T.: the attributes and thresholds pages and their readings.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))] // only Windows and Linux query the disks
pub mod ata;

/// The provider's name in "Sources on this PC" / "Read from".
pub const SOURCE: &str = "Disk counters";
/// "Read from" of the S.M.A.R.T. and drive temperature readings (the
/// disks' own health data, not the counters); "Sources on this PC" lists it
/// with its own state.
pub const SMART_SOURCE: &str = "S.M.A.R.T.";

/// Why the S.M.A.R.T. rows are empty when the app is not elevated.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))] // only Windows and Linux query the disks
pub const NEEDS_ADMIN: &str = "needs administrator";
/// Why the S.M.A.R.T. rows are empty before the user ran the Manual SMART Probe.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))] // only Windows and Linux query the disks
pub const PROBE_OFF: &str = "Manual SMART Probe not run";

/// What smartctl's exit status says of a disk besides its readings: its
/// bits 3 to 7 (the disk is failing, attributes at or below their
/// threshold now or in the past, errors in its error or self-test log).
/// Empty where nothing says more (Windows reads the disk itself).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))] // only Windows and Linux query the disks
pub struct DiskStatus(pub u8);

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))] // only Windows and Linux query the disks
impl DiskStatus {
    /// The words of each status bit, from bit 3.
    const WORDS: [&'static str; 5] = [
        "the disk reports that it is failing",
        "some attributes are at or below their threshold",
        "some attributes were at or below their threshold in the past",
        "the disk's error log holds errors",
        "the disk's self-test log holds errors",
    ];

    /// The status of smartctl's exit `code` (its other bits say how the
    /// command ran, not how the disk is). Only Linux runs smartctl.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn of_exit_code(code: i32) -> Self {
        DiskStatus((code & 0xF8) as u8)
    }

    /// `health` ("Healthy" or "Warning: …") with what the status says
    /// added to it.
    pub fn added_to(self, health: String) -> String {
        let said: Vec<&str> = Self::WORDS.iter().enumerate().filter(|(i, _)| self.0 & (1 << (i + 3)) != 0).map(|(_, w)| *w).collect();
        match (said.is_empty(), health == "Healthy") {
            (true, _) => health,
            (false, true) => format!("Warning: {}", said.join(", ")),
            (false, false) => format!("{health}; {}", said.join(", ")),
        }
    }
}

/// What the last direct S.M.A.R.T. query of a disk gave.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))] // only Windows and Linux query the disks
pub enum Probe<T> {
    /// The app is not elevated: the query is not even tried (Linux asks
    /// through pkexec instead).
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    NeedsAdmin,
    /// The user has not agreed to the Manual SMART Probe: not tried.
    Off,
    /// The query failed; why.
    Failed(String),
    Read(T),
}

impl<T> Probe<T> {
    /// What was read, and why nothing was ("" when read).
    pub fn value(&self) -> (Option<&T>, &str) {
        match self {
            Probe::Read(v) => (Some(v), ""),
            Probe::NeedsAdmin => (None, NEEDS_ADMIN),
            Probe::Off => (None, PROBE_OFF),
            Probe::Failed(why) => (None, why.as_str()),
        }
    }
}

#[cfg(any(windows, test))]
/// Whether a direct disk query may run: never without administrator
/// rights. The ATA pass-through of SATA disks (`ata`) also waits for the
/// user to agree to the Manual SMART Probe; the NVMe health log, a standard
/// storage query, reads by itself when elevated.
pub fn blocked<T>(ata: bool, admin: bool, consent: bool) -> Option<Probe<T>> {
    match (admin, ata && !consent) {
        (false, _) => Some(Probe::NeedsAdmin),
        (true, true) => Some(Probe::Off),
        (true, false) => None,
    }
}

/// `\\.\PhysicalDrive{n}`, open for read and write (both S.M.A.R.T.
/// queries need it); closed when dropped.
#[cfg(windows)]
pub(super) struct Drive(crate::win_ffi::Handle);

#[cfg(windows)]
impl Drive {
    /// Opens physical drive `n` (administrator only).
    pub(super) fn open(n: u32) -> Result<Drive, String> {
        use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
        let path = crate::win_ffi::wide_path(std::path::Path::new(&format!(r"\\.\PhysicalDrive{n}")));
        // SAFETY: `path` is NUL-terminated and outlives the call; no
        // security attributes or template handle are passed.
        let h = unsafe { CreateFileW(path.as_ptr(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut()) };
        if h == INVALID_HANDLE_VALUE {
            Err("the disk cannot be opened".into())
        } else {
            Ok(Drive(crate::win_ffi::Handle(h)))
        }
    }

    /// The open handle, for DeviceIoControl.
    pub(super) fn raw(&self) -> windows_sys::Win32::Foundation::HANDLE {
        self.0 .0
    }
}

/// The user's consent to the Manual SMART Probe, given by Power & Freq
/// from its settings (the provider runs on its own thread).
static PROBE_CONSENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Records the user's consent to the Manual SMART Probe.
pub fn set_probe_consent(consent: bool) {
    PROBE_CONSENT.store(consent, std::sync::atomic::Ordering::Relaxed);
}

/// How many times the user asked for a Manual SMART Probe (Linux reads the
/// disks' health once per request, never at every sample; the other
/// systems probe in an elevated copy of the app and never ask here).
static PROBE_REQUESTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Asks the disk provider to read every disk's health once now (Linux:
/// `smartctl` through pkexec, on its own thread).
pub fn request_probe() {
    PROBE_REQUESTS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

/// The Manual SMART Probe requests the production disk provider follows.
#[cfg(target_os = "linux")]
fn probe_request_counter() -> &'static std::sync::atomic::AtomicU64 {
    &PROBE_REQUESTS
}

/// How many Manual SMART Probes were asked for so far.
#[cfg(all(test, target_os = "linux"))]
pub fn probe_requests() -> u64 {
    PROBE_REQUESTS.load(std::sync::atomic::Ordering::SeqCst)
}

/// Which disks have a direct S.M.A.R.T. query, by their bus: `Some(false)`
/// = NVMe health log, `Some(true)` = ATA attributes, `None` = none (USB,
/// RAID, virtual...).
pub fn smart_bus(bus: &str) -> Option<bool> {
    match bus {
        "NVMe" => Some(false),
        "SATA" | "ATA" => Some(true),
        _ => None,
    }
}

/// NVMe and SATA disks: number, whether ATA, last direct S.M.A.R.T. query
/// and when it was made.
#[cfg(target_os = "linux")]
pub type SmartDisks = [(u32, bool, Option<(DiskSmart, Instant)>)];

/// The S.M.A.R.T. query of a disk, by its kind.
#[derive(Clone, Debug, PartialEq)]
pub enum DiskSmart {
    #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))] // only Windows and Linux query the disks
    Nvme(nvme::Smart),
    #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))] // only Windows and Linux query the disks
    Ata(ata::Smart),
}
const NO_COUNTER: &str = "no counter on this PC";

/// The physical disk number of a `PhysicalDisk` instance ("0 C:", "1");
/// `None` for "_Total".
pub fn disk_number(instance: &str) -> Option<u32> {
    instance.split_whitespace().next()?.parse().ok()
}

/// One physical disk's raw values.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiskSample {
    pub number: u32,
    /// The model ("Samsung SSD 990 PRO 2TB"); empty = unknown.
    pub model: String,
    /// `% Idle Time` (activity = 100 − idle).
    pub idle_percent: Option<f64>,
    pub read_bytes_per_sec: Option<f64>,
    pub write_bytes_per_sec: Option<f64>,
    /// The last S.M.A.R.T. query (NVMe and SATA disks only).
    pub smart: Option<DiskSmart>,
    /// The drive's temperatures read without the S.M.A.R.T. query (Linux:
    /// the kernel's hardware-monitoring chip of the disk). A S.M.A.R.T.
    /// temperature row with the same id is left out for it.
    pub temperatures: Vec<DriveTemperature>,
}

/// A drive temperature read from the kernel's hardware-monitoring chip of
/// the disk ([`super::hwmon::SOURCE`]).
#[derive(Clone, Debug, PartialEq)]
pub struct DriveTemperature {
    /// The row id after `disk{n}.`, the same as the S.M.A.R.T. row of that
    /// temperature: `temperature.composite_c`, `temperature.drive_c`.
    pub id: String,
    pub name: String,
    /// °C; `None` when the sensor did not answer.
    pub celsius: Option<f64>,
}

#[cfg(any(windows, test))]
/// How often the NVMe health log is read (slower than the refresh).
pub const SMART_PERIOD: Duration = Duration::from_secs(10);

#[cfg(any(windows, test))]
/// Whether the health log last read at `last` is due again at `now`.
pub fn smart_due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|t| now.saturating_duration_since(t) >= SMART_PERIOD)
}

impl DiskSample {
    /// The readings of this disk, in the order shown.
    pub fn readings(&self, at: Instant) -> Vec<Reading> {
        let n = self.number;
        let name = if self.model.is_empty() { format!("Disk {n}") } else { self.model.clone() };
        let disk = Device::new(DeviceKind::Disk, &format!("disk{n}"), &name);
        let row = |id: &str, group: Group, name: &str, unit: Unit, value: Option<f64>| {
            Reading::measure(&format!("disk{n}.{id}"), disk.clone(), group, name, unit, SOURCE, at).with(value, NO_COUNTER)
        };
        let activity = self.idle_percent.map(|idle| (100.0 - idle).clamp(0.0, 100.0));
        let mut out: Vec<Reading> = self
            .temperatures
            .iter()
            .map(|t| {
                Reading::measure(&format!("disk{n}.{}", t.id), disk.clone(), Group::Temperatures, &t.name, Unit::Celsius, super::hwmon::SOURCE, at).with(t.celsius, super::hwmon::UNREADABLE)
            })
            .collect();
        out.extend([
            row("utilization.activity_percent", Group::Utilization, "Activity", Unit::Percent, activity),
            row("speed.read_bytes_per_sec", Group::Speed, "Read Speed", Unit::BytesPerSec, self.read_bytes_per_sec.map(|v| v.max(0.0))),
            row("speed.write_bytes_per_sec", Group::Speed, "Write Speed", Unit::BytesPerSec, self.write_bytes_per_sec.map(|v| v.max(0.0))),
        ]);
        let smart: Vec<Reading> = match &self.smart {
            Some(DiskSmart::Nvme(smart)) => nvme::readings(n, &disk, smart, at).into_iter().collect(),
            Some(DiskSmart::Ata(smart)) => ata::readings(n, &disk, smart, at).into_iter().collect(),
            None => Vec::new(),
        };
        let read_elsewhere = |r: &Reading| self.temperatures.iter().any(|t| r.id == format!("disk{n}.{}", t.id));
        out.extend(smart.into_iter().filter(|r| !read_elsewhere(r)));
        out
    }
}

/// The disk provider. Built on its worker thread (holds a PDH query).
pub struct DiskCounters {
    counters: imp::Counters,
    /// (disk number, model) of every physical disk.
    models: Vec<(u32, String)>,
    /// NVMe and SATA disks: number, whether ATA, last direct S.M.A.R.T.
    /// query and when it was made (`None` while the query is blocked).
    smart: Vec<(u32, bool, Option<(DiskSmart, Instant)>)>,
    /// Whether the hardware sensors are looked at: the health of the disks
    /// (S.M.A.R.T.) is read only then (see [`Provider::hardware_wanted`]).
    health: bool,
    /// What the last read counted: every disk's idle time, read and write
    /// rate, the last two with their raw totals (see [`Provider::counted`]).
    counted: Vec<CounterSet>,
}

impl DiskCounters {
    pub fn new() -> Self {
        Self::over(super::machine::disks())
    }

    /// A provider over the disks under `root` (Linux), running its health
    /// queries through `runner` when `requests` grows.
    #[cfg(all(test, target_os = "linux"))]
    pub fn at(root: crate::fs_root::FsRoot, runner: std::sync::Arc<dyn crate::platform::ProcessRunner>, requests: &'static std::sync::atomic::AtomicU64) -> Self {
        DiskCounters { counters: imp::Counters::at(root, runner, requests), models: Vec::new(), smart: Vec::new(), health: true, counted: Vec::new() }
    }

    /// A provider for these disks (their models and buses are its input).
    pub fn over(disks: Vec<crate::perfdata::DiskInfo>) -> Self {
        DiskCounters {
            counters: imp::Counters::open(),
            models: disks.iter().map(|d| (d.number, d.model.clone())).collect(),
            smart: disks.iter().filter_map(|d| smart_bus(d.bus).map(|ata| (d.number, ata, None))).collect(),
            health: true,
            counted: Vec::new(),
        }
    }
}

impl Provider for DiskCounters {
    fn name(&self) -> &'static str {
        SOURCE
    }

    fn availability(&mut self) -> Result<(), String> {
        self.counters.availability()
    }

    fn hardware_wanted(&mut self, wanted: bool) {
        self.health = wanted;
    }

    fn counted(&mut self) -> Vec<CounterSet> {
        std::mem::take(&mut self.counted)
    }

    fn read(&mut self, at: Instant) -> Vec<Reading> {
        let disks = self.counters.sample(&self.models, &mut self.smart, self.health, &mut self.counted);
        disks.iter().flat_map(|d| d.readings(at)).collect()
    }
}

#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(windows)]
use windows as imp;
#[cfg(target_os = "linux")]
use linux as imp;
#[cfg(target_os = "macos")]
use macos as imp;

/// The system facilities the disk counters reader implements, declared by
/// each system's code.
pub use imp::FACILITIES;
/// The reasons it names for a missing system facility: none, on any system.
pub const REASONS: &[(crate::availability::SystemFacility, &str)] = &[];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sensors::model::{Frame, Kind};

    fn two_disks() -> Vec<Reading> {
        let at = Instant::now();
        let nvme = DiskSample { number: 0, model: "Samsung SSD 990 PRO 2TB".into(), idle_percent: Some(75.0), read_bytes_per_sec: Some(2.5e9), write_bytes_per_sec: Some(40e6), smart: None, temperatures: Vec::new() };
        let sata = DiskSample { number: 1, model: String::new(), idle_percent: None, read_bytes_per_sec: Some(0.0), write_bytes_per_sec: None, smart: None, temperatures: Vec::new() };
        nvme.readings(at).into_iter().chain(sata.readings(at)).collect()
    }

    #[test]
    fn each_physical_disk_is_a_device_with_utilization_then_speed() {
        let frame = Frame::build(1, &[two_disks()], Vec::new());
        let names: Vec<_> = frame.devices.iter().map(|d| (d.device.kind, d.device.name.as_str())).collect();
        assert_eq!(names, vec![(DeviceKind::Disk, "Samsung SSD 990 PRO 2TB"), (DeviceKind::Disk, "Disk 1")]);
        for d in &frame.devices {
            let groups: Vec<_> = d.groups.iter().map(|g| g.group.name()).collect();
            assert_eq!(groups, vec!["Utilization", "Speed"]);
            let rows: Vec<_> = d.groups.iter().flat_map(|g| &g.readings).map(|r| r.name.as_str()).collect();
            assert_eq!(rows, vec!["Activity", "Read Speed", "Write Speed"]);
        }
    }

    #[test]
    fn activity_is_the_time_the_disk_was_not_idle() {
        let frame = Frame::build(1, &[two_disks()], Vec::new());
        let activity = frame.reading("disk0.utilization.activity_percent").unwrap();
        assert_eq!(activity.text(), "25 %");
        assert_eq!(activity.kind, Kind::Measure, "has Min/Max");
        assert_eq!(frame.reading("disk0.speed.read_bytes_per_sec").unwrap().text(), "2.50 GB/s");
        assert_eq!(frame.reading("disk0.speed.write_bytes_per_sec").unwrap().text(), "40.0 MB/s");
    }

    #[test]
    fn a_missing_disk_counter_is_unavailable_not_zero() {
        let frame = Frame::build(1, &[two_disks()], Vec::new());
        assert_eq!(frame.reading("disk1.utilization.activity_percent").unwrap().value, None);
        assert_eq!(frame.reading("disk1.speed.write_bytes_per_sec").unwrap().text(), NO_COUNTER);
        assert_eq!(frame.reading("disk1.speed.read_bytes_per_sec").unwrap().value, Some(0.0), "an idle disk reads zero");
    }

    #[test]
    fn an_nvme_disk_adds_temperatures_first_and_smart_last() {
        let nvme = DiskSample { number: 0, model: "NVMe".into(), smart: Some(DiskSmart::Nvme(nvme::Smart::NeedsAdmin)), ..Default::default() };
        let frame = Frame::build(1, &[nvme.readings(Instant::now())], Vec::new());
        let groups: Vec<_> = frame.devices[0].groups.iter().map(|g| g.group.name()).collect();
        assert_eq!(groups, vec!["Temperatures", "Utilization", "Speed", "S.M.A.R.T."]);
        assert_eq!(frame.devices.len(), 1, "one device for the counters and the health log");
    }

    #[test]
    fn a_sata_disk_is_queried_only_elevated_and_after_the_users_consent() {
        let sata = true;
        assert_eq!(blocked::<()>(sata, false, true), Some(Probe::NeedsAdmin), "never without administrator");
        assert_eq!(blocked::<()>(sata, false, false), Some(Probe::NeedsAdmin));
        assert_eq!(blocked::<()>(sata, true, false), Some(Probe::Off), "never without the Manual SMART Probe");
        assert_eq!(blocked::<()>(sata, true, true), None);
        assert_eq!(Probe::<()>::Off.value(), (None, PROBE_OFF));
    }

    #[test]
    fn the_nvme_health_log_reads_by_itself_when_elevated() {
        let nvme = false;
        assert_eq!(blocked::<()>(nvme, true, false), None, "no Manual SMART Probe needed");
        assert_eq!(blocked::<()>(nvme, true, true), None);
        assert_eq!(blocked::<()>(nvme, false, true), Some(Probe::NeedsAdmin), "never without administrator");
        assert_eq!(blocked::<()>(nvme, false, false), Some(Probe::NeedsAdmin));
    }

    #[test]
    fn smart_readings_are_read_from_smart_not_the_disk_counters() {
        for smart in [DiskSmart::Nvme(nvme::Smart::NeedsAdmin), DiskSmart::Ata(ata::Smart::Off)] {
            let disk = DiskSample { number: 0, model: "Disk".into(), smart: Some(smart), ..Default::default() };
            let rows = disk.readings(Instant::now());
            for r in &rows {
                let from_smart = matches!(r.group, Group::Smart | Group::Temperatures);
                assert_eq!(r.source, if from_smart { SMART_SOURCE } else { SOURCE }, "{}", r.id);
            }
        }
        assert_eq!(SMART_SOURCE, "S.M.A.R.T.");
    }

    #[test]
    fn sata_disks_get_ata_counters_and_nvme_disks_the_health_log() {
        assert_eq!(smart_bus("NVMe"), Some(false));
        assert_eq!(smart_bus("SATA"), Some(true));
        assert_eq!(smart_bus("ATA"), Some(true));
        assert_eq!(smart_bus("USB"), None);
        assert_eq!(smart_bus("RAID"), None);
    }

    #[test]
    fn a_sata_disk_adds_temperatures_first_and_smart_last() {
        let sata = DiskSample { number: 1, model: "SATA".into(), smart: Some(DiskSmart::Ata(ata::Smart::Off)), ..Default::default() };
        let frame = Frame::build(1, &[sata.readings(Instant::now())], Vec::new());
        let groups: Vec<_> = frame.devices[0].groups.iter().map(|g| g.group.name()).collect();
        assert_eq!(groups, vec!["Temperatures", "Utilization", "Speed", "S.M.A.R.T."]);
        assert_eq!(frame.reading("disk1.smart.health").unwrap().text(), PROBE_OFF);
    }

    #[test]
    fn the_health_log_is_read_on_a_slower_rhythm() {
        let t0 = Instant::now();
        assert!(smart_due(None, t0), "first read at once");
        assert!(!smart_due(Some(t0), t0 + Duration::from_secs(1)));
        assert!(smart_due(Some(t0), t0 + SMART_PERIOD));
    }

    #[test]
    fn physical_disk_instances_name_the_disk_number() {
        assert_eq!(disk_number("0 C:"), Some(0));
        assert_eq!(disk_number("1 D: E:"), Some(1));
        assert_eq!(disk_number("2"), Some(2));
        assert_eq!(disk_number("_Total"), None);
    }

    /// Reads this PC's disks (S.M.A.R.T. when elevated) and prints them.
    #[test]
    #[ignore]
    fn reads_this_pcs_disks() {
        let mut p = DiskCounters::new();
        assert_eq!(p.availability(), Ok(()));
        let frame = Frame::build(1, &[p.read(Instant::now())], Vec::new());
        assert!(!frame.devices.is_empty(), "at least one physical disk");
        for d in &frame.devices {
            println!("{}", d.device.name);
            for g in &d.groups {
                for r in &g.readings {
                    println!("  {:<12} {:<12} {}", g.group.name(), r.name, r.text());
                    // The health log needs administrator; the counters never do.
                    let from_health_log = matches!(g.group, Group::Smart | Group::Temperatures);
                    assert!(r.value.is_some() || from_health_log, "{} has a value", r.id);
                }
            }
        }
    }
}
