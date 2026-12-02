//! macOS: Low Power Mode, read from `pmset -g` (run through the process
//! runner; read only, nothing is ever changed). A Mac has no power plan,
//! processor states or energy performance preference: those rows are not
//! shown.

use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::platform::{ProcessRunner, Ran};
use crate::sensors::model::{Device, Group, Reading, Unit};

/// The provider's name in "Sources on this PC" / "Read from".
pub const SOURCE: &str = "macOS power settings (pmset)";
/// What decides the clocks. Never drawn on a Mac: its clocks need root,
/// so the rows that show it are hidden (`Feature::CpuClocks`).
pub const FREQUENCY_DRIVER: &str = "macOS power management";

/// How long a `pmset` answer is reused: the setting changes rarely, and a
/// program is not started on every sample.
const REREAD_AFTER: Duration = Duration::from_secs(10);

/// One read of the power settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LowPowerSample {
    /// `None` when `pmset` did not say (it failed, or this Mac lacks the setting).
    pub low_power_mode: Option<bool>,
}

impl LowPowerSample {
    /// The Low Power Mode row under This PC; none when macOS did not say.
    pub fn readings(&self, at: Instant) -> Vec<Reading> {
        let Some(on) = self.low_power_mode else { return Vec::new() };
        let unit = Unit::YesNo { yes: "On", no: "Off" };
        let r = Reading::measure("system.low_power_mode", Device::this_pc(), Group::General, "Low Power Mode", unit, SOURCE, at);
        vec![r.with(Some(f64::from(on)), "").counter()]
    }
}

/// The `lowpowermode` setting of `pmset -g`'s output.
pub fn parse_low_power_mode(text: &str) -> Option<bool> {
    text.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        (words.next() == Some("lowpowermode")).then(|| words.next()).flatten().and_then(|v| match v {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        })
    })
}

/// Low Power Mode, from `pmset -g` run through `runner`.
pub fn read_with(runner: &dyn ProcessRunner) -> Option<bool> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("upcm-pmset-{}-{n}.txt", std::process::id()));
    let ran = runner.run("pmset", &["-g"], &file, &AtomicBool::new(false), &mut |_| {});
    let text = std::fs::read(&file).map(|b| String::from_utf8_lossy(&b).into_owned());
    let _ = std::fs::remove_file(&file);
    match ran {
        Ran::Exited(0) => text.ok().as_deref().and_then(parse_low_power_mode),
        _ => None,
    }
}

/// Whether the power settings can be read: `pmset` is part of macOS.
pub fn availability() -> Result<(), String> {
    Ok(())
}

/// Low Power Mode now (reread at most every [`REREAD_AFTER`]).
pub fn sample(_cpu: &str) -> LowPowerSample {
    static LAST: Mutex<Option<(Instant, Option<bool>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let low_power_mode = match *last {
        Some((at, value)) if at.elapsed() < REREAD_AFTER => value,
        _ => {
            let value = read_with(&crate::platform::SystemRunner);
            *last = Some((Instant::now(), value));
            value
        }
    };
    LowPowerSample { low_power_mode }
}

/// The active plan's name: none.
pub fn plan_name() -> Option<String> {
    None
}

/// The Windows power mode's overlay scheme: none.
pub fn overlay() -> Option<u128> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Launch, RecordingRunner, When};
    use crate::sensors::model::{DeviceKind, Frame};
    use crate::sensors::provider::Provider;
    use std::time::Instant;

    /// `pmset -g` on a MacBook (macOS 26), Low Power Mode off.
    const PMSET: &str = "System-wide power settings:\nCurrently in use:\n standby              1\n Sleep On Power Button 1\n hibernatefile        /var/vm/sleepimage\n powernap             1\n sleep                1 (sleep prevented by caffeinate, powerd)\n hibernatemode        3\n displaysleep         180\n lowpowermode         0\n womp                 1\n";

    fn frame(s: &LowPowerSample) -> Frame {
        Frame::build(1, &[s.readings(Instant::now())], Vec::new())
    }

    #[test]
    fn low_power_mode_is_read_from_pmset() {
        assert_eq!(parse_low_power_mode(PMSET), Some(false));
        assert_eq!(parse_low_power_mode(&PMSET.replace("lowpowermode         0", "lowpowermode         1")), Some(true));
        assert_eq!(parse_low_power_mode("System-wide power settings:\n sleep 1\n"), None, "a Mac without the setting");
    }

    #[test]
    fn pmset_runs_through_the_process_runner() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Nth(0), 0, &PMSET.replace("lowpowermode         0", "lowpowermode         1"));
        assert_eq!(read_with(&runner), Some(true));
        let runs: Vec<(String, Vec<String>)> = runner
            .launches()
            .into_iter()
            .filter_map(|l| match l {
                Launch::Run { program, args, .. } => Some((program, args)),
                _ => None,
            })
            .collect();
        assert_eq!(runs, vec![("pmset".to_string(), vec!["-g".to_string()])], "read only: never changes a setting");
        let failing = RecordingRunner::default();
        failing.prepare(When::Nth(0), 1, "pmset: error");
        assert_eq!(read_with(&failing), None);
    }

    #[test]
    fn low_power_mode_shows_under_this_pc_and_is_hidden_when_macos_does_not_say() {
        let f = frame(&LowPowerSample { low_power_mode: Some(true) });
        let r = f.reading("system.low_power_mode").expect("the Low Power Mode row");
        assert_eq!((r.name.as_str(), r.text(), r.source), ("Low Power Mode", "On".to_string(), "macOS power settings (pmset)"));
        assert_eq!(f.devices[0].device.kind, DeviceKind::ThisPc);
        assert_eq!(frame(&LowPowerSample { low_power_mode: Some(false) }).reading("system.low_power_mode").unwrap().text(), "Off");
        let hidden = frame(&LowPowerSample { low_power_mode: None });
        assert_eq!(hidden.readings().count(), 0, "no Windows plan rows, no empty row");
    }

    #[test]
    fn the_provider_is_named_for_macos() {
        let mut p = crate::sensors::power_plan::PowerPlan::new();
        assert_eq!(p.name(), "macOS power settings (pmset)");
        assert_eq!(p.availability(), Ok(()));
        assert_eq!(crate::sensors::power::PowerStatusProvider::new().name(), "macOS power sources", "not \"Windows power status\"");
    }

    #[test]
    fn real_mac_reads_its_low_power_mode() {
        // What `pmset -g` itself lists: a Mac without the setting (a virtual machine) lists none.
        let out = std::process::Command::new("pmset").arg("-g").output().expect("pmset is part of macOS");
        let text = String::from_utf8_lossy(&out.stdout);
        let listed = text.lines().find_map(|l| l.trim().strip_prefix("lowpowermode ")).map(|v| v.trim() == "1");
        assert_eq!(read_with(&crate::platform::SystemRunner), listed, "{text}");
    }
}
