//! The details pane under the Processes table: the selected process's
//! grouped fields and its End task button.

use super::*;

/// One group of the details pane: its heading and its (label, value,
/// dimmed) fields.
type DetailGroup = (&'static str, Vec<(&'static str, String, bool)>);

/// A process's parent as the details pane and the Inspector show it: its
/// PID, or "9916 (exited)" (true: drawn dimmed) when it no longer runs.
pub(crate) fn parent_text(p: &ProcRow, procs: &[ProcRow]) -> (String, bool) {
    match p.parent {
        Some(pp) if procs.iter().any(|q| q.pid == pp) => (pp.to_string(), false),
        Some(pp) => (tf("processes.details.exitedParent", &[("pid", &pp)]), true),
        None => (String::new(), false),
    }
}

/// The details pane's fields for one process, grouped as the approved
/// prototype groups the 22 fields (IDENTITY, PROCESSOR, MEMORY, I/O),
/// plus SERVICE on a service row. `procs` tells whether the parent still
/// runs: a gone parent reads "9916 (exited)", dimmed.
fn detail_groups(p: &ProcRow, procs: &[ProcRow]) -> Vec<DetailGroup> {
    let parent = parent_text(p, procs);
    let f = |k: &'static str, v: String| (k, v, false);
    let mut groups = vec![
        (tr("processes.details.groups.identity"), vec![
            f(tr("processes.fields.pid"), p.pid.to_string()),
            (tr("processes.fields.parent"), parent.0, parent.1),
            f(tr("processes.fields.session"), p.session.to_string()),
            f(tr("processes.fields.architecture"), p.arch.to_string()),
            f(tr("processes.fields.imagePath"), p.exe.clone()),
            f(tr("processes.fields.group"), p.group.to_string()),
        ]),
        (tr("processes.details.groups.processor"), vec![
            f(tr("processes.fields.cpuTime"), fmt_cpu_time(p.cpu_time)),
            f(tr("processes.fields.kernelTime"), fmt_cpu_time(p.kernel_time)),
            f(tr("processes.fields.userTime"), fmt_cpu_time(p.user_time)),
            f(tr("processes.fields.gpu"), crate::locale_format::Format::active().percent(p.gpu as f64, 1)),
            f(tr("processes.fields.priority"), crate::process_actions::priority_label(p.priority).to_string()),
            f(tr("processes.fields.basePriority"), p.base_priority.to_string()),
        ]),
        (tr("processes.details.groups.memory"), vec![
            f(tr("processes.fields.workingSet"), fmt_bytes(p.working_set)),
            f(tr("processes.fields.peakWorkingSet"), fmt_bytes(p.peak_mem)),
            f(tr("processes.fields.commitSize"), fmt_bytes(p.commit)),
            f(tr("processes.fields.pageFaults"), p.page_faults.to_string()),
            f(tr("processes.fields.handles"), p.handles.to_string()),
        ]),
        (tr("processes.details.groups.io"), vec![
            f(tr("processes.fields.ioRead"), fmt_bytes(p.io_read)),
            f(tr("processes.fields.ioWrite"), fmt_bytes(p.io_write)),
            f(tr("processes.fields.ioOther"), fmt_bytes(p.io_other)),
            f(tr("processes.fields.ioReadOps"), p.io_read_ops.to_string()),
            f(tr("processes.fields.ioWriteOps"), p.io_write_ops.to_string()),
        ]),
    ];
    if let Some(s) = &p.service {
        groups.push((tr("processes.details.groups.service"), vec![
            f(tr("processes.fields.serviceName"), s.name.clone()),
            f(tr("processes.fields.displayName"), s.display_name.clone()),
            f(tr("processes.fields.description"), s.description.clone()),
            f(tr("processes.fields.hostProcess"), s.host.clone()),
            f(tr("processes.fields.group"), s.group.clone()),
            f(tr("processes.fields.registration"), s.registration.clone()),
        ]));
    }
    groups
}

/// The details under the Processes table, on the page's ground after a
/// rule (System Info's grammar): with exactly one row in `chosen`, its name
/// and PID, its image path, End task and its grouped fields as detail rows,
/// a field the system leaves empty left out; otherwise a line asking to pick
/// one. True when End task was clicked: the page asks before ending it.
pub(super) fn process_details(ui: &mut Ui, t: &Theme, chosen: &[&ProcRow], procs: &[ProcRow], availability: Availability) -> bool {
    let mut end = false;
    parts::rule(ui, t.line);
    ui.add_space(12.0);
    let [p] = chosen else {
        let words = if chosen.is_empty() { tr(PICK_A_PROCESS).to_string() } else { tf("processes.details.many", &[("count", &chosen.len())]) };
        ui.label(RichText::new(words).font(t.fonts.row.clone()).color(t.faint));
        return false;
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.label(RichText::new(&p.name).font(t.fonts.figure_large.clone()).color(t.text));
        ui.label(RichText::new(tf("processes.details.pid", &[("pid", &p.pid)])).font(t.fonts.row.clone()).color(t.faint));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if availability.is_available(SystemFacility::ProcessControl) {
                end = parts::destructive_button(ui, tr("processes.details.endTask"), true).clicked();
            }
        });
    });
    let program = if p.exe.is_empty() { &p.cmd } else { &p.exe };
    if !program.is_empty() {
        ui.add(egui::Label::new(RichText::new(program).font(t.fonts.row.clone()).color(t.soft)).truncate());
    }
    ui.add_space(10.0);
    let groups = detail_groups(p, procs);
    egui::ScrollArea::vertical().id_salt("process-detail").auto_shrink([false, false]).show(ui, |ui| {
        // As many columns of at least 220 px as fit, 40 px apart.
        let (gap, least) = (40.0, 220.0);
        let per_row = (((ui.available_width() + gap) / (least + gap)).floor() as usize).clamp(1, groups.len().max(1));
        let col_w = (ui.available_width() - gap * (per_row - 1) as f32) / per_row as f32;
        for row in groups.chunks(per_row) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (heading, fields) in row {
                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(RichText::new(*heading).font(t.fonts.label.clone()).color(t.label));
                        ui.add_space(4.0);
                        for (k, v, dim) in fields.iter().filter(|(_, v, _)| !v.is_empty()) {
                            parts::detail_row(ui, k, v, if *dim { t.soft } else { t.text }, |_| {});
                        }
                    });
                }
            });
            ui.add_space(10.0);
        }
    });
    end
}
