//! The fake adapter for tests: scripted lists and outcomes, and a record of
//! what was asked. Tests keep an `Arc<FakeSystem>` and hand a clone to the
//! app, so they can script and read it after the app owns the seam.

use std::sync::Mutex;

use super::{ScheduledList, ScheduledRow, ServiceKey, ServiceList, ServiceRow, StartupList, StartupRow, SystemLists};

struct State {
    services: Result<Vec<ServiceRow>, String>,
    service_notices: Vec<String>,
    service_reads: usize,
    service_control: Result<(), String>,
    service_requests: Vec<(String, String)>,
    service_targets: Vec<ServiceKey>,

    startup: Vec<StartupRow>,
    startup_notices: Vec<String>,
    startup_reads: usize,
    startup_outcome: Result<(), String>,
    startup_requests: Vec<(String, bool)>,

    scheduled: Vec<ScheduledRow>,
    scheduled_notices: Vec<String>,
    scheduled_not_shown: usize,
    scheduled_reads: usize,
    scheduled_change: Result<(), String>,
    scheduled_requests: Vec<(String, bool)>,
    scheduled_run: Result<(), String>,
    scheduled_runs: Vec<String>,
}

pub struct FakeSystem {
    state: Mutex<State>,
}

impl Default for FakeSystem {
    /// An empty, readable services list.
    fn default() -> Self {
        FakeSystem {
            state: Mutex::new(State {
                services: Ok(Vec::new()),
                service_notices: Vec::new(),
                service_reads: 0,
                service_control: Ok(()),
                service_requests: Vec::new(),
                service_targets: Vec::new(),
                startup: Vec::new(),
                startup_notices: Vec::new(),
                startup_reads: 0,
                startup_outcome: Ok(()),
                startup_requests: Vec::new(),
                scheduled: Vec::new(),
                scheduled_notices: Vec::new(),
                scheduled_not_shown: 0,
                scheduled_reads: 0,
                scheduled_change: Ok(()),
                scheduled_requests: Vec::new(),
                scheduled_run: Ok(()),
                scheduled_runs: Vec::new(),
            }),
        }
    }
}

impl FakeSystem {
    /// The list the next services reads return.
    pub fn script_services(&self, rows: Vec<ServiceRow>) {
        self.state.lock().unwrap().services = Ok(rows);
    }

    /// The notices (sources that could not be read) the next services reads carry.
    pub fn script_service_notices(&self, notices: Vec<String>) {
        self.state.lock().unwrap().service_notices = notices;
    }

    /// The notices the next startup reads carry.
    pub fn script_startup_notices(&self, notices: Vec<String>) {
        self.state.lock().unwrap().startup_notices = notices;
    }

    /// Makes the next services reads fail with `reason`.
    pub fn fail_services(&self, reason: &str) {
        self.state.lock().unwrap().services = Err(reason.into());
    }

    /// How many times the services list was read.
    pub fn service_reads(&self) -> usize {
        self.state.lock().unwrap().service_reads
    }

    /// Makes the next service controls fail with `reason`.
    pub fn fail_service_control(&self, reason: &str) {
        self.state.lock().unwrap().service_control = Err(reason.into());
    }

    /// Every service control asked for, as (service name, action), in order.
    pub fn service_requests(&self) -> Vec<(String, String)> {
        self.state.lock().unwrap().service_requests.clone()
    }

    /// The services control was asked for (name, manager and scope), in order.
    pub fn service_targets(&self) -> Vec<ServiceKey> {
        self.state.lock().unwrap().service_targets.clone()
    }

    /// The list the next startup reads return.
    pub fn script_startup(&self, rows: Vec<StartupRow>) {
        self.state.lock().unwrap().startup = rows;
    }

    /// Makes the next enable or disable fail with `reason`.
    pub fn fail_startup_toggle(&self, reason: &str) {
        self.state.lock().unwrap().startup_outcome = Err(reason.into());
    }

    /// How many times the startup list was read.
    pub fn startup_reads(&self) -> usize {
        self.state.lock().unwrap().startup_reads
    }

    /// Every enable or disable asked for, as (entry id, enable), in order.
    pub fn startup_requests(&self) -> Vec<(String, bool)> {
        self.state.lock().unwrap().startup_requests.clone()
    }

    /// The tasks the next scheduled reads return.
    pub fn script_scheduled(&self, rows: Vec<ScheduledRow>) {
        self.state.lock().unwrap().scheduled = rows;
    }

    /// The notices the next scheduled reads carry.
    pub fn script_scheduled_notices(&self, notices: Vec<String>) {
        self.state.lock().unwrap().scheduled_notices = notices;
    }

    /// How many unreadable tasks the next scheduled reads count.
    pub fn script_scheduled_not_shown(&self, count: usize) {
        self.state.lock().unwrap().scheduled_not_shown = count;
    }

    /// How many times the scheduled tasks were read.
    pub fn scheduled_reads(&self) -> usize {
        self.state.lock().unwrap().scheduled_reads
    }

    /// Makes the next turning off or on of a scheduled task fail with `reason`.
    pub fn fail_scheduled_change(&self, reason: &str) {
        self.state.lock().unwrap().scheduled_change = Err(reason.into());
    }

    /// Makes the next Run now fail with `reason`.
    pub fn fail_scheduled_run(&self, reason: &str) {
        self.state.lock().unwrap().scheduled_run = Err(reason.into());
    }

    /// Every turning off or on asked for, as (task id, enable), in order.
    pub fn scheduled_requests(&self) -> Vec<(String, bool)> {
        self.state.lock().unwrap().scheduled_requests.clone()
    }

    /// Every Run now asked for, by task id, in order.
    pub fn scheduled_runs(&self) -> Vec<String> {
        self.state.lock().unwrap().scheduled_runs.clone()
    }
}

impl SystemLists for FakeSystem {
    fn list_services(&self) -> Result<ServiceList, String> {
        let mut s = self.state.lock().unwrap();
        s.service_reads += 1;
        s.services.clone().map(|rows| ServiceList { rows, notices: s.service_notices.clone() })
    }

    fn control_service(&self, service: &ServiceKey, action: &str) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        s.service_requests.push((service.name.clone(), action.into()));
        s.service_targets.push(service.clone());
        s.service_control.clone()
    }

    fn list_startup(&self) -> StartupList {
        let mut s = self.state.lock().unwrap();
        s.startup_reads += 1;
        StartupList { rows: s.startup.clone(), notices: s.startup_notices.clone() }
    }

    fn set_startup_enabled(&self, id: &str, enable: bool) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        s.startup_requests.push((id.to_string(), enable));
        s.startup_outcome.clone()
    }

    fn list_scheduled(&self) -> ScheduledList {
        let mut s = self.state.lock().unwrap();
        s.scheduled_reads += 1;
        ScheduledList { rows: s.scheduled.clone(), notices: s.scheduled_notices.clone(), not_shown: s.scheduled_not_shown }
    }

    fn set_scheduled_enabled(&self, id: &str, enable: bool) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        s.scheduled_requests.push((id.to_string(), enable));
        s.scheduled_change.clone()
    }

    fn run_scheduled(&self, id: &str) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        s.scheduled_runs.push(id.to_string());
        s.scheduled_run.clone()
    }
}
