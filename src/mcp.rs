//! The MCP server: a JSON-RPC 2.0 loop over any reader and writer pair,
//! one message per line, answering MCP `initialize`, `tools/list` and
//! `tools/call` with read-only tools.

use crate::availability::{Availability, SystemFacility};
use crate::sampler::Snapshot;
use crate::system_lists::SystemLists;
use serde_json::{json, Map, Value};
use std::io::{self, BufRead, Write};

/// The MCP protocol versions this server speaks, newest first.
const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// What the tools read: the same readers the pages use. The app gives the
/// live ones; tests give fixed ones, so every reply is deterministic.
pub trait Readers {
    /// The sampler's latest snapshot.
    fn snapshot(&self) -> Snapshot;
    /// The system facilities this system has.
    fn availability(&self) -> Availability;
    /// System Info's facts for the snapshot, as its page shows them
    /// ([`crate::page_system::facts`]).
    fn system_facts(&self, snapshot: &Snapshot) -> Vec<(&'static str, String)>;
    /// The system lists behind the Services and Startup apps pages. Tools
    /// only read them, never control a service or a startup entry.
    fn system_lists(&self) -> &dyn SystemLists;
    /// App history's totals, as its page has them ([`crate::app_history`]).
    fn app_history(&self) -> app_history::Totals;
}

mod app_history;
mod performance_snapshot;
mod processes;
mod services;
mod startup_apps;
mod system_summary;
mod top_processes;

pub mod endpoint;
pub mod live;

/// The arguments of a `tools/call`, by name.
pub type Arguments = Map<String, Value>;

/// A read-only tool: its name, what it answers, the arguments it takes and
/// how it answers. A tool only reads; adding one is a module with its
/// `TOOL` and one entry in [`TOOLS`].
pub struct Tool {
    /// The name AI clients call it by: part of the contract, never renamed.
    pub name: &'static str,
    /// What it answers, for the AI client.
    pub description: &'static str,
    /// The JSON schema of its arguments.
    pub input_schema: fn() -> Value,
    /// Its answer from the readers and the arguments, or why the arguments
    /// are invalid.
    pub call: fn(&dyn Readers, &Arguments) -> Result<Answer, String>,
}

/// What a tool answers: the figures as JSON and a short text summary of them.
pub struct Answer {
    pub structured: Value,
    pub summary: String,
}

/// Every tool the server offers, in list order: the read-only set.
const TOOLS: &[Tool] = &[system_summary::TOOL, services::TOOL, startup_apps::TOOL, processes::TOOL, top_processes::TOOL, performance_snapshot::TOOL, app_history::TOOL];

/// The input schema of a tool that takes no arguments.
pub fn no_arguments_schema() -> Value {
    json!({"type": "object", "properties": {}, "additionalProperties": false})
}

/// Refuses any argument, for a tool that takes none.
pub fn expect_no_arguments(arguments: &Arguments) -> Result<(), String> {
    match arguments.keys().next() {
        Some(name) => Err(format!("Invalid params: this tool takes no argument, got {name:?}")),
        None => Ok(()),
    }
}

/// The name AI clients read a system facility by: part of the contract,
/// never renamed, and never the enum's own name, which may change.
pub fn facility_name(facility: SystemFacility) -> &'static str {
    use SystemFacility::*;
    match facility {
        Winget => "winget",
        Homebrew => "homebrew",
        Flatpak => "flatpak",
        ProgramLaunch => "program_launch",
        Elevation => "elevation",
        Notifications => "notifications",
        ServiceListing => "service_listing",
        ServiceControl => "service_control",
        ProcessControl => "process_control",
        ProcessEfficiency => "process_efficiency",
        ProcessAffinity => "process_affinity",
        ProcessFileActivity => "process_file_activity",
        ProcessWaitChain => "process_wait_chain",
        ProcessUacVirtualization => "process_uac_virtualization",
        ProcessDump => "process_dump",
        ProcessGpuUsage => "process_gpu_usage",
        GpuUsage => "gpu_usage",
        ProcessNetworkUsage => "process_network_usage",
        ProcessHandleCounts => "process_handle_counts",
        ProcessArchitecture => "process_architecture",
        FileSignatures => "file_signatures",
        MicrosoftSignatures => "microsoft_signatures",
        FileVersionInfo => "file_version_info",
        StartupEntries => "startup_entries",
        ScheduledTasks => "scheduled_tasks",
        PowerOptionsPanel => "power_options_panel",
        DriverStore => "driver_store",
        FilterDrivers => "filter_drivers",
        UninstallRegistry => "uninstall_registry",
        OpenHandles => "open_handles",
        ProcessRegistryKeys => "process_registry_keys",
        MachineInformation => "machine_information",
        MoveToTrash => "move_to_trash",
        CpuClocks => "cpu_clocks",
        CommitCharge => "commit_charge",
        CpuPower => "cpu_power",
        FirmwareDetails => "firmware_details",
        VendorLibraries => "vendor_libraries",
        DiskCounters => "disk_counters",
        GraphicsAdapters => "graphics_adapters",
    }
}

/// A figure the system cannot give, in place of its value: the system
/// facility behind it and why it is missing. Never reported as zero.
pub fn unavailable(availability: Availability, facility: SystemFacility) -> Value {
    let reason = availability.unavailable_text(facility).unwrap_or_else(crate::availability::not_read_on_this_system);
    unavailable_because(facility, &reason)
}

/// [`unavailable`] with the reason a reader gave (a list that failed to read).
pub fn unavailable_because(facility: SystemFacility, reason: &str) -> Value {
    json!({"unavailable": {"facility": facility_name(facility), "reason": reason}})
}

/// Why a figure from the sampler is missing before its first sample.
pub const NOT_SAMPLED: &str = "Not sampled yet: the app has not taken its first sample.";

/// A figure from the sampler before its first sample, in place of its
/// value: unavailable with no system facility missing. Never reported as
/// zero.
pub fn not_sampled() -> Value {
    json!({"unavailable": {"reason": NOT_SAMPLED}})
}

/// Whether the snapshot is a sample: the sampler numbers them from 1, and
/// the snapshot before the first is the empty default.
pub fn sampled(snapshot: &Snapshot) -> bool {
    snapshot.seq > 0
}

/// The figure the sampler gives, or [`not_sampled`] before its first sample.
pub fn sampled_figure<T: Into<Value>>(snapshot: &Snapshot, value: T) -> Value {
    if sampled(snapshot) {
        value.into()
    } else {
        not_sampled()
    }
}

/// A system list (services, startup apps) the system cannot give: `missing`
/// under `key`, no notices, and a text that says why.
pub fn list_unavailable(key: &str, what: &str, missing: Value) -> Answer {
    let summary = format!("{what} are not available: {}", missing["unavailable"]["reason"].as_str().unwrap_or_default());
    Answer { structured: json!({key: missing, "notices": []}), summary }
}

/// A system list as read: its rows under `key` and the sources it could not
/// read as notices, each named in the text after `summary`.
pub fn list_read(key: &str, rows: Vec<Value>, notices: &[String], mut summary: String) -> Answer {
    for notice in notices {
        summary += &format!(" Not read: {notice}.");
    }
    Answer { structured: json!({key: rows, "notices": notices}), summary }
}

/// The figure when the system gives it, else [`unavailable`].
pub fn figure<T: Into<Value>>(value: Option<T>, availability: Availability, facility: SystemFacility) -> Value {
    match value {
        Some(v) if availability.is_available(facility) => v.into(),
        _ => unavailable(availability, facility),
    }
}

/// A JSON-RPC error: its code and message.
struct RpcError {
    code: i64,
    message: String,
}

impl RpcError {
    fn parse_error(e: &serde_json::Error) -> Self {
        Self { code: -32700, message: format!("Parse error: {e}") }
    }

    fn invalid_request() -> Self {
        Self { code: -32600, message: "Invalid request: expected one JSON-RPC 2.0 request object".into() }
    }

    fn method_not_found(method: &str) -> Self {
        Self { code: -32601, message: format!("Method not found: {method}") }
    }

    fn invalid_params(message: impl Into<String>) -> Self {
        Self { code: -32602, message: message.into() }
    }
}

/// Answers every message read from `input` on `output` until `input` ends.
pub fn serve(input: impl BufRead, mut output: impl Write, readers: &dyn Readers) -> io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = answer(&line, readers) {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
    Ok(())
}

/// The reply to one line, or none for a notification (a request without an
/// id, which JSON-RPC never answers, not even with an error).
fn answer(line: &str, readers: &dyn Readers) -> Option<Value> {
    let message: Value = match serde_json::from_str(line) {
        Ok(message) => message,
        Err(e) => return Some(reply(Value::Null, Err(RpcError::parse_error(&e)))),
    };
    let id = message.get("id").cloned();
    // A batch (an array) is not part of MCP since 2025-06-18.
    let Some(request) = message.as_object().filter(|m| m.get("jsonrpc") == Some(&json!("2.0"))) else {
        return Some(reply(id.unwrap_or(Value::Null), Err(RpcError::invalid_request())));
    };
    let Some(method) = request.get("method").and_then(Value::as_str) else {
        return Some(reply(id.unwrap_or(Value::Null), Err(RpcError::invalid_request())));
    };
    let id = id?;
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    // A data feed for AI clients: English whatever the app's language, like
    // the system report (this thread only; the pages keep their language).
    Some(reply(id, crate::i18n::in_english(|| handle(method, &params, readers))))
}

/// The JSON-RPC reply that carries a result or an error.
fn reply(id: Value, outcome: Result<Value, RpcError>) -> Value {
    match outcome {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": e.code, "message": e.message}}),
    }
}

/// The result of one request.
fn handle(method: &str, params: &Value, readers: &dyn Readers) -> Result<Value, RpcError> {
    match method {
        "initialize" => Ok(initialize(params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": TOOLS.iter().map(listed).collect::<Vec<_>>()})),
        "tools/call" => call(params, readers),
        _ => Err(RpcError::method_not_found(method)),
    }
}

/// A tool as `tools/list` gives it, marked read-only for the client.
fn listed(tool: &Tool) -> Value {
    json!({
        "name": tool.name,
        "description": tool.description,
        "inputSchema": (tool.input_schema)(),
        "annotations": {"readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false},
    })
}

/// `tools/call`: the named tool's answer as structured JSON and a text
/// summary.
fn call(params: &Value, readers: &dyn Readers) -> Result<Value, RpcError> {
    let name = params.get("name").and_then(Value::as_str).ok_or_else(|| RpcError::invalid_params("Invalid params: expected the tool's name"))?;
    let tool = TOOLS.iter().find(|t| t.name == name).ok_or_else(|| RpcError::invalid_params(format!("Unknown tool: {name}")))?;
    let empty = Map::new();
    let arguments = match params.get("arguments") {
        None | Some(Value::Null) => &empty,
        Some(Value::Object(arguments)) => arguments,
        Some(_) => return Err(RpcError::invalid_params("Invalid params: the arguments must be an object")),
    };
    let answer = (tool.call)(readers, arguments).map_err(RpcError::invalid_params)?;
    Ok(json!({
        "content": [{"type": "text", "text": answer.summary}],
        "structuredContent": answer.structured,
        "isError": false,
    }))
}

/// The handshake: the version both sides speak, the server and what it offers.
fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = asked.filter(|v| PROTOCOL_VERSIONS.contains(v)).unwrap_or(PROTOCOL_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": {"tools": {"listChanged": false}},
        "serverInfo": {"name": env!("CARGO_PKG_NAME"), "version": env!("CARGO_PKG_VERSION")},
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::system_lists::fake::FakeSystem;
    use serde_json::{json, Value};
    use std::sync::Arc;

    /// Every tool the server offers, all of them read-only. A ticket that
    /// adds a read-only tool adds its name here; nothing that changes the
    /// system is ever listed.
    const READ_ONLY_TOOLS: &[&str] = &["system_summary", "services", "startup_apps", "processes", "top_processes", "performance_snapshot", "app_history"];

    /// Fixed readers: a snapshot, the facts System Info would show for it
    /// and the system facilities the test gives.
    pub(crate) struct Fixed {
        pub snapshot: Snapshot,
        pub availability: Availability,
        pub facts: Vec<(&'static str, String)>,
        /// The scripted system lists; the test keeps a clone to script and
        /// read what was asked of them.
        pub lists: Arc<FakeSystem>,
        pub history: app_history::Totals,
    }

    impl Readers for Fixed {
        fn snapshot(&self) -> Snapshot {
            self.snapshot.clone()
        }
        fn availability(&self) -> Availability {
            self.availability
        }
        fn system_facts(&self, _: &Snapshot) -> Vec<(&'static str, String)> {
            self.facts.clone()
        }
        fn system_lists(&self) -> &dyn SystemLists {
            self.lists.as_ref()
        }
        fn app_history(&self) -> app_history::Totals {
            self.history.clone()
        }
    }

    /// Readers with an empty snapshot and every system facility.
    pub(crate) fn readers() -> Fixed {
        Fixed { snapshot: Snapshot::default(), availability: Availability::everything(), facts: Vec::new(), lists: Arc::default(), history: Default::default() }
    }

    /// The replies the loop writes for these messages, one per line.
    fn exchange(messages: &[Value]) -> Vec<Value> {
        exchange_with(&readers(), messages)
    }

    /// The replies the loop writes for these messages over these readers.
    pub(crate) fn exchange_with(readers: &Fixed, messages: &[Value]) -> Vec<Value> {
        let input: String = messages.iter().map(|m| format!("{m}\n")).collect();
        let mut output = Vec::new();
        serve(input.as_bytes(), &mut output, readers).expect("the loop ends at the end of input");
        String::from_utf8(output).unwrap().lines().map(|l| serde_json::from_str(l).expect("each reply is one JSON line")).collect()
    }

    /// The JSON-RPC error code of a reply.
    pub(crate) fn code(reply: &Value) -> i64 {
        reply["error"]["code"].as_i64().unwrap_or_else(|| panic!("no error code in {reply}"))
    }

    #[test]
    fn every_system_facility_has_a_stable_snake_case_name_for_ai_clients() {
        let names: Vec<&str> = SystemFacility::ALL.iter().map(|f| facility_name(*f)).collect();
        assert_eq!(
            names,
            [
                "winget", "homebrew", "flatpak", "program_launch", "elevation", "notifications", "service_listing", "service_control",
                "process_control", "process_efficiency", "process_affinity", "process_file_activity", "process_wait_chain",
                "process_uac_virtualization", "process_dump", "process_gpu_usage", "gpu_usage", "process_network_usage",
                "process_handle_counts", "process_architecture", "file_signatures", "microsoft_signatures", "file_version_info",
                "startup_entries", "scheduled_tasks", "power_options_panel", "driver_store", "filter_drivers", "uninstall_registry", "open_handles",
                "process_registry_keys", "machine_information", "move_to_trash", "cpu_clocks", "commit_charge", "cpu_power",
                "firmware_details", "vendor_libraries", "disk_counters", "graphics_adapters",
            ]
        );
        let missing = unavailable(Availability::nothing(), SystemFacility::CpuClocks);
        assert_eq!(missing["unavailable"]["facility"], "cpu_clocks", "the shape carries the name: {missing}");
    }

    #[test]
    fn initialize_names_the_server_its_version_and_the_tools_capability() {
        let replies = exchange(&[json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}})]);
        assert_eq!(replies.len(), 1, "{replies:?}");
        let reply = &replies[0];
        assert_eq!(reply["jsonrpc"], "2.0");
        assert_eq!(reply["id"], 1);
        assert_eq!(reply["result"]["serverInfo"]["name"], "ultimate-pc-manager");
        assert_eq!(reply["result"]["serverInfo"]["version"], env!("CARGO_PKG_VERSION"), "the version Cargo.toml names");
        assert_eq!(reply["result"]["protocolVersion"], "2025-06-18");
        assert!(reply["result"]["capabilities"]["tools"].is_object(), "{reply}");
    }

    #[test]
    fn a_notification_gets_no_reply_and_the_loop_ends_with_its_input() {
        let replies = exchange(&[json!({"jsonrpc": "2.0", "method": "notifications/initialized"}), json!({"jsonrpc": "2.0", "id": 2, "method": "ping"})]);
        assert_eq!(replies, vec![json!({"jsonrpc": "2.0", "id": 2, "result": {}})]);
    }

    #[test]
    fn an_unknown_method_is_method_not_found() {
        let replies = exchange(&[json!({"jsonrpc": "2.0", "id": "a", "method": "resources/list"})]);
        assert_eq!(code(&replies[0]), -32601);
        assert_eq!(replies[0]["id"], "a");
    }

    #[test]
    fn malformed_json_is_a_parse_error_with_no_id_and_the_loop_goes_on() {
        let mut output = Vec::new();
        serve("{\"jsonrpc\": \"2.0\", \"id\": 1,\n{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}\n".as_bytes(), &mut output, &readers()).unwrap();
        let replies: Vec<Value> = String::from_utf8(output).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(code(&replies[0]), -32700);
        assert_eq!(replies[0]["id"], Value::Null);
        assert_eq!(replies[1]["id"], 3, "the next message is still answered");
    }

    #[test]
    fn a_message_that_is_not_a_request_is_an_invalid_request() {
        let replies = exchange(&[json!({"jsonrpc": "1.0", "id": 4, "method": "ping"}), json!({"jsonrpc": "2.0", "id": 5}), json!([1, 2])]);
        assert_eq!(replies.iter().map(code).collect::<Vec<_>>(), vec![-32600, -32600, -32600]);
        assert_eq!(replies[0]["id"], 4);
    }

    #[test]
    fn the_tool_list_has_only_the_read_only_set_each_with_an_input_schema() {
        let replies = exchange(&[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})]);
        let tools = replies[0]["result"]["tools"].as_array().expect("a list of tools").clone();
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().expect("a name")).collect();
        assert_eq!(names, READ_ONLY_TOOLS, "only the read-only set is offered");
        for tool in &tools {
            assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
            assert!(tool["description"].as_str().is_some_and(|d| !d.is_empty()), "{tool}");
            assert_eq!(tool["annotations"]["readOnlyHint"], true, "{tool}");
            assert_eq!(tool["annotations"]["destructiveHint"], false, "{tool}");
        }
    }

    #[test]
    fn an_unknown_tool_and_invalid_params_are_invalid_params() {
        let replies = exchange(&[
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "end_process", "arguments": {"pid": 4}}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {}}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "system_summary", "arguments": [1]}}),
        ]);
        assert_eq!(replies.iter().map(code).collect::<Vec<_>>(), vec![-32602, -32602, -32602]);
        assert!(replies[0]["error"]["message"].as_str().unwrap().contains("end_process"), "{}", replies[0]);
    }

    #[test]
    fn every_tool_answers_in_english_whatever_the_app_s_language() {
        let mut fixed = readers();
        fixed.availability = Availability::nothing();
        fixed.snapshot = Snapshot { seq: 1, mem_total: 8 << 30, mem_used: 3 << 30, uptime: 93_784, ..Default::default() };
        fixed.facts = vec![("Computer name", "workstation".into()), ("Cores", "8".into())];
        fixed.history = app_history::Totals {
            programs: vec![crate::app_history::ProgramUsage { name: "firefox".into(), cpu_seconds: 3_725.4, disk_bytes: 12.5 * 1024.0 * 1024.0 }],
            counted_for: std::time::Duration::from_secs(754),
        };
        let calls: Vec<Value> =
            READ_ONLY_TOOLS.iter().enumerate().map(|(i, name)| json!({"jsonrpc": "2.0", "id": i, "method": "tools/call", "params": {"name": name}})).collect();
        let english = exchange_with(&fixed, &calls);
        crate::i18n::apply_choice("it");
        let shown_in_italian = crate::page_history::history_headline(12);
        let italian = exchange_with(&fixed, &calls);
        crate::i18n::apply_choice("");
        assert_ne!(shown_in_italian, crate::page_history::history_headline(12), "the pages follow the language");
        assert_eq!(italian, english, "the tools do not");
        let history = english.iter().find(|r| r["result"]["structuredContent"]["since"].is_string()).expect("app_history answered");
        assert_eq!(history["result"]["structuredContent"]["since"], "Resource usage since 12 minutes ago", "{history}");
        assert_eq!(history["result"]["structuredContent"]["programs"][0]["disk_traffic"], "12.5 MB", "{history}");
    }
}
