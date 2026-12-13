//! The page drawn: the device tabs, the chosen device's titles, figure and
//! graphs.

use super::*;

impl<'a> Frame<'a> {
    /// Draws the device tabs and the chosen device below them.
    pub(super) fn page(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let devs = self.devices();
        // A device can be missing for a moment (CPU Power before the first
        // sample): show the CPU meanwhile but keep the saved choice.
        let shown = if devs.iter().any(|d| d.item == self.perf) { self.perf } else { PerfItem::Cpu };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for d in &devs {
                if device_tab(ui, d, d.item == shown).clicked() {
                    actions.push(Action::PerfSetting(PerfSetting::Device(d.item.key())));
                }
            }
        });
        ui.separator();
        let Some(d) = devs.iter().find(|d| d.item == shown) else { return };
        let stats = self.stats(d.item);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // The figures beside the graphs, under them in a narrow window.
            let (aside, gap) = (300.0, 20.0);
            if ui.available_width() >= 760.0 {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let main = ui.available_width() - aside - gap;
                    ui.vertical(|ui| {
                        ui.set_width(main);
                        self.detail(ui, d, actions);
                    });
                    ui.vertical(|ui| {
                        ui.set_width(aside);
                        stat_groups(ui, &stats);
                    });
                });
            } else {
                self.detail(ui, d, actions);
                stat_groups(ui, &stats);
            }
        });
    }

    /// Big title and the line under it.
    pub(super) fn detail_titles(&self, d: &Dev) -> (String, String) {
        let s = &self.snap;
        let info = self.machine();
        match d.item {
            PerfItem::Cpu => {
                let b = cpu_brand();
                (if b.is_empty() { tr("performance.devices.cpu").into() } else { b }, tn("performance.devices.logicalProcessors", s.cpu_per_core.len() as u64, &[]))
            }
            PerfItem::Memory => (
                tr("performance.devices.memory").into(),
                format!("{}{}", fmt_size(s.mem_total), info.mem.kind.map(|k| format!(" {k}")).unwrap_or_default()),
            ),
            PerfItem::Disk(_) => (d.title.clone(), d.line1.clone()),
            PerfItem::Network => {
                let k = self.net_interfaces();
                (tr("performance.devices.network").into(), tn("performance.devices.interfacesCombined", k as u64, &[]))
            }
            PerfItem::Gpu(_) => (d.title.clone(), tr("performance.devices.gpuAdapter").into()),
            PerfItem::Power => (tr("performance.devices.cpuPower").into(), tr("performance.devices.cpuPackage").into()),
        }
    }

    /// The device's current figure, as drawn beside its title.
    fn now_value(&self, d: &Dev) -> String {
        let s = &self.snap;
        match d.item {
            PerfItem::Cpu => pct1(s.cpu_total),
            PerfItem::Memory => pct1(if s.mem_total > 0 { s.mem_used as f32 * 100.0 / s.mem_total as f32 } else { 0.0 }),
            PerfItem::Disk(n) => pct1(s.perf.disks.iter().find(|x| x.number == n).map(|x| x.active).unwrap_or(0.0)),
            PerfItem::Network => {
                let r = self.hist("net.r").back().copied().unwrap_or(0.0) + self.hist("net.s").back().copied().unwrap_or(0.0);
                self.rate(r as f64)
            }
            PerfItem::Gpu(l) => pct1(s.perf.gpus.iter().find(|g| g.luid == l).map(|g| g.util).unwrap_or(0.0)),
            PerfItem::Power => watts(s.perf.cpu_power_w.unwrap_or(0.0)),
        }
    }

    /// The chosen device: its title and figure, its graph's label and
    /// controls, then its graphs (for the CPU, the logical processors' heat
    /// map under the utilization).
    fn detail(&self, ui: &mut Ui, d: &Dev, actions: &mut Vec<Action>) {
        let t = theme::of_ui(ui);
        let (title, sub) = self.detail_titles(d);
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 140.0).max(80.0);
            ui.label(egui::RichText::new(fit(ui.painter(), &title, &display(22.0), w)).font(display(22.0)).color(t.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // The device's colour, on the light page the text's for contrast.
                let ink = if t.mode == Mode::Dark { d.color } else { t.text };
                ui.label(egui::RichText::new(self.now_value(d)).font(display(30.0)).color(ink));
            });
        });
        ui.label(egui::RichText::new(sub).font(text(12.0)).color(t.label));
        ui.add_space(10.0);
        let label = match d.item {
            PerfItem::Cpu => tr("performance.graphs.utilization"),
            PerfItem::Memory => tr("performance.graphs.memory"),
            PerfItem::Disk(_) => tr("performance.graphs.activeTime"),
            PerfItem::Network => tr("performance.graphs.throughput"),
            PerfItem::Gpu(_) if self.settings.perf_gpu_engines => tr("performance.graphs.byEngine"),
            PerfItem::Gpu(_) => tr("performance.graphs.utilization"),
            PerfItem::Power => tr("performance.graphs.packagePower"),
        };
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(label).font(text(12.0)).color(t.label));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match d.item {
                PerfItem::Cpu => {
                    let mut k = self.settings.perf_kernel;
                    if ui.checkbox(&mut k, tr("performance.menu.kernel")).changed() {
                        actions.push(Action::PerfSetting(PerfSetting::Kernel(k)));
                    }
                    let mut logical = self.settings.perf_logical;
                    if ui.checkbox(&mut logical, tr("performance.menu.logical")).changed() {
                        actions.push(Action::PerfSetting(PerfSetting::Logical(logical)));
                    }
                }
                PerfItem::Gpu(_) => {
                    for (label, engines) in [(tr("performance.graphs.engines"), true), (tr("performance.graphs.overall"), false)] {
                        let on = self.settings.perf_gpu_engines == engines;
                        if ui.selectable_label(on, label).clicked() && !on {
                            actions.push(Action::PerfSetting(PerfSetting::GpuEngines(engines)));
                        }
                    }
                }
                _ => {}
            });
        });
        let w = ui.available_width();
        let area = |ui: &mut Ui, h: f32| ui.allocate_exact_size(vec2(w, h), Sense::hover()).0;
        let caption = |ui: &mut Ui, words: &str| {
            ui.add_space(12.0);
            ui.label(egui::RichText::new(words).font(text(12.0)).color(t.label));
        };
        match d.item {
            PerfItem::Cpu => {
                let r = area(ui, 220.0);
                self.cpu_graph(ui.painter(), r);
                if self.settings.perf_logical {
                    caption(ui, tr("performance.graphs.byLogical"));
                    let n = self.snap.cpu_per_core.len();
                    let r = area(ui, heat_row(n) * n as f32);
                    self.core_heatmap(ui.painter(), r);
                }
            }
            PerfItem::Memory => {
                let r = area(ui, 220.0);
                plot(ui.painter(), r, &[(self.hist("mem"), self.graphs().memory)], 100.0, &big());
                caption(ui, tr("performance.graphs.hardFaults"));
                let r = area(ui, 120.0);
                plot(ui.painter(), r, &[(self.hist("mem.hf"), self.graphs().memory)], auto_max(self.hist("mem.hf"), 10.0), &big());
            }
            PerfItem::Disk(n) => {
                let r = area(ui, 220.0);
                plot(ui.painter(), r, &[(self.hist(&format!("disk{n}.act")), self.graphs().disk)], 100.0, &big());
                caption(ui, tr("performance.graphs.diskTransfer"));
                let r = area(ui, 120.0);
                let (rd, wr) = (self.hist(&format!("disk{n}.r")), self.hist(&format!("disk{n}.w")));
                let max = auto_max(rd, 64.0 * 1024.0).max(auto_max(wr, 64.0 * 1024.0));
                plot(ui.painter(), r, &[(wr, self.graphs().disk_write), (rd, self.graphs().disk)], max, &big());
            }
            PerfItem::Network => {
                let r = area(ui, 260.0);
                let (rx, tx) = (self.hist("net.r"), self.hist("net.s"));
                let max = auto_max(rx, 1024.0).max(auto_max(tx, 1024.0));
                plot(ui.painter(), r, &[(tx, self.graphs().network_sent), (rx, self.graphs().network)], max, &big());
            }
            PerfItem::Gpu(l) => {
                let r = area(ui, 320.0);
                self.gpu_graphs(ui.painter(), r, l);
            }
            PerfItem::Power => {
                let r = area(ui, 260.0);
                plot(ui.painter(), r, &[(self.hist("power"), self.graphs().power)], d.max, &big());
            }
        }
    }

    /// The CPU's utilization, with the kernel time under it when shown.
    fn cpu_graph(&self, p: &Painter, area: Rect) {
        let mut series = vec![(self.hist("cpu"), self.graphs().utilisation)];
        if self.settings.perf_kernel {
            series.insert(0, (self.hist("cpu.k"), self.graphs().kernel));
        }
        plot(p, area, &series, 100.0, &big());
    }

    /// The logical processors as rows and their last [`HEAT_COLUMNS`]
    /// samples as columns, newest on the right: a cell is brighter the busier
    /// the processor was, and left empty where it has no reading.
    fn core_heatmap(&self, p: &Painter, area: Rect) {
        let n = self.snap.cpu_per_core.len();
        if n == 0 {
            return;
        }
        let t = theme::current(p.ctx());
        let row = heat_row(n);
        let label_w = 60.0;
        let cell_w = (area.width() - label_w) / HEAT_COLUMNS as f32;
        let (cold, hot) = (self.graphs().cells, self.graphs().cpu);
        for i in 0..n {
            let y = area.top() + i as f32 * row;
            // Every row named while the rows are tall enough to read.
            if row >= 10.0 || i % 4 == 0 {
                p.text(Pos2::new(area.left(), y + row / 2.0), Align2::LEFT_CENTER, tf("performance.graphs.core", &[("index", &i)]), text(10.5), t.label);
            }
            let h = self.hist(&format!("core{i}"));
            let shown: Vec<f32> = h.iter().skip(h.len().saturating_sub(HEAT_COLUMNS)).copied().collect();
            let first = HEAT_COLUMNS - shown.len();
            for (j, v) in shown.iter().enumerate() {
                if !v.is_finite() {
                    continue;
                }
                let x = area.left() + label_w + (first + j) as f32 * cell_w;
                let cell = Rect::from_min_size(Pos2::new(x, y + 1.0), vec2((cell_w - 1.0).max(1.0), row - 2.0));
                p.rect_filled(cell, CornerRadius::same(1), lerp_colour(cold, hot, v / 100.0));
            }
        }
    }

    fn gpu_graphs(&self, p: &Painter, area: Rect, luid: u64) {
        let info = self.machine().gpus.iter().find(|g| g.luid == luid);
        let live = self.snap.perf.gpus.iter().find(|g| g.luid == luid);
        let (top, mem) = split(area, 0.66, 6.0);
        if self.settings.perf_gpu_engines {
            let engines: Vec<(String, f32)> = live.map(|g| g.engines.clone()).unwrap_or_default();
            let n = engines.len().max(1);
            let cols = 3usize.min(n);
            let rows = n.div_ceil(cols);
            let gap = 5.0;
            let cw = (top.width() - gap * (cols - 1) as f32) / cols as f32;
            let ch = (top.height() - gap * (rows - 1) as f32) / rows as f32;
            for (i, (name, v)) in engines.iter().enumerate() {
                let r = Rect::from_min_size(top.min + vec2((i % cols) as f32 * (cw + gap), (i / cols) as f32 * (ch + gap)), vec2(cw, ch));
                let opts = GraphOpts { grid: true, ppu: (cw / 16.0).clamp(3.0, PPU) };
                plot(p, r, &[(self.hist(&format!("gpu{luid}.e.{name}")), self.graphs().gpu)], 100.0, &opts);
                cell_title(p, r, name, &pct1(*v));
            }
        } else {
            plot(p, top, &[(self.hist(&format!("gpu{luid}")), self.graphs().gpu)], 100.0, &big());
        }
        let half = (mem.width() - 6.0) / 2.0;
        let ded = Rect::from_min_size(mem.min, vec2(half, mem.height()));
        let sh = Rect::from_min_size(mem.min + vec2(half + 6.0, 0.0), vec2(half, mem.height()));
        let ded_total = info.map(|g| g.dedicated as f32).unwrap_or(0.0);
        let sh_total = info.map(|g| g.shared as f32).unwrap_or(0.0);
        let hd = self.hist(&format!("gpu{luid}.ded"));
        let hs = self.hist(&format!("gpu{luid}.sh"));
        let opts = GraphOpts { grid: true, ppu: (half / 16.0).clamp(3.0, PPU) };
        plot(p, ded, &[(hd, self.graphs().gpu)], if ded_total > 0.0 { ded_total } else { auto_max(hd, 1.0) }, &opts);
        plot(p, sh, &[(hs, self.graphs().gpu)], if sh_total > 0.0 { sh_total } else { auto_max(hs, 1.0) }, &opts);
        cell_title(p, ded, tr("performance.graphs.dedicated"), &fmt_size(live.map(|g| g.dedicated).unwrap_or(0)));
        cell_title(p, sh, tr("performance.graphs.shared"), &fmt_size(live.map(|g| g.shared).unwrap_or(0)));
    }
}
