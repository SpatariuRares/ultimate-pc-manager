//! Services on macOS: the launchd jobs of the system domain and of the
//! user's GUI domain, through [`super::launchd`], with Start, Stop, Restart
//! and Enable or Disable.

/// The system facilities the services implement on macOS: the list and the
/// control of launchd's jobs.
pub const FACILITIES: &[crate::availability::SystemFacility] = &[crate::availability::SystemFacility::ServiceListing, crate::availability::SystemFacility::ServiceControl];

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::launchd::Launchd;
use super::sources::{control, list_all, ControlHost, ServiceSource};
use super::{RunningService, ServiceRow};
use crate::action_elevation::spawn_and_wait;
use crate::fs_root::FsRoot;
use crate::platform::{ProcessRunner, SystemRunner};
use crate::system_lists::ServiceKey;

/// Where the Services page says the list comes from, and when it is read.
pub const SOURCE_NOTE: &str = "From launchd, read when the page opens, on Refresh and after each start, stop or restart.";

fn launchd() -> Launchd {
    let home = std::env::var("HOME").unwrap_or_default();
    // SAFETY: getuid cannot fail and touches no memory.
    let uid = unsafe { libc::getuid() };
    Launchd { root: FsRoot::system(), home, uid, runner: Arc::new(SystemRunner) }
}

fn sources() -> Vec<Box<dyn ServiceSource>> {
    vec![Box::new(launchd())]
}

/// The jobs of both domains, with a notice when one could not be read, or why
/// none could be read.
pub fn list_services_noticed() -> Result<(Vec<ServiceRow>, Vec<String>), String> {
    list_all(&sources(), &SystemRunner)
}

/// How long the running jobs are kept before `launchctl` is asked again (the
/// sampler asks on every tick).
const RUNNING_FOR: Duration = Duration::from_secs(10);

/// The running jobs with their host processes.
pub fn running_services() -> Vec<RunningService> {
    static LAST: Mutex<Option<(Instant, Vec<RunningService>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((when, running)) = &*last {
        if when.elapsed() < RUNNING_FOR {
            return running.clone();
        }
    }
    let running = launchd().running(&SystemRunner as &dyn ProcessRunner);
    *last = Some((Instant::now(), running.clone()));
    running
}

/// The program or bundle name of a job, from its job file; empty when unknown.
pub fn service_description(label: &str) -> String {
    launchd().description(label)
}

/// Does `action` to the job `service` names (the system's ask for permission).
pub fn control_service(service: &ServiceKey, action: &str) -> Result<(), String> {
    let env = |name: &str| std::env::var(name).ok();
    control(&sources(), &ControlHost { launch: &spawn_and_wait, env: &env }, service, action)
}
