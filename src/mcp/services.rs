//! The `services` tool: every service with its state and start type, read
//! from the same system lists the Services page reads. It never starts,
//! stops or changes a service.

use super::{expect_no_arguments, no_arguments_schema, unavailable, Answer, Arguments, Readers, Tool};
use crate::availability::SystemFacility;
use serde_json::json;

pub const TOOL: Tool = Tool {
    name: "services",
    description: "The services the system runs, as the Services page lists them: name, display name, state, start type, the service manager and scope it belongs to. Read-only: it cannot start, stop or change a service. A list the system cannot give is an object {\"unavailable\": {\"facility\", \"reason\"}} instead of a list.",
    input_schema: no_arguments_schema,
    call,
};

fn call(readers: &dyn Readers, arguments: &Arguments) -> Result<Answer, String> {
    expect_no_arguments(arguments)?;
    let availability = readers.availability();
    // A system that cannot list its services is not read, as on the page.
    if !availability.is_available(SystemFacility::ServiceListing) {
        let structured = json!({"services": unavailable(availability, SystemFacility::ServiceListing), "notices": []});
        let reason = availability.unavailable_text(SystemFacility::ServiceListing).unwrap_or_default();
        return Ok(Answer { structured, summary: format!("Services are not available: {reason}") });
    }
    let list = match readers.system_lists().list_services() {
        Ok(list) => list,
        Err(reason) => {
            let structured = json!({"services": {"unavailable": {"facility": format!("{:?}", SystemFacility::ServiceListing), "reason": reason}}, "notices": []});
            return Ok(Answer { structured, summary: format!("Services are not available: {reason}") });
        }
    };
    let services = list
        .rows
        .iter()
        .map(|r| json!({"name": r.name, "display_name": r.display, "state": r.status, "start_type": r.start_type, "source": r.source, "scope": r.scope}))
        .collect::<Vec<_>>();
    let running = list.rows.iter().filter(|r| r.status.eq_ignore_ascii_case("running")).count();
    let mut summary = format!("{} services: {running} running, {} stopped or in another state.", list.rows.len(), list.rows.len() - running);
    for notice in &list.notices {
        summary += &format!(" Not read: {notice}.");
    }
    Ok(Answer { structured: json!({"services": services, "notices": list.notices}), summary })
}

#[cfg(test)]
mod tests {
    use crate::availability::{Availability, SystemFacility};
    use crate::mcp::tests::{code, exchange_with, readers, Fixed};
    use crate::system_lists::ServiceRow;
    use serde_json::{json, Value};

    /// Readers whose system lists two services: one running at boot, one
    /// stopped and started by hand.
    fn two_services() -> Fixed {
        let readers = readers();
        readers.lists.script_services(vec![
            ServiceRow { name: "sshd".into(), display: "OpenSSH server".into(), pid: 812, status: "Running".into(), start_type: "Automatic".into(), source: "systemd".into(), scope: "System".into(), ..Default::default() },
            ServiceRow { name: "cups".into(), display: "CUPS printing".into(), status: "Stopped".into(), start_type: "Manual".into(), source: "systemd".into(), scope: "System".into(), ..Default::default() },
        ]);
        readers
    }

    /// The `tools/call` result of the services tool over these readers.
    fn services(readers: &Fixed) -> Value {
        let replies = exchange_with(readers, &[json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": "services", "arguments": {}}})]);
        assert_eq!(replies[0]["id"], 9);
        replies[0]["result"].clone()
    }

    #[test]
    fn the_services_tool_gives_each_service_with_its_state_and_start_type() {
        let result = services(&two_services());
        let s = &result["structuredContent"];
        assert_eq!(
            s["services"],
            json!([
                {"name": "sshd", "display_name": "OpenSSH server", "state": "Running", "start_type": "Automatic", "source": "systemd", "scope": "System"},
                {"name": "cups", "display_name": "CUPS printing", "state": "Stopped", "start_type": "Manual", "source": "systemd", "scope": "System"},
            ])
        );
        assert_eq!(s["notices"], json!([]));
        assert_eq!(result["isError"], false);
        assert_eq!(result["content"][0]["type"], "text");
        assert_eq!(result["content"][0]["text"], "2 services: 1 running, 1 stopped or in another state.");
    }

    #[test]
    fn the_services_tool_passes_on_the_notice_of_a_source_that_could_not_be_read() {
        let readers = two_services();
        readers.lists.script_service_notices(vec!["User services: the user manager is not running".into()]);
        let result = services(&readers);
        assert_eq!(result["structuredContent"]["notices"], json!(["User services: the user manager is not running"]));
        assert!(result["content"][0]["text"].as_str().unwrap().contains("the user manager is not running"), "{result}");
    }

    #[test]
    fn a_services_list_the_system_cannot_give_is_unavailable_with_its_facility() {
        let without = Fixed { availability: Availability::everything_without(&[SystemFacility::ServiceListing]), ..two_services() };
        let result = services(&without);
        let list = &result["structuredContent"]["services"];
        assert_eq!(list["unavailable"]["facility"], "ServiceListing", "{list}");
        assert_eq!(list["unavailable"]["reason"].as_str(), without.availability.unavailable_text(SystemFacility::ServiceListing).as_deref());
        assert_eq!(without.lists.service_reads(), 0, "a facility the system lacks is not read");

        let failing = two_services();
        failing.lists.fail_services("Access denied");
        let result = services(&failing);
        assert_eq!(result["structuredContent"]["services"], json!({"unavailable": {"facility": "ServiceListing", "reason": "Access denied"}}));
        assert_eq!(result["content"][0]["text"], "Services are not available: Access denied");
    }

    #[test]
    fn the_services_tool_takes_no_argument_and_never_controls_a_service() {
        let readers = two_services();
        let replies = exchange_with(&readers, &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "services", "arguments": {"name": "sshd", "action": "stop"}}})]);
        assert_eq!(code(&replies[0]), -32602);
        services(&readers);
        assert!(readers.lists.service_requests().is_empty(), "no service was controlled");
    }
}
