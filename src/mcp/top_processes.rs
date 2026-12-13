//! The `top_processes` tool: the top N processes of the sampler's latest
//! snapshot by a chosen resource.

use super::processes::{cpu_percent, row};
use super::{not_sampled, sampled, unavailable, Answer, Arguments, Readers, Tool, NOT_SAMPLED};
use crate::availability::SystemFacility;
use crate::sampler::ProcRow;
use crate::widgets::{fmt_bytes, fmt_rate};
use serde_json::{json, Value};

/// The most processes one call gives.
const MAX_COUNT: u64 = 100;

pub const TOOL: Tool = Tool {
    name: "top_processes",
    description: "The top N processes from the app's latest snapshot by a resource (cpu, memory, disk or network), busiest first, with the same fields as the processes tool (before the app's first sample the list is {\"unavailable\": {\"reason\"}}). When the system cannot give the chosen figure, the list is empty and \"unavailable\" names the facility and why.",
    input_schema,
    call,
};

/// A resource a process can be ranked by, with the name the arguments give it.
#[derive(Clone, Copy, PartialEq)]
enum Resource {
    Cpu,
    Memory,
    Disk,
    Network,
}

impl Resource {
    const ALL: [Resource; 4] = [Resource::Cpu, Resource::Memory, Resource::Disk, Resource::Network];

    fn name(self) -> &'static str {
        match self {
            Resource::Cpu => "cpu",
            Resource::Memory => "memory",
            Resource::Disk => "disk",
            Resource::Network => "network",
        }
    }

    /// How a process's use of it is ranked and written, or None for a
    /// figure the sampler reads on no system (network).
    fn measure(self) -> Option<Measure> {
        match self {
            Resource::Cpu => Some(Measure { key: |p| f64::from(p.cpu), text: |p| format!("{:.1}% CPU", cpu_percent(p)) }),
            Resource::Memory => Some(Measure { key: |p| p.mem as f64, text: |p| fmt_bytes(p.mem) }),
            Resource::Disk => Some(Measure { key: |p| p.disk_read + p.disk_write, text: |p| fmt_rate(p.disk_read + p.disk_write) }),
            Resource::Network => None,
        }
    }
}

/// A process's use of a resource: the figure it is ranked by and how the
/// text writes it.
struct Measure {
    key: fn(&ProcRow) -> f64,
    text: fn(&ProcRow) -> String,
}

fn input_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "count": {"type": "integer", "minimum": 1, "maximum": MAX_COUNT, "description": "How many processes to give (N)."},
            "resource": {"type": "string", "enum": Resource::ALL.map(Resource::name), "description": "The resource to rank by: cpu, memory, disk (read plus write) or network."},
        },
        "required": ["count", "resource"],
        "additionalProperties": false,
    })
}

/// The count and the resource the arguments name, or why they are invalid.
fn parse(arguments: &Arguments) -> Result<(usize, Resource), String> {
    if let Some(name) = arguments.keys().find(|k| !matches!(k.as_str(), "count" | "resource")) {
        return Err(format!("Invalid params: unknown argument {name:?}; expected count and resource"));
    }
    let count = arguments
        .get("count")
        .and_then(Value::as_u64)
        .filter(|n| (1..=MAX_COUNT).contains(n))
        .ok_or_else(|| format!("Invalid params: count must be a whole number from 1 to {MAX_COUNT}"))?;
    let asked = arguments.get("resource").and_then(Value::as_str);
    let resource = Resource::ALL
        .into_iter()
        .find(|r| Some(r.name()) == asked)
        .ok_or_else(|| format!("Invalid params: resource must be one of {}", Resource::ALL.map(Resource::name).join(", ")))?;
    Ok((count as usize, resource))
}

fn call(readers: &dyn Readers, arguments: &Arguments) -> Result<Answer, String> {
    let (count, resource) = parse(arguments)?;
    let name = resource.name();
    let availability = readers.availability();
    let Some(measure) = resource.measure() else {
        // The sampler reads no process's network use: a ranking would only order zeros.
        let missing = unavailable(availability, SystemFacility::ProcessNetworkUsage)["unavailable"].take();
        let summary = format!("Network use per process is not available: {}", missing["reason"].as_str().unwrap_or_default());
        return Ok(Answer { structured: json!({"resource": name, "processes": [], "unavailable": missing}), summary });
    };
    let s = readers.snapshot();
    if !sampled(&s) {
        return Ok(Answer { structured: json!({"resource": name, "processes": not_sampled()}), summary: NOT_SAMPLED.to_string() });
    }
    let mut ranked: Vec<&ProcRow> = s.procs.iter().collect();
    // Busiest first; a tie goes to the lower PID, so the order is stable.
    ranked.sort_by(|a, b| (measure.key)(b).total_cmp(&(measure.key)(a)).then(a.pid.cmp(&b.pid)));
    ranked.truncate(count);
    let structured = json!({"resource": name, "processes": ranked.iter().map(|p| row(p, availability)).collect::<Vec<_>>()});
    let summary = if ranked.is_empty() {
        "No processes in the latest snapshot.".to_string()
    } else {
        let listed = ranked.iter().map(|p| format!("{} (PID {}) {}", p.name, p.pid, (measure.text)(p))).collect::<Vec<_>>();
        format!("Top {} of {} processes by {name}: {}.", ranked.len(), s.procs.len(), listed.join(", "))
    };
    Ok(Answer { structured, summary })
}

#[cfg(test)]
mod tests {
    use crate::mcp::processes::tests::{busy_pc, call};
    use crate::mcp::tests::{code, exchange_with};
    use serde_json::{json, Value};

    /// The PIDs of the top processes for these arguments.
    fn top(arguments: Value) -> Vec<u64> {
        let result = call(&busy_pc(), "top_processes", arguments);
        result["structuredContent"]["processes"].as_array().expect("a list of processes").iter().map(|r| r["pid"].as_u64().unwrap()).collect()
    }

    #[test]
    fn top_processes_sorts_by_the_chosen_resource_and_keeps_the_top_n() {
        assert_eq!(top(json!({"count": 2, "resource": "cpu"})), vec![101, 303]);
        assert_eq!(top(json!({"count": 3, "resource": "memory"})), vec![202, 101, 303]);
        assert_eq!(top(json!({"count": 2, "resource": "disk"})), vec![303, 202], "read plus write");
        assert_eq!(top(json!({"count": 10, "resource": "cpu"})), vec![101, 303, 202, 404], "N above the count gives every process");
    }

    #[test]
    fn top_processes_rows_carry_the_same_fields_as_processes() {
        let all = call(&busy_pc(), "processes", json!({}));
        let result = call(&busy_pc(), "top_processes", json!({"count": 1, "resource": "memory"}));
        assert_eq!(result["structuredContent"]["processes"][0], all["structuredContent"]["processes"][1]);
        assert_eq!(result["structuredContent"]["resource"], "memory");
        assert_eq!(result["content"][0]["text"], "Top 1 of 4 processes by memory: postgres (PID 202) 2.0 GB.");
    }

    #[test]
    fn top_processes_by_network_says_the_figure_is_unavailable_instead_of_ranking_zeros() {
        let result = call(&busy_pc(), "top_processes", json!({"count": 3, "resource": "network"}));
        let s = &result["structuredContent"];
        assert_eq!(s["processes"], json!([]), "no ranking on a figure the app cannot read");
        assert_eq!(s["unavailable"]["facility"], "process_network_usage", "{s}");
        assert!(result["content"][0]["text"].as_str().unwrap().contains("not available"), "{result}");
    }

    #[test]
    fn an_invalid_count_or_resource_is_invalid_params() {
        let bad = [
            json!({"count": 0, "resource": "cpu"}),
            json!({"count": -1, "resource": "cpu"}),
            json!({"count": 2.5, "resource": "cpu"}),
            json!({"count": "3", "resource": "cpu"}),
            json!({"count": 101, "resource": "cpu"}),
            json!({"resource": "cpu"}),
            json!({"count": 3, "resource": "gpu"}),
            json!({"count": 3}),
            json!({"count": 3, "resource": "cpu", "sort": "asc"}),
        ];
        let messages: Vec<Value> = bad.iter().enumerate().map(|(i, a)| json!({"jsonrpc": "2.0", "id": i, "method": "tools/call", "params": {"name": "top_processes", "arguments": a}})).collect();
        let replies = exchange_with(&busy_pc(), &messages);
        assert_eq!(replies.iter().map(code).collect::<Vec<_>>(), vec![-32602; bad.len()], "{replies:?}");
    }

    #[test]
    fn the_input_schema_names_count_and_the_four_resources() {
        let schema = (super::TOOL.input_schema)();
        assert_eq!(schema["properties"]["resource"]["enum"], json!(["cpu", "memory", "disk", "network"]));
        assert_eq!(schema["properties"]["count"]["type"], "integer");
        assert_eq!(schema["required"], json!(["count", "resource"]));
    }
}
