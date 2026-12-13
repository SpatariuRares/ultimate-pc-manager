//! The `app_history` tool: the CPU time and disk traffic each program used,
//! from the running app's App history totals, and since when they count.

use super::{Answer, Arguments, Readers, Tool};
use crate::app_history::ProgramUsage;
use crate::page_history::{cpu_time, disk_traffic, history_headline, listed};
use serde_json::{json, Value};
use std::time::Duration;

pub const TOOL: Tool = Tool {
    name: "app_history",
    description: "The CPU time and disk traffic (read + write) each program used while this app was open, as its App history page shows them, and since when they count (app start or the last Delete usage history). Optionally only the top N, by CPU time (the default) or by disk traffic.",
    input_schema,
    call,
};

/// The most programs the text summary names; the JSON has every one asked.
const SUMMARY_PROGRAMS: usize = 5;

/// App history's totals as its page has them: every program counted and
/// how long ago the counting started (app start or the last Delete usage
/// history).
#[derive(Clone, Debug, Default)]
pub struct Totals {
    pub programs: Vec<ProgramUsage>,
    pub counted_for: Duration,
}

fn input_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "top": {"type": "integer", "minimum": 1, "description": "Only the first N programs in the chosen order."},
            "sort_by": {"type": "string", "enum": ["cpu", "disk"], "default": "cpu", "description": "Most CPU time first (cpu) or most disk traffic first (disk)."},
        },
        "additionalProperties": false,
    })
}

/// The order asked for: most CPU time or most disk traffic first.
#[derive(Clone, Copy, PartialEq)]
enum SortBy {
    Cpu,
    Disk,
}

fn call(readers: &dyn Readers, arguments: &Arguments) -> Result<Answer, String> {
    let mut top = None;
    let mut sort_by = SortBy::Cpu;
    for (name, value) in arguments {
        match name.as_str() {
            "top" => top = Some(value.as_u64().filter(|n| *n >= 1).ok_or("Invalid params: top must be a whole number of at least 1")? as usize),
            "sort_by" => {
                sort_by = match value.as_str() {
                    Some("cpu") => SortBy::Cpu,
                    Some("disk") => SortBy::Disk,
                    _ => return Err("Invalid params: sort_by must be \"cpu\" or \"disk\"".into()),
                }
            }
            other => return Err(format!("Invalid params: unknown argument {other:?}")),
        }
    }
    let totals = readers.app_history();
    // The rows the page lists, which come most CPU time first.
    let mut rows = listed(totals.programs);
    if sort_by == SortBy::Disk {
        rows.sort_by(|a, b| b.disk_bytes.total_cmp(&a.disk_bytes));
    }
    let count = rows.len();
    if let Some(n) = top {
        rows.truncate(n);
    }
    let since = history_headline(totals.counted_for.as_secs() / 60);
    let structured = json!({
        "since": since,
        "since_seconds_ago": totals.counted_for.as_secs(),
        "sort_by": if sort_by == SortBy::Cpu { "cpu" } else { "disk" },
        "program_count": count,
        "programs": rows.iter().map(|r| json!({
            "name": r.name,
            "cpu_seconds": r.cpu_seconds,
            "cpu_time": cpu_time(r.cpu_seconds),
            "disk_bytes": r.disk_bytes as u64,
            "disk_traffic": disk_traffic(r.disk_bytes),
        })).collect::<Vec<_>>(),
    });
    Ok(Answer { summary: summary(&since, &rows, count, sort_by), structured })
}

/// "Resource usage since 12 minutes ago. Top 2 of 3 programs by CPU time:
/// firefox (CPU time 1:02:05, disk 12.0 MB), ...", naming at most
/// [`SUMMARY_PROGRAMS`] and leaving out a figure the page leaves blank.
fn summary(since: &str, rows: &[ProgramUsage], count: usize, sort_by: SortBy) -> String {
    if rows.is_empty() {
        return format!("{since}. No program has used CPU time or disk yet.");
    }
    let named = &rows[..rows.len().min(SUMMARY_PROGRAMS)];
    let order = if sort_by == SortBy::Cpu { "CPU time" } else { "disk traffic" };
    let noun = if count == 1 { "program" } else { "programs" };
    let heading = if named.len() < count { format!("Top {} of {count} {noun}", named.len()) } else { format!("{count} {noun}") };
    let programs = named
        .iter()
        .map(|r| {
            let figures: Vec<String> = [("CPU time", cpu_time(r.cpu_seconds)), ("disk", disk_traffic(r.disk_bytes))]
                .into_iter()
                .filter(|(_, v)| !v.is_empty())
                .map(|(k, v)| format!("{k} {v}"))
                .collect();
            format!("{} ({})", r.name, figures.join(", "))
        })
        .collect::<Vec<_>>();
    format!("{since}. {heading} by {order}: {}.", programs.join(", "))
}

#[cfg(test)]
mod tests {
    use super::Totals;
    use crate::app_history::ProgramUsage;
    use crate::mcp::tests::{code, exchange_with, readers, Fixed};
    use serde_json::{json, Value};
    use std::time::Duration;

    const MB: f64 = 1024.0 * 1024.0;

    fn program(name: &str, cpu_seconds: f64, disk_bytes: f64) -> ProgramUsage {
        ProgramUsage { name: name.into(), cpu_seconds, disk_bytes }
    }

    /// Fixed App history totals, 12 minutes 34 seconds after they started:
    /// most CPU time first, as the totals give them.
    fn counted() -> Fixed {
        Fixed {
            history: Totals {
                programs: vec![
                    program("firefox", 3_725.4, 12.0 * MB),
                    program("code", 65.0, 300.0 * MB),
                    program("backupd", 0.5, 2_048.0 * MB),
                    program("idle", 0.0, 0.0),
                ],
                counted_for: Duration::from_secs(754),
            },
            ..readers()
        }
    }

    /// The `tools/call` result of the app history over these readers.
    fn history(readers: &Fixed, arguments: Value) -> Value {
        let replies = exchange_with(readers, &[json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": "app_history", "arguments": arguments}})]);
        assert_eq!(replies[0]["id"], 9);
        replies[0]["result"].clone()
    }

    #[test]
    fn the_app_history_gives_each_program_s_totals_and_since_when_as_json() {
        let result = history(&counted(), json!({}));
        let s = &result["structuredContent"];
        assert_eq!(s["since_seconds_ago"], 754);
        assert_eq!(s["since"], "Resource usage since 12 minutes ago");
        assert_eq!(s["sort_by"], "cpu");
        assert_eq!(
            s["programs"],
            json!([
                {"name": "firefox", "cpu_seconds": 3_725.4, "cpu_time": "1:02:05", "disk_bytes": 12_582_912, "disk_traffic": "12.0 MB"},
                {"name": "code", "cpu_seconds": 65.0, "cpu_time": "0:01:05", "disk_bytes": 314_572_800, "disk_traffic": "300.0 MB"},
                {"name": "backupd", "cpu_seconds": 0.5, "cpu_time": "< 0:00:01", "disk_bytes": 2_147_483_648_u64, "disk_traffic": "2.0 GB"},
            ]),
            "the rows the App history page lists, with its figures: a program that used nothing is left out"
        );
        assert_eq!(s["program_count"], 3);
        assert_eq!(result["isError"], false);
    }

    #[test]
    fn the_app_history_has_a_short_text_summary_of_the_same_figures() {
        let result = history(&counted(), json!({"top": 2}));
        assert_eq!(result["content"][0]["type"], "text");
        assert_eq!(
            result["content"][0]["text"],
            "Resource usage since 12 minutes ago. Top 2 of 3 programs by CPU time: firefox (CPU time 1:02:05, disk 12.0 MB), code (CPU time 0:01:05, disk 300.0 MB)."
        );
    }

    #[test]
    fn top_n_keeps_the_first_n_and_sort_by_disk_puts_the_most_disk_traffic_first() {
        let result = history(&counted(), json!({"top": 2, "sort_by": "disk"}));
        let s = &result["structuredContent"];
        let names: Vec<&str> = s["programs"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["backupd", "code"]);
        assert_eq!(s["sort_by"], "disk");
        assert_eq!(s["program_count"], 3, "how many programs there are, not how many are shown");
        assert!(result["content"][0]["text"].as_str().unwrap().contains("Top 2 of 3 programs by disk traffic: backupd"), "{result}");
    }

    #[test]
    fn an_empty_history_says_since_when_and_has_no_programs() {
        let result = history(&readers(), json!({}));
        assert_eq!(result["structuredContent"]["since"], "Resource usage since just now");
        assert_eq!(result["structuredContent"]["programs"], json!([]));
        assert_eq!(result["content"][0]["text"], "Resource usage since just now. No program has used CPU time or disk yet.");
    }

    #[test]
    fn a_bad_top_or_sort_by_is_invalid_params() {
        let replies = exchange_with(
            &counted(),
            &[
                json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "app_history", "arguments": {"top": 0}}}),
                json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "app_history", "arguments": {"top": "5"}}}),
                json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "app_history", "arguments": {"sort_by": "memory"}}}),
                json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "app_history", "arguments": {"pid": 4}}}),
            ],
        );
        assert_eq!(replies.iter().map(code).collect::<Vec<_>>(), vec![-32602; 4]);
    }

    #[test]
    fn the_input_schema_offers_top_and_sort_by() {
        let replies = exchange_with(&readers(), &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})]);
        let tool = replies[0]["result"]["tools"].as_array().unwrap().iter().find(|t| t["name"] == "app_history").expect("listed").clone();
        assert_eq!(tool["inputSchema"]["properties"]["top"]["type"], "integer");
        assert_eq!(tool["inputSchema"]["properties"]["sort_by"]["enum"], json!(["cpu", "disk"]));
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    }
}
