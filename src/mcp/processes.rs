//! The `processes` tool: every process of the sampler's latest snapshot
//! with its name, PID, CPU, memory, disk and network use.

use super::{expect_no_arguments, figure, no_arguments_schema, not_sampled, sampled, Answer, Arguments, Readers, Tool, NOT_SAMPLED};
use crate::availability::{Availability, SystemFacility};
use crate::sampler::ProcRow;
use serde_json::{json, Value};

pub const TOOL: Tool = Tool {
    name: "processes",
    description: "Every running process from the app's latest snapshot: name, PID, CPU (percent of the whole machine), memory (bytes), disk read and write (bytes per second) and network use. A figure the system cannot give is an object {\"unavailable\": {\"facility\", \"reason\"}} instead of a value; before the app's first sample the list is {\"unavailable\": {\"reason\"}}.",
    input_schema: no_arguments_schema,
    call,
};

/// One process as the process tools give it.
pub fn row(p: &ProcRow, availability: Availability) -> Value {
    json!({
        "name": p.name,
        "pid": p.pid,
        "cpu_percent": cpu_percent(p),
        "memory_bytes": p.mem,
        "disk_read_bytes_per_sec": rate(p.disk_read),
        "disk_write_bytes_per_sec": rate(p.disk_write),
        // The sampler reads no process's network use on any system.
        "network_bytes_per_sec": figure(None::<u64>, availability, SystemFacility::ProcessNetworkUsage),
    })
}

/// The CPU use rounded to a tenth of a percent, as the Processes page shows it.
pub fn cpu_percent(p: &ProcRow) -> f64 {
    (f64::from(p.cpu) * 10.0).round() / 10.0
}

/// A rate in whole bytes per second.
fn rate(bytes_per_sec: f64) -> u64 {
    bytes_per_sec.max(0.0).round() as u64
}

fn call(readers: &dyn Readers, arguments: &Arguments) -> Result<Answer, String> {
    expect_no_arguments(arguments)?;
    let s = readers.snapshot();
    if !sampled(&s) {
        return Ok(Answer { structured: json!({"processes": not_sampled()}), summary: NOT_SAMPLED.to_string() });
    }
    let availability = readers.availability();
    let structured = json!({"processes": s.procs.iter().map(|p| row(p, availability)).collect::<Vec<_>>()});
    // The busiest; a tie goes to the lower PID.
    let busiest = s.procs.iter().max_by(|a, b| a.cpu.total_cmp(&b.cpu).then(b.pid.cmp(&a.pid)));
    let summary = match busiest {
        None => "No processes in the latest snapshot.".to_string(),
        Some(p) => format!("{} processes. Busiest on the processor: {} (PID {}) at {:.1}% CPU.", s.procs.len(), p.name, p.pid, cpu_percent(p)),
    };
    Ok(Answer { structured, summary })
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::availability::Availability;
    use crate::mcp::tests::{code, exchange_with, readers, Fixed};
    use crate::sampler::{ProcRow, Snapshot};
    use serde_json::{json, Value};

    const MB: u64 = 1024 * 1024;

    /// Four processes as the sampler saw them: a browser busy on the
    /// processor, a database heavy on memory, a backup writing to disk and
    /// an idle shell.
    pub(crate) fn busy_pc() -> Fixed {
        let proc = |pid: u32, name: &str, cpu: f32, mem: u64, disk_read: f64, disk_write: f64| ProcRow { pid, name: name.into(), cpu, mem, disk_read, disk_write, ..Default::default() };
        Fixed {
            snapshot: Snapshot {
                seq: 1,
                procs: vec![
                    proc(101, "firefox", 42.5, 900 * MB, 1_000.0, 2_000.0),
                    proc(202, "postgres", 3.25, 2_048 * MB, 50_000.0, 10_000.0),
                    proc(303, "backup", 7.0, 120 * MB, 4_000_000.0, 6_000_000.0),
                    proc(404, "zsh", 0.0, 4 * MB, 0.0, 0.0),
                ],
                ..Default::default()
            },
            ..readers()
        }
    }

    /// The `tools/call` result of a tool with these arguments over these readers.
    pub(crate) fn call(readers: &Fixed, tool: &str, arguments: Value) -> Value {
        let replies = exchange_with(readers, &[json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": tool, "arguments": arguments}})]);
        assert_eq!(replies[0]["id"], 9);
        assert!(replies[0]["error"].is_null(), "{}", replies[0]);
        replies[0]["result"].clone()
    }

    #[test]
    fn processes_gives_every_row_of_the_latest_snapshot_with_its_figures() {
        let result = call(&busy_pc(), "processes", json!({}));
        let rows = result["structuredContent"]["processes"].as_array().expect("a list of processes").clone();
        assert_eq!(rows.iter().map(|r| r["pid"].as_u64().unwrap()).collect::<Vec<_>>(), vec![101, 202, 303, 404], "every row, in snapshot order");
        assert_eq!(rows[1]["name"], "postgres");
        assert_eq!(rows[1]["cpu_percent"], 3.3, "rounded to a tenth");
        assert_eq!(rows[1]["memory_bytes"], 2_048 * MB);
        assert_eq!(rows[1]["disk_read_bytes_per_sec"], 50_000);
        assert_eq!(rows[1]["disk_write_bytes_per_sec"], 10_000);
        assert_eq!(result["isError"], false);
    }

    #[test]
    fn a_process_network_use_the_app_cannot_read_is_unavailable_never_zero() {
        let result = call(&busy_pc(), "processes", json!({}));
        let network = &result["structuredContent"]["processes"][0]["network_bytes_per_sec"];
        assert_eq!(network["unavailable"]["facility"], "process_network_usage", "{network}");
        assert!(network["unavailable"]["reason"].is_string(), "{network}");
        let without = Fixed { availability: Availability::nothing(), ..busy_pc() };
        let reason = &call(&without, "processes", json!({}))["structuredContent"]["processes"][0]["network_bytes_per_sec"]["unavailable"]["reason"];
        assert_eq!(reason.as_str(), without.availability.unavailable_text(crate::availability::SystemFacility::ProcessNetworkUsage).as_deref());
    }

    #[test]
    fn processes_has_a_short_text_summary() {
        let result = call(&busy_pc(), "processes", json!({}));
        assert_eq!(result["content"][0]["text"], "4 processes. Busiest on the processor: firefox (PID 101) at 42.5% CPU.");
        let mut sampled_empty = readers();
        sampled_empty.snapshot.seq = 1;
        assert_eq!(call(&sampled_empty, "processes", json!({}))["content"][0]["text"], "No processes in the latest snapshot.");
    }

    #[test]
    fn before_the_first_sample_the_processes_are_not_sampled_never_an_empty_list() {
        let result = call(&readers(), "processes", json!({}));
        assert_eq!(result["structuredContent"]["processes"], json!({"unavailable": {"reason": crate::mcp::NOT_SAMPLED}}));
        assert_eq!(result["content"][0]["text"], crate::mcp::NOT_SAMPLED);
        let top = call(&readers(), "top_processes", json!({"count": 3, "resource": "cpu"}));
        assert_eq!(top["structuredContent"]["processes"], json!({"unavailable": {"reason": crate::mcp::NOT_SAMPLED}}));
        assert_eq!(top["content"][0]["text"], crate::mcp::NOT_SAMPLED);
    }

    #[test]
    fn processes_takes_no_argument() {
        let replies = exchange_with(&busy_pc(), &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "processes", "arguments": {"count": 3}}})]);
        assert_eq!(code(&replies[0]), -32602);
    }
}
