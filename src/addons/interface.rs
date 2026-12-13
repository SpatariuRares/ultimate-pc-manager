//! What an add-on is to the host: the [`Addon`] trait, and the capabilities one
//! add-on can lend the others.

use super::*;

/// The interface every add-on implements.
pub trait Addon {
    /// Stable, lowercase identifier (saved in settings); never the shown name.
    fn id(&self) -> &'static str;
    /// The name shown in the menu, the page title and Settings › Add-ons,
    /// in the active language: its row in [`ADDONS`] by default.
    fn name(&self) -> &'static str {
        shown_name(self.id())
    }
    /// One line telling what it is for.
    fn description(&self) -> &'static str;
    /// What it needs from the PC (shown before turning it on).
    fn requirements(&self) -> Requirements;
    /// The resources it uses, in words.
    fn consumption(&self) -> Consumption;
    /// Free or paid: its row in [`ADDONS`]. Only test add-ons override it.
    fn tier(&self) -> Tier {
        tier_of(self.id())
    }
    /// Called when the add-on is turned on; must be cheap and launch no
    /// program (heavy work starts when its page opens or on a user action).
    fn start(&mut self, _context: &AddonContext) {}
    /// Called when the add-on is turned off; stops what can be stopped and
    /// bumps its generation, so late results of older work are dropped.
    fn stop(&mut self) {}
    /// An operation that must not be cut short (install, uninstall,
    /// update) is running. Turning the add-on off then waits for its end
    /// ("turns off when done"); see [`AddonHost::is_stopping`].
    fn uninterruptible(&self) -> bool {
        false
    }
    /// How many threads of its own run now (0 by default). Contract-tested:
    /// none once it is off.
    #[cfg_attr(not(test), allow(dead_code))] // read by the contract tests
    fn threads(&self) -> usize {
        0
    }
    /// Draws its page below the header the app draws (title, Refresh).
    fn ui(&mut self, ui: &mut egui::Ui, page: &mut PageContext);
    /// "Refresh" while its page is open (optional).
    fn refresh(&mut self) {}
    /// Its tile on Summary, below the core cards (optional; none by default).
    fn summary(&mut self, _ui: &mut egui::Ui, _page: &mut PageContext) {}
    /// Its section in Settings (optional; none by default). Values it keeps
    /// stay saved while it is off.
    fn settings_section(&mut self, _ui: &mut egui::Ui, _page: &mut PageContext) {}
    /// Called once for every new performance sample while the add-on is
    /// on, whether its page is open or not (optional). Short work only: it
    /// runs on the UI thread and must stay within [`SAMPLE_HOOK_BUDGET`].
    fn on_sample(&mut self, _sample: &Snapshot) {}
    /// Its controls in the status bar's area on the right (optional; none
    /// by default), drawn right to left. Only drawn while it is on.
    fn status_bar(&mut self, _ui: &mut egui::Ui, _page: &mut PageContext) {}
    /// The title of its menu in the page header (optional; none by
    /// default), e.g. "Disk Space".
    fn menu_title(&self) -> Option<&'static str> {
        None
    }
    /// The items of that menu, drawn inside it while it is open.
    fn header_menu(&mut self, _ui: &mut egui::Ui, _page: &mut PageContext) {}
    /// That menu sits in the app's menu bar (after View) instead of the
    /// page header, still only while its page is open (optional; the
    /// header by default), e.g. "Benchmarks".
    fn menu_in_menu_bar(&self) -> bool {
        false
    }
    /// The line next to its page title (optional; none by default), e.g.
    /// "Connection Management".
    fn subtitle(&self) -> Option<&'static str> {
        None
    }
    /// Its status in the page header, left of the header's buttons
    /// (optional; nothing by default), e.g. the inventory line.
    fn header_status(&mut self, _ui: &mut egui::Ui, _page: &mut PageContext) {}
    /// Called once when its page, drawn in the last frame, is not drawn any
    /// more (another page opened). Drop here what only a visible page
    /// needs. Not for sensors: the host drops a page's sensor interest
    /// itself (see [`AddonContext::sensors`]).
    fn page_hidden(&mut self) {}
    /// Called once when Summary, drawn with its tile in the last frame, is
    /// not drawn any more. Drop here what only a visible tile needs.
    fn summary_hidden(&mut self) {}
    /// Other names `--page` accepts for it (e.g. a longer page id).
    fn aliases(&self) -> &'static [&'static str] {
        &[]
    }
    /// The app's command-line arguments, once at start-up and only while
    /// it is on (optional), for flags it owns (e.g. Disk Space's `--scan`).
    /// Returns true when its flags ask for its page, which then opens
    /// unless `--page` names another one.
    fn command_line(&mut self, _args: &[String]) -> bool {
        false
    }
    /// A problem with its flags worth telling the user (e.g. an invalid
    /// value), asked right after [`Addon::command_line`]; the app puts it
    /// in the status line. None by default.
    fn command_line_error(&mut self) -> Option<String> {
        None
    }
    /// "Packages changed": a job of the install queue (see
    /// [`AddonContext::install_queue`]) ended; `by` is the id of the add-on
    /// that ran it (it may be this one). Told only while it is on, once per
    /// job; reload here what lists installed software (optional).
    fn packages_changed(&mut self, _by: &'static str) {}
    /// The capability it offers when `asked` for it (optional); none by
    /// default. The host asks one capability at a time, so an add-on can
    /// offer several: it answers each it offers with itself and the others
    /// with `None`. Whether an add-on counts as offering it is decided once,
    /// by the lookup that asks (see [`Capability`]).
    fn offers(&mut self, _asked: Asked) -> Option<Capability<'_>> {
        None
    }
    /// The title of the report section it offers while on (optional; none
    /// by default): a fixed declaration, never a reading, so the report can
    /// list the section as not available while the add-on is off.
    fn report_section_title(&self) -> Option<&'static str> {
        None
    }
    /// Its own settings, opaque to the host (optional). `Null`, the
    /// default, means it keeps none of its own and the host keeps the value
    /// last given to it. Saved with the add-on's entry, kept while it is off.
    fn settings(&self) -> serde_json::Value {
        serde_json::Value::Null
    }
    /// Hands it its saved settings (optional): once at start-up, whether it
    /// is on or off, and on [`AddonHost::set_settings`]. Settings it cannot
    /// read give its defaults (see [`read_settings`]).
    fn load_settings(&mut self, _settings: &serde_json::Value) {}
}

/// Lists the capabilities an add-on can offer to the others once: each gets a
/// variant of [`Asked`] (what the host asks for) and of [`Capability`] (what an
/// add-on lends when it is asked), so a capability is never named twice.
macro_rules! capabilities {
    ($($(#[$doc:meta])* $name:ident($offered:path),)*) => {
        /// What the host asks an add-on to offer (see [`Addon::offers`]).
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Asked {
            $($(#[$doc])* $name,)*
        }

        /// What an add-on lends of itself when it is [`Asked`] for a
        /// capability: the variant is the one asked for.
        pub enum Capability<'a> {
            $($name(&'a mut dyn $offered),)*
        }
    };
}

// To add a capability: a trait for it, one line here, a host method that asks
// `provider` (or `providers`) for it, and the add-ons that offer it answering
// that `Asked` in `Addon::offers`.
capabilities! {
    /// Recording sensors for other add-ons' pages (Flight Recorder).
    SensorRecorder(SensorRecorder),
    /// A column in the Processes table and an item in a process's menu
    /// (Connections).
    ProcessColumn(ProcessColumnProvider),
    /// Owning paths, so other add-ons' pages can link to its row (Installed
    /// Apps).
    PathOwner(PathOwner),
    /// Holding work that turning it off or closing the app would lose
    /// (Flight Recorder's recording).
    UnsavedWork(UnsavedWork),
    /// A reason to wait before the app closes (Package Manager's series of
    /// installs).
    CloseWait(CloseWait),
    /// A section of the system report (Drivers, Installed Apps).
    ReportSection(ReportSection),
    /// Reading the mounted drives of the samples (Disk Space, System
    /// Report).
    DiskReader(DiskReader),
    /// Reading the process list of every sample, also while the window is
    /// hidden (Flight Recorder's recording).
    ProcessSampleReader(ProcessSampleReader),
}

/// The process-sample-reader capability: an add-on that, at times, reads
/// what the process list gives each sample (the rows, or the disk rates
/// summed from them) whatever is shown, so the sampler keeps refreshing the
/// list at the update speed while the window is hidden.
pub trait ProcessSampleReader {
    /// It reads every process sample now.
    fn reads_process_samples(&self) -> bool;
}

/// The disk-reader capability: an add-on that reads the mounted drives of
/// the samples ([`Snapshot::disks`]) on its page, and says when it reads
/// them elsewhere, so the sampler lists them only while something reads
/// them.
pub trait DiskReader {
    /// It reads them whatever is shown: a scan waits for the drives.
    fn reads_disks_in_background(&self) -> bool;
    /// Its Summary tile shows them.
    fn shows_disks_on_summary(&self) -> bool;
}

/// Where the add-ons that are on read the mounted drives (see
/// [`DiskReader`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiskReads {
    /// One of them reads them whatever is shown.
    pub background: bool,
    /// The pages that show them, by add-on id.
    pub pages: Vec<&'static str>,
    /// A Summary tile shows them.
    pub summary: bool,
}

/// The report-section capability: what the system report asks an add-on
/// that is on for its section.
pub trait ReportSection {
    /// Its section now, from what it already holds; it may start reading
    /// (off the window's thread) and say so in the section's failure text
    /// until it has read. Keep it cheap.
    fn report_section(&mut self) -> report::Section;
}

/// The Processes column capability: a column in the Processes table and an
/// item in a process's menu, only while the add-on that offers it is on.
pub trait ProcessColumnProvider {
    /// Its column and menu item; keep it cheap.
    fn process_column(&self) -> ProcessColumn;
    /// The figure of each process (by PID) in that column, asked once per
    /// frame while the column shows: it may start reading then (see
    /// [`ProcessColumnProvider::process_column_hidden`]). None until it has
    /// a reading.
    fn process_figures(&mut self, settings: &crate::settings::Settings) -> Option<HashMap<u32, usize>>;
    /// Called once when its column, drawn in the last frame, is not drawn
    /// any more (hidden, or another page opened). Drop here what only the
    /// column needs.
    fn process_column_hidden(&mut self);
    /// Opens its page on the process `pid` (its menu item was chosen); the
    /// app then opens the page.
    fn reveal_process(&mut self, pid: u32);
}

/// The owner-of-paths capability: what Disk Space's link to a row talks to.
pub trait PathOwner {
    /// The name of its row that owns `path` (e.g. the installed app whose
    /// folder holds it). Asked while it is on; keep it cheap.
    fn owner_of(&self, path: &std::path::Path) -> Option<String>;
    /// Shows the row that owns `path` on its page (after
    /// [`PathOwner::owner_of`] named it); the app then opens the page.
    fn reveal(&mut self, path: &std::path::Path);
}

/// The unsaved work capability: what the app asks about before it turns
/// the add-on off or closes.
pub trait UnsavedWork {
    /// Work that turning it off would lose (e.g. a recording running):
    /// the question the app asks first, with Save / Discard / Cancel (see
    /// [`AddonHost::off_question`]). None: nothing would be lost.
    fn unsaved_work(&self) -> Option<&'static str>;
    /// Save on that question: keeps the work (e.g. writes it to a file).
    /// False when it was not saved (dialog cancelled, write failed): the
    /// add-on then stays on with its work.
    fn save_work(&mut self) -> bool;
}

/// The reason to wait before the app closes while the add-on works (e.g. a
/// series of installs).
pub trait CloseWait {
    /// What the app asks before it closes; `None` closes without asking.
    /// See [`AddonHost::close_questions`].
    fn close_reason(&self) -> Option<String>;
}

/// The sensor recorder capability: what Power & Freq's "Record" talks to.
pub trait SensorRecorder {
    /// What it can do now at the update speed `interval_ms`; keep it cheap.
    fn sensor_recording(&self, interval_ms: u64) -> Recording;
    /// Starts (`on`) or stops its sensor recording for another add-on's
    /// page, through its own Record and Stop (see
    /// [`AddonHost::record_sensors`]).
    fn set_sensor_recording(&mut self, on: bool, page: &mut PageContext) -> Result<(), &'static str>;
}

/// What the add-on that records sensors for other pages (Flight Recorder)
/// can do now, as the host tells another add-on's page (see
/// [`SensorRecorder::sensor_recording`] and [`PageContext::recording`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Recording {
    /// It is off (or stopping, or not registered): nothing can be recorded.
    #[default]
    Off,
    /// It is on but cannot start a recording now, for this reason.
    Locked(&'static str),
    /// It can start a recording.
    Ready,
    /// A recording runs.
    Running,
}

/// Said when [`AddonHost::record_sensors`] finds no add-on that records
/// sensors on. Generic: the host does not know which add-on records (a page
/// that names it says so in its own words).
/// A catalog key: translate it where it is shown.
pub const RECORDING_OFF: &str = "addons.recordingOff";
