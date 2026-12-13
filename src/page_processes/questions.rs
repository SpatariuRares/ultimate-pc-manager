//! The questions the Processes page asks before ending a process, turning
//! on Efficiency mode or setting Realtime priority.

use super::*;

/// The rows of the selected processes that still run, in the snapshot's
/// order.
pub fn rows_of<'a>(procs: &'a [ProcRow], selected: &Selection) -> Vec<&'a ProcRow> {
    procs.iter().filter(|p| selected.contains(p.pid)).collect()
}

/// Which end the user is asked to agree to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EndKind {
    /// "End task" in the detail panel: a graceful end of one process.
    Task,
    /// "Force quit" in the menu: a forced end of one process.
    ForceQuit,
    /// "End process tree" in the menu: a graceful end of the process and
    /// every process it started.
    Tree,
}

/// The processes to end once the user agrees: "End task" in the detail
/// panel or the Delete key, "Force quit" or "End process tree" in the menu,
/// and any end of several selected rows.
#[derive(Clone, Debug, PartialEq)]
pub struct EndAsk {
    pub pids: Vec<u32>,
    /// The process's name when there is one; empty for several.
    pub name: String,
    pub kind: EndKind,
}

impl EndAsk {
    /// "End task" for the selected `rows` (the detail panel's button and
    /// the Delete key); None with nothing selected, or where this system
    /// cannot end a process.
    pub fn task(rows: &[&ProcRow], availability: Availability) -> Option<EndAsk> {
        if !availability.is_available(SystemFacility::ProcessControl) {
            return None;
        }
        let name = match rows {
            [] => return None,
            [p] => p.name.clone(),
            _ => String::new(),
        };
        Some(EndAsk { pids: rows.iter().map(|p| p.pid).collect(), name, kind: EndKind::Task })
    }

    /// The question a menu end asks before it runs, if it asks one. For one
    /// process "End task" and "Force quit process tree" run as they are;
    /// for several only "Force quit process tree" does.
    pub fn before(a: &Action) -> Option<EndAsk> {
        let (pids, name, force, tree) = match a {
            Action::End { pid, force, tree, name } => (vec![*pid], name.clone(), *force, *tree),
            Action::EndMany { pids, force, tree } => (pids.clone(), String::new(), *force, *tree),
            _ => return None,
        };
        let kind = match (force, tree) {
            (true, false) => EndKind::ForceQuit,
            (false, true) => EndKind::Tree,
            (false, false) if pids.len() > 1 => EndKind::Task,
            _ => return None,
        };
        Some(EndAsk { pids, name, kind })
    }

    fn many(&self) -> bool {
        self.pids.len() > 1
    }

    /// The dialog's title and its button: the menu item's label.
    pub fn title(&self) -> &'static str {
        let one = match self.kind {
            EndKind::Task => "processes.menu.endTask",
            EndKind::ForceQuit => "processes.menu.forceQuit",
            EndKind::Tree => "processes.menu.endTree",
        };
        menu_label(one, self.many())
    }

    pub fn question(&self) -> String {
        match self.kind {
            EndKind::Task if self.many() => tn("processes.end.question", self.pids.len() as u64, &[]),
            EndKind::Task => tf("processes.end.questionOne", &[("name", &self.name)]),
            EndKind::ForceQuit => tr("processes.end.forceQuit").into(),
            EndKind::Tree => tr("processes.end.tree").into(),
        }
    }

    pub fn note(&self) -> &'static str {
        match self.kind {
            EndKind::Task if self.many() => tr("processes.end.noteMany"),
            EndKind::Task => tr("processes.end.noteOne"),
            // Force quit asks without a note.
            EndKind::ForceQuit => "",
            EndKind::Tree => tr("processes.end.noteTree"),
        }
    }

    /// What runs once the user agrees.
    pub fn action(&self) -> Action {
        let force = self.kind == EndKind::ForceQuit;
        let tree = self.kind == EndKind::Tree;
        match self.pids[..] {
            [pid] => Action::End { pid, force, tree, name: self.name.clone() },
            _ => Action::EndMany { pids: self.pids.clone(), force, tree },
        }
    }
}

/// Efficiency mode's question, waiting for the user's answer.
#[derive(Clone, Debug, PartialEq)]
pub struct EfficiencyAsk {
    pub pids: Vec<u32>,
    /// "Don't ask again" ticked.
    pub dont_ask: bool,
}

/// The question Efficiency mode asks before it runs (a catalog key).
pub const EFFICIENCY_QUESTION: &str = "processes.questions.efficiency";

/// The question Set priority ▸ Realtime asks before it runs (a catalog key).
pub const REALTIME_QUESTION: &str = "processes.questions.realtime";

impl EfficiencyAsk {
    /// The dialog's title and its button: the menu item's label.
    pub fn title(&self) -> &'static str {
        menu_label("processes.menu.efficiency", self.pids.len() > 1)
    }
}
