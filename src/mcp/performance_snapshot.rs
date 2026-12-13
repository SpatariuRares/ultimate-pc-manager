//! The `performance_snapshot` tool: the current load of the processor,
//! memory, disks, network and graphics, from the sampler's latest snapshot.

use super::{expect_no_arguments, figure, no_arguments_schema, not_sampled, sampled, Answer, Arguments, Readers, Tool, NOT_SAMPLED};
use crate::availability::SystemFacility;
use crate::sampler::Snapshot;
use crate::widgets::{fmt_bytes, fmt_rate};
use serde_json::{json, Value};

pub const TOOL: Tool = Tool {
    name: "performance_snapshot",
    description: "The PC's current performance from the app's latest snapshot: processor use (total and per logical processor, percent) and speed, memory and swap (bytes), disk read and write (bytes per second, mounted volumes and physical disks), network receive and send (bytes per second, every interface summed) and each graphics card's use and memory. A figure the system cannot give is an object {\"unavailable\": {\"facility\", \"reason\"}} instead of a value; before the app's first sample every section is {\"unavailable\": {\"reason\"}}.",
    input_schema: no_arguments_schema,
    call,
};

/// A percentage rounded to a tenth, as the Performance page shows it.
fn percent(p: f32) -> f64 {
    (f64::from(p) * 10.0).round() / 10.0
}

/// A rate in whole bytes per second.
fn rate(bytes_per_sec: f64) -> u64 {
    bytes_per_sec.max(0.0).round() as u64
}

/// A graphics card as the tool gives it.
struct Card {
    name: Option<String>,
    usage: f64,
    dedicated: u64,
    shared: u64,
}

/// Each graphics card, named when the machine's facts name it.
fn cards(s: &Snapshot) -> Vec<Card> {
    let name = |luid: u64| s.machine.as_ref().and_then(|m| m.gpus.iter().find(|g| g.luid == luid)).map(|g| g.name.clone()).filter(|n| !n.is_empty());
    s.perf.gpus.iter().map(|g| Card { name: name(g.luid), usage: percent(g.util), dedicated: g.dedicated, shared: g.shared }).collect()
}

fn call(readers: &dyn Readers, arguments: &Arguments) -> Result<Answer, String> {
    expect_no_arguments(arguments)?;
    let s = readers.snapshot();
    if !sampled(&s) {
        let structured = json!({"cpu": not_sampled(), "memory": not_sampled(), "disks": not_sampled(), "network": not_sampled(), "gpus": not_sampled()});
        return Ok(Answer { structured, summary: NOT_SAMPLED.to_string() });
    }
    let availability = readers.availability();
    let speed = Some(s.cpu_freq_mhz).filter(|mhz| *mhz > 0);
    let commit = |n: u64| figure(Some(n).filter(|_| s.perf.commit_limit > 0), availability, SystemFacility::CommitCharge);
    let (receive, send) = s.net.iter().fold((0.0, 0.0), |(rx, tx), n| (rx + n.rx_bps, tx + n.tx_bps));
    let physical: Value = s
        .perf
        .disks
        .iter()
        .map(|d| json!({"number": d.number, "active_percent": percent(d.active), "read_bytes_per_sec": rate(d.read_bps), "write_bytes_per_sec": rate(d.write_bps)}))
        .collect();
    let cards = cards(&s);
    let gpus: Value = cards
        .iter()
        .map(|c| json!({"name": c.name, "usage_percent": c.usage, "dedicated_memory_bytes": c.dedicated, "shared_memory_bytes": c.shared}))
        .collect();
    // Each card as a whole, read by the GPU counters reader. No card (no
    // driver) is an empty list, not a gap.
    let gpu_facility = SystemFacility::GpuUsage;
    let structured = json!({
        "cpu": {
            "usage_percent": percent(s.cpu_total),
            "per_core_percent": s.cpu_per_core.iter().map(|c| percent(*c)).collect::<Vec<_>>(),
            "speed_mhz": figure(speed, availability, SystemFacility::CpuClocks),
        },
        "memory": {
            "total_bytes": s.mem_total,
            "used_bytes": s.mem_used,
            "available_bytes": s.mem_avail,
            "swap_total_bytes": s.swap_total,
            "swap_used_bytes": s.swap_used,
            "commit_bytes": commit(s.perf.commit),
            "commit_limit_bytes": commit(s.perf.commit_limit),
        },
        "disks": {
            "read_bytes_per_sec": rate(s.disk_read_bps),
            "write_bytes_per_sec": rate(s.disk_write_bps),
            "volumes": s.disks.iter().map(|d| json!({"name": d.name, "mount": d.mount, "total_bytes": d.total, "free_bytes": d.free})).collect::<Vec<_>>(),
            "physical": figure(Some(physical), availability, SystemFacility::DiskCounters),
        },
        "network": {
            "receive_bytes_per_sec": rate(receive),
            "send_bytes_per_sec": rate(send),
        },
        "gpus": figure(Some(gpus), availability, gpu_facility),
    });
    let mut summary = format!(
        "CPU {:.1}%. Memory {} of {} used. Disk {} read, {} write. Network {} down, {} up.",
        percent(s.cpu_total),
        fmt_bytes(s.mem_used),
        fmt_bytes(s.mem_total),
        fmt_rate(s.disk_read_bps),
        fmt_rate(s.disk_write_bps),
        fmt_rate(receive),
        fmt_rate(send),
    );
    if !availability.is_available(gpu_facility) {
        summary += " GPU not available.";
    } else if !cards.is_empty() {
        let listed = cards.iter().map(|c| format!("{} {:.1}%", c.name.as_deref().unwrap_or("GPU"), c.usage)).collect::<Vec<_>>();
        summary += &format!(" GPU {}.", listed.join(", "));
    }
    Ok(Answer { structured, summary })
}

#[cfg(test)]
mod tests {
    use crate::availability::{Availability, SystemFacility};
    use crate::mcp::processes::tests::call;
    use crate::mcp::tests::{code, exchange_with, readers, Fixed};
    use crate::perfdata::{DiskLive, GpuInfo, GpuLive, PerfLive, StaticInfo};
    use crate::sampler::{DiskRow, NetRow, Snapshot};
    use serde_json::json;
    use std::sync::Arc;

    const MB: u64 = 1024 * 1024;
    const GB: u64 = 1024 * MB;

    /// A PC under load as the sampler saw it: four cores, half its memory
    /// used, a disk being written, a download and one busy graphics card.
    fn loaded_pc() -> Fixed {
        Fixed {
            snapshot: Snapshot {
                seq: 1,
                cpu_total: 37.46,
                cpu_per_core: vec![80.0, 40.0, 20.0, 9.84],
                cpu_freq_mhz: 3_200,
                mem_total: 16 * GB,
                mem_used: 8 * GB,
                mem_avail: 7 * GB,
                swap_total: 2 * GB,
                swap_used: 512 * MB,
                disk_read_bps: 1_000_000.4,
                disk_write_bps: 3_000_000.0,
                net: vec![NetRow { rx_bps: 2_000_000.0, tx_bps: 50_000.0, ..Default::default() }, NetRow { rx_bps: 500_000.0, tx_bps: 10_000.0, ..Default::default() }],
                disks: vec![DiskRow { name: "Macintosh HD".into(), mount: "/".into(), fs: "apfs".into(), total: 500 * GB, free: 200 * GB, ..Default::default() }],
                perf: PerfLive {
                    commit: 10 * GB,
                    commit_limit: 24 * GB,
                    disks: vec![DiskLive { number: 0, active: 42.0, read_bps: 1_000_000.0, write_bps: 3_000_000.0, ..Default::default() }],
                    gpus: vec![GpuLive { luid: 7, util: 63.04, dedicated: 3 * GB, shared: 256 * MB, ..Default::default() }],
                    ..Default::default()
                },
                machine: Some(Arc::new(StaticInfo { gpus: vec![GpuInfo { luid: 7, name: "GeForce RTX 3070".into(), ..Default::default() }], ..Default::default() })),
                ..Default::default()
            },
            ..readers()
        }
    }

    #[test]
    fn performance_snapshot_gives_the_processor_memory_disks_network_and_graphics_load() {
        let result = call(&loaded_pc(), "performance_snapshot", json!({}));
        let s = &result["structuredContent"];
        assert_eq!(s["cpu"]["usage_percent"], 37.5, "rounded to a tenth");
        assert_eq!(s["cpu"]["per_core_percent"], json!([80.0, 40.0, 20.0, 9.8]));
        assert_eq!(s["cpu"]["speed_mhz"], 3_200);
        assert_eq!(s["memory"]["total_bytes"], 16 * GB);
        assert_eq!(s["memory"]["used_bytes"], 8 * GB);
        assert_eq!(s["memory"]["available_bytes"], 7 * GB);
        assert_eq!(s["memory"]["swap_used_bytes"], 512 * MB);
        assert_eq!(s["memory"]["commit_bytes"], 10 * GB);
        assert_eq!(s["memory"]["commit_limit_bytes"], 24 * GB);
        assert_eq!(s["disks"]["read_bytes_per_sec"], 1_000_000);
        assert_eq!(s["disks"]["write_bytes_per_sec"], 3_000_000);
        assert_eq!(s["disks"]["volumes"], json!([{"name": "Macintosh HD", "mount": "/", "total_bytes": 500 * GB, "free_bytes": 200 * GB}]));
        assert_eq!(s["disks"]["physical"], json!([{"number": 0, "active_percent": 42.0, "read_bytes_per_sec": 1_000_000, "write_bytes_per_sec": 3_000_000}]));
        assert_eq!(s["network"]["receive_bytes_per_sec"], 2_500_000, "every interface summed");
        assert_eq!(s["network"]["send_bytes_per_sec"], 60_000);
        assert_eq!(s["gpus"], json!([{"name": "GeForce RTX 3070", "usage_percent": 63.0, "dedicated_memory_bytes": 3 * GB, "shared_memory_bytes": 256 * MB}]));
        assert_eq!(result["isError"], false);
    }

    #[test]
    fn performance_snapshot_has_a_short_text_summary() {
        let result = call(&loaded_pc(), "performance_snapshot", json!({}));
        assert_eq!(
            result["content"][0]["text"],
            "CPU 37.5%. Memory 8.0 GB of 16.0 GB used. Disk 977 KB/s read, 2.9 MB/s write. Network 2.4 MB/s down, 59 KB/s up. GPU GeForce RTX 3070 63.0%."
        );
    }

    #[test]
    fn a_gpu_and_other_figures_the_system_cannot_give_are_unavailable_with_their_facility() {
        let missing = [SystemFacility::GpuUsage, SystemFacility::DiskCounters, SystemFacility::CpuClocks, SystemFacility::CommitCharge];
        let without = Fixed { availability: Availability::everything_without(&missing), ..loaded_pc() };
        let result = call(&without, "performance_snapshot", json!({}));
        let s = &result["structuredContent"];
        for (figure, facility) in [(&s["gpus"], "gpu_usage"), (&s["disks"]["physical"], "disk_counters"), (&s["cpu"]["speed_mhz"], "cpu_clocks"), (&s["memory"]["commit_bytes"], "commit_charge"), (&s["memory"]["commit_limit_bytes"], "commit_charge")] {
            assert_eq!(figure["unavailable"]["facility"], facility, "{figure}");
            assert!(figure["unavailable"]["reason"].is_string(), "{figure}");
        }
        assert_eq!(s["cpu"]["usage_percent"], 37.5, "the figures every system gives stay");
        assert!(result["content"][0]["text"].as_str().unwrap().ends_with("GPU not available."), "{result}");
    }

    #[test]
    fn the_cards_use_is_its_own_facility_not_each_processs_gpu_usage() {
        let without_per_process = Fixed { availability: Availability::everything_without(&[SystemFacility::ProcessGpuUsage]), ..loaded_pc() };
        let result = call(&without_per_process, "performance_snapshot", json!({}));
        assert_eq!(result["structuredContent"]["gpus"][0]["usage_percent"], 63.0, "the card's use stays: {result}");
    }

    #[test]
    fn before_the_first_sample_every_figure_is_not_sampled_never_zero() {
        let result = call(&readers(), "performance_snapshot", json!({}));
        let s = &result["structuredContent"];
        for section in ["cpu", "memory", "disks", "network", "gpus"] {
            assert_eq!(s[section], json!({"unavailable": {"reason": crate::mcp::NOT_SAMPLED}}), "{section}: {s}");
        }
        assert_eq!(result["content"][0]["text"], crate::mcp::NOT_SAMPLED);
    }

    #[test]
    fn a_pc_without_a_graphics_card_lists_none_rather_than_unavailable() {
        let mut pc = loaded_pc();
        pc.snapshot.perf.gpus.clear();
        let result = call(&pc, "performance_snapshot", json!({}));
        assert_eq!(result["structuredContent"]["gpus"], json!([]));
        assert!(!result["content"][0]["text"].as_str().unwrap().contains("GPU"), "{result}");
    }

    #[test]
    fn performance_snapshot_takes_no_argument() {
        let replies = exchange_with(&loaded_pc(), &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "performance_snapshot", "arguments": {"cpu": true}}})]);
        assert_eq!(code(&replies[0]), -32602);
    }
}
