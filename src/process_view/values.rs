//! What a column shows beside the sampler's facts: the add-ons' figures,
//! the program files' texts, how two processes compare in a column, and
//! a figure as a share of the machine's totals.

use super::*;

/// The figures of the add-ons' columns drawn now: by add-on id, each
/// process's figure by PID. An add-on without a reading yet has none.
pub type Figures = std::collections::HashMap<&'static str, std::collections::HashMap<u32, usize>>;

/// A process's figure in an add-on's column: None while the add-on has no
/// reading; 0 for a process it has nothing for.
pub fn figure_of(figures: &Figures, addon: &str, pid: u32) -> Option<usize> {
    figures.get(addon).map(|by_pid| by_pid.get(&pid).copied().unwrap_or(0))
}

/// What the columns read from a process's program file show (Publisher,
/// Description; marked additions), by the file's path. Filled for the
/// columns drawn, like [`Figures`]; a path not read yet shows nothing.
#[derive(Clone, Debug, Default)]
pub struct FileTexts {
    /// The verified signer, or "Not verified".
    pub publisher: HashMap<String, String>,
    /// The file's version-details description.
    pub description: HashMap<String, String>,
}

impl FileTexts {
    /// What column `col` shows for the program file `exe` (empty for a
    /// column that does not read the file).
    pub fn of(&self, col: ProcCol, exe: &str) -> &str {
        let by_path = match col {
            ProcCol::Publisher => &self.publisher,
            ProcCol::Description => &self.description,
            _ => return "",
        };
        by_path.get(exe).map_or("", String::as_str)
    }
}

/// How two processes compare in a column, smallest first (an add-on's
/// column by its figures, no figure lowest; a file's column by its text,
/// case aside).
pub fn compare(col: ProcCol, a: &ProcRow, b: &ProcRow, figures: &Figures, files: &FileTexts) -> Ordering {
    use std::cmp::Ordering::Equal;
    // Priorities compare by rank, Low below Realtime; unknown lowest.
    let rank = |p: &ProcRow| crate::process_actions::PRIORITIES.iter().rev().position(|c| *c == p.priority);
    match col {
        ProcCol::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        ProcCol::Pid => a.pid.cmp(&b.pid),
        ProcCol::Status => a.status.cmp(&b.status),
        ProcCol::User => a.user.cmp(&b.user),
        ProcCol::Cpu => a.cpu.partial_cmp(&b.cpu).unwrap_or(Equal),
        ProcCol::Mem => a.mem.cmp(&b.mem),
        ProcCol::DiskRead => a.disk_read.partial_cmp(&b.disk_read).unwrap_or(Equal),
        ProcCol::DiskWrite => a.disk_write.partial_cmp(&b.disk_write).unwrap_or(Equal),
        ProcCol::Threads => a.threads.cmp(&b.threads),
        ProcCol::Gpu => a.gpu.partial_cmp(&b.gpu).unwrap_or(Equal),
        ProcCol::PeakMem => a.peak_mem.cmp(&b.peak_mem),
        ProcCol::CpuTime => a.cpu_time.cmp(&b.cpu_time),
        ProcCol::PageFaults => a.page_faults.cmp(&b.page_faults),
        ProcCol::Handles => a.handles.cmp(&b.handles),
        ProcCol::Priority => rank(a).cmp(&rank(b)),
        ProcCol::Arch => a.arch.cmp(b.arch),
        ProcCol::Cmd => a.cmd.cmp(&b.cmd),
        ProcCol::Publisher | ProcCol::Description => files.of(col, &a.exe).to_lowercase().cmp(&files.of(col, &b.exe).to_lowercase()),
        ProcCol::Addon(id) => figure_of(figures, id, a.pid).cmp(&figure_of(figures, id, b.pid)),
    }
}

/// The machine's totals a process's figures are a share of (Resource
/// values ▸ Percents).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    /// Physical memory, bytes.
    pub mem: u64,
    /// The machine's disk read and write rates, bytes per second.
    pub disk_read: f64,
    pub disk_write: f64,
}

/// A process's figure in `col` as a percent of the machine's: Memory and
/// Peak memory of the physical memory, Disk read and Disk write of the
/// machine's rate (0 while the disk is idle); CPU and GPU already are.
/// None for the other columns.
pub fn percent(col: ProcCol, row: &ProcRow, totals: &Totals) -> Option<f32> {
    let share = |part: f64, whole: f64| if whole > 0.0 { (part / whole * 100.0) as f32 } else { 0.0 };
    match col {
        ProcCol::Cpu => Some(row.cpu),
        ProcCol::Gpu => Some(row.gpu),
        ProcCol::Mem => Some(share(row.mem as f64, totals.mem as f64)),
        ProcCol::PeakMem => Some(share(row.peak_mem as f64, totals.mem as f64)),
        ProcCol::DiskRead => Some(share(row.disk_read, totals.disk_read)),
        ProcCol::DiskWrite => Some(share(row.disk_write, totals.disk_write)),
        _ => None,
    }
}
