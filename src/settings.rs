//! Settings saved between runs (a small JSON file in the user's app-data folder).

use serde::{Deserialize, Serialize};

/// Update speeds, by the catalog key of their name, and their interval in
/// milliseconds, fastest first: Fast 4/sec, High 2/sec, Normal 1/sec,
/// Slow 0.5/sec, Paused.
pub const SPEEDS: [(&str, u64); 5] = [
    ("settings.general.speeds.fast", 250),
    ("settings.general.speeds.high", 500),
    ("settings.general.speeds.normal", 1000),
    ("settings.general.speeds.slow", 2000),
    ("settings.general.speeds.paused", 0),
];

/// How often the process list refreshes while the window is minimized, by
/// the catalog key of the choice's name, and the milliseconds between two
/// refreshes (0: at the update speed). The second is the default.
pub const MINIMIZED_PROCESS_RATES: [(&str, u64); 4] = [
    ("settings.general.minimizedRates.updateSpeed", 0),
    ("settings.general.minimizedRates.every5s", crate::sampler::MINIMIZED_PROCESS_MS),
    ("settings.general.minimizedRates.every15s", 15_000),
    ("settings.general.minimizedRates.every60s", 60_000),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub dark: bool,
    pub speed: usize,
    /// "Process list while minimized": the index of the choice in
    /// [`MINIMIZED_PROCESS_RATES`] (every 5 s by default).
    pub minimized_process_list: usize,
    pub always_on_top: bool,
    /// What the window's close button (X, the system's close shortcut)
    /// does: quit (the default) or minimize. File › Exit always quits.
    pub close_button: CloseButton,
    /// The interface language: a catalog code ("en", "it"), or empty to
    /// follow the system (see `i18n::resolve`).
    pub language: String,
    pub start_page: String,
    /// The page shown when the app was closed (the app reopens there).
    pub last_page: String,
    pub bits_per_second: bool,
    pub fahrenheit: bool,
    pub cpu_color: [u8; 3],
    pub mem_color: [u8; 3],
    pub disk_color: [u8; 3],
    pub net_color: [u8; 3],
    pub accent: [u8; 3],
    /// Performance page: the device shown on the right ("cpu", "disk:0", ...).
    pub perf_device: String,
    /// CPU graph: one cell per logical processor ("CPUs Expanded") or overall.
    pub perf_logical: bool,
    /// Draw kernel time under CPU utilisation ("Show kernel times").
    pub perf_kernel: bool,
    /// GPU graph: one cell per engine ("Engines") or overall.
    pub perf_gpu_engines: bool,
    /// Processes: children under their parent ("Process tree") or a flat
    /// list.
    pub process_tree: bool,
    /// Processes: a process that ends stays a short while, tinted ("Show
    /// exited processes").
    pub show_exited: bool,
    /// Processes: each process's CPU is a moving average of its readings
    /// ("Smooth CPU readings").
    pub smooth_cpu: bool,
    /// Processes: a row whose figures changed is lit a moment ("Highlight
    /// Process Updates", a Settings item).
    pub highlight_updates: bool,
    /// Processes: Memory, Disk and Peak memory as a percent of the
    /// machine's ("Resource values ▸ Percents") instead of values.
    pub process_percents: bool,
    /// Processes: the table's columns and sort.
    pub process_table: ProcessTable,
    /// "Show Task Manager in Reports": Processes lists the app itself (off
    /// by default).
    pub show_self_in_reports: bool,
    /// "Hide Microsoft Services and Processes": Processes leaves out the
    /// programs with a verified Microsoft Windows signature.
    pub hide_microsoft: bool,
    /// "Ask before applying Efficiency mode": Efficiency mode asks first
    /// (on by default; "Don't ask again" turns it off).
    pub ask_efficiency: bool,
    /// "Answer AI clients (MCP)": while the app is open, AI clients started
    /// with `--mcp` read it through a local endpoint (off by default).
    pub answer_ai_clients: bool,
    /// Startup apps: the column the list is sorted by.
    pub startup_sort: TableSort,
    /// Services: the column the list is sorted by.
    pub services_sort: TableSort,
    /// Add-ons by id: `{ "enabled": bool, "settings": <opaque>, ... }`.
    /// Missing means on. Read and written through `AddonHost`.
    pub addons: serde_json::Value,
    /// Root fields this version does not know (written by a newer one),
    /// kept so that saving does not erase them.
    #[serde(flatten)]
    pub unknown: serde_json::Map<String, serde_json::Value>,
    /// The saved `dark` while `--theme` replaces it for this run.
    #[serde(skip)]
    saved_dark: Option<bool>,
}

/// What the window's close button does. #198 adds a third choice, hiding
/// to the notification area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloseButton {
    /// The app quits (after its usual questions).
    #[default]
    Quit,
    /// The window is minimized; the app keeps running.
    Minimize,
}

impl CloseButton {
    /// Every choice, with the catalog key of its name, in the order shown.
    pub const CHOICES: [(CloseButton, &'static str); 2] = [(CloseButton::Quit, "settings.general.closeButtons.quit"), (CloseButton::Minimize, "settings.general.closeButtons.minimize")];
}

/// A table sorted by a click on a column heading: the column, by its
/// heading, and the direction. No column keeps the order the list was read
/// in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TableSort {
    /// The heading of the column sorted by; empty for none.
    pub column: String,
    /// Z to A, largest first.
    pub descending: bool,
}

impl TableSort {
    /// The sort after a click on `heading`: the column already sorted by
    /// turns around, another sorts A to Z, smallest first.
    pub fn clicked(&self, heading: &str) -> TableSort {
        TableSort { column: heading.to_owned(), descending: self.column == heading && !self.descending }
    }

    /// What `heading` shows: `Some(descending)` while the list is sorted
    /// by it.
    pub fn shown(&self, heading: &str) -> Option<bool> {
        (self.column == heading).then_some(self.descending)
    }

    /// `ascending`, the order of two rows A to Z, in this sort's direction.
    pub fn directed(&self, ascending: std::cmp::Ordering) -> std::cmp::Ordering {
        if self.descending {
            ascending.reverse()
        } else {
            ascending
        }
    }
}

/// What a page changed in the settings: the settings it was drawn with and
/// the ones it asks for. Applying it changes only the fields that differ
/// between the two, so a change made in the same frame by another page (or
/// by an add-on) is never undone.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsChange {
    before: Settings,
    after: Settings,
}

impl SettingsChange {
    /// The change from `before` (what the page was drawn with) to `after`.
    pub fn new(before: &Settings, after: Settings) -> Self {
        SettingsChange { before: before.clone(), after }
    }

    /// Sets, in `current`, every field this change changed.
    pub fn apply(&self, current: &mut Settings) {
        let (Ok(serde_json::Value::Object(before)), Ok(serde_json::Value::Object(after)), Ok(serde_json::Value::Object(mut now))) =
            (serde_json::to_value(&self.before), serde_json::to_value(&self.after), serde_json::to_value(&*current))
        else {
            return;
        };
        for key in before.keys().chain(after.keys()) {
            if before.get(key) != after.get(key) {
                match after.get(key) {
                    Some(value) => now.insert(key.clone(), value.clone()),
                    None => now.remove(key),
                };
            }
        }
        let saved_dark = if self.before.saved_dark != self.after.saved_dark { self.after.saved_dark } else { current.saved_dark };
        if let Ok(mut merged) = serde_json::from_value::<Settings>(serde_json::Value::Object(now)) {
            merged.saved_dark = saved_dark;
            *current = merged;
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            dark: true,
            speed: 2,
            minimized_process_list: 1,
            always_on_top: false,
            close_button: CloseButton::Quit,
            language: String::new(),
            start_page: "Last used".into(),
            last_page: "summary".into(),
            bits_per_second: true,
            fahrenheit: false,
            cpu_color: GraphColor::Cpu.original(),
            mem_color: GraphColor::Memory.original(),
            disk_color: GraphColor::Disk.original(),
            net_color: GraphColor::Network.original(),
            accent: GraphColor::Values.original(),
            perf_device: "cpu".into(),
            perf_logical: true,
            perf_kernel: true,
            perf_gpu_engines: true,
            process_tree: true,
            show_exited: true,
            smooth_cpu: false,
            highlight_updates: true,
            process_percents: false,
            process_table: ProcessTable::default(),
            show_self_in_reports: false,
            hide_microsoft: false,
            ask_efficiency: true,
            answer_ai_clients: false,
            startup_sort: TableSort::default(),
            services_sort: TableSort::default(),
            addons: serde_json::Value::Object(Default::default()),
            unknown: Default::default(),
            saved_dark: None,
        }
    }
}

/// The Processes table's saved layout: column order, hidden columns,
/// column widths and the sort column and direction. Columns are named by
/// their keys (the Processes page's column table); a key this version does
/// not know is kept, so a newer version's columns survive a save.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcessTable {
    /// Every column the user has laid out, hidden ones too, left to right.
    /// Empty until the user moves, hides or shows a column; a column
    /// missing from it is new and takes its default place and visibility.
    pub column_order: Vec<String>,
    /// The columns of `column_order` the user hid.
    pub hidden_columns: Vec<String>,
    /// Widths in points of the columns the user resized.
    pub column_widths: std::collections::BTreeMap<String, f32>,
    /// The key of the column the table is sorted by.
    pub sort_column: String,
    /// "descending" (largest first) or "ascending".
    pub sort_direction: String,
    /// The Process Inspector window's width in points, as last resized.
    pub inspector_width: f32,
    /// The File activity window's width in points, as last resized.
    pub file_activity_width: f32,
}

/// The Process Inspector's width before the user resizes it.
pub const INSPECTOR_WIDTH: f32 = 620.0;

/// The File activity window's width before the user resizes it.
pub const FILE_ACTIVITY_WIDTH: f32 = 760.0;

impl Default for ProcessTable {
    /// All columns visible, sorted by Memory, largest first.
    fn default() -> Self {
        ProcessTable {
            column_order: Vec::new(),
            hidden_columns: Vec::new(),
            column_widths: Default::default(),
            sort_column: "memory".into(),
            sort_direction: "descending".into(),
            inspector_width: INSPECTOR_WIDTH,
            file_activity_width: FILE_ACTIVITY_WIDTH,
        }
    }
}

/// The name of the app's data folders, in %APPDATA% and %LOCALAPPDATA%.
pub const DATA_FOLDER: &str = crate::app_folders::APP_FOLDER;

/// Their name before the app was renamed "Ultimate PC Manager".
const OLD_DATA_FOLDER: &str = "MyTaskManager";

/// The app's data folder (%APPDATA%\UltimatePCManager), where its settings and
/// the add-ons' files live.
pub fn app_dir() -> Option<std::path::PathBuf> {
    crate::app_folders::config()
}

/// Renames the data folders of the old name ("MyTaskManager") to the new
/// one, once, so settings and histories survive the rename. A folder of the
/// new name, once there, is left as it is.
pub fn move_old_data_folders() {
    for base in crate::app_folders::legacy_bases() {
        let (old, new) = (base.join(OLD_DATA_FOLDER), base.join(DATA_FOLDER));
        if old.is_dir() && !new.exists() {
            let _ = std::fs::rename(old, new);
        }
    }
}

/// A graph colour the settings keep, one row in Settings › Appearance. Its
/// default is the built-in palette (`theme::GraphPalette`); the user can
/// still pick their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphColor {
    Cpu,
    Memory,
    Disk,
    Network,
    /// Figures and values next to graphs (saved as `accent`).
    Values,
}

impl GraphColor {
    pub const ALL: [GraphColor; 5] =
        [GraphColor::Cpu, GraphColor::Memory, GraphColor::Disk, GraphColor::Network, GraphColor::Values];

    /// The catalog key of its name.
    pub fn key(self) -> &'static str {
        match self {
            GraphColor::Cpu => "colors.graphs.cpu",
            GraphColor::Memory => "colors.graphs.memory",
            GraphColor::Disk => "colors.graphs.disk",
            GraphColor::Network => "colors.graphs.network",
            GraphColor::Values => "colors.graphs.values",
        }
    }

    /// Its name, in the active language.
    pub fn label(self) -> &'static str {
        crate::i18n::t(self.key())
    }

    /// The catalog key of what the colour paints, under its name, if it
    /// says it.
    pub fn sub_key(self) -> Option<&'static str> {
        match self {
            GraphColor::Cpu => Some("colors.graphs.cpuSub"),
            GraphColor::Memory => None,
            GraphColor::Disk => Some("colors.graphs.diskSub"),
            GraphColor::Network => None,
            GraphColor::Values => Some("colors.graphs.valuesSub"),
        }
    }

    /// The row's built-in colour, from the default palette.
    pub fn original(self) -> [u8; 3] {
        let g = crate::theme::Theme::of(crate::theme::Mode::Dark).graphs;
        let c = match self {
            GraphColor::Cpu => g.cpu,
            GraphColor::Memory => g.memory,
            GraphColor::Disk => g.disk,
            GraphColor::Network => g.network,
            GraphColor::Values => g.value,
        };
        [c.r(), c.g(), c.b()]
    }

    /// The defaults of earlier versions: Windows' classic colours with the
    /// old accent, then the bright palette before the mint one. Saved
    /// unchanged, one of them means the user never chose a colour.
    fn old_defaults(self) -> [[u8; 3]; 2] {
        match self {
            GraphColor::Cpu => [[0x11, 0x7d, 0xbb], [0x31, 0xd1, 0xff]],
            GraphColor::Memory => [[0x8b, 0x12, 0xae], [0xbe, 0x69, 0xff]],
            GraphColor::Disk => [[0x4d, 0xa6, 0x0c], [0x36, 0xd3, 0x66]],
            GraphColor::Network => [[0xa7, 0x4f, 0x01], [0x39, 0xb1, 0xff]],
            GraphColor::Values => [[0x60, 0xa5, 0xfa], [0x53, 0xbe, 0xfa]],
        }
    }

    pub fn get(self, s: &Settings) -> [u8; 3] {
        match self {
            GraphColor::Cpu => s.cpu_color,
            GraphColor::Memory => s.mem_color,
            GraphColor::Disk => s.disk_color,
            GraphColor::Network => s.net_color,
            GraphColor::Values => s.accent,
        }
    }

    pub fn get_mut(self, s: &mut Settings) -> &mut [u8; 3] {
        match self {
            GraphColor::Cpu => &mut s.cpu_color,
            GraphColor::Memory => &mut s.mem_color,
            GraphColor::Disk => &mut s.disk_color,
            GraphColor::Network => &mut s.net_color,
            GraphColor::Values => &mut s.accent,
        }
    }

    pub fn is_original(self, s: &Settings) -> bool {
        self.get(s) == self.original()
    }

    /// "Use default": this row goes back to its built-in colour.
    pub fn use_original(self, s: &mut Settings) {
        *self.get_mut(s) = self.original();
    }
}

/// The settings file. Tests have none: nothing they do reads or writes the
/// user's real settings.
fn path() -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(app_dir()?.join("settings.json"))
}

impl Settings {
    pub fn load() -> Self {
        path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|s| Self::from_json(&s))
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Some(p) = path() {
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(p, self.to_json());
        }
    }

    /// Reads the settings file's text. Text that is not a JSON object gives
    /// the defaults; a field that cannot be read falls back to its default
    /// alone, so one bad value never erases the others.
    /// Graph colours still at an earlier version's default move to the
    /// built-in palette.
    pub fn from_json(text: &str) -> Self {
        let mut s = Self::parse(text);
        s.migrate_colors();
        s
    }

    /// A saved colour equal to an earlier version's default was never chosen
    /// by the user: it becomes the built-in one. Any other colour is a choice
    /// and stays.
    fn migrate_colors(&mut self) {
        for c in GraphColor::ALL {
            if c.old_defaults().contains(&c.get(self)) {
                c.use_original(self);
            }
        }
    }

    fn parse(text: &str) -> Self {
        let Ok(serde_json::Value::Object(raw)) = serde_json::from_str::<serde_json::Value>(text) else {
            return Self::default();
        };
        if let Ok(s) = serde_json::from_value(serde_json::Value::Object(raw.clone())) {
            return s;
        }
        let mut good = match serde_json::to_value(Self::default()) {
            Ok(serde_json::Value::Object(m)) => m,
            _ => return Self::default(),
        };
        for (key, value) in raw {
            let previous = good.insert(key.clone(), value);
            if serde_json::from_value::<Self>(serde_json::Value::Object(good.clone())).is_err() {
                match previous {
                    Some(v) => good.insert(key, v),
                    None => good.remove(&key),
                };
            }
        }
        serde_json::from_value(serde_json::Value::Object(good)).unwrap_or_default()
    }

    /// The settings file's text, unknown fields included.
    pub fn to_json(&self) -> String {
        match self.saved_dark {
            Some(dark) => serde_json::to_string_pretty(&Settings { dark, ..self.clone() }),
            None => serde_json::to_string_pretty(self),
        }
        .unwrap_or_default()
    }

    /// Uses the dark or light theme for this run only (`--theme`): saving
    /// keeps the theme that was saved.
    pub fn theme_for_this_run(&mut self, dark: bool) {
        self.saved_dark.get_or_insert(self.dark);
        self.dark = dark;
    }

    /// The user picks the theme: it is saved, even during a `--theme` run.
    pub fn set_dark(&mut self, dark: bool) {
        self.saved_dark = None;
        self.dark = dark;
    }

    /// The theme of the dark or light setting, its graph colours the saved
    /// ones (CPU, memory, disk, network and values). Pages draw graphs with
    /// it, so a colour picked in Settings › Appearance applies everywhere; the colours the
    /// settings don't keep stay the built-in ones.
    pub fn theme(&self) -> crate::theme::Theme {
        let mut t = crate::theme::Theme::of(crate::theme::Mode::from_dark(self.dark));
        let colour = |c: GraphColor| {
            let [r, g, b] = c.get(self);
            egui::Color32::from_rgb(r, g, b)
        };
        let g = &mut t.graphs;
        (g.cpu, g.memory, g.disk, g.network, g.value) =
            (colour(GraphColor::Cpu), colour(GraphColor::Memory), colour(GraphColor::Disk), colour(GraphColor::Network), colour(GraphColor::Values));
        t
    }

    pub fn interval_ms(&self) -> u64 {
        SPEEDS.get(self.speed).map(|s| s.1).unwrap_or(1000)
    }

    /// The milliseconds between two refreshes of the process list while the
    /// window is minimized (0: at the update speed); an unknown choice
    /// gives the default, every 5 s.
    pub fn minimized_process_ms(&self) -> u64 {
        MINIMIZED_PROCESS_RATES.get(self.minimized_process_list).map(|r| r.1).unwrap_or(crate::sampler::MINIMIZED_PROCESS_MS)
    }
}

#[cfg(test)]
mod tests;
