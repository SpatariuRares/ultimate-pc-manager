//! The Processes table's columns: the standard ones and the add-ons',
//! their saved layout (order, visibility, widths, sort), the column
//! chooser, and each cell's words as the table and the CSV export write them.

use super::*;

/// A column of the Processes table: its key in the settings, its title,
/// its default width and whether a fresh layout hides it.
#[derive(Clone, Copy, Debug)]
pub struct ProcColumn {
    pub col: ProcCol,
    /// The name the settings save it by (`ProcessTable`); never changes.
    pub key: &'static str,
    pub title: &'static str,
    /// The column's default width, in points.
    pub width: f32,
    /// Hidden until the user shows it (the additions are, the standard
    /// columns are not).
    pub hidden: bool,
}

pub(super) const fn column(col: ProcCol, key: &'static str, title: &'static str, width: f32) -> ProcColumn {
    ProcColumn { col, key, title, width, hidden: false }
}

/// A marked addition's column: after the standard ones, hidden until shown.
const fn addition(col: ProcCol, key: &'static str, title: &'static str, width: f32) -> ProcColumn {
    ProcColumn { col, key, title, width, hidden: true }
}

/// The Processes table's standard columns, left to right, with their titles
/// (catalog keys, translated where drawn; an add-on's own title has no key
/// and is drawn as it is) and default widths, then the marked additions (Publisher, Description),
/// hidden by default.
/// A new column is one more row here: the layout, the chooser and the saved
/// settings follow.
pub const PROC_COLUMNS: [ProcColumn; 19] = [
    column(ProcCol::Name, "name", "processes.columns.name", 190.0),
    column(ProcCol::Pid, "pid", "processes.columns.pid", 50.0),
    column(ProcCol::Status, "status", "processes.columns.status", 70.0),
    column(ProcCol::User, "user", "processes.columns.user", 85.0),
    column(ProcCol::Cpu, "cpu", "processes.columns.cpu", 105.0),
    column(ProcCol::Mem, "memory", "processes.columns.memory", 115.0),
    column(ProcCol::DiskRead, "disk_read", "processes.columns.diskRead", 135.0),
    column(ProcCol::DiskWrite, "disk_write", "processes.columns.diskWrite", 135.0),
    column(ProcCol::Threads, "threads", "processes.columns.threads", 55.0),
    column(ProcCol::Gpu, "gpu", "processes.columns.gpu", 60.0),
    column(ProcCol::PeakMem, "peak_memory", "processes.columns.peakMemory", 90.0),
    column(ProcCol::CpuTime, "cpu_time", "processes.columns.cpuTime", 75.0),
    column(ProcCol::PageFaults, "page_faults", "processes.columns.pageFaults", 75.0),
    column(ProcCol::Handles, "handles", "processes.columns.handles", 60.0),
    column(ProcCol::Priority, "priority", "processes.columns.priority", 85.0),
    column(ProcCol::Arch, "architecture", "processes.columns.architecture", 70.0),
    column(ProcCol::Cmd, "command", "processes.columns.command", 135.0),
    addition(ProcCol::Publisher, "publisher", "processes.columns.publisher", 130.0),
    addition(ProcCol::Description, "description", "processes.columns.description", 160.0),
];

/// The system facility a standard column needs, if it needs one; a column
/// whose facility the system lacks is not offered at all.
fn column_facility(col: ProcCol) -> Option<SystemFacility> {
    match col {
        ProcCol::Gpu => Some(SystemFacility::ProcessGpuUsage),
        ProcCol::Handles => Some(SystemFacility::ProcessHandleCounts),
        ProcCol::Arch => Some(SystemFacility::ProcessArchitecture),
        ProcCol::Publisher => Some(SystemFacility::FileSignatures),
        ProcCol::Description => Some(SystemFacility::FileVersionInfo),
        _ => None,
    }
}

/// The narrowest a column can be dragged.
pub(super) const MIN_COLUMN_WIDTH: f32 = 40.0;

/// The column that cannot be hidden: a row needs a name.
const ALWAYS_SHOWN: ProcCol = ProcCol::Name;

/// One column as the table lays it out now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub col: ProcCol,
    pub shown: bool,
    pub width: f32,
}

pub(super) fn column_of(columns: &[ProcColumn], col: ProcCol) -> Option<&ProcColumn> {
    columns.iter().find(|c| c.col == col)
}

/// The default width of a column an add-on adds.
const ADDON_COLUMN_WIDTH: f32 = 90.0;

/// The Processes table's columns: the standard ones, then the columns of the
/// add-ons that are on (`(add-on id, column)`), hidden until the user shows
/// them. An add-on's column is saved by its add-on's id.
pub fn columns_with(addons: &[(&'static str, crate::addons::ProcessColumn)], availability: Availability) -> Vec<ProcColumn> {
    PROC_COLUMNS
        .iter()
        .filter(|c| column_facility(c.col).is_none_or(|f| availability.is_available(f)))
        .map(|c| ProcColumn { ..*c })
        .chain(addons.iter().map(|(id, c)| ProcColumn { col: ProcCol::Addon(id), key: id, title: c.title, width: ADDON_COLUMN_WIDTH, hidden: true }))
        .collect()
}

/// Every column of `columns`, hidden ones too, in the user's order, with
/// whether it shows and its width. Columns the saved layout has never seen
/// (added by a later version) take the slot after their neighbour in
/// `columns` and their default visibility; keys this version does not know
/// are skipped.
pub fn layout_of(columns: &[ProcColumn], saved: &crate::settings::ProcessTable) -> Vec<Placed> {
    let mut order: Vec<&ProcColumn> = Vec::new();
    for key in &saved.column_order {
        if let Some(c) = columns.iter().find(|c| c.key == key) {
            if !order.iter().any(|o| o.key == c.key) {
                order.push(c);
            }
        }
    }
    for (i, c) in columns.iter().enumerate() {
        if order.iter().any(|o| o.key == c.key) {
            continue;
        }
        // After the nearest earlier column of the table that is placed.
        let at = columns[..i].iter().rev().find_map(|prev| order.iter().position(|o| o.key == prev.key)).map_or(0, |p| p + 1);
        order.insert(at, c);
    }
    order
        .into_iter()
        .map(|c| {
            let seen = saved.column_order.iter().any(|k| k == c.key);
            let hidden = if seen { saved.hidden_columns.iter().any(|k| k == c.key) } else { c.hidden };
            let width = saved.column_widths.get(c.key).copied().unwrap_or(c.width).max(MIN_COLUMN_WIDTH);
            Placed { col: c.col, shown: !hidden || c.col == ALWAYS_SHOWN, width }
        })
        .collect()
}

/// The Processes table's layout from the saved settings.
#[cfg(test)]
pub fn proc_layout(saved: &crate::settings::ProcessTable) -> Vec<Placed> {
    layout_of(&PROC_COLUMNS, saved)
}

/// Writes `layout` (every column, in order) into the saved settings,
/// keeping the keys of columns this version does not know.
fn store_layout(columns: &[ProcColumn], saved: &mut crate::settings::ProcessTable, layout: &[Placed]) {
    let known = |k: &String| columns.iter().any(|c| c.key == k);
    let key = |p: &Placed| column_of(columns, p.col).map(|c| c.key.to_string());
    let unknown_order: Vec<String> = saved.column_order.iter().filter(|k| !known(k)).cloned().collect();
    let unknown_hidden: Vec<String> = saved.hidden_columns.iter().filter(|k| !known(k)).cloned().collect();
    saved.column_order = layout.iter().filter_map(key).chain(unknown_order).collect();
    saved.hidden_columns = layout.iter().filter(|p| !p.shown).filter_map(key).chain(unknown_hidden).collect();
}

/// Hides or shows a column. A column shown again keeps its old slot; the
/// Name column always shows.
pub fn set_column_shown_in(columns: &[ProcColumn], saved: &mut crate::settings::ProcessTable, col: ProcCol, shown: bool) {
    if col == ALWAYS_SHOWN && !shown {
        return;
    }
    let mut layout = layout_of(columns, saved);
    if let Some(p) = layout.iter_mut().find(|p| p.col == col) {
        p.shown = shown;
    }
    store_layout(columns, saved, &layout);
}

/// [`set_column_shown_in`] for the Processes table.
#[cfg(test)]
pub fn set_column_shown(saved: &mut crate::settings::ProcessTable, col: ProcCol, shown: bool) {
    set_column_shown_in(&PROC_COLUMNS, saved, col, shown);
}

/// Moves column `from` to the slot of column `onto`, as dropping a dragged
/// header on another one does: moving right it lands after `onto`, moving
/// left before it.
#[cfg(test)]
pub fn move_column(saved: &mut crate::settings::ProcessTable, from: ProcCol, onto: ProcCol) {
    move_column_in(&PROC_COLUMNS, saved, from, onto);
}

/// [`move_column`] among `columns`.
pub(super) fn move_column_in(columns: &[ProcColumn], saved: &mut crate::settings::ProcessTable, from: ProcCol, onto: ProcCol) {
    let mut layout = layout_of(columns, saved);
    let (Some(a), Some(b)) = (layout.iter().position(|p| p.col == from), layout.iter().position(|p| p.col == onto)) else {
        return;
    };
    if a == b {
        return;
    }
    let p = layout.remove(a);
    layout.insert(b, p);
    store_layout(columns, saved, &layout);
}

/// Saves the width a column was resized to (half a point or more off what
/// is saved).
#[cfg(test)]
pub(super) fn set_column_width(saved: &mut crate::settings::ProcessTable, col: ProcCol, width: f32) {
    set_column_width_in(&PROC_COLUMNS, saved, col, width);
}

/// [`set_column_width`] for a column of `columns`.
pub(super) fn set_column_width_in(columns: &[ProcColumn], saved: &mut crate::settings::ProcessTable, col: ProcCol, width: f32) {
    let Some(c) = column_of(columns, col) else { return };
    let now = saved.column_widths.get(c.key).copied().unwrap_or(c.width).max(MIN_COLUMN_WIDTH);
    if (now - width).abs() >= 0.5 {
        saved.column_widths.insert(c.key.to_string(), width.round());
    }
}

/// The saved sort: a column and whether largest first. A column this
/// version does not know sorts by Memory, largest first.
#[cfg(test)]
pub fn proc_sort(saved: &crate::settings::ProcessTable) -> (ProcCol, bool) {
    proc_sort_in(&PROC_COLUMNS, saved)
}

/// [`proc_sort`] among `columns` (the column of an add-on that is off is
/// not among them: Memory then).
pub(super) fn proc_sort_in(columns: &[ProcColumn], saved: &crate::settings::ProcessTable) -> (ProcCol, bool) {
    match columns.iter().find(|c| c.key == saved.sort_column) {
        Some(c) => (c.col, saved.sort_direction != "ascending"),
        None => (ProcCol::Mem, true),
    }
}

#[cfg(test)]
pub(super) fn set_proc_sort(saved: &mut crate::settings::ProcessTable, sort: (ProcCol, bool)) {
    set_proc_sort_in(&PROC_COLUMNS, saved, sort);
}

pub(super) fn set_proc_sort_in(columns: &[ProcColumn], saved: &mut crate::settings::ProcessTable, (col, desc): (ProcCol, bool)) {
    if let Some(c) = column_of(columns, col) {
        saved.sort_column = c.key.to_string();
        saved.sort_direction = if desc { "descending" } else { "ascending" }.to_string();
    }
}

/// One line of the column chooser: a column of the table, in the table's
/// own order, ticked while it shows.
#[derive(Debug, PartialEq)]
pub struct ColumnChoice {
    pub col: ProcCol,
    pub title: &'static str,
    pub shown: bool,
    /// False for the column that always shows.
    pub enabled: bool,
}

/// The column chooser's lines (header right-click).
#[cfg(test)]
pub fn column_choices(saved: &crate::settings::ProcessTable) -> Vec<ColumnChoice> {
    column_choices_in(&PROC_COLUMNS, saved)
}

/// [`column_choices`] for `columns`: the add-ons' columns come last.
pub fn column_choices_in(columns: &[ProcColumn], saved: &crate::settings::ProcessTable) -> Vec<ColumnChoice> {
    let layout = layout_of(columns, saved);
    columns
        .iter()
        .map(|c| ColumnChoice {
            col: c.col,
            title: tr(c.title),
            shown: layout.iter().any(|p| p.col == c.col && p.shown),
            enabled: c.col != ALWAYS_SHOWN,
        })
        .collect()
}

/// "Columns 16 of 17": how many columns show.
#[cfg(test)]
pub(super) fn columns_label(saved: &crate::settings::ProcessTable) -> String {
    columns_label_in(&PROC_COLUMNS, saved)
}

pub(super) fn columns_label_in(columns: &[ProcColumn], saved: &crate::settings::ProcessTable) -> String {
    let layout = layout_of(columns, saved);
    tf("processes.toolbar.columns", &[("shown", &layout.iter().filter(|p| p.shown).count()), ("total", &layout.len())])
}

/// Draws the column chooser; a ticked or unticked line hides or shows its
/// column in `saved`.
pub(super) fn column_menu(ui: &mut Ui, columns: &[ProcColumn], saved: &mut crate::settings::ProcessTable) {
    for choice in column_choices_in(columns, saved) {
        let mut on = choice.shown;
        if ui.add_enabled(choice.enabled, egui::Checkbox::new(&mut on, choice.title)).changed() {
            set_column_shown_in(columns, saved, choice.col, on);
        }
    }
}

/// A process's icon before its name, or its empty room for a process the
/// system gives none, so the names stay aligned.
pub(super) fn process_icon(ui: &mut Ui, texture: Option<egui::TextureId>) {
    let side = crate::process_icons::DRAW_SIZE;
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    if let Some(texture) = texture {
        let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.painter().image(texture, rect, whole, crate::theme::UNTINTED);
    }
}

/// Draws one process's cell of line `l` in column `col`: CPU, Memory,
/// Disk, GPU and Peak memory shaded by load, the CPU cell lit green while
/// the row is lit, Memory, Disk and Peak memory as shares of `totals`
/// with `percents` (Resource values), and an exited process's GPU left
/// blank. Publisher and Description show the program file's
/// `files` texts.
#[allow(clippy::too_many_arguments)]
pub(super) fn proc_cell(ui: &mut Ui, col: ProcCol, l: &ProcessLine, on: bool, totals: &Totals, percents: bool, figures: &Figures, files: &FileTexts) {
    let p = &l.row;
    let mem_total = totals.mem.max(1);
    // The shading of the columns of load, each in its part's colour.
    let t = theme::of_ui(ui);
    match col {
        ProcCol::Cpu if l.lit => parts::lit_cell(ui),
        ProcCol::Cpu => parts::heat_cell(ui, p.cpu / 100.0 * 4.0, t.cpu_ink),
        ProcCol::Mem => parts::heat_cell(ui, p.mem as f32 / mem_total as f32 * 10.0, t.memory_ink),
        ProcCol::DiskRead => parts::heat_cell(ui, (p.disk_read / 1_048_576.0) as f32 / 20.0, t.disk_ink),
        ProcCol::DiskWrite => parts::heat_cell(ui, (p.disk_write / 1_048_576.0) as f32 / 20.0, t.disk_ink),
        ProcCol::Gpu if !l.exited => parts::heat_cell(ui, p.gpu / 100.0 * 4.0, t.gpu_ink),
        ProcCol::PeakMem => parts::heat_cell(ui, p.peak_mem as f32 / mem_total as f32 * 10.0, t.memory_ink),
        _ => {}
    }
    let soft = matches!(col, ProcCol::Status | ProcCol::Priority | ProcCol::Arch | ProcCol::Cmd | ProcCol::Publisher | ProcCol::Description) || (col == ProcCol::Gpu && l.exited);
    cell_text(ui, &cell_value(col, l, totals, percents, figures, files), if soft { CellInk::Soft } else { CellInk::Main }, on);
}

/// The words of line `l`'s cell in column `col`, as the table and the CSV
/// export write them: Memory, Disk and Peak memory as shares of `totals`
/// with `percents` (Resource values), an exited process's GPU blank (the
/// system no longer gives it).
fn cell_value(col: ProcCol, l: &ProcessLine, totals: &Totals, percents: bool, figures: &Figures, files: &FileTexts) -> String {
    let p = &l.row;
    // A figure as a percent with Resource values ▸ Percents, else `value`.
    let shown = |value: String| match percent(col, p, totals) {
        Some(share) if percents => format!("{share:.1}%"),
        _ => value,
    };
    match col {
        ProcCol::Name => p.name.clone(),
        ProcCol::Pid => p.pid.to_string(),
        ProcCol::Status => process_view::status_label(&p.status).to_string(),
        ProcCol::User => p.user.clone(),
        ProcCol::Cpu => crate::locale_format::Format::active().percent(p.cpu as f64, 1),
        ProcCol::Mem => shown(fmt_bytes(p.mem)),
        ProcCol::DiskRead => shown(fmt_rate(p.disk_read)),
        ProcCol::DiskWrite => shown(fmt_rate(p.disk_write)),
        ProcCol::Threads => p.threads.to_string(),
        ProcCol::Gpu if l.exited => String::new(),
        ProcCol::Gpu => crate::locale_format::Format::active().percent(p.gpu as f64, 1),
        ProcCol::PeakMem => shown(fmt_bytes(p.peak_mem)),
        ProcCol::CpuTime => fmt_cpu_time(p.cpu_time),
        ProcCol::PageFaults => p.page_faults.to_string(),
        ProcCol::Handles => p.handles.to_string(),
        ProcCol::Priority => crate::process_actions::priority_label(p.priority).to_string(),
        ProcCol::Arch => p.arch.to_string(),
        ProcCol::Cmd => p.cmd.clone(),
        ProcCol::Publisher | ProcCol::Description => files.of(col, &p.exe).to_string(),
        ProcCol::Addon(id) => figure_of(figures, id, p.pid).map_or(String::new(), |n| n.to_string()),
    }
}

/// The CSV text of the process `lines`: a header of the column titles
/// shown, in the user's order, then one row per line as the table writes
/// it (a field a line leaves empty is empty; fields are quoted as CSV
/// needs).
#[allow(clippy::too_many_arguments)]
pub fn process_csv<'a>(lines: impl Iterator<Item = &'a ProcessLine>, columns: &[ProcColumn], saved: &crate::settings::ProcessTable, totals: &Totals, percents: bool, figures: &Figures, files: &FileTexts) -> String {
    use crate::platform::csv_field;
    let shown: Vec<&ProcColumn> = layout_of(columns, saved).iter().filter(|p| p.shown).filter_map(|p| column_of(columns, p.col)).collect();
    let mut out = shown.iter().map(|c| csv_field(tr(c.title))).collect::<Vec<_>>().join(",");
    out.push('\n');
    for l in lines {
        let fields: Vec<String> = shown.iter().map(|c| if l.shows(c.col) { csv_field(&cell_value(c.col, l, totals, percents, figures, files)) } else { String::new() }).collect();
        out.push_str(&fields.join(","));
        out.push('\n');
    }
    out
}
