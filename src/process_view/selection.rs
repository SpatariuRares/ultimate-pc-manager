//! The rows the user picked: the selection and how a click changes it,
//! Follow process, and type-ahead.

use super::*;

/// How a click on a process row changes the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// A plain click: only this row.
    One,
    /// Ctrl+click: this row in or out, the others kept.
    Toggle,
    /// Shift+click: the drawn process rows from the last row clicked to
    /// this one (group headers are never selected).
    Range,
}

impl Pick {
    /// The pick the held keys make: Shift ranges, Ctrl toggles.
    pub fn of(ctrl: bool, shift: bool) -> Pick {
        match (ctrl, shift) {
            (_, true) => Pick::Range,
            (true, false) => Pick::Toggle,
            _ => Pick::One,
        }
    }
}

/// The selected process rows: their PIDs and the row a Shift+click ranges
/// from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    pids: std::collections::BTreeSet<u32>,
    anchor: Option<u32>,
    /// Set when the row selected is a service under its host (the host's
    /// PID is then the one in `pids`).
    service: Option<String>,
}

impl Selection {
    /// Only the process `pid`.
    pub fn only(pid: u32) -> Selection {
        Selection { pids: [pid].into(), anchor: Some(pid), service: None }
    }

    /// Only the service row `row` (a line [`view`] puts under its host).
    /// No process counts as selected then: nothing ends its host.
    pub fn service(row: &ProcRow) -> Selection {
        Selection { pids: [row.pid].into(), anchor: Some(row.pid), service: row.service.as_ref().map(|s| s.name.clone()) }
    }

    /// Whether the line of `row` is selected: a process by its PID, a
    /// service by its host and name.
    pub fn has(&self, row: &ProcRow) -> bool {
        self.service.as_deref() == row.service.as_ref().map(|s| s.name.as_str()) && self.pids.contains(&row.pid)
    }

    /// The selected service's line in `view`, when a service row is
    /// selected.
    pub fn service_line<'a>(&self, view: &'a View) -> Option<&'a ProcessLine> {
        self.service.as_ref()?;
        view.processes().find(|l| self.has(&l.row))
    }

    /// A click on the row of `pid` in `view`.
    pub fn click(&mut self, view: &View, pid: u32, pick: Pick) {
        // From a service row, any click on a process starts over.
        let pick = if self.service.is_some() { Pick::One } else { pick };
        match pick {
            Pick::One => *self = Selection::only(pid),
            Pick::Toggle => {
                if !self.pids.remove(&pid) {
                    self.pids.insert(pid);
                }
                self.anchor = Some(pid);
            }
            Pick::Range => {
                let from = self.anchor.and_then(|a| view.line_of(a));
                let (Some(a), Some(b)) = (from, view.line_of(pid)) else {
                    *self = Selection::only(pid);
                    return;
                };
                self.pids = view.lines[a.min(b)..=a.max(b)]
                    .iter()
                    .filter_map(|l| match l {
                        Line::Process(p) => Some(p.row.pid),
                        Line::Group(_) => None,
                    })
                    .collect();
            }
        }
    }

    /// The selected PIDs, smallest first.
    #[cfg(test)]
    pub fn pids(&self) -> impl Iterator<Item = u32> + '_ {
        self.pids.iter().copied()
    }

    /// Whether the process `pid` is selected (a service row selected is
    /// no process).
    pub fn contains(&self, pid: u32) -> bool {
        self.service.is_none() && self.pids.contains(&pid)
    }

    /// The PID when exactly one process row is selected.
    pub fn single(&self) -> Option<u32> {
        if self.service.is_some() {
            return None;
        }
        match self.pids.len() {
            1 => self.pids.first().copied(),
            _ => None,
        }
    }
}

/// Follow process: the process kept selected and in view, and the line
/// of the table it was last drawn on.
#[derive(Clone, Debug, PartialEq)]
pub struct Follow {
    pub pid: u32,
    line: Option<usize>,
}

impl Follow {
    pub fn new(pid: u32) -> Follow {
        Follow { pid, line: None }
    }

    /// Whether the followed row is drawn on another line of `view` than
    /// at the last call (a new snapshot or sort moved it, or it is drawn
    /// for the first time): the table then scrolls to it.
    pub fn moved(&mut self, view: &View) -> bool {
        let now = view.line_of(self.pid);
        let moved = now.is_some() && now != self.line;
        self.line = now;
        moved
    }
}

/// How long typed letters keep adding to the name searched for.
pub const TYPE_AHEAD_SECONDS: f64 = 2.0;

/// Type-ahead on the table: letters typed within two seconds of each other
/// spell the start of a process name.
#[derive(Clone, Debug, Default)]
pub struct TypeAhead {
    typed: String,
    last: Option<f64>,
}

impl TypeAhead {
    /// `text` typed at `now` (seconds): the PID of the first drawn process
    /// whose name starts with what was typed, ignoring case.
    pub fn key(&mut self, view: &View, text: &str, now: f64) -> Option<u32> {
        if self.last.is_none_or(|t| now - t > TYPE_AHEAD_SECONDS) {
            self.typed.clear();
        }
        self.last = Some(now);
        self.typed.push_str(&text.to_lowercase());
        view.processes().filter(|p| p.row.service.is_none()).find(|p| p.row.name.to_lowercase().starts_with(&self.typed)).map(|p| p.row.pid)
    }
}
