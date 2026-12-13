//! The Processes page's view: the snapshot's rows plus the view options in,
//! the ordered lines to draw out (group headers and process rows, with their
//! tree depth, chevron and the sums a tree parent shows). The page only
//! draws what `view` returns.
//!
//! Later slices add to it without reshaping it: exited rows and statuses
//! keep their state in `ViewState`; smoothing, highlights, values or
//! percents, hiding the app itself or Microsoft's processes, selections and
//! the services under a host process add fields to `ViewOptions`,
//! `ViewState` or `ProcessLine`.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::app::ProcCol;
use crate::i18n::{t as tr, tf};
use crate::sampler::{ProcRow, ServiceInfo};
use crate::settings::Settings;

mod selection;
mod values;

pub use selection::*;
pub use values::*;

/// The two groups of the table, Apps first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    /// Processes that own a visible top-level window.
    Apps,
    /// Every other process.
    Background,
}

impl Group {
    /// Both groups, in the order the table shows them.
    pub const ALL: [Group; 2] = [Group::Apps, Group::Background];

    /// The group's header: "Apps (15)", "Background processes (49)".
    pub fn title(self, count: usize) -> String {
        match self {
            Group::Apps => tf("processes.groups.apps", &[("count", &count)]),
            Group::Background => tf("processes.groups.background", &[("count", &count)]),
        }
    }
}

/// What the user chose for the view; the page builds it each frame.
#[derive(Clone, Debug)]
pub struct ViewOptions {
    /// Process tree on: children under their parent. Off: a flat list.
    pub tree: bool,
    /// The filter box's text: name, user or command contain it, or it is
    /// the PID.
    pub filter: String,
    /// The column sorted by and whether the largest comes first.
    pub sort: (ProcCol, bool),
    /// The add-ons' column figures, for sorting by an add-on's column.
    pub figures: Figures,
    /// What the Publisher and Description columns show, for sorting by them.
    pub files: FileTexts,
    /// The processes Settings keeps out of the table.
    pub hide: Hide,
    /// Show exited processes: processes that ended stay a short while.
    pub show_exited: bool,
    /// Smooth CPU readings: each process's CPU is a moving average of its
    /// readings instead of the last one.
    pub smooth: bool,
    /// Highlight Process Updates: a row whose figures changed is lit for
    /// [`LIT_FOR`]; off, no row is lit.
    pub highlight: bool,
    /// The time of this frame, to tell which rows are still lit.
    pub now: Instant,
    /// The services each host process runs, by the host's PID: in the
    /// tree they are its first children.
    pub services: Services,
}

/// The running services by the PID of the process that hosts them.
pub type Services = Arc<HashMap<u32, Vec<ServiceInfo>>>;

impl Default for ViewOptions {
    fn default() -> Self {
        ViewOptions {
            tree: true,
            filter: String::new(),
            sort: (ProcCol::Mem, true),
            figures: Figures::new(),
            files: FileTexts::default(),
            hide: Hide::default(),
            show_exited: true,
            smooth: false,
            highlight: true,
            now: Instant::now(),
            services: Services::default(),
        }
    }
}

/// Why Settings keeps a process out of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hidden {
    /// The app itself, while "Show Task Manager in Reports" is off.
    Own,
    /// Its program file carries a verified Microsoft Windows signature and
    /// "Hide Microsoft Services and Processes" is on.
    Microsoft,
}

/// The processes Settings keeps out of the table. The default hides none.
#[derive(Clone, Debug, Default)]
pub struct Hide {
    /// The app's own PID, while "Show Task Manager in Reports" is off.
    pub own_pid: Option<u32>,
    /// While "Hide Microsoft Services and Processes" is on: the program
    /// files known to carry a verified Microsoft Windows signature (a file
    /// not checked yet is shown).
    pub microsoft: Option<Arc<HashSet<String>>>,
}

impl Hide {
    /// What `settings` hide: the app (`own_pid`) unless it is shown in
    /// reports, and the `microsoft` program files while that option is on.
    pub fn new(settings: &Settings, own_pid: u32, microsoft: Arc<HashSet<String>>) -> Self {
        Hide { own_pid: (!settings.show_self_in_reports).then_some(own_pid), microsoft: settings.hide_microsoft.then_some(microsoft) }
    }

    /// Why `p` is kept out of the table, if it is.
    pub fn why(&self, p: &ProcRow) -> Option<Hidden> {
        if self.own_pid == Some(p.pid) {
            Some(Hidden::Own)
        } else if self.microsoft.as_ref().is_some_and(|m| m.contains(&p.exe)) {
            Some(Hidden::Microsoft)
        } else {
            None
        }
    }
}

/// The status of a process that has ended and is kept for a while. The
/// statuses are what the systems' code gives and the page compares;
/// [`status_label`] gives the words drawn.
pub const EXITED: &str = "Exited";

/// The words drawn for a process's `status` in the active language; a
/// status the catalog does not name is drawn as it is.
pub fn status_label(status: &str) -> &str {
    match status {
        "Running" => tr("processes.status.running"),
        "Suspended" => tr("processes.status.suspended"),
        "Not responding" => tr("processes.status.notResponding"),
        EXITED => tr("processes.status.exited"),
        other => other,
    }
}

/// How long an exited process stays in the table (Show exited processes).
pub const EXITED_FOR: Duration = Duration::from_secs(3);

/// How long a row stays lit after its figures changed (Highlight Process
/// Updates).
pub const LIT_FOR: Duration = Duration::from_secs(1);

/// The weight of a new CPU reading in the smoothed figure (Smooth CPU
/// readings): the rest is the figure so far.
pub const SMOOTHING: f32 = 0.3;

/// What the page keeps between frames: which tree rows are open, which
/// groups are folded, and the processes that have just ended.
#[derive(Clone, Debug, Default)]
pub struct ViewState {
    /// PIDs of the tree parents whose children show.
    pub expanded: HashSet<u32>,
    /// Groups whose rows are hidden under their header.
    pub folded: HashSet<Group>,
    /// The letters typed to jump to a row.
    pub type_ahead: TypeAhead,
    /// The rows of the last sample, by PID, to notice which ones end.
    last: HashMap<u32, ProcRow>,
    /// Processes that have ended, as last seen (status "Exited"), and
    /// when their end was noticed.
    exited: HashMap<u32, (ProcRow, Instant)>,
    /// Each live process's smoothed CPU (Smooth CPU readings).
    smoothed: HashMap<u32, f32>,
    /// When each process's CPU or Memory last changed, to light its row.
    lit: HashMap<u32, Instant>,
}

/// A tree row's chevron.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chevron {
    /// No children: no chevron.
    Leaf,
    /// Children hidden (pointing right).
    Closed,
    /// Children shown (pointing down).
    Open,
}

/// A group header line.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupLine {
    pub group: Group,
    /// The processes in the group, those inside closed trees included.
    pub count: usize,
    pub folded: bool,
}

/// A process line.
#[derive(Clone, Debug)]
pub struct ProcessLine {
    /// The process; a tree parent carries its tree's sums in Memory, Disk
    /// read, Disk write, Threads and GPU.
    pub row: ProcRow,
    /// 0 for a top row, 1 for its children, and so on.
    pub depth: usize,
    pub chevron: Chevron,
    /// The process has ended: drawn tinted red, its GPU "Unavailable".
    pub exited: bool,
    /// Its CPU or Memory changed less than [`LIT_FOR`] ago and Highlight
    /// Process Updates is on: its CPU cell is lit.
    pub lit: bool,
}

impl ProcessLine {
    /// Whether the line shows a value in `col`: a tree parent reads as a
    /// total and leaves the per-process fields (User name, Peak memory,
    /// CPU time, Page faults, Handles, Priority) empty; a service under its
    /// host has no figures of its own (only Name, PID, Status, User name).
    pub fn shows(&self, col: ProcCol) -> bool {
        if self.row.service.is_some() {
            return matches!(col, ProcCol::Name | ProcCol::Pid | ProcCol::Status | ProcCol::User);
        }
        self.chevron == Chevron::Leaf
            || !matches!(col, ProcCol::User | ProcCol::PeakMem | ProcCol::CpuTime | ProcCol::PageFaults | ProcCol::Handles | ProcCol::Priority)
    }
}

/// One line of the table.
// Almost every line is a process: boxing them would only add allocations.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum Line {
    Group(GroupLine),
    Process(ProcessLine),
}

/// The lines to draw and how many processes the filter lets through.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub lines: Vec<Line>,
    /// Processes that match the filter, shown or inside closed trees.
    pub shown: usize,
}

impl View {
    /// The process lines, in order.
    pub fn processes(&self) -> impl Iterator<Item = &ProcessLine> {
        self.lines.iter().filter_map(|l| match l {
            Line::Process(p) => Some(p),
            Line::Group(_) => None,
        })
    }

    /// The line of the process `pid`, if it is drawn.
    pub fn line_of(&self, pid: u32) -> Option<usize> {
        self.lines.iter().position(|l| matches!(l, Line::Process(p) if p.row.pid == pid))
    }
}

/// The group of a process by its own window: a tree goes to the group of
/// its top process.
fn group_of(p: &ProcRow) -> Group {
    if p.app {
        Group::Apps
    } else {
        Group::Background
    }
}

/// Whether the filter box's text (trimmed, lower case) lets `p` through:
/// its name, user or command contain it, or it is the PID.
fn matches(p: &ProcRow, q: &str) -> bool {
    q.is_empty() || p.name.to_lowercase().contains(q) || p.pid.to_string() == q || p.user.to_lowercase().contains(q) || p.cmd.to_lowercase().contains(q)
}

/// The parent of each row among `rows`, by index. A parent must be listed
/// and at least as old as its child: a younger process with the parent's
/// PID reused it after the real parent ended. An app's process is never
/// put under a background one: on Linux every process descends from
/// systemd, and the apps it starts would vanish inside Background
/// processes; a background child of an app still stays with the app.
fn parents(rows: &[&ProcRow]) -> Vec<Option<usize>> {
    let at: HashMap<u32, usize> = rows.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
    rows.iter()
        .map(|p| {
            let i = *at.get(&p.parent?)?;
            let q = rows[i];
            (q.pid != p.pid && q.run_time >= p.run_time && (q.app || !p.app)).then_some(i)
        })
        .collect()
}

/// The rows as a forest: the top rows and each row's children, by index.
/// A loop of parents (possible only with equal start times) is cut where
/// it is first met.
fn forest(rows: &[&ProcRow]) -> (Vec<usize>, Vec<Vec<usize>>) {
    let parent = parents(rows);
    let mut children = vec![Vec::new(); rows.len()];
    let mut tops = Vec::new();
    for (i, p) in parent.iter().enumerate() {
        match p {
            Some(p) => children[*p].push(i),
            None => tops.push(i),
        }
    }
    // Rows not reached from a top row sit on a loop: the first of each
    // becomes a top row and the link into it is dropped.
    let mut reached = vec![false; rows.len()];
    let mut stack = tops.clone();
    let mut next = 0;
    loop {
        while let Some(i) = stack.pop() {
            if !std::mem::replace(&mut reached[i], true) {
                stack.extend(children[i].iter().copied());
            }
        }
        while next < rows.len() && reached[next] {
            next += 1;
        }
        if next == rows.len() {
            break;
        }
        if let Some(p) = parent[next] {
            children[p].retain(|&c| c != next);
        }
        tops.push(next);
        stack.push(next);
    }
    (tops, children)
}

/// The row of the service `s` under its host `host`: the host's PID and
/// user, named "Service: Winmgmt (Windows Management Instrumentation)".
fn service_row(host: &ProcRow, s: &ServiceInfo) -> ProcRow {
    ProcRow {
        pid: host.pid,
        parent: Some(host.pid),
        name: tf("processes.serviceRow", &[("name", &s.name), ("display", &s.display_name)]),
        status: "Running".into(),
        user: host.user.clone(),
        app: host.app,
        service: Some(s.clone()),
        ..Default::default()
    }
}

/// The lines of the table for `rows` under `opts` and `state`.
pub fn view(rows: &[ProcRow], opts: &ViewOptions, state: &ViewState) -> View {
    let q = opts.filter.trim().to_lowercase();
    // The processes that ended a moment ago join the live ones (a PID
    // listed again belongs to a new process).
    let live: HashSet<u32> = rows.iter().map(|p| p.pid).collect();
    let mut gone: Vec<&ProcRow> = if opts.show_exited { state.exited.values().map(|(r, _)| r).filter(|r| !live.contains(&r.pid)).collect() } else { Vec::new() };
    gone.sort_by_key(|r| r.pid);
    // Rows Settings hides go, as if they did not run.
    let kept: Vec<&ProcRow> = rows.iter().chain(gone).filter(|p| opts.hide.why(p).is_none() && matches(p, &q)).collect();
    let (tops, children) = if opts.tree { forest(&kept) } else { ((0..kept.len()).collect(), vec![Vec::new(); kept.len()]) };
    // Each row as it is drawn: a parent carries its tree's sums.
    let mut shown: Vec<Option<ProcRow>> = vec![None; kept.len()];
    fn total(i: usize, kept: &[&ProcRow], children: &[Vec<usize>], shown: &mut [Option<ProcRow>]) {
        let mut r = kept[i].clone();
        for &c in &children[i] {
            total(c, kept, children, shown);
            let child = shown[c].as_ref().expect("summed above");
            r.mem += child.mem;
            r.disk_read += child.disk_read;
            r.disk_write += child.disk_write;
            r.threads += child.threads;
            // GPU is capped at 100%, a tree's sum too (owner decision).
            r.gpu = (r.gpu + child.gpu).min(100.0);
        }
        shown[i] = Some(r);
    }
    for &t in &tops {
        total(t, &kept, &children, &mut shown);
    }
    let mut shown: Vec<ProcRow> = shown.into_iter().map(|r| r.expect("every row is in a tree")).collect();
    // Smooth CPU readings: a live process's CPU is its moving average (a
    // tree parent shows its own CPU, not a sum, so this comes after).
    if opts.smooth {
        for r in shown.iter_mut().filter(|r| live.contains(&r.pid)) {
            if let Some(cpu) = state.smoothed.get(&r.pid) {
                r.cpu = *cpu;
            }
        }
    }
    let (col, desc) = opts.sort;
    let order = |list: &mut Vec<usize>| {
        list.sort_by(|&a, &b| {
            let o = compare(col, &shown[a], &shown[b], &opts.figures, &opts.files);
            let o = if desc { o.reverse() } else { o };
            o.then(shown[a].pid.cmp(&shown[b].pid))
        })
    };
    let mut children = children;
    children.iter_mut().for_each(&order);
    let mut tops = tops;
    order(&mut tops);
    let size = |t: usize| -> usize {
        let mut n = 0;
        let mut stack = vec![t];
        while let Some(i) = stack.pop() {
            n += 1;
            stack.extend(children[i].iter().copied());
        }
        n
    };
    let mut lines = Vec::new();
    for group in Group::ALL {
        let mine: Vec<usize> = tops.iter().copied().filter(|&t| group_of(&shown[t]) == group).collect();
        if mine.is_empty() {
            continue;
        }
        let folded = state.folded.contains(&group);
        lines.push(Line::Group(GroupLine { group, count: mine.iter().map(|&t| size(t)).sum(), folded }));
        if folded {
            continue;
        }
        // Depth first, children in their sorted order.
        let mut stack: Vec<(usize, usize)> = mine.iter().rev().map(|&t| (t, 0)).collect();
        while let Some((i, depth)) = stack.pop() {
            let open = state.expanded.contains(&shown[i].pid);
            // In the tree, a live host's services are its first children.
            let services: &[ServiceInfo] = match opts.services.get(&shown[i].pid) {
                Some(s) if opts.tree && live.contains(&shown[i].pid) => s,
                _ => &[],
            };
            let chevron = match (children[i].is_empty() && services.is_empty(), open) {
                (true, _) => Chevron::Leaf,
                (false, false) => Chevron::Closed,
                (false, true) => Chevron::Open,
            };
            if chevron == Chevron::Open {
                stack.extend(children[i].iter().rev().map(|&c| (c, depth + 1)));
            }
            let exited = !live.contains(&shown[i].pid);
            let lit = opts.highlight && !exited && state.lit.get(&shown[i].pid).is_some_and(|at| opts.now.saturating_duration_since(*at) < LIT_FOR);
            lines.push(Line::Process(ProcessLine { row: shown[i].clone(), depth, chevron, exited, lit }));
            if chevron == Chevron::Open {
                let mut services: Vec<&ServiceInfo> = services.iter().collect();
                services.sort_by_key(|s| s.name.to_lowercase());
                for s in services {
                    let row = service_row(&shown[i], s);
                    lines.push(Line::Process(ProcessLine { row, depth: depth + 1, chevron: Chevron::Leaf, exited: false, lit: false }));
                }
            }
        }
    }
    View { lines, shown: kept.len() }
}

impl ViewState {
    /// Takes a new sample's `rows`, seen at `now`: a process of the last
    /// sample that is not listed any more has ended and is kept for
    /// [`EXITED_FOR`] when `keep` (Show exited processes) is on; with it
    /// off, none is kept. It also moves each process's smoothed CPU
    /// ([`SMOOTHING`]) and notes the rows whose CPU (by 0.1%) or Memory (by
    /// 0.1 MB) changed, to light them. The sampler keeps nothing: the view
    /// does.
    pub fn track(&mut self, rows: &[ProcRow], now: Instant, keep: bool) {
        let live: HashMap<u32, ProcRow> = rows.iter().map(|p| (p.pid, p.clone())).collect();
        self.smoothed = rows
            .iter()
            .map(|p| (p.pid, self.smoothed.get(&p.pid).map_or(p.cpu, |old| old + (p.cpu - old) * SMOOTHING)))
            .collect();
        for p in rows {
            let changed = self.last.get(&p.pid).is_some_and(|old| (p.cpu - old.cpu).abs() >= 0.1 || p.mem.abs_diff(old.mem) >= 1_048_576 / 10);
            if changed {
                self.lit.insert(p.pid, now);
            }
        }
        self.lit.retain(|pid, at| live.contains_key(pid) && now.saturating_duration_since(*at) < LIT_FOR);
        if keep {
            for (pid, row) in &self.last {
                if !live.contains_key(pid) && !self.exited.contains_key(pid) {
                    let gone = ProcRow { status: EXITED.into(), cpu: 0.0, gpu: 0.0, disk_read: 0.0, disk_write: 0.0, ..row.clone() };
                    self.exited.insert(*pid, (gone, now));
                }
            }
            self.exited.retain(|pid, (_, at)| !live.contains_key(pid) && now.saturating_duration_since(*at) < EXITED_FOR);
        } else {
            self.exited.clear();
        }
        self.last = live;
    }

    /// The processes that have ended and are still kept, as last seen.
    pub fn exited_rows(&self) -> impl Iterator<Item = &ProcRow> {
        self.exited.values().map(|(r, _)| r)
    }

    /// Forgets every exited process (Show exited processes turned off).
    pub fn drop_exited(&mut self) {
        self.exited.clear();
    }

    /// Opens (`open`) or closes the tree row of `pid`: Right and Left on
    /// the selected row. Rows without children are left alone.
    pub fn open(&mut self, view: &View, pid: u32, open: bool) {
        let parent = view.processes().any(|p| p.row.pid == pid && p.chevron != Chevron::Leaf);
        if !parent {
            return;
        }
        if open {
            self.expanded.insert(pid);
        } else {
            self.expanded.remove(&pid);
        }
    }

    /// Folds or unfolds a group (a double-click on its header).
    pub fn toggle_group(&mut self, group: Group) {
        if !self.folded.remove(&group) {
            self.folded.insert(group);
        }
    }

    /// Expand all: opens every tree parent among `rows`.
    pub fn expand_all(&mut self, rows: &[ProcRow]) {
        let all: Vec<&ProcRow> = rows.iter().collect();
        let (_, children) = forest(&all);
        self.expanded.extend(all.iter().zip(&children).filter(|(_, c)| !c.is_empty()).map(|(p, _)| p.pid));
    }

    /// Collapse all: closes every tree row.
    pub fn collapse_all(&mut self) {
        self.expanded.clear();
    }

    /// Makes `pid` visible: opens its ancestors and unfolds its group (Go
    /// to the process from another page).
    pub fn reveal(&mut self, rows: &[ProcRow], pid: u32) {
        let all: Vec<&ProcRow> = rows.iter().collect();
        let parent = parents(&all);
        let Some(mut i) = all.iter().position(|p| p.pid == pid) else { return };
        let mut seen = HashSet::new();
        while let Some(p) = parent[i] {
            if !seen.insert(p) {
                break;
            }
            self.expanded.insert(all[p].pid);
            i = p;
        }
        // Its tree's group, or its own in a flat list.
        self.folded.remove(&group_of(all[i]));
        self.folded.remove(&group_of(all.iter().find(|p| p.pid == pid).expect("found above")));
    }
}

#[cfg(test)]
mod tests;
