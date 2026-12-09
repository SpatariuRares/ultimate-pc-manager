//! The recording runner, compiled only for tests: an executor that
//! records each request, launches nothing and answers with the replies a
//! test prepared, each one for the request it was chosen to answer.

use std::sync::atomic::{AtomicBool, Ordering};

use super::{FileType, Launch, ProcessRunner, Ran, Waited};

/// A file dialog an add-on asked for through the recording context, with
/// the types of file it offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialog {
    /// A Save dialog offering `types`, suggesting `default` (a name or path).
    Save { types: Vec<FileType>, default: String },
    /// An Open dialog titled `title` ("" for none) listing `types`, opened
    /// in `folder` ("" for the system's choice).
    Open { title: String, types: Vec<FileType>, folder: String },
}

/// An executor that records every request and launches nothing.
#[derive(Default)]
pub struct RecordingRunner {
    launches: std::sync::Mutex<Vec<Launch>>,
    /// While true, every request is recorded and then waits (a program
    /// that is still running), until [`RecordingRunner::release`].
    held: std::sync::Mutex<bool>,
    released: std::sync::Condvar,
    /// The error every request gets (see [`RecordingRunner::answer`]).
    reply: std::sync::Mutex<Option<String>>,
    /// Prepared replies, in the order they were prepared (see
    /// [`RecordingRunner::prepare`]).
    prepared: std::sync::Mutex<Vec<Prepared>>,
    /// Held runs ended early because their `stop` was set (a real
    /// executor would have ended the program).
    stopped: std::sync::atomic::AtomicUsize,
    /// The system an elevated launch is built for (the running one unless
    /// a test says so) and how its launcher ends.
    elevation: std::sync::Mutex<Option<(crate::system::System, crate::action_elevation::Spawned)>>,
    /// The environment variables an elevated launch can read.
    env: std::sync::Mutex<Vec<(String, String)>>,
    /// The file dialogs asked for, in order.
    dialogs: std::sync::Mutex<Vec<Dialog>>,
    /// Why the last notification could not be shown (see
    /// [`RecordingRunner::fail_notifications`]).
    notify_problem: std::sync::Mutex<Option<String>>,
}

impl RecordingRunner {
    /// Elevated launches are built for `system` and their launcher ends as
    /// `spawned` (without it: the running system, exit code 0).
    pub fn elevate_as(&self, system: crate::system::System, spawned: crate::action_elevation::Spawned) {
        *self.elevation.lock().unwrap_or_else(|e| e.into_inner()) = Some((system, spawned));
    }
    /// Sets an environment variable elevated launches can read.
    pub fn set_env(&self, name: &str, value: &str) {
        self.env.lock().unwrap_or_else(|e| e.into_inner()).push((name.into(), value.into()));
    }
    /// From now on [`ProcessRunner::notify_problem`] answers `why`, as the
    /// system does after a notification it could not show.
    pub fn fail_notifications(&self, why: &str) {
        *self.notify_problem.lock().unwrap_or_else(|e| e.into_inner()) = Some(why.into());
    }
    /// The file dialogs asked for so far, in order.
    pub fn dialogs(&self) -> Vec<Dialog> {
        self.dialogs.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    /// Notes a file dialog asked for (the recording context's dialogs).
    pub(super) fn record_dialog(&self, dialog: Dialog) {
        self.dialogs.lock().unwrap_or_else(|e| e.into_inner()).push(dialog);
    }
    /// The requests so far, in order.
    pub fn launches(&self) -> Vec<Launch> {
        self.launches.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    /// From now on requests do not return until [`RecordingRunner::release`]:
    /// lets a test act while a program "runs".
    pub fn hold(&self) {
        *self.held.lock().unwrap_or_else(|e| e.into_inner()) = true;
    }
    /// From now on every request fails with `error` (e.g.
    /// [`ELEVATION_CANCELLED`](super::ELEVATION_CANCELLED), as if the UAC prompt was dismissed).
    pub fn answer(&self, error: &str) {
        *self.reply.lock().unwrap_or_else(|e| e.into_inner()) = Some(error.into());
    }
    /// Lets every held request (and later ones) return.
    pub fn release(&self) {
        *self.held.lock().unwrap_or_else(|e| e.into_inner()) = false;
        self.released.notify_all();
    }
    /// Waits (a few seconds at most) until `n` requests were made.
    pub fn wait_for(&self, n: usize) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while self.launches().len() < n {
            assert!(std::time::Instant::now() < until, "expected {n} launches, got {:?}", self.launches());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    /// How many held runs were ended by their `stop` flag.
    pub fn stopped(&self) -> usize {
        self.stopped.load(Ordering::SeqCst)
    }
    /// Prepares the reply (exit code and output) of one later
    /// [`ProcessRunner::run`], [`ProcessRunner::start_and_wait`] or
    /// [`ProcessRunner::run_elevated`] (only the exit code is used)
    /// request: the first one `when` matches gets it, once. Requests nothing matches get the usual
    /// error.
    pub fn prepare(&self, when: When, code: i32, output: &str) {
        self.prepared.lock().unwrap_or_else(|e| e.into_inner()).push(Prepared { when, code, output: output.into(), file: None, translated: None });
    }
    /// Like [`RecordingRunner::prepare`] for a [`ProcessRunner::run`] or
    /// [`ProcessRunner::run_elevated`] request that writes a file named by its argument after `flag`
    /// (`winget export --output <path>`): `contents` goes to that file,
    /// nothing to the output.
    pub fn prepare_file(&self, when: When, flag: &str, code: i32, contents: &str) {
        self.prepared.lock().unwrap_or_else(|e| e.into_inner()).push(Prepared { when, code, output: contents.into(), file: Some(flag.into()), translated: None });
    }
    /// Like [`RecordingRunner::prepare`] on a PC whose user has a
    /// translated locale: a [`ProcessRunner::run_untranslated`] request
    /// gets `untranslated`, any other `translated` (the program's words in
    /// the user's language).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn prepare_translated(&self, when: When, code: i32, untranslated: &str, translated: &str) {
        self.prepared.lock().unwrap_or_else(|e| e.into_inner()).push(Prepared { when, code, output: untranslated.into(), file: None, translated: Some(translated.into()) });
    }
    /// Notes `launch`, then waits while held; returns the error every
    /// request gets (nothing is launched).
    fn record(&self, launch: Launch) -> String {
        match self.record_until(launch, &AtomicBool::new(false)) {
            Answer::Prepared(..) | Answer::Stopped => unreachable!("only run, start-and-wait and elevated-run requests are answered; nothing stops this wait"),
            Answer::Error(e) => e,
        }
    }
    /// Like [`RecordingRunner::record`], but a set `stop` ends the wait
    /// (counted in [`RecordingRunner::stopped`]), and a run, start-and-wait
    /// or elevated-run request may get a prepared reply.
    fn record_until(&self, launch: Launch, stop: &AtomicBool) -> Answer {
        let answerable = matches!(launch, Launch::Run { .. } | Launch::StartAndWait { .. } | Launch::RunElevated { .. });
        let index = {
            let mut launches = self.launches.lock().unwrap_or_else(|e| e.into_inner());
            launches.push(launch.clone());
            launches.len() - 1
        };
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        while *held {
            if stop.load(Ordering::SeqCst) {
                self.stopped.fetch_add(1, Ordering::SeqCst);
                return Answer::Stopped;
            }
            held = self.released.wait_timeout(held, std::time::Duration::from_millis(5)).unwrap_or_else(|e| e.into_inner()).0;
        }
        drop(held);
        if answerable {
            if let Some(p) = self.take_prepared(index, &launch) {
                return Answer::Prepared(p);
            }
        }
        Answer::Error(self.reply.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(|| "Not launched: test executor.".into()))
    }
    /// Removes and returns the first prepared reply that matches the
    /// request `launch`, the `index`-th one made.
    fn take_prepared(&self, index: usize, launch: &Launch) -> Option<Prepared> {
        let args: Vec<String> = match launch {
            Launch::Run { args, .. } | Launch::StartAndWait { args, .. } | Launch::RunElevated { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        let mut prepared = self.prepared.lock().unwrap_or_else(|e| e.into_inner());
        let at = prepared.iter().position(|p| match &p.when {
            When::Arg(arg) => args.contains(arg),
            When::Nth(n) => *n == index,
        })?;
        Some(prepared.remove(at))
    }
}

/// A prepared reply (see [`RecordingRunner::prepare`]).
struct Prepared {
    when: When,
    code: i32,
    output: String,
    /// The flag whose next argument names the file `output` is written to
    /// instead (see [`RecordingRunner::prepare_file`]).
    file: Option<String>,
    /// The output in the user's own language, given to a run that is not
    /// untranslated (see [`RecordingRunner::prepare_translated`]).
    translated: Option<String>,
}

/// Which request a prepared reply answers (see [`RecordingRunner::prepare`]).
#[derive(Clone, Debug, PartialEq)]
pub enum When {
    /// The first request with this argument.
    Arg(String),
    /// The request in this position (0 is the first request made).
    Nth(usize),
}

/// How the recording executor answers a request.
enum Answer {
    Prepared(Prepared),
    Stopped,
    Error(String),
}

impl RecordingRunner {
    /// Records a run of `program` (`untranslated` when asked through
    /// [`ProcessRunner::run_untranslated`]) and answers it: a reply prepared
    /// with [`RecordingRunner::prepare_translated`] gives its translated
    /// output unless the run is untranslated.
    fn run_in(&self, program: &str, args: &[&str], output: &std::path::Path, stop: &AtomicBool, on_line: &mut dyn FnMut(&str), untranslated: bool) -> Ran {
        let launch = Launch::Run { program: program.into(), args: args.iter().map(|a| a.to_string()).collect(), output: output.into(), untranslated };
        match self.record_until(launch, stop) {
            Answer::Prepared(Prepared { code, output: text, file, translated, .. }) => {
                let text = match translated {
                    Some(translated) if !untranslated => translated,
                    _ => text,
                };
                let named = file.and_then(|flag| args.iter().position(|a| *a == flag).and_then(|i| args.get(i + 1)));
                let (path, text) = match named {
                    Some(path) => {
                        if let Err(e) = std::fs::write(path, &text) {
                            return Ran::NotStarted(format!("Could not write {path}: {e}"));
                        }
                        (output, String::new())
                    }
                    None => (output, text),
                };
                if let Err(e) = std::fs::write(path, &text) {
                    return Ran::NotStarted(format!("Could not write the output file: {e}"));
                }
                text.lines().for_each(|l| on_line(l));
                Ran::Exited(code)
            }
            Answer::Stopped => Ran::Stopped,
            Answer::Error(e) => Ran::NotStarted(e),
        }
    }
}

impl ProcessRunner for RecordingRunner {
    fn run(&self, program: &str, args: &[&str], output: &std::path::Path, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        self.run_in(program, args, output, stop, on_line, false)
    }
    fn run_untranslated(&self, program: &str, args: &[&str], output: &std::path::Path, stop: &AtomicBool, on_line: &mut dyn FnMut(&str)) -> Ran {
        self.run_in(program, args, output, stop, on_line, true)
    }
    fn start_and_wait(&self, program: &str, args: &[&str], stop: &AtomicBool) -> Result<Waited, String> {
        let launch = Launch::StartAndWait { program: program.into(), args: args.iter().map(|a| a.to_string()).collect() };
        match self.record_until(launch, stop) {
            Answer::Stopped => Ok(Waited::Stopped),
            Answer::Prepared(p) => Ok(Waited::Finished(Some(p.code))),
            Answer::Error(e) => Err(e),
        }
    }
    fn open(&self, target: &str) -> Result<(), String> {
        Err(self.record(Launch::Open(target.into())))
    }
    fn restart_elevated(&self, args: &[&str]) -> Result<(), String> {
        Err(self.record(Launch::Elevated(args.iter().map(|a| a.to_string()).collect())))
    }
    fn notify(&self, title: &str, body: &str) -> Result<(), String> {
        Err(self.record(Launch::Notify { title: title.into(), body: body.into() }))
    }
    fn notify_problem(&self) -> Option<String> {
        self.notify_problem.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    fn run_elevated(&self, program: &str, args: &[&str]) -> Result<i32, String> {
        match self.record_until(Launch::RunElevated { program: program.into(), args: args.iter().map(|a| a.to_string()).collect() }, &AtomicBool::new(false)) {
            Answer::Prepared(Prepared { code, output, file: Some(flag), .. }) => {
                // A prepared file goes to the path after its flag, as for a run.
                let path = args.iter().position(|a| *a == flag).and_then(|i| args.get(i + 1)).ok_or_else(|| format!("No {flag} argument to write to."))?;
                std::fs::write(path, output).map_err(|e| format!("Could not write {path}: {e}"))?;
                Ok(code)
            }
            Answer::Prepared(p) => Ok(p.code),
            Answer::Stopped => unreachable!("nothing stops an elevated run"),
            Answer::Error(e) => Err(e),
        }
    }
    fn run_elevated_launcher(&self, argv: &[String]) -> crate::action_elevation::Spawned {
        self.launches.lock().unwrap_or_else(|e| e.into_inner()).push(Launch::ElevatedProgram(argv.to_vec()));
        match &*self.elevation.lock().unwrap_or_else(|e| e.into_inner()) {
            Some((_, spawned)) => spawned.clone(),
            None => crate::action_elevation::Spawned::Exited { code: 0, stderr: String::new() },
        }
    }
    fn elevation_system(&self) -> crate::system::System {
        self.elevation.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(s, _)| *s).unwrap_or_else(crate::system::System::current)
    }
    fn env_var(&self, name: &str) -> Option<String> {
        self.env.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(n, _)| n == name).map(|(_, v)| v.clone())
    }
}

mod tests {
    use super::*;
    use crate::platform::AddonContext;

    /// A file in a fresh folder outside the repository, for run output.
    fn scratch_output(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("upm-rec-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("output.txt")
    }

    /// Runs `program` with `args` through the context's neutral run
    /// request: (how it ended, its output); the output folder is deleted.
    fn run(ctx: &AddonContext, name: &str, program: &str, args: &[&str]) -> (Ran, String) {
        let output = scratch_output(name);
        let ran = ctx.run(program, args, &output, &AtomicBool::new(false), &mut |_| {});
        let text = std::fs::read_to_string(&output).unwrap_or_default();
        let _ = std::fs::remove_dir_all(output.parent().unwrap());
        (ran, text)
    }

    #[test]
    fn the_test_executor_records_neutral_requests_and_launches_nothing() {
        let (ctx, runner) = AddonContext::recording();
        let output = scratch_output("neutral");
        assert_eq!(ctx.run("winget", &["list", "--disable-interactivity"], &output, &AtomicBool::new(false), &mut |_| {}), Ran::NotStarted("Not launched: test executor.".into()));
        assert!(ctx.start_and_wait("MsiExec.exe", &["/X{1234}"], &AtomicBool::new(false)).is_err());
        assert!(runner.run_elevated("powershell.exe", &["-File", "job.ps1"]).is_err());
        let _ = std::fs::remove_dir_all(output.parent().unwrap());
        assert_eq!(
            runner.launches(),
            vec![
                Launch::Run { program: "winget".into(), args: vec!["list".into(), "--disable-interactivity".into()], output: output.clone(), untranslated: false },
                Launch::StartAndWait { program: "MsiExec.exe".into(), args: vec!["/X{1234}".into()] },
                Launch::RunElevated { program: "powershell.exe".into(), args: vec!["-File".into(), "job.ps1".into()] },
            ]
        );
    }

    #[test]
    fn start_and_wait_is_recorded_with_its_program_and_argument_list() {
        let (ctx, runner) = AddonContext::recording();
        let waited = ctx.start_and_wait("/Apps/Foo Uninstaller", &["/S", r"C:\Program Files\Foo"], &AtomicBool::new(false));
        assert_eq!(waited, Err("Not launched: test executor.".into()));
        assert_eq!(
            runner.launches(),
            vec![Launch::StartAndWait { program: "/Apps/Foo Uninstaller".into(), args: vec!["/S".into(), r"C:\Program Files\Foo".into()] }]
        );
    }

    #[test]
    fn a_prepared_reply_answers_start_and_wait_by_a_whole_argument() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg(r"C:\Program Files\Foo".into()), 3, "");
        assert!(ctx.start_and_wait("uninst.exe", &["/S"], &AtomicBool::new(false)).is_err());
        assert_eq!(ctx.start_and_wait("uninst.exe", &["/S", r"C:\Program Files\Foo"], &AtomicBool::new(false)), Ok(Waited::Finished(Some(3))));
    }

    #[test]
    fn a_prepared_reply_answers_start_and_wait_by_position() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(1), 0, "");
        assert!(ctx.start_and_wait("a.exe", &[], &AtomicBool::new(false)).is_err());
        assert_eq!(ctx.start_and_wait("b.exe", &[], &AtomicBool::new(false)), Ok(Waited::Finished(Some(0))));
    }

    #[test]
    fn stopping_a_held_start_and_wait_stops_waiting() {
        let (ctx, runner) = AddonContext::recording();
        runner.hold();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let worker = {
            let (ctx, stop) = (ctx.clone(), stop.clone());
            std::thread::spawn(move || ctx.start_and_wait("uninst.exe", &["/S"], &stop))
        };
        runner.wait_for(1);
        stop.store(true, Ordering::SeqCst);
        assert_eq!(worker.join().unwrap(), Ok(Waited::Stopped));
        assert_eq!(runner.stopped(), 1);
        runner.release();
    }

    #[test]
    fn a_prepared_reply_answers_the_run_request_with_its_argument() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("upgrade".into()), 0, "Successfully installed");
        assert_eq!(run(&ctx, "arg-1", "winget", &["list"]), (Ran::NotStarted("Not launched: test executor.".into()), String::new()));
        assert_eq!(run(&ctx, "arg-2", "winget", &["upgrade", "--id", "Git.Git"]), (Ran::Exited(0), "Successfully installed".into()));
        assert_eq!(run(&ctx, "arg-3", "winget", &["upgrade", "--id", "Git.Git"]).0, Ran::NotStarted("Not launched: test executor.".into()), "a reply answers once");
    }

    #[test]
    fn an_elevated_run_is_recorded_as_its_program_and_arguments_and_answered_with_the_prepared_code() {
        let runner = RecordingRunner::default();
        assert_eq!(runner.run_elevated("tool.exe", &["--fix", "a b"]), Err("Not launched: test executor.".into()));
        runner.prepare(When::Arg("--fix".into()), 3, "");
        assert_eq!(runner.run_elevated("tool.exe", &["--fix", "a b"]), Ok(3));
        let expected = Launch::RunElevated { program: "tool.exe".into(), args: vec!["--fix".into(), "a b".into()] };
        assert_eq!(runner.launches(), vec![expected.clone(), expected]);
    }

    #[test]
    fn a_prepared_reply_answers_the_request_in_its_position() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Nth(1), 0x8A15002B_u32 as i32, "No applicable update found.");
        assert!(matches!(run(&ctx, "nth-1", "winget", &["upgrade", "--id", "A"]).0, Ran::NotStarted(_)));
        assert_eq!(run(&ctx, "nth-2", "winget", &["upgrade", "--id", "B"]), (Ran::Exited(0x8A15002B_u32 as i32), "No applicable update found.".into()));
    }
}
