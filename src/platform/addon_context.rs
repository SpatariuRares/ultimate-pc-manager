//! The add-on context: what the platform gives every add-on to work
//! through. It builds the real context or the recording one for tests, and
//! carries the sensors, leases and install queue, the program-running
//! methods, the administrator answer and the file dialogs.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

#[cfg(doc)]
use super::PageContext;
#[cfg(test)]
use super::RecordingRunner;
use super::{file_filter, install_queue, is_admin, system, FileType, ProcessRunner, Ran, SystemRunner, Waited};
use crate::addons::leases::Leases;
use crate::availability::Availability;
use crate::sensors::SensorService;

/// What the platform gives every add-on. Cheap to clone; background
/// threads keep a clone.
#[derive(Clone)]
pub struct AddonContext {
    runner: Arc<dyn ProcessRunner>,
    admin: bool,
    dialogs: bool,
    sensors: SensorService,
    leases: Leases,
    queue: install_queue::InstallQueue,
    /// The system facilities the add-ons may offer (spec #202).
    availability: Availability,
}

impl AddonContext {
    /// The real context: launches programs and shows dialogs, with the
    /// availability start-up built for this system (passed, never looked up).
    pub fn system(availability: Availability) -> Self {
        let sensors = SensorService::grouped(crate::sensors::provider::standard(availability));
        let leases = Leases::new(sensors.clone());
        AddonContext { runner: Arc::new(SystemRunner), admin: is_admin(), dialogs: true, sensors, leases, queue: Default::default(), availability }
    }

    /// A context for tests: not admin, no dialogs, an executor that
    /// records the requests (returned too) without launching anything, and
    /// a sensor service over a fixed, made-up CPU, on a system with every
    /// facility ([`AddonContext::on`] for fewer).
    #[cfg(test)]
    pub fn recording() -> (Self, Arc<RecordingRunner>) {
        Self::recording_over(SensorService::new(vec![crate::sensors::cpu::made_up(), crate::sensors::power_plan::made_up()]))
    }

    /// [`AddonContext::recording`] over a sensor service of the test's own
    /// (made of fake providers).
    #[cfg(test)]
    pub fn recording_over(sensors: SensorService) -> (Self, Arc<RecordingRunner>) {
        let runner = Arc::new(RecordingRunner::default());
        let leases = Leases::new(sensors.clone());
        let availability = Availability::everything();
        (AddonContext { runner: runner.clone(), admin: false, dialogs: false, sensors, leases, queue: Default::default(), availability }, runner)
    }

    /// The same context on a system with `availability` (a test's
    /// "everything without these").
    #[cfg(test)]
    pub fn on(mut self, availability: Availability) -> Self {
        self.availability = availability;
        self
    }

    /// The system facilities the add-ons may offer: what to show, and what
    /// to hide (never grey out, ADR-0001).
    pub fn availability(&self) -> Availability {
        self.availability
    }

    /// The shared sensor service. It runs only while someone holds an
    /// [`crate::sensors::Interest`]. For anything that is drawn, take nothing
    /// by hand: a page or tile reads sensors through [`PageContext::sensors`]
    /// while it draws, and the host keeps the interest while it is drawn and
    /// drops it at the end of the first frame it is not, and when the add-on
    /// is turned off. There is nothing to drop in `page_hidden` or `stop`. Only
    /// an interest that does not depend on what is on screen (a recording, an
    /// alert) is taken here, by the add-on that owns it, and dropped by it.
    pub fn sensors(&self) -> &SensorService {
        &self.sensors
    }

    /// The host's keeper of the interests that depend on what is on screen.
    pub fn leases(&self) -> &Leases {
        &self.leases
    }

    /// The program runner add-ons launch their tools through: the system's
    /// in the app, a recording one in tests.
    #[cfg(any(target_os = "macos", windows))]
    pub fn runner(&self) -> Arc<dyn ProcessRunner> {
        Arc::clone(&self.runner)
    }

    /// The app's install queue: every install, update or uninstall job
    /// enters it, so only one runs at a time in the whole app.
    pub fn install_queue(&self) -> &install_queue::InstallQueue {
        &self.queue
    }

    /// Runs a PowerShell script (elevated through UAC when asked) that
    /// writes its JSON result to `-Out`.
    pub fn powershell(&self, script: &str, args: &[(&str, &str)], elevated: bool) -> Result<serde_json::Value, String> {
        self.runner.powershell(script, args, elevated)
    }

    /// Runs winget without a window: (exit code, output).
    pub fn winget(&self, args: &[&str]) -> Result<(i32, String), String> {
        self.runner.winget(args)
    }

    /// Runs `program` without a window with these arguments (each passed
    /// as is), its output written to the file `output`; `on_line` gets
    /// each new line while it runs and a set `stop` ends it.
    pub fn run(&self, program: &str, args: &[&str], output: &std::path::Path, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        self.runner.run(program, args, output, stop, on_line)
    }

    /// Starts a program (Windows asks for permission when it needs it) and
    /// waits for it and every process it starts, until `stop` is set.
    pub fn run_and_wait(&self, file: &str, params: &str, stop: &AtomicBool) -> Result<Waited, String> {
        self.runner.run_and_wait(file, params, stop)
    }

    /// Starts `program` with `args` (each passed as one argument; Windows
    /// asks for permission when it needs it) and waits for it and every
    /// process it starts, until `stop` is set.
    // Callers move to it from `run_and_wait` in later changes.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn start_and_wait(&self, program: &str, args: &[&str], stop: &AtomicBool) -> Result<Waited, String> {
        self.runner.start_and_wait(program, args, stop)
    }

    /// Opens a program, document or console (e.g. `devmgmt.msc`) without waiting.
    pub fn open(&self, target: &str) -> Result<(), String> {
        self.runner.open(target)
    }

    /// "Restart as administrator": starts this app again elevated (UAC
    /// asks) on the page `page` (a `--page` value). On `Ok` the caller
    /// closes this window; on `Err` (e.g. the prompt was dismissed) it stays.
    pub fn restart_elevated(&self, page: &str) -> Result<(), String> {
        self.runner.restart_elevated(&["--page", page])
    }

    /// Shows a Windows notification (toast) with `title` and `body`,
    /// without waiting; it also shows while the window is minimized.
    pub fn notify(&self, title: &str, body: &str) -> Result<(), String> {
        self.runner.notify(title, body)
    }

    /// Whether this app runs with administrator rights.
    pub fn is_admin(&self) -> bool {
        self.admin
    }

    /// A save dialog for a file of type `kind`; `default` is the suggested
    /// name, or a whole path to start in its folder (None when cancelled).
    pub fn pick_save_as(&self, kind: &FileType, default: &str) -> Option<String> {
        self.pick_save(&file_filter(std::slice::from_ref(kind)), kind.extension, default)
    }

    /// A save dialog with a Win32 filter, opened on `default_path` (a full
    /// path picks the starting folder too); `ext` is added to a name typed
    /// without one. None when cancelled.
    pub fn pick_save(&self, filter: &str, ext: &str, default_path: &str) -> Option<String> {
        if !self.dialogs {
            return None;
        }
        system::file_dialog(true, filter, ext, default_path, "")
    }

    /// An open dialog listing files of the types `kinds` (the first one
    /// shown first), starting in `folder` when given (None when cancelled).
    pub fn pick_open_file(&self, kinds: &[FileType], folder: Option<&std::path::Path>) -> Option<String> {
        if !self.dialogs {
            return None;
        }
        let folder = folder.map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        system::file_dialog(false, &file_filter(kinds), "", "", &folder)
    }

    /// A folder picker with a title and the text of its OK button (None
    /// when cancelled).
    pub fn pick_folder(&self, title: &str, ok: &str) -> Option<String> {
        if !self.dialogs {
            return None;
        }
        system::folder_dialog(title, ok)
    }

    /// An Open dialog titled `title` with a Win32 filter, opened in the
    /// folder `initial_dir` (Windows' choice when empty): Ok(None) when
    /// cancelled, Err when the dialog could not be shown.
    pub fn pick_open(&self, title: &str, filter: &str, initial_dir: &str) -> Result<Option<String>, ()> {
        if !self.dialogs {
            return Ok(None);
        }
        system::open_dialog(title, filter, initial_dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{ANY_FILE, CSV_FILE};

    #[test]
    fn a_test_context_has_every_facility_unless_it_is_put_on_a_system_without_some() {
        use crate::availability::SystemFacility;
        let (context, _) = AddonContext::recording();
        assert_eq!(context.availability(), Availability::everything());
        let without = Availability::everything_without(&[SystemFacility::Winget]);
        let context = context.on(without);
        assert!(!context.availability().is_available(SystemFacility::Winget));
        assert_eq!(context.clone().availability(), without, "a clone carries the same value");
    }

    #[test]
    fn the_real_context_carries_the_value_it_is_given() {
        use crate::availability::SystemFacility;
        let given = Availability::everything_without(&[SystemFacility::CpuPower]);
        assert_eq!(AddonContext::system(given).availability(), given);
    }

    #[test]
    fn the_test_context_is_not_admin_and_opens_no_dialogs() {
        let (ctx, _) = AddonContext::recording();
        assert!(!ctx.is_admin());
        assert_eq!(ctx.pick_save_as(&CSV_FILE, "apps.csv"), None);
        assert_eq!(ctx.pick_open_file(&[ANY_FILE], None), None);
    }
}
