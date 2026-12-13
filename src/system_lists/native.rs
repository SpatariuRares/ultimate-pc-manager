//! The Windows adapter: the Service Control Manager and the startup
//! locations, through the per-concern modules (`crate::services`, `crate::startup_entries`).

use super::{ScheduledList, ScheduledRow, ServiceKey, ServiceList, StartupList, StartupRow, SystemLists, STARTUP_GONE};

/// The machine this app runs on.
pub struct NativeSystem;

impl SystemLists for NativeSystem {
    fn list_services(&self) -> Result<ServiceList, String> {
        crate::services::list_services_noticed().map(|(rows, notices)| ServiceList { rows, notices })
    }

    fn control_service(&self, service: &ServiceKey, action: &str) -> Result<(), String> {
        crate::services::control_service(service, action)
    }

    fn list_startup(&self) -> StartupList {
        let (entries, notices) = crate::startup_entries::list_startup_noticed();
        let rows = entries
            .into_iter()
            .map(|e| StartupRow { id: startup_id(&e), name: e.name, command: e.command, location: e.location, enabled: e.enabled, file: e.file })
            .collect();
        StartupList { rows, notices }
    }

    fn set_startup_enabled(&self, id: &str, enable: bool) -> Result<(), String> {
        // Read the entry again by its identity: where it lives (hive, key)
        // is Windows' business, not the page's.
        match crate::startup_entries::list_startup_noticed().0.iter().find(|e| startup_id(e) == id) {
            Some(entry) => crate::startup_entries::set_startup_enabled(entry, enable),
            None => Err(crate::i18n::t(STARTUP_GONE).into()),
        }
    }

    fn list_scheduled(&self) -> ScheduledList {
        let crate::scheduled_tasks::Read { tasks, notices, not_shown } = crate::scheduled_tasks::list_scheduled_noticed();
        let rows = tasks
            .into_iter()
            .map(|t| ScheduledRow {
                id: crate::scheduled_tasks::task_id(&t),
                view_only: crate::scheduled_tasks::view_only(&t).to_string(),
                name: t.name,
                starts: t.program,
                trigger: t.trigger,
                last_run: t.last_run,
                next_run: t.next_run,
                last_result: t.last_result,
                program_file: t.program_file,
                system: t.system,
                enabled: t.enabled,
                can_change: t.can_change,
                can_run: t.can_run,
            })
            .collect();
        ScheduledList { rows, notices, not_shown }
    }

    fn set_scheduled_enabled(&self, id: &str, enable: bool) -> Result<(), String> {
        crate::scheduled_tasks::set_scheduled_enabled(id, enable)
    }

    fn run_scheduled(&self, id: &str) -> Result<(), String> {
        crate::scheduled_tasks::run_scheduled(id)
    }
}

/// A startup entry's identity: its location with its name (registry) or its
/// file (Startup folder); an entry of a source: the source with its
/// name there.
fn startup_id(e: &crate::startup_entries::StartupEntry) -> String {
    if !e.source.is_empty() {
        return format!("{}|{}", e.source, e.key);
    }
    let key = if e.location == "Startup folder" { &e.command } else { &e.name };
    format!("{}|{key}", e.location)
}

#[cfg(test)]
mod tests {
    use super::startup_id;
    use crate::startup_entries::StartupEntry;

    #[test]
    fn a_registry_entry_and_a_startup_folder_file_keep_their_ids() {
        let run = StartupEntry { name: "Steam".into(), location: "Registry (current user)".into(), ..Default::default() };
        assert_eq!(startup_id(&run), "Registry (current user)|Steam");
        let folder = StartupEntry { command: r"C:\S\a.lnk".into(), location: "Startup folder".into(), ..Default::default() };
        assert_eq!(startup_id(&folder), r"Startup folder|C:\S\a.lnk");
    }

    #[test]
    fn an_entry_of_a_source_is_named_by_the_source_and_its_name_there() {
        let e = StartupEntry { name: "My Notes".into(), source: "xdg-autostart".into(), key: "notes.desktop".into(), ..Default::default() };
        assert_eq!(startup_id(&e), "xdg-autostart|notes.desktop");
    }
}
