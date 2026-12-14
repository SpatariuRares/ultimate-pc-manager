//! Task Scheduler's tasks (Windows): what the system and installed programs
//! asked Windows to run on a trigger.
//!
//! The tasks are read through a [`TaskReader`]: the real one talks to the
//! Task Scheduler 2.0 COM interface (`windows.rs`, Windows only), a fake
//! runs in tests, as the Drivers add-on does with its listing reader. This
//! file holds no system call, so it is compiled and tested on every system.
//!
//! A task is named by its full path in the task folders
//! (`\Microsoft\Windows\Defrag\ScheduledDefrag`); a task under the
//! `\Microsoft\` folder is a system task. Turning a task off or on sets its
//! enabled flag, Run now asks Task Scheduler to run it; a change Windows
//! refuses for want of rights says an administrator is needed. Tasks the
//! account cannot read are counted, not listed; folders it cannot open
//! (their tasks or subfolders refused, usually access denied) are counted
//! too and named in the tab's notice for this source. The walk over the
//! folders ([`walk`]) is here, over a [`Folder`] the COM reader gives.

use super::{ScheduledSource, ScheduledTask};
use crate::i18n::{t as tr, tn};
use std::cell::Cell;
use std::sync::Arc;

#[cfg(windows)]
mod windows;

/// Names this source in [`ScheduledTask::source`].
pub const ID: &str = "task-scheduler";
/// Said when Windows refuses to change a task for want of rights.
pub const ADMIN_TO_CHANGE: &str = "startup.scheduled.errors.adminToChange";
/// Said when Windows refuses to run a task for want of rights.
pub const ADMIN_TO_RUN: &str = "startup.scheduled.errors.adminToRun";
/// Said, without asking Task Scheduler anything, for a key that is not a
/// task's path.
const NOT_A_TASK: &str = "startup.scheduled.errors.notATask";
/// Said, in the tab's notice, for the folders the last list could not open.
const FOLDERS_NOT_READ: &str = "startup.scheduled.errors.foldersNotRead";

/// One task as the reader gives it: raw values, turned into the tab's text
/// by the source. A value Windows does not give is empty, 0 or `None`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawTask {
    /// Its full path in the task folders (`\Folder\Name`).
    pub path: String,
    /// The program of its first "start a program" action, as written.
    pub program: String,
    /// That action's arguments.
    pub arguments: String,
    /// Its triggers' types (`TASK_TRIGGER_TYPE2`).
    pub triggers: Vec<i32>,
    /// When it last ran (an OLE date; 0 or before 2000 when it never ran).
    pub last_run: f64,
    /// When it runs next (an OLE date; 0 when it is not scheduled).
    pub next_run: f64,
    /// The result of its last run (an HRESULT), when Windows gave one.
    pub last_result: Option<i32>,
    /// Whether it is on.
    pub enabled: bool,
}

/// What the reader read: the tasks, and how many it could not read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    pub tasks: Vec<RawTask>,
    /// Tasks Task Scheduler counts but this account could not read.
    pub not_shown: usize,
    /// Folders whose tasks or subfolders this account could not list (what
    /// they hold is unknown, so it is not in `not_shown`).
    pub folders_not_read: usize,
}

/// One task folder as the reader sees it.
pub trait Folder: Sized {
    /// Its tasks, `None` for one that could not be read; `Err` when the
    /// folder refused to list them.
    fn tasks(&self) -> Result<Vec<Option<RawTask>>, ()>;
    /// The folders under it (one that could not be had is left out); `Err`
    /// when the folder refused to list them.
    fn folders(&self) -> Result<Vec<Self>, ()>;
}

/// The tasks of `folder` and of every folder under it, into `listing`. A
/// task that cannot be read is counted as not shown; a folder that refuses
/// its tasks or its subfolders is counted once as not read, and what it
/// could still list is kept.
pub fn walk<F: Folder>(folder: &F, listing: &mut Listing) {
    let tasks = folder.tasks();
    let folders = folder.folders();
    if tasks.is_err() || folders.is_err() {
        listing.folders_not_read += 1;
    }
    for task in tasks.unwrap_or_default() {
        match task {
            Some(task) => listing.tasks.push(task),
            None => listing.not_shown += 1,
        }
    }
    for sub in folders.unwrap_or_default() {
        walk(&sub, listing);
    }
}

/// Why Windows did not change or run a task.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// Access denied: the account lacks the rights.
    Denied,
    /// Any other failure, with what Windows said.
    Failed(String),
}

/// Reads and changes Task Scheduler's tasks: the COM reader in the app, a
/// fake in tests.
pub trait TaskReader {
    /// Every task of every folder this account can read.
    fn list(&self) -> Result<Listing, String>;
    /// Sets the enabled flag of the task at `path`.
    fn set_enabled(&self, path: &str, enable: bool) -> Result<(), Refusal>;
    /// Asks Task Scheduler to run the task at `path` now.
    fn run(&self, path: &str) -> Result<(), Refusal>;
}

/// Task Scheduler as a scheduled source.
pub struct TaskScheduler {
    reader: Arc<dyn TaskReader>,
    /// The value of a `%NAME%` in a program's path: what the path is
    /// expanded with before its file's signature is checked.
    env: fn(&str) -> Option<String>,
    /// How many tasks the last list could not read.
    not_shown: Cell<usize>,
    /// How many folders the last list could not open.
    folders_not_read: Cell<usize>,
}

impl TaskScheduler {
    /// The tasks `reader` reads, `%NAME%` values expanded with `env`.
    pub fn over(reader: Arc<dyn TaskReader>, env: fn(&str) -> Option<String>) -> Self {
        TaskScheduler { reader, env, not_shown: Cell::new(0), folders_not_read: Cell::new(0) }
    }

    /// The running system's tasks, through the COM reader.
    #[cfg(windows)]
    pub fn system() -> Self {
        Self::over(Arc::new(windows::ComReader), |name| std::env::var(name).ok())
    }
}

impl ScheduledSource for TaskScheduler {
    fn id(&self) -> &'static str {
        ID
    }

    fn list(&self) -> Result<Vec<ScheduledTask>, String> {
        let listing = self.reader.list()?;
        self.not_shown.set(listing.not_shown);
        self.folders_not_read.set(listing.folders_not_read);
        Ok(listing
            .tasks
            .iter()
            .map(|t| {
                let file = expand(t.program.trim().trim_matches('"'), self.env);
                let program = if t.arguments.trim().is_empty() { t.program.clone() } else { format!("{} {}", t.program, t.arguments.trim()) };
                ScheduledTask {
                    name: t.path.clone(),
                    program,
                    program_file: file,
                    trigger: trigger_text(&t.triggers),
                    last_run: date_text(t.last_run),
                    next_run: date_text(t.next_run),
                    last_result: result_text(t.last_result),
                    enabled: Some(t.enabled),
                    system: is_system(&t.path),
                    can_change: true,
                    can_run: true,
                    ..Default::default()
                }
            })
            .collect())
    }

    fn set_enabled(&self, task: &ScheduledTask, enable: bool) -> Result<(), String> {
        let path = task_key(task)?;
        self.reader.set_enabled(path, enable).map_err(|r| refusal_text(r, ADMIN_TO_CHANGE))
    }

    fn run_now(&self, task: &ScheduledTask) -> Result<(), String> {
        let path = task_key(task)?;
        self.reader.run(path).map_err(|r| refusal_text(r, ADMIN_TO_RUN))
    }

    fn not_shown(&self) -> usize {
        self.not_shown.get()
    }

    fn notice(&self) -> Option<String> {
        match self.folders_not_read.get() {
            0 => None,
            n => Some(tn(FOLDERS_NOT_READ, n as u64, &[])),
        }
    }
}

fn refusal_text(refusal: Refusal, denied: &str) -> String {
    match refusal {
        Refusal::Denied => tr(denied).to_string(),
        Refusal::Failed(why) => why,
    }
}

/// The task's path, when its key is one: it starts at the root folder, names
/// a task under it and holds no nul. Nothing is asked otherwise.
fn task_key(task: &ScheduledTask) -> Result<&str, String> {
    let path = task.name.as_str();
    if path.starts_with('\\') && path.len() > 1 && !path.ends_with('\\') && !path.contains('\0') {
        Ok(path)
    } else {
        Err(tr(NOT_A_TASK).to_string())
    }
}

/// Whether the task at `path` is a system task: under `\Microsoft\`.
pub fn is_system(path: &str) -> bool {
    path.to_ascii_lowercase().starts_with("\\microsoft\\")
}

/// The triggers as Task Scheduler's own list names them, each kind once, in
/// order; empty for a task without triggers.
pub fn trigger_text(types: &[i32]) -> String {
    let mut words: Vec<&str> = Vec::new();
    for t in types {
        let word = match t {
            0 => "startup.scheduled.trigger.onEvent",
            1 => "startup.scheduled.trigger.oneTime",
            2 => "startup.scheduled.trigger.daily",
            3 => "startup.scheduled.trigger.weekly",
            4 | 5 => "startup.scheduled.trigger.monthly",
            6 => "startup.scheduled.trigger.onIdle",
            7 => "startup.scheduled.trigger.atCreation",
            8 => "startup.scheduled.trigger.atStartup",
            9 => "startup.scheduled.trigger.atLogOn",
            11 => "startup.scheduled.trigger.onSessionChange",
            _ => "startup.scheduled.trigger.custom",
        };
        if !words.contains(&word) {
            words.push(word);
        }
    }
    words.into_iter().map(tr).collect::<Vec<_>>().join(", ")
}

/// An OLE date as the tab shows it ("2026-12-13 03:00"); empty for no date
/// (0) and for Task Scheduler's "never ran" date (1999-11-30).
pub fn date_text(date: f64) -> String {
    // 2000-01-01 as an OLE date (days since 1899-12-30).
    if date.is_nan() || date < 36_526.0 {
        return String::new();
    }
    // An OLE date is local time already: shown as it is.
    let secs = ((date - 25_569.0) * 86_400.0).round() as i64;
    crate::platform::iso_text(secs)[..16].replacen('T', " ", 1)
}

/// The last run's result: "Success (0x0)", "Running (0x41301)", the code
/// in hex otherwise; empty when Windows gave none or the task never ran.
pub fn result_text(result: Option<i32>) -> String {
    match result.map(|r| r as u32) {
        None | Some(0x41303) => String::new(),
        Some(0) => tr("startup.scheduled.result.success").to_string(),
        Some(0x41301) => tr("startup.scheduled.result.running").to_string(),
        Some(code) => format!("0x{code:X}"),
    }
}

/// `text` with each `%NAME%` that `env` knows replaced by its value; an
/// unknown one is kept as written.
pub fn expand(text: &str, env: fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        let Some(len) = rest[start + 1..].find('%') else { break };
        let name = &rest[start + 1..start + 1 + len];
        out.push_str(&rest[..start]);
        match env(name).filter(|_| !name.is_empty()) {
            Some(value) => out.push_str(&value),
            None => out.push_str(&rest[start..start + len + 2]),
        }
        rest = &rest[start + len + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
pub mod fake {
    //! A Task Scheduler that answers what a test scripted and records what
    //! it was asked; it never touches a real task.

    use super::*;
    use std::sync::Mutex;

    pub struct FakeReader {
        pub listing: Mutex<Result<Listing, String>>,
        pub answer: Mutex<Option<Refusal>>,
        pub asked: Mutex<Vec<String>>,
    }

    impl Default for FakeReader {
        fn default() -> Self {
            FakeReader { listing: Mutex::new(Ok(Listing::default())), answer: Mutex::new(None), asked: Mutex::new(Vec::new()) }
        }
    }

    impl FakeReader {
        pub fn with(tasks: Vec<RawTask>, not_shown: usize) -> Arc<Self> {
            Arc::new(FakeReader { listing: Mutex::new(Ok(Listing { tasks, not_shown, folders_not_read: 0 })), ..Default::default() })
        }
    }

    impl TaskReader for FakeReader {
        fn list(&self) -> Result<Listing, String> {
            self.listing.lock().unwrap().clone()
        }
        fn set_enabled(&self, path: &str, enable: bool) -> Result<(), Refusal> {
            self.asked.lock().unwrap().push(format!("set {path} {enable}"));
            self.answer.lock().unwrap().clone().map_or(Ok(()), Err)
        }
        fn run(&self, path: &str) -> Result<(), Refusal> {
            self.asked.lock().unwrap().push(format!("run {path}"));
            self.answer.lock().unwrap().clone().map_or(Ok(()), Err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeReader;
    use super::*;

    fn env(name: &str) -> Option<String> {
        match name.to_ascii_lowercase().as_str() {
            "windir" => Some(r"C:\Windows".into()),
            "programfiles" => Some(r"C:\Program Files".into()),
            _ => None,
        }
    }

    /// 2026-12-13 03:00 and 2026-12-14 03:00 as OLE dates.
    const LAST: f64 = 46_369.125;
    const NEXT: f64 = 46_370.125;

    fn updater() -> RawTask {
        RawTask {
            path: r"\GoogleUpdateTaskMachineCore".into(),
            program: r#""%ProgramFiles%\Google\Update\GoogleUpdate.exe""#.into(),
            arguments: "/c".into(),
            triggers: vec![9, 2],
            last_run: LAST,
            next_run: NEXT,
            last_result: Some(0),
            enabled: true,
        }
    }

    fn defrag() -> RawTask {
        RawTask {
            path: r"\Microsoft\Windows\Defrag\ScheduledDefrag".into(),
            program: r"%windir%\system32\defrag.exe".into(),
            arguments: "-c -h -o".into(),
            triggers: vec![3],
            last_run: 36_494.0,
            next_run: 0.0,
            last_result: Some(0x41303),
            enabled: false,
        }
    }

    fn source(reader: Arc<FakeReader>) -> TaskScheduler {
        TaskScheduler::over(reader, env)
    }

    #[test]
    fn tasks_are_listed_through_the_reader_with_their_fields_and_missing_ones_empty() {
        let tasks = source(FakeReader::with(vec![updater(), defrag()], 0)).list().unwrap();
        let seen: Vec<_> = tasks
            .iter()
            .map(|t| (t.name.as_str(), t.program.as_str(), t.trigger.as_str(), t.last_run.as_str(), t.next_run.as_str(), t.last_result.as_str(), t.enabled))
            .collect();
        assert_eq!(
            seen,
            [
                (r"\GoogleUpdateTaskMachineCore", r#""%ProgramFiles%\Google\Update\GoogleUpdate.exe" /c"#, "At log on, Daily", "2026-12-13 03:00", "2026-12-14 03:00", "Success (0x0)", Some(true)),
                (r"\Microsoft\Windows\Defrag\ScheduledDefrag", r"%windir%\system32\defrag.exe -c -h -o", "Weekly", "", "", "", Some(false)),
            ],
            "a task that never ran and is not scheduled has no runs and no result"
        );
        assert!(tasks.iter().all(|t| t.can_change && t.can_run));
    }

    #[test]
    fn the_file_whose_publisher_is_checked_is_the_program_with_its_folders_spelled_out() {
        let tasks = source(FakeReader::with(vec![updater(), defrag(), RawTask { path: r"\NoProgram".into(), ..Default::default() }], 0)).list().unwrap();
        let files: Vec<_> = tasks.iter().map(|t| t.program_file.as_str()).collect();
        assert_eq!(files, [r"C:\Program Files\Google\Update\GoogleUpdate.exe", r"C:\Windows\system32\defrag.exe", ""]);
    }

    #[test]
    fn a_task_under_the_microsoft_folder_is_a_system_task() {
        let tasks = source(FakeReader::with(vec![updater(), defrag()], 0)).list().unwrap();
        assert_eq!(tasks.iter().map(|t| t.system).collect::<Vec<_>>(), [false, true]);
        assert!(is_system(r"\microsoft\Office\OfficeTelemetryAgentLogOn"), "in any case");
        assert!(!is_system(r"\MicrosoftEdgeUpdateTaskMachineCore"), "a name that only starts like the folder");
    }

    #[test]
    fn the_tasks_the_account_cannot_read_are_counted_as_not_shown() {
        let source = source(FakeReader::with(vec![updater()], 3));
        assert_eq!(source.not_shown(), 0, "nothing read yet");
        source.list().unwrap();
        assert_eq!(source.not_shown(), 3);
    }

    /// A folder tree: its tasks (`None`: unreadable) or a refusal, and its
    /// subfolders or a refusal.
    #[derive(Clone)]
    struct Tree(Result<Vec<Option<RawTask>>, ()>, Result<Vec<Tree>, ()>);

    impl Folder for Tree {
        fn tasks(&self) -> Result<Vec<Option<RawTask>>, ()> {
            self.0.clone()
        }
        fn folders(&self) -> Result<Vec<Tree>, ()> {
            self.1.clone()
        }
    }

    fn named(path: &str) -> Option<RawTask> {
        Some(RawTask { path: path.into(), ..Default::default() })
    }

    #[test]
    fn a_folder_the_account_cannot_open_is_counted_and_the_rest_still_listed() {
        let tree = Tree(
            Ok(vec![named(r"\Updater"), None]),
            Ok(vec![
                Tree(Err(()), Ok(vec![Tree(Ok(vec![named(r"\Locked\Open\Task")]), Ok(vec![]))])),
                Tree(Ok(vec![named(r"\Half\Task")]), Err(())),
                Tree(Err(()), Err(())),
            ]),
        );
        let mut listing = Listing::default();
        walk(&tree, &mut listing);
        assert_eq!(listing.tasks.iter().map(|t| t.path.as_str()).collect::<Vec<_>>(), [r"\Updater", r"\Locked\Open\Task", r"\Half\Task"]);
        assert_eq!((listing.not_shown, listing.folders_not_read), (1, 3), "a folder refusing both is counted once");
    }

    #[test]
    fn the_folders_task_scheduler_could_not_open_are_said_in_the_sources_notice() {
        let listing = Listing { tasks: vec![updater()], not_shown: 0, folders_not_read: 2 };
        let source = source(Arc::new(FakeReader { listing: std::sync::Mutex::new(Ok(listing)), ..Default::default() }));
        assert_eq!(source.notice(), None, "nothing read yet");
        assert_eq!(source.list().unwrap().len(), 1);
        assert_eq!(source.notice().as_deref(), Some("2 task folders this account cannot open"));
    }

    #[test]
    fn a_reader_that_cannot_list_is_a_source_that_cannot_be_read() {
        let reader = Arc::new(FakeReader { listing: std::sync::Mutex::new(Err("Task Scheduler is not running".into())), ..Default::default() });
        assert_eq!(source(reader).list(), Err("Task Scheduler is not running".to_string()));
    }

    fn task(path: &str) -> ScheduledTask {
        ScheduledTask { name: path.into(), source: ID.into(), can_change: true, can_run: true, ..Default::default() }
    }

    #[test]
    fn off_and_on_set_the_tasks_enabled_flag_and_run_now_asks_it_to_run() {
        let reader = FakeReader::with(vec![], 0);
        let source = source(reader.clone());
        source.set_enabled(&task(r"\GoogleUpdateTaskMachineCore"), false).unwrap();
        source.set_enabled(&task(r"\GoogleUpdateTaskMachineCore"), true).unwrap();
        source.run_now(&task(r"\GoogleUpdateTaskMachineCore")).unwrap();
        assert_eq!(
            *reader.asked.lock().unwrap(),
            [r"set \GoogleUpdateTaskMachineCore false", r"set \GoogleUpdateTaskMachineCore true", r"run \GoogleUpdateTaskMachineCore"]
        );
    }

    #[test]
    fn a_change_refused_for_want_of_rights_says_an_administrator_is_needed() {
        let reader = FakeReader::with(vec![], 0);
        *reader.answer.lock().unwrap() = Some(Refusal::Denied);
        let source = source(reader.clone());
        let owned = task(r"\Microsoft\Windows\Defrag\ScheduledDefrag");
        assert_eq!(source.set_enabled(&owned, false), Err(tr(ADMIN_TO_CHANGE).to_string()));
        assert_eq!(source.run_now(&owned), Err(tr(ADMIN_TO_RUN).to_string()));
        *reader.answer.lock().unwrap() = Some(Refusal::Failed("The task is already running".into()));
        assert_eq!(source.run_now(&owned), Err("The task is already running".to_string()), "any other refusal says what Windows said");
    }

    #[test]
    fn a_key_that_is_not_a_tasks_path_is_refused_without_asking_task_scheduler() {
        let reader = FakeReader::with(vec![], 0);
        let source = source(reader.clone());
        for bad in ["", "\\", "Updater", r"\Folder\", "\\a\0b"] {
            assert_eq!(source.set_enabled(&task(bad), true), Err(tr(NOT_A_TASK).to_string()), "{bad:?}");
            assert_eq!(source.run_now(&task(bad)), Err(tr(NOT_A_TASK).to_string()), "{bad:?}");
        }
        assert!(reader.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn an_unknown_folder_value_is_kept_as_written() {
        assert_eq!(expand(r"%NOPE%\x.exe", env), r"%NOPE%\x.exe");
        assert_eq!(expand("50% off", env), "50% off");
        assert_eq!(result_text(Some(0x8007_0002_u32 as i32)), "0x80070002");
        assert_eq!(result_text(Some(0x41301)), "Running (0x41301)");
    }
}
