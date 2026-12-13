//! The `system_summary` tool: the system, its processor, memory, disks and
//! up time, read from System Info's facts and the sampler's snapshot.

use super::{expect_no_arguments, figure, no_arguments_schema, Answer, Arguments, Readers, Tool};
use crate::availability::SystemFacility;
use crate::widgets::{fmt_bytes, fmt_uptime};
use serde_json::json;

pub const TOOL: Tool = Tool {
    name: "system_summary",
    description: "The PC's system (name, operating system, kernel, architecture), processor, memory, mounted disks and up time. A figure the system cannot give is an object {\"unavailable\": {\"facility\", \"reason\"}} instead of a value.",
    input_schema: no_arguments_schema,
    call,
};

fn call(readers: &dyn Readers, arguments: &Arguments) -> Result<Answer, String> {
    expect_no_arguments(arguments)?;
    let s = readers.snapshot();
    let availability = readers.availability();
    let facts = readers.system_facts(&s);
    let fact = |name: &str| facts.iter().find(|(k, _)| *k == name).map(|(_, v)| v.clone());
    // The machine's facts System Info shows; one it does not show is not given.
    let machine = |name: &str| figure(fact(name), availability, SystemFacility::MachineInformation);
    let nonzero = |n: u64| Some(n).filter(|n| *n > 0);
    let cores = fact("Cores").and_then(|c| c.parse::<u64>().ok());
    let logical = nonzero(s.cpu_per_core.len() as u64);
    let speed = nonzero(s.cpu_freq_mhz).filter(|_| availability.is_available(SystemFacility::CpuClocks));
    let total = nonzero(s.mem_total);
    let memory = |n: u64| figure(total.map(|_| n), availability, SystemFacility::MachineInformation);
    let structured = json!({
        "system": {
            "computer_name": machine("Computer name"),
            "operating_system": machine("Operating system"),
            "version": machine("Version"),
            "kernel": machine("Kernel"),
            "architecture": machine("Architecture"),
        },
        "cpu": {
            "name": machine("Processor"),
            "cores": figure(cores, availability, SystemFacility::MachineInformation),
            "logical_processors": figure(logical, availability, SystemFacility::MachineInformation),
            "speed_mhz": figure(speed, availability, SystemFacility::CpuClocks),
        },
        "memory": {
            "total_bytes": memory(s.mem_total),
            "used_bytes": memory(s.mem_used),
            "available_bytes": memory(s.mem_avail),
            "swap_total_bytes": s.swap_total,
            "swap_used_bytes": s.swap_used,
        },
        "disks": s.disks.iter().map(|d| json!({
            "name": d.name,
            "mount": d.mount,
            "file_system": d.fs,
            "total_bytes": d.total,
            "free_bytes": d.free,
            "removable": d.removable,
        })).collect::<Vec<_>>(),
        "uptime_seconds": s.uptime,
    });
    // The text names only what is given: a missing figure is left out.
    let name = fact("Computer name").unwrap_or_else(|| "This PC".into());
    let os = fact("Operating system").map(|os| match fact("Architecture") {
        Some(arch) => format!(", {os} ({arch})"),
        None => format!(", {os}"),
    });
    let processor = [
        fact("Processor"),
        cores.map(|c| format!("{c} cores")),
        logical.map(|l| format!("{l} logical processors")),
        speed.map(|mhz| format!("{:.2} GHz", mhz as f64 / 1000.0)),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    let mut summary = format!("{name}{}.", os.unwrap_or_default());
    if !processor.is_empty() {
        summary += &format!(" Processor: {}.", processor.join(", "));
    }
    if let Some(total) = total {
        summary += &format!(" Memory: {} of {} used.", fmt_bytes(s.mem_used), fmt_bytes(total));
    }
    summary += &format!(" Disks: {}. Up time: {}.", s.disks.len(), fmt_uptime(s.uptime));
    Ok(Answer { structured, summary })
}

#[cfg(test)]
mod tests {
    use crate::availability::{Availability, SystemFacility};
    use crate::mcp::tests::{code, exchange_with, readers, Fixed};
    use crate::sampler::{DiskRow, Snapshot};
    use serde_json::{json, Value};

    const GB: u64 = 1024 * 1024 * 1024;

    /// A workstation as the readers see it: its facts, 12 logical
    /// processors at 3.6 GHz, 16 GB of memory, two disks and a day up.
    fn workstation() -> Fixed {
        Fixed {
            snapshot: Snapshot {
                cpu_per_core: vec![0.0; 12],
                cpu_freq_mhz: 3_600,
                mem_total: 16 * GB,
                mem_used: 4 * GB,
                mem_avail: 12 * GB,
                swap_total: 2 * GB,
                swap_used: 0,
                uptime: 90_061,
                disks: vec![
                    DiskRow { name: "Macintosh HD".into(), mount: "/".into(), fs: "apfs".into(), total: 500 * GB, free: 200 * GB, ..Default::default() },
                    DiskRow { name: "Backup".into(), mount: "/Volumes/Backup".into(), fs: "exfat".into(), total: 1000 * GB, free: 900 * GB, removable: true, ..Default::default() },
                ],
                ..Default::default()
            },
            availability: Availability::everything(),
            facts: vec![
                ("Computer name", "workstation".into()),
                ("Operating system", "Ubuntu 24.04.1 LTS".into()),
                ("Version", "24.04".into()),
                ("Kernel", "6.8.0-45-generic".into()),
                ("Architecture", "x86_64".into()),
                ("Processor", "AMD Ryzen 5 7600X 6-Core Processor".into()),
                ("Cores", "6".into()),
            ],
            ..readers()
        }
    }

    /// The `tools/call` result of the system summary over these readers.
    fn summary(readers: &Fixed) -> Value {
        let replies = exchange_with(readers, &[json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": "system_summary", "arguments": {}}})]);
        assert_eq!(replies[0]["id"], 7);
        replies[0]["result"].clone()
    }

    #[test]
    fn the_system_summary_gives_the_system_cpu_memory_disks_and_up_time_as_json() {
        let result = summary(&workstation());
        let s = &result["structuredContent"];
        assert_eq!(s["system"], json!({"computer_name": "workstation", "operating_system": "Ubuntu 24.04.1 LTS", "version": "24.04", "kernel": "6.8.0-45-generic", "architecture": "x86_64"}));
        assert_eq!(s["cpu"], json!({"name": "AMD Ryzen 5 7600X 6-Core Processor", "cores": 6, "logical_processors": 12, "speed_mhz": 3600}));
        assert_eq!(s["memory"], json!({"total_bytes": 16 * GB, "used_bytes": 4 * GB, "available_bytes": 12 * GB, "swap_total_bytes": 2 * GB, "swap_used_bytes": 0}));
        assert_eq!(s["disks"][1], json!({"name": "Backup", "mount": "/Volumes/Backup", "file_system": "exfat", "total_bytes": 1000 * GB, "free_bytes": 900 * GB, "removable": true}));
        assert_eq!(s["disks"].as_array().map(Vec::len), Some(2));
        assert_eq!(s["uptime_seconds"], 90_061);
        assert_eq!(result["isError"], false);
    }

    #[test]
    fn the_system_summary_has_a_short_text_summary_of_the_same_figures() {
        let result = summary(&workstation());
        assert_eq!(result["content"][0]["type"], "text");
        assert_eq!(
            result["content"][0]["text"],
            "workstation, Ubuntu 24.04.1 LTS (x86_64). Processor: AMD Ryzen 5 7600X 6-Core Processor, 6 cores, 12 logical processors, 3.60 GHz. Memory: 4.0 GB of 16.0 GB used. Disks: 2. Up time: 1:01:01:01."
        );
    }

    #[test]
    fn a_figure_the_system_cannot_give_is_unavailable_with_its_facility_never_zero() {
        let without_clocks = Fixed { availability: Availability::everything_without(&[SystemFacility::CpuClocks]), ..workstation() };
        let result = summary(&without_clocks);
        let speed = &result["structuredContent"]["cpu"]["speed_mhz"];
        assert_eq!(speed["unavailable"]["facility"], "CpuClocks", "{speed}");
        assert_eq!(speed["unavailable"]["reason"].as_str(), without_clocks.availability.unavailable_text(SystemFacility::CpuClocks).as_deref());
        assert!(!result["content"][0]["text"].as_str().unwrap().contains("GHz"), "no speed in the text either");

        let unread = summary(&readers());
        let s = &unread["structuredContent"];
        for missing in [&s["system"]["computer_name"], &s["cpu"]["name"], &s["cpu"]["logical_processors"], &s["cpu"]["speed_mhz"], &s["memory"]["total_bytes"]] {
            assert!(missing["unavailable"]["facility"].is_string(), "unavailable, not zero: {missing}");
        }
        assert_eq!(s["memory"]["total_bytes"]["unavailable"]["facility"], "MachineInformation");
    }

    #[test]
    fn the_system_summary_takes_no_argument() {
        let replies = exchange_with(&workstation(), &[json!({"jsonrpc": "2.0", "id": 8, "method": "tools/call", "params": {"name": "system_summary", "arguments": {"pid": 4}}})]);
        assert_eq!(code(&replies[0]), -32602);
    }
}
