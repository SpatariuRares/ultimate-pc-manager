//! The machine facts System Info shows on macOS.
//!
//! Compiled on macOS and in tests on every system, so the parsers' tests
//! run everywhere; the live readers stay macOS-only.
//!
//! The system's name, version, build, kernel, host name and boot time come
//! from `sysctl` keys; the Mac's model, chip and memory from the hardware
//! profile (`system_profiler -json`); the System Integrity Protection and
//! Gatekeeper status from their status tools (`csrutil status`,
//! `spctl --status`). The tools run through the process runner and the keys
//! through an injected lookup, so the conversions are tested on captured
//! output on any host.
//!
//! A fact the Mac does not give is `None` and its field is left out of the
//! page: nothing is shown as a dash.

use crate::platform::ProcessRunner;

/// System Info's name for the swap space: macOS's swap.
#[cfg(target_os = "macos")]
pub const SWAP_LABEL: &str = "Swap";

/// The running Mac's facts as System Info fields.
#[cfg(target_os = "macos")]
pub fn fields() -> Vec<(&'static str, String)> {
    system_fields()
}

/// What the hardware profile says about the Mac.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hardware {
    /// "MacBook Air (Mac16,12)".
    pub model: Option<String>,
    /// "Apple M4".
    pub chip: Option<String>,
    /// "16 GB", as the profile says it.
    pub memory: Option<String>,
    /// "LPDDR5".
    pub memory_kind: Option<&'static str>,
}

/// The security settings' status: `Some(true)` when on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Security {
    pub sip: Option<bool>,
    pub gatekeeper: Option<bool>,
}

/// Everything System Info learns from a Mac.
#[derive(Debug, Default, PartialEq)]
pub struct MacFacts {
    /// "macOS Tahoe".
    pub name: Option<String>,
    /// "26.6.1 (25G76)".
    pub version: Option<String>,
    /// "Darwin 25.6.0".
    pub kernel: Option<String>,
    pub host_name: Option<String>,
    /// Seconds since boot.
    pub uptime: Option<u64>,
    pub hardware: Hardware,
    pub security: Security,
    /// One line per physical disk: "APPLE SSD AP0512Z · NVMe · 500 GB".
    pub disks: Vec<String>,
}

/// The `sysctl` keys read: each gives its text; `kern.boottime` gives the
/// boot time in Unix seconds.
pub type Sysctl<'a> = &'a dyn Fn(&str) -> Option<String>;

impl MacFacts {
    /// The system's facts from `sysctl` at Unix time `now`, plus the
    /// hardware, the security status and the disks read elsewhere.
    pub fn read(sysctl: Sysctl, now: u64, hardware: Hardware, security: Security, disks: Vec<String>) -> Self {
        let version = sysctl("kern.osproductversion");
        let name = version.as_deref().map(|v| match release_name(v) {
            Some(n) => format!("macOS {n}"),
            None => "macOS".to_string(),
        });
        let version = match (version, sysctl("kern.osversion")) {
            (Some(v), Some(b)) => Some(format!("{v} ({b})")),
            (v, _) => v,
        };
        let boot = sysctl("kern.boottime").and_then(|s| s.parse::<u64>().ok()).filter(|&b| b > 0 && b <= now);
        Self {
            name,
            version,
            kernel: sysctl("kern.osrelease").map(|k| format!("Darwin {k}")),
            host_name: sysctl("kern.hostname"),
            uptime: boot.map(|b| now - b),
            hardware,
            security,
            disks,
        }
    }

    /// The facts as System Info fields (named like the page's own), in page order.
    pub fn fields(&self) -> Vec<(&'static str, String)> {
        let on_off = |b: Option<bool>| b.map(|on| if on { "Enabled" } else { "Disabled" }.to_string());
        let disks = (!self.disks.is_empty()).then(|| self.disks.join("\n"));
        let items: [(&'static str, Option<String>); 12] = [
            ("Computer name", self.host_name.clone()),
            ("Operating system", self.name.clone()),
            ("Version", self.version.clone()),
            ("Kernel", self.kernel.clone()),
            ("Up time", self.uptime.map(crate::widgets::fmt_uptime)),
            ("Model", self.hardware.model.clone()),
            ("Processor", self.hardware.chip.clone()),
            ("Installed memory", self.hardware.memory.clone()),
            ("Memory type", self.hardware.memory_kind.map(str::to_string)),
            ("Disks", disks),
            ("System Integrity Protection", on_off(self.security.sip)),
            ("Gatekeeper", on_off(self.security.gatekeeper)),
        ];
        items.into_iter().filter_map(|(k, v)| Some((k, v?))).collect()
    }
}

/// The release's name for a macOS version ("26.6.1" is Tahoe).
fn release_name(version: &str) -> Option<&'static str> {
    Some(match version.split('.').next()?.parse::<u32>().ok()? {
        11 => "Big Sur",
        12 => "Monterey",
        13 => "Ventura",
        14 => "Sonoma",
        15 => "Sequoia",
        26 => "Tahoe",
        _ => return None,
    })
}

/// The memory types the profile names, as the fixed facts keep them.
const MEMORY_KINDS: &[&str] = &["LPDDR6", "LPDDR5X", "LPDDR5", "LPDDR4X", "LPDDR4", "LPDDR3", "DDR5", "DDR4", "DDR3"];

/// The hardware facts of `system_profiler -json SPHardwareDataType SPMemoryDataType`.
pub fn parse_hardware(json: &str) -> Hardware {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Hardware::default();
    };
    let text = |section: &str, key: &str| {
        v[section][0][key].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
    };
    let model = match (text("SPHardwareDataType", "machine_name"), text("SPHardwareDataType", "machine_model")) {
        (Some(name), Some(id)) => Some(format!("{name} ({id})")),
        (name, id) => name.or(id),
    };
    // Intel Macs name the processor, Apple silicon the chip.
    let chip = text("SPHardwareDataType", "chip_type").or_else(|| text("SPHardwareDataType", "cpu_type"));
    let kind = text("SPMemoryDataType", "dimm_type");
    Hardware {
        model,
        chip,
        memory: text("SPHardwareDataType", "physical_memory"),
        memory_kind: kind.and_then(|k| MEMORY_KINDS.iter().copied().find(|m| m.eq_ignore_ascii_case(&k))),
    }
}

/// System Integrity Protection's status from `csrutil status`; `None` when
/// it says neither enabled nor disabled (a custom configuration).
pub fn parse_sip(text: &str) -> Option<bool> {
    let t = text.to_ascii_lowercase();
    if t.contains("custom configuration") {
        return None;
    }
    if t.contains("status: enabled") {
        Some(true)
    } else if t.contains("status: disabled") {
        Some(false)
    } else {
        None
    }
}

/// Gatekeeper's status from `spctl --status`.
pub fn parse_gatekeeper(text: &str) -> Option<bool> {
    let t = text.to_ascii_lowercase();
    if t.contains("assessments enabled") {
        Some(true)
    } else if t.contains("assessments disabled") {
        Some(false)
    } else {
        None
    }
}

/// The output of `program args` run through `runner`; none when it could not run.
pub(crate) fn run_text(runner: &dyn ProcessRunner, program: &str, args: &[&str]) -> Option<String> {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("upcm-facts-{}-{n}.txt", std::process::id()));
    let ran = runner.run(program, args, &file, &AtomicBool::new(false), &mut |_| {});
    let text = std::fs::read_to_string(&file).ok();
    let _ = std::fs::remove_file(&file);
    // `spctl --status` ends with 1 when Gatekeeper is off: the text decides.
    matches!(ran, crate::platform::Ran::Exited(_)).then_some(text).flatten()
}

/// The hardware profile, read through `runner`.
pub fn read_hardware(runner: &dyn ProcessRunner) -> Hardware {
    run_text(runner, "system_profiler", &["-json", "SPHardwareDataType", "SPMemoryDataType"]).map(|j| parse_hardware(&j)).unwrap_or_default()
}

/// The security settings' status, read through `runner`.
pub fn read_security(runner: &dyn ProcessRunner) -> Security {
    Security {
        sip: run_text(runner, "csrutil", &["status"]).and_then(|t| parse_sip(&t)),
        gatekeeper: run_text(runner, "spctl", &["--status"]).and_then(|t| parse_gatekeeper(&t)),
    }
}

/// A physical disk's line for System Info: model, type and size.
pub fn disk_line(model: &str, kind: &str, capacity: u64) -> String {
    let size = (capacity > 0).then(|| crate::widgets::fmt_bytes(capacity));
    [Some(model), (!kind.is_empty()).then_some(kind), size.as_deref()].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" \u{b7} ")
}

#[cfg(target_os = "macos")]
mod system {
    use super::*;
    use std::sync::OnceLock;

    /// The hardware profile, read once: it does not change while the Mac runs.
    pub fn hardware() -> Hardware {
        static HARDWARE: OnceLock<Hardware> = OnceLock::new();
        HARDWARE.get_or_init(|| read_hardware(&crate::platform::SystemRunner)).clone()
    }

    /// The security status, read once (System Integrity Protection changes
    /// only from the recovery system; Gatekeeper rarely).
    fn security() -> Security {
        static SECURITY: OnceLock<Security> = OnceLock::new();
        SECURITY.get_or_init(|| read_security(&crate::platform::SystemRunner)).clone()
    }

    /// The text of the `sysctl` key `name`; `kern.boottime` as Unix seconds.
    fn sysctl(name: &str) -> Option<String> {
        let key = std::ffi::CString::new(name).ok()?;
        let mut len: libc::size_t = 0;
        // SAFETY: a size query (null buffer), then a read into a buffer of that size.
        let bytes = unsafe {
            if libc::sysctlbyname(key.as_ptr(), std::ptr::null_mut(), &mut len, std::ptr::null_mut(), 0) != 0 || len == 0 {
                return None;
            }
            let mut buf = vec![0u8; len];
            if libc::sysctlbyname(key.as_ptr(), buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) != 0 {
                return None;
            }
            buf.truncate(len);
            buf
        };
        if name == "kern.boottime" {
            // A `struct timeval`: its first field is the seconds.
            return Some(i64::from_ne_bytes(bytes.get(..8)?.try_into().ok()?).to_string());
        }
        let end = bytes.iter().position(|&c| c == 0).unwrap_or(bytes.len());
        Some(String::from_utf8_lossy(&bytes[..end]).trim().to_string()).filter(|s| !s.is_empty())
    }

    /// The running Mac's facts as System Info fields.
    pub fn system_fields() -> Vec<(&'static str, String)> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let disks = crate::sensors::system_counters::macos::disk::physical_disks().into_iter().map(|d| disk_line(&d.model, d.kind, d.capacity)).collect();
        MacFacts::read(&sysctl, now, hardware(), security(), disks).fields()
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn real_mac_system_info_names_the_system_the_chip_and_the_security_status() {
            let fields = super::system_fields();
            let get = |k: &str| fields.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone());
            assert!(get("Operating system").is_some_and(|n| n.starts_with("macOS")), "{fields:?}");
            assert!(get("Kernel").is_some_and(|k| k.starts_with("Darwin ")), "{fields:?}");
            assert!(get("Up time").is_some(), "{fields:?}");
            assert!(get("Model").is_some() && get("Processor").is_some(), "{fields:?}");
            assert!(get("System Integrity Protection").is_some(), "{fields:?}");
        }
    }
}
#[cfg(target_os = "macos")]
pub use system::{hardware, system_fields};

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::platform::{Launch, RecordingRunner, When};

    /// `system_profiler -json SPHardwareDataType SPMemoryDataType` on a
    /// MacBook Air M4 (identifiers redacted).
    pub(crate) const PROFILE: &str = r#"{
  "SPHardwareDataType" : [
    {
      "_name" : "hardware_overview",
      "boot_rom_version" : "18000.161.9",
      "chip_type" : "Apple M4",
      "machine_model" : "Mac16,12",
      "machine_name" : "MacBook Air",
      "model_number" : "MC6U4T/A",
      "number_processors" : "proc 10:4:6:0",
      "physical_memory" : "16 GB",
      "serial_number" : "REDACTED"
    }
  ],
  "SPMemoryDataType" : [
    {
      "dimm_manufacturer" : "Hynix",
      "dimm_type" : "LPDDR5",
      "SPMemoryDataType" : "16 GB"
    }
  ]
}"#;

    /// The keys of that Mac (booted 90,061 s before `NOW`).
    pub(crate) fn sysctl(name: &str) -> Option<String> {
        Some(
            match name {
                "kern.osproductversion" => "26.6.1",
                "kern.osversion" => "25G76",
                "kern.osrelease" => "25.6.0",
                "kern.hostname" => "studio.local",
                "kern.boottime" => "1794872639",
                _ => return None,
            }
            .to_string(),
        )
    }
    pub(crate) const NOW: u64 = 1_794_872_639 + 90_061;

    #[test]
    fn the_hardware_profile_gives_the_model_the_chip_and_the_memory() {
        let h = parse_hardware(PROFILE);
        assert_eq!(h.model.as_deref(), Some("MacBook Air (Mac16,12)"));
        assert_eq!(h.chip.as_deref(), Some("Apple M4"));
        assert_eq!(h.memory.as_deref(), Some("16 GB"));
        assert_eq!(h.memory_kind, Some("LPDDR5"));
    }

    #[test]
    fn an_unreadable_profile_gives_no_hardware_facts() {
        assert_eq!(parse_hardware("not json"), Hardware::default());
        assert_eq!(parse_hardware("{}"), Hardware::default());
    }

    #[test]
    fn the_status_tools_say_whether_sip_and_gatekeeper_are_on() {
        assert_eq!(parse_sip("System Integrity Protection status: enabled.\n"), Some(true));
        assert_eq!(parse_sip("System Integrity Protection status: disabled.\n"), Some(false));
        assert_eq!(parse_sip("System Integrity Protection status: unknown (Custom Configuration).\n"), None);
        assert_eq!(parse_gatekeeper("assessments enabled\n"), Some(true));
        assert_eq!(parse_gatekeeper("assessments disabled\n"), Some(false));
        assert_eq!(parse_gatekeeper(""), None);
    }

    #[test]
    fn the_tools_run_through_the_process_runner_with_these_command_lines() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Arg("SPHardwareDataType".into()), 0, PROFILE);
        runner.prepare(When::Arg("status".into()), 0, "System Integrity Protection status: enabled.\n");
        // Gatekeeper off: `spctl` ends with 1, its text still counts.
        runner.prepare(When::Arg("--status".into()), 1, "assessments disabled\n");
        let hardware = read_hardware(&runner);
        let security = read_security(&runner);
        assert_eq!(hardware.chip.as_deref(), Some("Apple M4"));
        assert_eq!(security, Security { sip: Some(true), gatekeeper: Some(false) });
        let lines: Vec<String> = runner
            .launches()
            .into_iter()
            .map(|l| match l {
                Launch::Run { program, args, .. } => format!("{program} {}", args.join(" ")),
                other => panic!("only programs run: {other:?}"),
            })
            .collect();
        assert_eq!(lines, ["system_profiler -json SPHardwareDataType SPMemoryDataType", "csrutil status", "spctl --status"]);
    }

    #[test]
    fn a_tool_that_cannot_run_leaves_its_facts_out() {
        let runner = RecordingRunner::default();
        assert_eq!(read_hardware(&runner), Hardware::default());
        assert_eq!(read_security(&runner), Security::default());
    }

    #[test]
    fn sysctl_gives_the_system_name_version_kernel_host_and_uptime() {
        let f = MacFacts::read(&sysctl, NOW, Hardware::default(), Security::default(), Vec::new());
        assert_eq!(f.name.as_deref(), Some("macOS Tahoe"));
        assert_eq!(f.version.as_deref(), Some("26.6.1 (25G76)"));
        assert_eq!(f.kernel.as_deref(), Some("Darwin 25.6.0"));
        assert_eq!(f.host_name.as_deref(), Some("studio.local"));
        assert_eq!(f.uptime, Some(90_061));
    }

    #[test]
    fn a_release_the_app_does_not_know_is_still_macos() {
        let f = MacFacts::read(&|k| (k == "kern.osproductversion").then(|| "99.0".to_string()), NOW, Hardware::default(), Security::default(), Vec::new());
        assert_eq!((f.name.as_deref(), f.version.as_deref()), (Some("macOS"), Some("99.0")));
    }

    #[test]
    fn the_fields_carry_the_page_names_in_page_order() {
        let security = Security { sip: Some(true), gatekeeper: Some(false) };
        let disks = vec![disk_line("APPLE SSD AP0512Z", "NVMe", 500_277_790_720)];
        let fields = MacFacts::read(&sysctl, NOW, parse_hardware(PROFILE), security, disks).fields();
        let names: Vec<&str> = fields.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            names,
            [
                "Computer name", "Operating system", "Version", "Kernel", "Up time", "Model", "Processor", "Installed memory",
                "Memory type", "Disks", "System Integrity Protection", "Gatekeeper"
            ]
        );
        let get = |k: &str| fields.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("Up time"), Some("1:01:01:01"));
        assert_eq!(get("System Integrity Protection"), Some("Enabled"));
        assert_eq!(get("Gatekeeper"), Some("Disabled"));
        assert_eq!(get("Disks"), Some("APPLE SSD AP0512Z \u{b7} NVMe \u{b7} 465.9 GB"));
    }

    #[test]
    fn facts_the_mac_does_not_give_are_not_listed() {
        assert!(MacFacts::read(&|_| None, NOW, Hardware::default(), Security::default(), Vec::new()).fields().is_empty());
    }
}
