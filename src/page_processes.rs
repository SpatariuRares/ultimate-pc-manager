//! The Processes page as a module (see [`crate::core_page`]): the table, its
//! selection, search and view, the questions it asks before ending or
//! lowering a process, the memory dumps and Explorer restarts it waits for,
//! and the Inspector, Analyze wait chain and File activity windows. What
//! changes the app (a status message, a setting, another page) is queued as
//! an [`Action`]; the app's handler runs it and calls back the methods of
//! [`ProcessesPage`] that open a window or move the selection.

use std::collections::HashMap;

use egui::{vec2, Align, Layout, RichText, Sense, Ui};
use egui_extras::Column;

use crate::addons::{AddonHost, Core, ProcessColumn};
use crate::app::{Action, ProcCol};
use crate::availability::{Availability, SystemFacility};
use crate::core_page::{CorePage, PageCtx, SampleSlot};
use crate::i18n::{t as tr, tf, tn};
use crate::process_menu::{menu_label, process_menu, read_menu_state, MenuState};
#[cfg(test)]
use crate::process_menu::{end_entries, menu_entries, process_links, MenuEntry, END_ITEMS, PROCESS_MENU, RESOURCE_VALUES};
use crate::process_view::{self, figure_of, percent, Chevron, FileTexts, Figures, Follow, Line, Pick, ProcessLine, Selection, Totals, ViewOptions, ViewState};
use crate::sampler::ProcRow;
use crate::settings::{Settings, SPEEDS};
use crate::signature::Signatures;
use crate::system_actions::SystemActions;
use crate::theme::{self, Theme};
use crate::widgets::parts::{self, cell_text, CellInk, TABLE_ROW_HEIGHT};
use crate::widgets::*;

mod columns;
mod details;
mod draw;
mod questions;
mod strip;
mod windows;

use columns::*;
use details::*;
use questions::*;
use strip::*;
#[cfg(test)]
pub(crate) use columns::set_column_shown;
pub(crate) use details::parent_text;

/// Shown when "Go to the process" targets one that Hide Microsoft Services
/// and Processes keeps out of the table (a catalog key, as the two below).
pub const SHOW_MICROSOFT_QUESTION: &str = "processes.questions.showMicrosoft";

/// The details' words while no single process is selected.
pub const PICK_A_PROCESS: &str = "processes.details.pick";

/// Asked once a memory dump is written.
pub const DUMP_QUESTION: &str = "processes.questions.dump";

/// What Processes reads that the app owns: the program signatures, the
/// Processes columns of the add-ons that are on, and what the app asks of
/// the system (the menu reads priority and affinity through it).
#[derive(Clone, Copy)]
pub struct ProcessInputs<'a> {
    pub signatures: &'a Signatures,
    pub columns: &'a dyn ProcessColumns,
    pub system: &'a dyn SystemActions,
}

impl<'a> ProcessInputs<'a> {
    /// Inputs without add-on columns (a new sample, a refresh, the windows).
    pub fn new(signatures: &'a Signatures, system: &'a dyn SystemActions) -> Self {
        ProcessInputs { signatures, columns: &NoColumns, system }
    }

    /// The same with the add-ons' columns (the page being drawn).
    pub fn with_columns(self, columns: &'a dyn ProcessColumns) -> Self {
        ProcessInputs { columns, ..self }
    }
}

/// The Processes columns the add-ons that are on add, and their figures.
pub trait ProcessColumns {
    /// The columns, by add-on id, in registry order.
    fn columns(&self) -> Vec<(&'static str, ProcessColumn)>;
    /// The figures of the column of add-on `id`, which is drawn in this frame.
    fn figures(&self, id: &str, settings: &Settings) -> Option<HashMap<u32, usize>>;
}

/// No add-on adds a column.
pub struct NoColumns;

impl ProcessColumns for NoColumns {
    fn columns(&self) -> Vec<(&'static str, ProcessColumn)> {
        Vec::new()
    }
    fn figures(&self, _: &str, _: &Settings) -> Option<HashMap<u32, usize>> {
        None
    }
}

/// The add-on host, behind a cell because reading a column marks it as drawn.
impl<H: std::ops::DerefMut<Target = AddonHost>> ProcessColumns for std::cell::RefCell<H> {
    fn columns(&self) -> Vec<(&'static str, ProcessColumn)> {
        self.borrow_mut().process_columns()
    }
    fn figures(&self, id: &str, settings: &Settings) -> Option<HashMap<u32, usize>> {
        self.borrow_mut().process_figures(id, settings)
    }
}

/// A host a test owns.
#[cfg(test)]
impl ProcessColumns for std::cell::RefCell<AddonHost> {
    fn columns(&self) -> Vec<(&'static str, ProcessColumn)> {
        self.borrow_mut().process_columns()
    }
    fn figures(&self, id: &str, settings: &Settings) -> Option<HashMap<u32, usize>> {
        self.borrow_mut().process_figures(id, settings)
    }
}

/// A change of the settings the Processes page asks for; the app saves it.
#[derive(Clone, Debug, PartialEq)]
pub enum ProcessesChange {
    /// The table's layout as the user left it (columns, widths, sort).
    Table(crate::settings::ProcessTable),
    /// The Process Inspector window's width as resized.
    InspectorWidth(f32),
    /// The File activity window's width as resized.
    FileActivityWidth(f32),
    /// "Don't ask again" on the Efficiency mode question.
    EfficiencyAskOff,
    /// "Turn off" on the question asked for a hidden process: the option
    /// goes off and Processes shows the process asked for.
    ShowMicrosoft,
}

/// The Processes page: the fields that were the app's.
#[derive(Default)]
pub struct ProcessesPage {
    /// What the filter box holds.
    pub search: String,
    /// The process rows selected (Ctrl and Shift add rows).
    pub selected: Selection,
    /// The page scrolls to the selected process once (after "Go to the
    /// process" or type-ahead).
    pub reveal_selected: bool,
    /// Follow process: the process kept selected and in view.
    pub following: Option<Follow>,
    /// Which tree rows are open and which groups are folded.
    pub view: ViewState,
    pub confirm_end: Option<EndAsk>,
    /// Efficiency mode's question, open while it waits for an answer.
    pub confirm_efficiency: Option<EfficiencyAsk>,
    /// The processes Set priority > Realtime waits to change while its
    /// question is open.
    pub confirm_realtime: Option<Vec<u32>>,
    /// The process another page went to while "Hide Microsoft Services and
    /// Processes" hides it: asks whether to turn the option off.
    pub ask_show_microsoft: Option<u32>,
    /// The memory dump file just written, while [`DUMP_QUESTION`] waits.
    pub dump_question: Option<std::path::PathBuf>,
    /// The memory dumps being written off the UI thread, each sending the
    /// file written or why Windows refused.
    dumps: Vec<std::sync::mpsc::Receiver<Result<std::path::PathBuf, String>>>,
    /// Restarts of Windows Explorer running off the UI thread.
    explorer_restarts: Vec<std::sync::mpsc::Receiver<Result<(), String>>>,
    /// Each program file's description, read off the UI thread.
    descriptions: crate::version_info::Descriptions,
    /// Each process's icon, read off the UI thread.
    pub icons: crate::process_icons::ProcessIcons,
    /// The open Process Inspector windows, one per process.
    pub inspectors: Vec<crate::inspector::Inspector>,
    /// The open Analyze wait chain windows, one per process.
    pub wait_chains: Vec<crate::wait_chain::WaitChain>,
    /// The open File activity windows, one per process; each holds its
    /// trace, stopped when the window goes.
    pub file_activity: Vec<crate::file_activity::FileActivity>,
}

/// The processes Settings keeps out of the table now.
fn hide_of(ctx: &PageCtx) -> process_view::Hide {
    process_view::Hide::new(ctx.settings, std::process::id(), ctx.processes.signatures.microsoft())
}

/// What the "Process View" menu lists now, top to bottom.
pub fn process_view_items(settings: &Settings) -> Vec<parts::DropItem<ProcView>> {
    let tree = settings.process_tree;
    let item = |id, label, checked, enabled| parts::DropItem::Item { id, label, checked, enabled };
    vec![
        item(ProcView::Tree, tr("processes.view.tree"), Some(tree), true),
        item(ProcView::Smooth, tr("processes.view.smooth"), Some(settings.smooth_cpu), true),
        item(ProcView::ShowExited, tr("processes.view.showExited"), Some(settings.show_exited), true),
        parts::DropItem::Separator,
        item(ProcView::ExpandAll, tr("processes.view.expandAll"), None, tree),
        item(ProcView::CollapseAll, tr("processes.view.collapseAll"), None, tree),
    ]
}

impl CorePage for ProcessesPage {
    fn sample_slot(&self) -> SampleSlot {
        SampleSlot::ProcessTracking
    }

    /// The view notices the processes that ended (it keeps them a moment;
    /// the sampler does not).
    fn on_sample(&mut self, ctx: &PageCtx) {
        self.view.track(&ctx.snapshot.procs, std::time::Instant::now(), ctx.settings.show_exited);
    }

    /// Draws with the add-ons' Processes columns, read through the host.
    fn draw_with_addons(&mut self, ui: &mut Ui, ctx: &PageCtx, host: &mut AddonHost, actions: &mut Vec<Action>) {
        let columns = std::cell::RefCell::new(host);
        let ctx = PageCtx { processes: ctx.processes.with_columns(&columns), ..*ctx };
        self.draw(ui, &ctx, actions);
    }

    fn draw(&mut self, ui: &mut Ui, ctx: &PageCtx, actions: &mut Vec<Action>) {
        self.draw_page(ui, ctx, actions);
    }

    /// What the page keeps open whichever page is shown: the questions and
    /// the Inspector, wait chain and File activity windows.
    fn windows(&mut self, egui_ctx: &egui::Context, ctx: &PageCtx, actions: &mut Vec<Action>) {
        self.draw_windows(egui_ctx, ctx, actions);
    }
}

/// An item of the Processes header's "Process View ⌄" menu. It holds
/// five, in this order: Process tree, Smooth CPU readings, Show exited
/// processes, a separator, Expand all, Collapse all.
/// Each arrives with its ticket (#165 tree and Expand / Collapse all, #166
/// exited processes, #167 smoothing) as a variant here, a line in
/// [`process_view_items`] and an arm in
/// `TaskApp::apply_process_view`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ProcView {
    /// Children under their parent, or a flat list (saved).
    Tree,
    /// Each process's CPU as a moving average of its readings (saved).
    Smooth,
    /// Processes that end stay a short while, tinted (saved).
    ShowExited,
    /// Opens every tree row; greyed while the tree is off.
    ExpandAll,
    /// Closes every tree row; greyed while the tree is off.
    CollapseAll,
}

#[cfg(test)]
pub(crate) mod tests;
