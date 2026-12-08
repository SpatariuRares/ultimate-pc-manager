//! The add-on context: what the platform gives every add-on to work
//! through. It builds the real context or the recording one for tests, and
//! carries the sensors, leases and install queue, the program-running
//! methods, the administrator answer and the file dialogs.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

#[cfg(doc)]
use super::PageContext;
#[cfg(test)]
use super::{Dialog, RecordingRunner};
use super::{install_queue, is_admin, system, FileType, Picked, ProcessRunner, Ran, SystemRunner, Waited};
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
    /// Tests: the recording runner that also records each dialog asked for.
    #[cfg(test)]
    recorder: Option<Arc<RecordingRunner>>,
    /// Tests: the root the programs run as root are found under (Linux),
    /// instead of the default fixture.
    #[cfg(test)]
    programs: Option<crate::fs_root::FsRoot>,
    /// Tests: the reason every file dialog fails with, as when no file
    /// chooser can be shown; None: each one is cancelled.
    #[cfg(test)]
    dialog_failure: Option<String>,
}

impl AddonContext {
    /// The real context: launches programs and shows dialogs, with the
    /// availability start-up built for this system (passed, never looked up).
    pub fn system(availability: Availability) -> Self {
        let sensors = SensorService::grouped(crate::sensors::provider::standard(availability));
        let leases = Leases::new(sensors.clone());
        AddonContext {
            runner: Arc::new(SystemRunner),
            admin: is_admin(),
            dialogs: true,
            sensors,
            leases,
            queue: Default::default(),
            availability,
            #[cfg(test)]
            recorder: None,
            #[cfg(test)]
            programs: None,
            #[cfg(test)]
            dialog_failure: None,
        }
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
        let recorder = Some(runner.clone());
        (AddonContext { runner: runner.clone(), admin: false, dialogs: false, sensors, leases, queue: Default::default(), availability, recorder, programs: None, dialog_failure: None }, runner)
    }

    /// The same context whose file dialogs all fail with `reason`.
    #[cfg(test)]
    pub fn with_failing_dialogs(mut self, reason: &str) -> Self {
        self.dialog_failure = Some(reason.into());
        self
    }

    /// What a dialog gives when this context shows none: cancelled, or in
    /// tests the failure [`AddonContext::with_failing_dialogs`] set.
    fn no_dialog(&self) -> Picked {
        #[cfg(test)]
        if let Some(why) = &self.dialog_failure {
            return Err(why.clone());
        }
        Ok(None)
    }

    /// The same context on a system with `availability` (a test's
    /// "everything without these").
    #[cfg(test)]
    pub fn on(mut self, availability: Availability) -> Self {
        self.availability = availability;
        self
    }

    /// The same context on a system whose programs run as root are the
    /// ones under `root` (Linux: which package front ends are installed).
    #[cfg(test)]
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn with_programs(mut self, root: crate::fs_root::FsRoot) -> Self {
        self.programs = Some(root);
        self
    }

    /// The root [`AddonContext::with_programs`] set, if any.
    #[cfg(test)]
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn programs(&self) -> Option<&crate::fs_root::FsRoot> {
        self.programs.as_ref()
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
    pub fn runner(&self) -> Arc<dyn ProcessRunner> {
        Arc::clone(&self.runner)
    }

    /// The app's install queue: every install, update or uninstall job
    /// enters it, so only one runs at a time in the whole app.
    pub fn install_queue(&self) -> &install_queue::InstallQueue {
        &self.queue
    }

    /// Runs `program` without a window with these arguments (each passed
    /// as is), its output written to the file `output`; `on_line` gets
    /// each new line while it runs and a set `stop` ends it.
    pub fn run(&self, program: &str, args: &[&str], output: &std::path::Path, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        self.runner.run(program, args, output, stop, on_line)
    }

    /// [`AddonContext::run`] for a program whose output is parsed: it runs
    /// in a fixed, untranslated locale (see [`ProcessRunner::run_untranslated`]).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn run_untranslated(&self, program: &str, args: &[&str], output: &std::path::Path, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        self.runner.run_untranslated(program, args, output, stop, on_line)
    }

    /// Starts `program` with `args` (each passed as one argument; the system
    /// may ask for permission when the program needs it) and waits for it
    /// and every process it starts, until `stop` is set.
    pub fn start_and_wait(&self, program: &str, args: &[&str], stop: &AtomicBool) -> Result<Waited, String> {
        self.runner.start_and_wait(program, args, stop)
    }

    /// Starts `program` with `args`, the tokens of a command line the system
    /// registered, and waits like [`AddonContext::start_and_wait`]: the tokens
    /// reach the program exactly as registered (see
    /// [`ProcessRunner::start_registered_and_wait`]).
    pub fn start_registered_and_wait(&self, program: &str, args: &[&str], stop: &AtomicBool) -> Result<Waited, String> {
        self.runner.start_registered_and_wait(program, args, stop)
    }

    /// Opens a program, document or console (e.g. `devmgmt.msc`) without waiting.
    pub fn open(&self, target: &str) -> Result<(), String> {
        self.runner.open(target)
    }

    /// "Restart as administrator": starts this app again elevated (the
    /// system's administrator prompt asks) on the page `page` (a `--page` value). On `Ok` the caller
    /// closes this window; on `Err` (e.g. the prompt was dismissed) it stays.
    pub fn restart_elevated(&self, page: &str) -> Result<(), String> {
        self.runner.restart_elevated(&["--page", page])
    }

    /// Shows a system notification with `title` and `body`, without
    /// waiting; it also shows while the window is minimized.
    pub fn notify(&self, title: &str, body: &str) -> Result<(), String> {
        self.runner.notify(title, body)
    }

    /// Why the last notification could not be shown, if the system said so
    /// after [`AddonContext::notify`] returned.
    pub fn notify_problem(&self) -> Option<String> {
        self.runner.notify_problem()
    }

    /// Whether this app runs with administrator rights.
    pub fn is_admin(&self) -> bool {
        self.admin
    }

    /// A save dialog for a file of type `kind`; `default` is the suggested
    /// name, or a whole path to start in its folder ([`Picked`]: Ok(None)
    /// when cancelled, Err with the reason when it could not be shown). A
    /// name typed without an extension gets `kind`'s.
    pub fn pick_save_as(&self, kind: &FileType, default: &str) -> Picked {
        #[cfg(test)]
        self.record(Dialog::Save { types: vec![*kind], default: default.into() });
        if !self.dialogs {
            return self.no_dialog();
        }
        system::file_dialog(true, std::slice::from_ref(kind), kind.extension, default, "")
    }

    /// An open dialog listing files of the types `kinds` (the first one
    /// shown first), starting in `folder` when given ([`Picked`]).
    pub fn pick_open_file(&self, kinds: &[FileType], folder: Option<&std::path::Path>) -> Picked {
        let folder = folder.map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        #[cfg(test)]
        self.record(Dialog::Open { title: String::new(), types: kinds.to_vec(), folder: folder.clone() });
        if !self.dialogs {
            return self.no_dialog();
        }
        system::file_dialog(false, kinds, "", "", &folder)
    }

    /// A folder picker with a title and the text of its OK button
    /// ([`Picked`]).
    pub fn pick_folder(&self, title: &str, ok: &str) -> Picked {
        if !self.dialogs {
            return self.no_dialog();
        }
        system::folder_dialog(title, ok)
    }

    /// An Open dialog titled `title` listing files of the types `kinds`,
    /// opened in the folder `initial_dir` (the system's choice when empty):
    /// Ok(None) when cancelled, Err with the reason when it could not be shown.
    pub fn pick_open(&self, title: &str, kinds: &[FileType], initial_dir: &str) -> Picked {
        #[cfg(test)]
        self.record(Dialog::Open { title: title.into(), types: kinds.to_vec(), folder: initial_dir.into() });
        if !self.dialogs {
            return self.no_dialog();
        }
        system::open_dialog(title, kinds, initial_dir)
    }

    /// Tests: notes a file dialog asked for with the recording runner.
    #[cfg(test)]
    fn record(&self, dialog: Dialog) {
        if let Some(recorder) = &self.recorder {
            recorder.record_dialog(dialog);
        }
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
        assert_eq!(ctx.pick_save_as(&CSV_FILE, "apps.csv"), Ok(None));
        assert_eq!(ctx.pick_open_file(&[ANY_FILE], None), Ok(None));
    }

    #[test]
    fn the_test_context_records_each_file_dialog_with_the_file_types_it_offers() {
        let (ctx, runner) = AddonContext::recording();
        let _ = ctx.pick_save_as(&CSV_FILE, "apps.csv");
        let _ = ctx.pick_open_file(&[CSV_FILE, ANY_FILE], Some(std::path::Path::new("/data")));
        let _ = ctx.pick_open("Open a trace", &[ANY_FILE], "/traces");
        assert_eq!(
            runner.dialogs(),
            vec![
                Dialog::Save { types: vec![CSV_FILE], default: "apps.csv".into() },
                Dialog::Open { title: String::new(), types: vec![CSV_FILE, ANY_FILE], folder: "/data".into() },
                Dialog::Open { title: "Open a trace".into(), types: vec![ANY_FILE], folder: "/traces".into() },
            ]
        );
        assert!(runner.launches().is_empty(), "a dialog is not a launch");
    }
}
