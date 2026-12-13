//! Page actions: the shared actions a page asks for while it is drawn,
//! which the app runs after drawing, and the texts said when Windows
//! Explorer does not end or restart or cannot reveal an item.

/// A shared action a page asks for while it is drawn; the app runs the
/// queue after drawing.
#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    End { pid: u32, force: bool, tree: bool, name: String },
    /// The same end for several processes (several rows selected on
    /// Processes).
    EndMany { pids: Vec<u32>, force: bool, tree: bool },
    Priority(u32, &'static str),
    OpenLocation(String),
    SearchOnline(String),
    Copy(String),
    Service(crate::system_lists::ServiceKey, &'static str),
    /// Enable or disable a startup entry, named by its stable id.
    Startup(String, bool),
    /// Turn a scheduled task off or on, named by its stable id.
    ScheduledEnable(String, bool),
    /// Run a scheduled task now, named by its stable id.
    RunScheduled(String),
    /// A short message in the status bar.
    Say(String),
    /// Opens Windows' Power Options (the app never changes the plan).
    OpenPowerOptions,
    /// File Explorer opens the item's folder with the item selected; a
    /// failure says "File Explorer could not reveal this item.".
    ShowInExplorer(std::path::PathBuf),
    /// Opens the page of another add-on on the row that owns `path` (see
    /// [`PageContext::owner_of`](super::PageContext::owner_of)); nothing
    /// when that add-on is off.
    ShowIn { addon: &'static str, path: std::path::PathBuf },
    /// Opens the page of the add-on with this id (e.g. from its Summary
    /// tile); nothing when that add-on is off.
    OpenPage(&'static str),
    /// Opens Settings › Add-ons with the add-on of this id selected, to
    /// turn it on (e.g. the system report's section of an add-on that is off).
    ManageAddon(&'static str),
    /// Opens one of the core pages (e.g. Processes from Summary's "See
    /// every process").
    OpenCore(crate::addons::Core),
    /// Opens Processes with the process of this PID selected.
    GoToProcess(u32),
    /// Opens the page of the add-on with this id on the process `pid` (the
    /// item its Processes column adds to a process's menu); nothing when
    /// that add-on is off.
    ShowProcessIn { addon: &'static str, pid: u32 },
    /// Opens the Process Inspector window of the process of this PID.
    Inspect(u32),
    /// Analyze wait chain: opens the wait chain window of the process of
    /// this PID, which walks its threads' wait chains off the UI thread.
    AnalyzeWaitChain(u32),
    /// Resource values: the Processes table shows Memory, Disk and Peak
    /// memory as percents of the machine's, or as values (saved).
    ResourceValues { percents: bool },
    /// Sets the app's update speed (an index of `settings::SPEEDS`; the
    /// last is Paused), as View › Update speed and Settings do.
    UpdateSpeed(usize),
    /// Asks where to save `text` as a CSV file, offering `file_name`.
    ExportCsv { file_name: &'static str, text: String },
    /// Suspends every thread of each process (NtSuspendProcess).
    Suspend(Vec<u32>),
    /// Resumes each suspended process (NtResumeProcess).
    Resume(Vec<u32>),
    /// Efficiency mode: each process gets power throttling and the Low
    /// priority class. The Processes page asks first while "Ask before
    /// applying Efficiency mode" is on.
    Efficiency(Vec<u32>),
    /// An item of the Processes page's Process View, also the View
    /// submenu of a process's menu.
    ProcessView(crate::page_processes::ProcView),
    /// Restart on the shell's Windows Explorer (the process of this PID):
    /// ends it and starts explorer.exe again.
    RestartExplorer(u32),
    /// Follow process (`Some`) or Stop following (`None`): the followed
    /// row stays selected and in view across snapshots and sorts.
    Follow(Option<u32>),
    /// Go to service(s): opens Services on the services the process `pid`
    /// hosts, with `service` (a service row's own) or its first selected.
    GoToServices { pid: u32, service: Option<String> },
    /// Set affinity: each process may run only on the logical processors
    /// whose bits are set in the mask.
    Affinity(Vec<u32>, u64),
    /// Opens the File activity window of the process of this PID.
    FileActivity(u32),
    /// "Restart as Administrator": starts this app again elevated (UAC
    /// asks) on Processes and closes this window; a refusal is said.
    RestartAsAdministrator,
    /// A change of the settings the Processes page asks for.
    Processes(crate::page_processes::ProcessesChange),
    /// Create memory dump file: a full dump of the process `pid` (named
    /// `name`) goes to the temp folder, off the UI thread; once written the
    /// app asks "Show it in File Explorer?".
    Dump { pid: u32, name: String },
    /// UAC virtualization: each process's token has it switched the other
    /// way (TokenVirtualizationEnabled).
    UacVirtualization(Vec<u32>),
    /// Bring to front: the process's main window comes to the foreground.
    BringToFront(u32),
    /// Starts (true) or stops (false) the sensor recording of the add-on
    /// that records sensors for other pages (see
    /// [`crate::addons::AddonHost::record_sensors`]); nothing when it is off.
    RecordSensors(bool),
    /// Settings or Colors changed settings: the app keeps these, saves
    /// them and acts on what changed (the sampler's interval, the
    /// signatures Hide Microsoft Services and Processes needs).
    ChangeSettings(crate::settings::SettingsChange),
    /// Settings › Add-ons: turns the add-on on or off and saves the choice.
    SetAddon(&'static str, bool),
    /// Refresh now (the Refresh button of a page that draws its own header).
    Refresh,
    /// A choice Performance saves (see [`crate::page_perf::PerfSetting`]).
    PerfSetting(crate::page_perf::PerfSetting),
}

/// Said when Restart ends Windows Explorer but explorer.exe does not start
/// again.
pub const EXPLORER_NOT_RESTARTED: &str = "Task Manager ended Windows Explorer, but it did not start again. Use Run new task to start explorer.exe.";

/// Said, before the reason, when Restart cannot end Windows Explorer.
pub const EXPLORER_NOT_ENDED: &str = "Task Manager could not end Windows Explorer.";

/// Said when [`Action::ShowInExplorer`] fails.
pub const REVEAL_FAILED: &str = "File Explorer could not reveal this item.";
