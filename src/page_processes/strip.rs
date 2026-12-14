//! The strip over the Processes table: the count of processes, the
//! machine's load and the busiest processes.

use super::*;

/// What the strip over the table says: how many processes run, how many
/// the filter shows, and the busiest processes now.
#[derive(Debug, PartialEq)]
pub(super) struct ProcessesBand {
    pub(super) count: usize,
    /// "process" or "processes", after the count.
    pub(super) noun: String,
    /// "12 shown for "chrome"" while a filter is typed.
    pub(super) shown: Option<String>,
    pub(super) most_cpu: Option<Busiest>,
    pub(super) most_memory: Option<Busiest>,
}

/// One of the busiest processes: a link to it and its figure.
#[derive(Debug, PartialEq)]
pub(super) struct Busiest {
    pub(super) pid: u32,
    pub(super) name: String,
    /// "8.0% CPU", "5.6 GB memory".
    pub(super) figure: String,
}

impl ProcessesBand {
    pub(super) fn of(procs: &[ProcRow], shown: usize, query: &str) -> Self {
        let real = || procs.iter().filter(|p| p.pid != 0);
        let count = real().count();
        let busiest = |p: &ProcRow, figure: String| Busiest { pid: p.pid, name: p.name.clone(), figure };
        let most_cpu = real()
            .filter(|p| p.cpu > 0.0)
            .max_by(|a, b| a.cpu.partial_cmp(&b.cpu).unwrap_or(std::cmp::Ordering::Equal))
            .map(|p| busiest(p, tf("processes.band.cpuFigure", &[("value", &format!("{:.1}", p.cpu))])));
        let most_memory = real().filter(|p| p.mem > 0).max_by_key(|p| p.mem).map(|p| busiest(p, tf("processes.band.memoryFigure", &[("value", &fmt_bytes(p.mem))])));
        let shown = (!query.is_empty()).then(|| tn("processes.band.shown", shown as u64, &[("query", &query)]));
        ProcessesBand { count, noun: tn("processes.band.noun", count as u64, &[]), shown, most_cpu, most_memory }
    }
}

/// The strip over the table, on the page's ground (DESIGN.md: figures in
/// Space Grotesk, each part in its colour): the count of processes, the
/// processor, memory and disk load with a line under each, and the busiest
/// processes as links to them; a rule under it. A line the system does not
/// give is left out.
pub(super) fn load_strip(ui: &mut Ui, t: &Theme, band: &ProcessesBand, s: &crate::sampler::Snapshot, actions: &mut Vec<Action>) {
    let ghz = s.average_clock_ghz();
    let logical = s.cpu_freqs.len();
    let cpu_sub = [
        (ghz > 0.0).then(|| tf("processes.band.ghz", &[("value", &format!("{ghz:.2}"))])),
        (logical > 0).then(|| tn("processes.band.logical", logical as u64, &[])),
    ];
    let mem_sub = (s.mem_total > 0).then(|| tf("processes.band.memoryOf", &[("used", &fmt_bytes(s.mem_used)), ("total", &fmt_bytes(s.mem_total))]));
    let disk_sub = tf("processes.band.diskRates", &[("read", &fmt_rate(s.disk_read_bps)), ("write", &fmt_rate(s.disk_write_bps))]);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(40.0, 12.0);
        // A block: its label, its figure (with a word after it) and the
        // line under it.
        let block = |ui: &mut Ui, label: &str, figure: &str, size: f32, ink: egui::Color32, word: Option<&str>, sub: &[Option<String>]| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(label).font(t.fonts.label.clone()).color(t.label));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(RichText::new(figure).font(display_font(ui, size)).color(ink));
                    if let Some(word) = word {
                        ui.label(RichText::new(word).font(t.fonts.body_lead.clone()).color(t.soft));
                    }
                });
                let line: Vec<&str> = sub.iter().flatten().map(String::as_str).collect();
                if !line.is_empty() {
                    ui.label(RichText::new(line.join(" \u{b7} ")).font(t.fonts.row.clone()).color(t.soft));
                }
            });
        };
        block(ui, tr("processes.band.running"), &band.count.to_string(), 30.0, t.text, Some(band.noun.as_str()), std::slice::from_ref(&band.shown));
        block(ui, tr("processes.band.processor"), &crate::locale_format::Format::active().percent(s.cpu_total as f64, 0), 22.0, t.cpu_ink, None, &cpu_sub);
        if s.mem_total > 0 {
            block(ui, tr("processes.band.memory"), &crate::locale_format::Format::active().percent(pct(s.mem_used, s.mem_total), 0), 22.0, t.memory_ink, None, &[mem_sub]);
        }
        block(ui, tr("processes.band.disk"), &fmt_rate(s.disk_read_bps + s.disk_write_bps), 22.0, t.disk_ink, None, &[Some(disk_sub)]);
        let busiest: Vec<(&Busiest, egui::Color32)> = [(&band.most_cpu, t.cpu_ink), (&band.most_memory, t.memory_ink)].into_iter().filter_map(|(b, ink)| b.as_ref().map(|b| (b, ink))).collect();
        if !busiest.is_empty() {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label(RichText::new(tr("processes.band.busiest")).font(t.fonts.label.clone()).color(t.label));
                for (b, ink) in busiest {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 4.0, ink);
                        if ui.link(RichText::new(shorten(&b.name, 34)).font(t.fonts.row.clone())).on_hover_text(&b.name).clicked() {
                            actions.push(Action::GoToProcess(b.pid));
                        }
                        ui.label(RichText::new(&b.figure).font(t.fonts.row.clone()).color(t.soft));
                    });
                }
            });
        }
    });
    ui.add_space(16.0);
    parts::rule(ui, t.line);
    ui.add_space(14.0);
}
