//! The `startup_apps` tool: every startup entry with its state and source,
//! read from the same system lists the Startup apps page reads. It never
//! enables or disables an entry.

use super::{expect_no_arguments, list_read, list_unavailable, no_arguments_schema, unavailable, Answer, Arguments, Readers, Tool};
use crate::availability::SystemFacility;
use serde_json::json;

pub const TOOL: Tool = Tool {
    name: "startup_apps",
    description: "The apps that start with the system, as the Startup apps page lists them: name, state (enabled or disabled) and source (where the entry lives). Read-only: it cannot enable or disable an entry. A list the system cannot give is an object {\"unavailable\": {\"facility\", \"reason\"}} instead of a list.",
    input_schema: no_arguments_schema,
    call,
};

fn call(readers: &dyn Readers, arguments: &Arguments) -> Result<Answer, String> {
    expect_no_arguments(arguments)?;
    let availability = readers.availability();
    // A system without startup entries is not read, as on the page.
    if !availability.is_available(SystemFacility::StartupEntries) {
        return Ok(list_unavailable(KEY, "Startup apps", unavailable(availability, SystemFacility::StartupEntries)));
    }
    let list = readers.system_lists().list_startup();
    let state = |enabled: bool| if enabled { "Enabled" } else { "Disabled" };
    // Name, state and source only: an entry's command line can carry paths
    // and arguments the user never meant to share (US17).
    let entries = list.rows.iter().map(|r| json!({"name": r.name, "state": state(r.enabled), "source": r.location})).collect::<Vec<_>>();
    let enabled = list.rows.iter().filter(|r| r.enabled).count();
    let summary = format!("{} startup apps: {enabled} enabled, {} disabled.", list.rows.len(), list.rows.len() - enabled);
    Ok(list_read(KEY, entries, &list.notices, summary))
}

/// Where the answer puts the list.
const KEY: &str = "startup_apps";

#[cfg(test)]
mod tests {
    use crate::availability::{Availability, SystemFacility};
    use crate::mcp::tests::{code, exchange_with, readers, Fixed};
    use crate::system_lists::StartupRow;
    use serde_json::{json, Value};

    /// Readers whose system lists two startup apps: one enabled, one turned off.
    fn two_entries() -> Fixed {
        let readers = readers();
        readers.lists.script_startup(vec![
            StartupRow { id: "hkcu-run:Dropbox".into(), name: "Dropbox".into(), command: "C:\\Dropbox\\Dropbox.exe /home".into(), location: "HKCU\\Run".into(), enabled: true, ..Default::default() },
            StartupRow { id: "folder:Teams".into(), name: "Teams".into(), command: "Teams.exe".into(), location: "Startup folder".into(), enabled: false, ..Default::default() },
        ]);
        readers
    }

    /// The `tools/call` result of the startup apps tool over these readers.
    fn startup_apps(readers: &Fixed) -> Value {
        let replies = exchange_with(readers, &[json!({"jsonrpc": "2.0", "id": 11, "method": "tools/call", "params": {"name": "startup_apps", "arguments": {}}})]);
        assert_eq!(replies[0]["id"], 11);
        replies[0]["result"].clone()
    }

    #[test]
    fn the_startup_apps_tool_gives_each_entry_with_its_state_and_source() {
        let result = startup_apps(&two_entries());
        let s = &result["structuredContent"];
        assert_eq!(
            s["startup_apps"],
            json!([
                {"name": "Dropbox", "state": "Enabled", "source": "HKCU\\Run"},
                {"name": "Teams", "state": "Disabled", "source": "Startup folder"},
            ])
        );
        assert_eq!(s["notices"], json!([]));
        assert_eq!(result["isError"], false);
        assert_eq!(result["content"][0]["text"], "2 startup apps: 1 enabled, 1 disabled.");
    }

    #[test]
    fn the_startup_apps_tool_passes_on_the_notice_of_a_location_that_could_not_be_read() {
        let readers = two_entries();
        readers.lists.script_startup_notices(vec!["Task Scheduler: access denied".into()]);
        let result = startup_apps(&readers);
        assert_eq!(result["structuredContent"]["notices"], json!(["Task Scheduler: access denied"]));
        assert!(result["content"][0]["text"].as_str().unwrap().contains("Task Scheduler: access denied"), "{result}");
    }

    #[test]
    fn a_startup_list_the_system_cannot_give_is_unavailable_with_its_facility() {
        let without = Fixed { availability: Availability::everything_without(&[SystemFacility::StartupEntries]), ..two_entries() };
        let result = startup_apps(&without);
        let list = &result["structuredContent"]["startup_apps"];
        assert_eq!(list["unavailable"]["facility"], "startup_entries", "{list}");
        assert_eq!(list["unavailable"]["reason"].as_str(), without.availability.unavailable_text(SystemFacility::StartupEntries).as_deref());
        assert_eq!(without.lists.startup_reads(), 0, "a facility the system lacks is not read");
        assert!(result["content"][0]["text"].as_str().unwrap().starts_with("Startup apps are not available"), "{result}");
    }

    #[test]
    fn the_startup_apps_tool_takes_no_argument_and_never_changes_an_entry() {
        let readers = two_entries();
        let replies = exchange_with(&readers, &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "startup_apps", "arguments": {"id": "folder:Teams", "enable": true}}})]);
        assert_eq!(code(&replies[0]), -32602);
        startup_apps(&readers);
        assert!(readers.lists.startup_requests().is_empty(), "no startup entry was changed");
    }
}
