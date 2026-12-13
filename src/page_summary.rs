//! Summary: the verdict (is the PC fine, and if not why), one row per
//! resource, the devices' tiles and who is using each resource. It owns its view (built once per new sample, and again when a
//! setting it shows changes) and the latest sensor frame its tiles read;
//! its sensors come from the host lease, asked every frame it is drawn.

use std::sync::Arc;

use egui::{vec2, CornerRadius, Margin, RichText, Ui};

use crate::addons::AddonHost;
use crate::i18n::{t as tr, tf, tn};
use crate::core_page::{CorePage, PageCtx, SampleSlot};
use crate::platform::{Action, PageContext};
use crate::sensors::Frame;
use crate::summary_view::{Built, Card, Consumers, Metric, Pressure, SummaryView, Verdict};
use crate::theme::{self, Theme};
use crate::widgets::*;

#[derive(Default)]
pub struct SummaryPage {
    /// What the page draws; `None` until the first draw or sample.
    view: Option<SummaryView>,
    /// The latest sensor frame the tiles read (GPU temperature and power,
    /// S.M.A.R.T.); `None` when no sensor has reported.
    frame: Option<Arc<Frame>>,
}

impl SummaryPage {
    /// The page left the screen: its old sensor frame goes, so coming back
    /// never shows it.
    pub fn drop_frame(&mut self) {
        self.frame = None;
    }

    /// Builds the view from the sample in `ctx`.
    fn rebuild(&mut self, ctx: &PageCtx) {
        self.view = Some(SummaryView::build(ctx, self.frame.as_deref()));
    }

    /// The view, rebuilt first if the pause, the network units, "Show Task
    /// Manager in Reports" or the language changed since it was built (the figures stay
    /// those of the last sample).
    pub fn view(&mut self, ctx: &PageCtx) -> &SummaryView {
        if self.view.as_ref().map(|v| v.built) != Some(Built::of(ctx.settings)) {
            self.rebuild(ctx);
        }
        self.view.get_or_insert_with(Default::default)
    }

    /// Asks the host for the sensors while Summary is drawn (the host keeps
    /// them while this is called every frame and drops them after) and,
    /// unless paused, puts a new sensor frame into the tiles at once.
    fn read_sensors(&mut self, ctx: &PageCtx, host: &AddonHost) {
        let sensors = host.core_sensors(crate::addons::leases::Surface::Summary);
        let interval_ms = ctx.settings.interval_ms();
        sensors.set_interval_ms(interval_ms);
        if interval_ms == 0 {
            // Paused: the tiles keep the last view.
            return;
        }
        let Some(frame) = sensors.latest() else { return };
        if self.frame.as_ref().map(|f| f.seq) != Some(frame.seq) {
            self.frame = Some(frame);
            if let Some(view) = &mut self.view {
                view.tiles = crate::summary_tiles::summary_tiles(ctx, self.frame.as_deref());
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn has_frame(&self) -> bool {
        self.frame.is_some()
    }
}

impl CorePage for SummaryPage {
    fn title(&self) -> Option<&'static str> {
        Some(tr("summary.title"))
    }

    fn sample_slot(&self) -> SampleSlot {
        SampleSlot::Summary
    }

    fn on_sample(&mut self, ctx: &PageCtx) {
        self.rebuild(ctx);
    }

    fn draw(&mut self, ui: &mut Ui, ctx: &PageCtx, actions: &mut Vec<Action>) {
        self.draw_page(ui, ctx, None, actions);
    }

    fn draw_with_addons(&mut self, ui: &mut Ui, ctx: &PageCtx, host: &mut AddonHost, actions: &mut Vec<Action>) {
        self.draw_page(ui, ctx, Some(host), actions);
    }
}

impl SummaryPage {
    /// Draws the page; with the add-on host it also holds the sensors and
    /// draws the add-ons' tiles.
    fn draw_page(&mut self, ui: &mut Ui, ctx: &PageCtx, mut host: Option<&mut AddonHost>, actions: &mut Vec<Action>) {
        let t = ctx.settings.theme();
        // Drawn from the view built once per sample (see `summary_view`).
        self.view(ctx);
        if let Some(host) = host.as_deref() {
            self.read_sensors(ctx, host);
        }
        let Some(view) = self.view.as_ref() else { return };
        let colour = |m: Metric| match m {
            Metric::Cpu => rgb(ctx.settings.cpu_color),
            Metric::Memory => rgb(ctx.settings.mem_color),
            Metric::Disk => rgb(ctx.settings.disk_color),
            Metric::Network | Metric::Gpu => rgb(ctx.settings.net_color),
        };
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // The answer first: is the PC fine, and if not, why; the data
            // sources' state ("Updates paused" when paused) beside it.
            verdict_panel(ui, &t, &view.verdict, &view.band.headline);
            ui.add_space(20.0);
            let mut resources = |ui: &mut Ui, actions: &mut Vec<Action>| {
                heading(ui, &t, tr("summary.headings.resources"));
                for c in view.cards() {
                    let detail = match c.metric {
                        Metric::Cpu => Some(view.cpu_footer.as_str()),
                        Metric::Memory => Some(view.memory_footer.as_str()),
                        _ => None,
                    };
                    resource_row(ui, &t, c, colour(c.metric), detail);
                }
                ui.add_space(18.0);
                heading(ui, &t, tr("summary.headings.devices"));
                // The devices' tiles, then the add-ons' after them.
                crate::summary_tiles::tile_row(ui, &view.tiles);
                if let Some(host) = host.as_deref_mut() {
                    let mut page = PageContext::new(ctx.settings, ctx.snapshot);
                    host.summary_tiles(ui, &mut page);
                    actions.append(&mut page.actions);
                }
            };
            // "Who is using it" beside the resources, under them when narrow.
            let gap = 28.0;
            if ui.available_width() >= WIDE {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let left = ((ui.available_width() - gap) * 0.6).floor();
                    let right = ui.available_width() - left - gap;
                    ui.vertical(|ui| {
                        ui.set_width(left);
                        resources(ui, actions);
                    });
                    ui.vertical(|ui| {
                        ui.set_width(right);
                        who_is_using_it(ui, &t, &view.consumers, &colour, actions);
                    });
                });
            } else {
                resources(ui, actions);
                ui.add_space(18.0);
                who_is_using_it(ui, &t, &view.consumers, &colour, actions);
            }
        });
    }
}

/// From this width "Who is using it" sits beside the resources.
const WIDE: f32 = 900.0;

/// The verdict on a panel tinted by how the PC is: a chip with the pressure,
/// the headline and its reason, and the data sources' state.
fn verdict_panel(ui: &mut Ui, t: &Theme, v: &Verdict, sources: &str) {
    let ink = pressure_ink(t, v.pressure);
    let tint = match v.pressure {
        Some(Pressure::Calm) => t.calm_note,
        Some(Pressure::Busy) => t.warm_note,
        Some(Pressure::Saturated) => t.alert_note,
        None => t.neutral_note,
    };
    let chip = verdict_chip(v.pressure);
    egui::Frame::new().fill(tint).corner_radius(CornerRadius::same(14)).inner_margin(Margin::symmetric(24, 20)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            if let Some(chip) = chip {
                // Level with the middle of the words beside it: each line
                // under the headline adds about 22 px to their height.
                let lines = if v.reason.is_empty() { 1.0 } else { 2.0 };
                ui.vertical(|ui| {
                    ui.add_space(lines * 11.0);
                    egui::Frame::new().fill(t.page).corner_radius(CornerRadius::same(15)).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            dot(ui, 8.0, ink);
                            ui.label(RichText::new(chip).font(t.fonts.panel_heading.clone()).color(ink));
                        });
                    });
                });
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label(RichText::new(&v.headline).font(display_font(ui, 24.0)).color(t.text));
                if !v.reason.is_empty() {
                    ui.label(RichText::new(&v.reason).font(t.fonts.row.clone()).color(t.soft));
                }
                ui.label(RichText::new(sources).font(t.fonts.label.clone()).color(t.label));
            });
        });
    });
}

/// The verdict chip's words for a pressure; none while nothing is judged.
fn verdict_chip(p: Option<Pressure>) -> Option<&'static str> {
    p.map(|p| {
        tr(match p {
            Pressure::Calm => "summary.chip.calm",
            Pressure::Busy => "summary.chip.busy",
            Pressure::Saturated => "summary.chip.saturated",
        })
    })
}

/// A dot of `size` in `colour`, as a colour key.
fn dot(ui: &mut Ui, size: f32, colour: egui::Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    ui.painter().circle_filled(r.center(), size / 2.0, colour);
}

/// A section heading: small capitals in the label grey.
fn heading(ui: &mut Ui, t: &Theme, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).font(t.fonts.panel_heading.clone()).color(t.label));
    ui.add_space(4.0);
}

/// The colour of a pressure word.
fn pressure_ink(t: &Theme, p: Option<Pressure>) -> egui::Color32 {
    match p {
        Some(Pressure::Calm) => t.green,
        Some(Pressure::Busy) => t.amber,
        Some(Pressure::Saturated) => t.red,
        None => t.label,
    }
}

/// The width of a resource row's pressure word.
const WORD_W: f32 = 96.0;

/// One resource's row: its colour key and name with the line under it (and
/// for the CPU and memory their details), the pressure word, the last
/// minute and the figure, over a hairline.
fn resource_row(ui: &mut Ui, t: &Theme, c: &Card, color: egui::Color32, detail: Option<&str>) {
    let (name_w, word_w, value_w) = (170.0, WORD_W, 120.0);
    let top = ui.cursor().top();
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        ui.vertical(|ui| {
            ui.set_width(name_w);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(3), color);
                ui.label(RichText::new(c.metric.title()).font(t.fonts.panel_heading.clone()).color(t.text));
            });
            for line in std::iter::once(c.sub_text()).chain(detail).filter(|l| !l.is_empty()) {
                ui.label(RichText::new(fitted_text(ui, line, name_w)).font(t.fonts.label.clone()).color(t.label));
            }
        });
        let word = c.pressure.map_or(crate::summary_view::GAP, Pressure::word);
        ui.add_sized(vec2(word_w, 20.0), egui::Label::new(RichText::new(word).font(t.fonts.row.clone()).color(pressure_ink(t, c.pressure))));
        let spark = (ui.available_width() - value_w - 16.0).max(60.0);
        trend_line(ui, vec2(spark, 34.0), &c.history, c.max, color);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.set_width(value_w);
            ui.label(RichText::new(c.value_text()).font(display_font(ui, 20.0)).color(t.text));
        });
    });
    ui.add_space(10.0);
    let r = ui.max_rect();
    let y = ui.cursor().top().round() - 0.5;
    if y > top {
        ui.painter().hline(r.left()..=r.right(), y, egui::Stroke::new(1.0, t.line));
    }
}

/// `text` cut with an ellipsis to fit `width` in the label face.
fn fitted_text(ui: &Ui, text: &str, width: f32) -> String {
    let font = theme::of_ui(ui).fonts.label;
    crate::page_perf::fit(ui.painter(), text, &font, width)
}

/// "Who is using it", on a panel: per resource, its busiest processes, each
/// a link to the process on Processes with a bar of its share and its figure,
/// then a link to every process.
fn who_is_using_it(ui: &mut Ui, t: &Theme, groups: &[Consumers], colour: &dyn Fn(Metric) -> egui::Color32, actions: &mut Vec<Action>) {
    egui::Frame::new().fill(t.panel).corner_radius(CornerRadius::same(14)).inner_margin(Margin::symmetric(20, 18)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.label(RichText::new(tr("summary.consumers.title")).font(display_font(ui, 17.0)).color(t.text));
        ui.add_space(6.0);
        for g in groups {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                dot(ui, 8.0, colour(g.metric));
                // The disk group counts the processes' reads and writes,
                // which can be more than the disks' own throughput.
                let (title, note) = match g.metric {
                    Metric::Disk => (tr("summary.consumers.disk"), tr("summary.consumers.diskNote")),
                    m => (m.title(), ""),
                };
                ui.label(RichText::new(title).font(t.fonts.panel_heading.clone()).color(t.text));
                if !note.is_empty() {
                    ui.label(RichText::new(note).font(t.fonts.label.clone()).color(t.label));
                }
            });
            if g.top.is_empty() {
                ui.label(RichText::new(g.metric.unused()).font(t.fonts.label.clone()).color(t.label));
            }
            // A process row: its name, its bar and its figure, with a gap
            // between each.
            let (bar_w, figure_w, gap) = (90.0, 80.0, 10.0);
            for p in &g.top {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let name_w = (ui.available_width() - bar_w - figure_w - 2.0 * gap).max(60.0);
                    ui.allocate_ui_with_layout(vec2(name_w, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_width(name_w);
                        let shown = crate::page_perf::fit(ui.painter(), &p.name, &t.fonts.row, name_w);
                        if ui.link(RichText::new(shown).font(t.fonts.row.clone())).on_hover_text(&p.name).clicked() {
                            actions.push(Action::GoToProcess(p.pid));
                        }
                    });
                    level_bar(ui, bar_w, p.share, colour(g.metric));
                    ui.allocate_ui_with_layout(vec2(figure_w, 18.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(&p.figure).font(t.fonts.row.clone()).color(t.soft));
                    });
                });
            }
            ui.add_space(8.0);
        }
        if ui.link(RichText::new(tr("summary.consumers.seeAll")).font(t.fonts.row.clone())).clicked() {
            actions.push(Action::OpenCore(crate::addons::Core::Processes));
        }
    });
}

#[cfg(test)]
impl crate::app::TaskApp {
    /// Rebuilds Summary's view from the app's latest sample (for tests that
    /// set `snap` or `machine_info` directly).
    pub(crate) fn rebuild_summary(&mut self) {
        let snap = self.snapshot_with_machine();
        let histories = crate::core_page::Histories { cpu: &self.cpu_hist, mem: &self.mem_hist, perf: &self.ph };
        self.pages.summary.on_sample(&PageCtx { settings: &self.settings, snapshot: &snap, histories, system: &*self.system, processes: crate::page_processes::ProcessInputs::new(&self.signatures, &*self.actions), availability: self.availability });
    }

    /// Summary's view as it would be drawn now.
    pub(crate) fn summary_view(&mut self) -> &SummaryView {
        let snap = self.snapshot_with_machine();
        let histories = crate::core_page::Histories { cpu: &self.cpu_hist, mem: &self.mem_hist, perf: &self.ph };
        self.pages.summary.view(&PageCtx { settings: &self.settings, snapshot: &snap, histories, system: &*self.system, processes: crate::page_processes::ProcessInputs::new(&self.signatures, &*self.actions), availability: self.availability })
    }

    /// Draws Summary once, so that it asks the host for its sensors.
    pub(crate) fn read_summary_sensors(&mut self) {
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        crate::test_ui::run(&ctx, (1400.0, 900.0), vec![], |ui| {
            self.page = crate::app::Page::Core(crate::addons::Core::Summary);
            self.draw_page(ui, &mut Vec::new())
        });
    }

    /// The latest snapshot with the machine facts a test set on the app.
    fn snapshot_with_machine(&self) -> crate::sampler::Snapshot {
        let mut snap = self.snap.clone();
        if let Some(info) = &self.machine_info {
            snap.machine = Some(Arc::new(info.clone()));
        }
        snap
    }
}

/// Summary's band line: "CPU 15.4% at 4.90 GHz · memory 40.5% · 389
/// processes" (no speed without a reading).
pub(crate) fn summary_sub(cpu: f32, freq_mhz: u64, memory: f64, procs: usize) -> String {
    let processes = tn("summary.band.processes", procs as u64, &[]);
    let f = crate::locale_format::Format::active();
    let (cpu, memory) = (f.percent(cpu as f64, 1), f.percent(memory, 1));
    if freq_mhz > 0 {
        let speed = crate::metrics::fmt_ghz(freq_mhz as f32);
        tf("summary.band.lineWithSpeed", &[("cpu", &cpu), ("speed", &speed), ("memory", &memory), ("processes", &processes)])
    } else {
        tf("summary.band.line", &[("cpu", &cpu), ("memory", &memory), ("processes", &processes)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sampler::ProcRow;
    use crate::theme;
    use crate::core_page::testing::{draw, draw_hosted_in, draw_in, Lent};
    use crate::perfdata::PerfLive;
    use crate::sampler::{NetRow, Snapshot};
    use crate::settings::{Settings, SPEEDS};

    fn proc(pid: u32, name: &str, user: &str, cpu: f32, mem: u64) -> ProcRow {
        ProcRow { pid, name: name.into(), user: user.into(), cpu, mem, ..Default::default() }
    }

    fn procs() -> Vec<ProcRow> {
        vec![
            proc(0, "System Idle Process", "", 90.0, 0),
            proc(4, "System", "", 0.4, 0),
            proc(35308, "chrome.exe", "spata", 0.2, 6_000_000_000),
            proc(16244, "Code.exe", "spata", 8.0, 4_300_000_000),
            proc(8944, "explorer.exe", "spata", 0.0, 470_000_000),
        ]
    }

    /// A sample with Code.exe busy and 2 MB/s on the network.
    fn sample() -> Snapshot {
        Snapshot {
            seq: 1,
            cpu_total: 15.4,
            cpu_per_core: vec![20.0, 10.0],
            mem_total: 64 << 30,
            mem_used: 25 << 30,
            perf: PerfLive { cpu_perf_pct: 110.0, ..Default::default() },
            net: vec![NetRow { rx_bps: 1_500_000.0, tx_bps: 500_000.0, total_rx: 9, total_tx: 9 }],
            procs: procs(),
            ..Default::default()
        }
    }

    fn has(texts: &[String], wanted: &str) -> bool {
        texts.iter().any(|t| t == wanted)
    }

    #[test]
    fn summary_draws_the_verdict_the_rows_and_who_is_using_each_resource_from_a_snapshot() {
        let drawn = draw(&mut SummaryPage::default(), &Settings::default(), &sample());
        for wanted in ["RESOURCES \u{b7} LAST MINUTE", "CPU", "Memory", "Disk", "Network", "15%", "Who is using it", "Code.exe", "8.0%", "chrome.exe", "5.6 GB", "Disk & I/O", "See every process \u{2192}"] {
            assert!(has(&drawn.texts, wanted), "{wanted} is drawn: {:?}", drawn.texts);
        }
        assert!(drawn.actions.is_empty());
    }

    #[test]
    fn the_verdict_chip_names_the_pressure_and_is_left_out_while_nothing_is_judged() {
        let ctx = crate::test_ui::context(theme::Mode::Dark);
        let t = Theme::of(theme::Mode::Dark);
        let cases = [(Some(Pressure::Calm), Some("All good")), (Some(Pressure::Busy), Some("Busy")), (Some(Pressure::Saturated), Some("Under load")), (None, None)];
        for (pressure, chip) in cases {
            let v = Verdict { pressure, headline: "Headline".into(), reason: "Reason".into() };
            let texts = crate::test_ui::texts(&crate::test_ui::run(&ctx, (900.0, 300.0), vec![], |ui| verdict_panel(ui, &t, &v, "Sources")));
            assert!(has(&texts, "Headline") && has(&texts, "Reason") && has(&texts, "Sources"), "{texts:?}");
            for word in ["All good", "Busy", "Under load"] {
                assert_eq!(has(&texts, word), chip == Some(word), "{pressure:?}: {texts:?}");
            }
        }
    }

    #[test]
    fn summary_is_a_page_with_the_standard_header_that_a_sample_reaches_after_the_histories() {
        let page = SummaryPage::default();
        assert_eq!(page.title(), Some("Summary"));
        assert_eq!(page.sample_slot(), SampleSlot::Summary);
    }

    #[test]
    fn a_new_sample_changes_what_summary_draws() {
        let settings = Settings::default();
        let empty = Lent::default();
        let first = sample();
        let mut page = SummaryPage::default();
        let ctx = crate::test_ui::context(theme::Mode::Dark);
        let drawn = draw_in(&ctx, &mut page, &empty.ctx(&settings, &first));
        assert!(has(&drawn.texts, "15%"));
        let second = Snapshot { seq: 2, cpu_total: 99.0, ..sample() };
        let page_ctx = empty.ctx(&settings, &second);
        page.on_sample(&page_ctx);
        let drawn = draw_in(&ctx, &mut page, &page_ctx);
        assert!(has(&drawn.texts, "99%"), "the new sample is drawn: {:?}", drawn.texts);
        assert!(!has(&drawn.texts, "15%"));
    }

    #[test]
    fn switching_to_italian_redraws_the_figures_with_a_decimal_comma_without_a_new_sample() {
        let settings = Settings::default();
        let empty = Lent::default();
        let snap = sample();
        let mut page = SummaryPage::default();
        let ctx = crate::test_ui::context(theme::Mode::Dark);
        let page_ctx = empty.ctx(&settings, &snap);
        page.on_sample(&page_ctx);
        let drawn = draw_in(&ctx, &mut page, &page_ctx);
        assert!(has(&drawn.texts, "8.0%") && has(&drawn.texts, "5.6 GB"), "English first: {:?}", drawn.texts);
        crate::i18n::apply_choice("it");
        let drawn = draw_in(&ctx, &mut page, &page_ctx);
        crate::i18n::apply_choice("");
        for wanted in ["8,0%", "5,6 GB", "25,0 GB / 64,0 GB"] {
            assert!(has(&drawn.texts, wanted), "{wanted} is drawn in Italian: {:?}", drawn.texts);
        }
        assert!(!has(&drawn.texts, "8.0%"));
    }

    #[test]
    fn switching_to_italian_redraws_every_word_of_summary_without_a_new_sample() {
        let settings = Settings::default();
        let empty = Lent::default();
        let snap = sample();
        let mut page = SummaryPage::default();
        let ctx = crate::test_ui::context(theme::Mode::Dark);
        let page_ctx = empty.ctx(&settings, &snap);
        page.on_sample(&page_ctx);
        draw_in(&ctx, &mut page, &page_ctx);
        crate::i18n::apply_choice("it");
        let drawn = draw_in(&ctx, &mut page, &page_ctx);
        let title = page.title();
        crate::i18n::apply_choice("");
        assert_eq!(title, Some("Riepilogo"));
        for wanted in ["RISORSE \u{b7} ULTIMO MINUTO", "DISPOSITIVI", "Memoria", "Disco", "Rete", "Nella norma", "Tutto bene", "Il PC funziona senza problemi", "Chi lo sta usando", "Disco e I/O", "letture e scritture dei processi", "Vedi tutti i processi \u{2192}", "1 scheda di rete", "Package della CPU"] {
            assert!(has(&drawn.texts, wanted), "{wanted} is drawn in Italian: {:?}", drawn.texts);
        }
        for english in ["Who is using it", "Calm", "All good", "Memory", "1 adapter", "See every process \u{2192}"] {
            assert!(!has(&drawn.texts, english), "{english} is left in English: {:?}", drawn.texts);
        }
    }

    #[test]
    fn the_italian_pressure_words_fit_their_column() {
        let ctx = crate::test_ui::context(theme::Mode::Dark);
        let t = Theme::of(theme::Mode::Dark);
        crate::i18n::apply_choice("it");
        let mut widths = Vec::new();
        crate::test_ui::run(&ctx, (400.0, 300.0), vec![], |ui| {
            for p in [Pressure::Calm, Pressure::Busy, Pressure::Saturated] {
                widths.push((p.word(), ui.painter().layout_no_wrap(p.word().to_string(), t.fonts.row.clone(), egui::Color32::WHITE).size().x));
            }
        });
        crate::i18n::apply_choice("");
        for (word, width) in widths {
            assert!(width <= WORD_W, "{word} is {width} px wide");
        }
    }

    #[test]
    fn the_verdict_names_the_resource_in_italian_with_its_own_article() {
        crate::i18n::apply_choice("it");
        let disk = Card { metric: Metric::Disk, value: Some("3,0 MB/s".into()), pressure: Some(Pressure::Saturated), ..Default::default() };
        let busiest = [Consumers { metric: Metric::Disk, top: vec![crate::summary_view::Consumer { pid: 1, name: "a.exe".into(), figure: "3,0 MB/s".into(), share: 1.0 }] }];
        let v = crate::summary_view::verdict(false, &[&disk], &busiest, "");
        crate::i18n::apply_choice("");
        assert_eq!(v.headline, "Il PC è sotto carico: il disco è saturo");
        assert_eq!(v.reason, "La maggior parte dell'attività del disco va a a.exe (3,0 MB/s)");
    }

    #[test]
    fn summary_rebuilds_when_the_network_units_change_without_a_new_sample() {
        let mut settings = Settings::default();
        settings.bits_per_second = true;
        let empty = Lent::default();
        let snap = sample();
        let mut page = SummaryPage::default();
        let ctx = crate::test_ui::context(theme::Mode::Dark);
        let before = draw_in(&ctx, &mut page, &empty.ctx(&settings, &snap));
        assert!(has(&before.texts, "16.0 Mbps"), "{:?}", before.texts);
        settings.bits_per_second = false;
        let after = draw_in(&ctx, &mut page, &empty.ctx(&settings, &snap));
        assert!(has(&after.texts, "1.9 MB/s"), "{:?}", after.texts);
        assert!(!has(&after.texts, "16.0 Mbps"));
    }

    #[test]
    fn paused_summary_says_so() {
        let mut settings = Settings::default();
        settings.speed = SPEEDS.iter().position(|s| s.1 == 0).expect("a Paused speed");
        let drawn = draw(&mut SummaryPage::default(), &settings, &sample());
        assert!(has(&drawn.texts, "Updates paused"), "{:?}", drawn.texts);
    }

    #[test]
    fn a_custom_cpu_colour_reaches_summary() {
        let (settings, cpu) = crate::test_ui::custom_cpu();
        let snap = Snapshot::default();
        let mut page = SummaryPage::default();
        let ctx = crate::test_ui::context(theme::Mode::Dark);
        let empty = Lent::default();
        let page_ctx = empty.ctx(&settings, &snap);
        let out = crate::test_ui::run(&ctx, (1200.0, 800.0), vec![], |ui| page.draw(ui, &page_ctx, &mut Vec::new()));
        assert!(crate::test_ui::colours(&out).contains(&cpu));
    }

    /// The test add-on host: a made-up CPU, no real sensor.
    fn host() -> crate::addons::AddonHost {
        crate::addons::AddonHost::for_tests(&serde_json::json!({})).0
    }

    #[test]
    fn summary_holds_the_sensors_only_while_it_is_drawn() {
        let (settings, snap, empty) = (Settings::default(), sample(), Lent::default());
        let mut addons = host();
        let mut page = SummaryPage::default();
        let ctx = crate::test_ui::context(theme::Mode::Dark);
        draw_hosted_in(&ctx, &mut page, &empty.ctx(&settings, &snap), &mut addons);
        crate::addons::until("the sensors run", || addons.context().sensors().threads() > 0);
        addons.end_frame();
        draw_hosted_in(&ctx, &mut page, &empty.ctx(&settings, &snap), &mut addons); // still drawn: kept
        addons.end_frame();
        assert!(addons.context().sensors().threads() > 0, "still drawn: kept");
        addons.end_frame(); // another page: Summary did not ask
        crate::addons::until("the sensors stop", || addons.context().sensors().threads() == 0);
    }

    #[test]
    fn summary_fills_its_sensor_tiles_from_the_sensors_while_it_is_drawn() {
        let (settings, snap, empty) = (Settings::default(), sample(), Lent::default());
        let mut addons = host();
        let mut page = SummaryPage::default();
        let ctx = crate::test_ui::context(theme::Mode::Dark);
        crate::addons::until("a sensor frame reaches the tiles", || {
            draw_hosted_in(&ctx, &mut page, &empty.ctx(&settings, &snap), &mut addons);
            page.has_frame()
        });
    }

    #[test]
    fn dropping_the_frame_when_summary_leaves_means_coming_back_never_shows_it() {
        let (settings, snap, empty) = (Settings::default(), sample(), Lent::default());
        let mut addons = host();
        let mut page = SummaryPage::default();
        let ctx = crate::test_ui::context(theme::Mode::Dark);
        crate::addons::until("a sensor frame reaches the tiles", || {
            draw_hosted_in(&ctx, &mut page, &empty.ctx(&settings, &snap), &mut addons);
            page.has_frame()
        });
        page.drop_frame();
        assert!(!page.has_frame(), "the old frame is gone");
    }

    #[test]
    fn the_summary_band_sums_up_cpu_speed_memory_and_processes() {
        assert_eq!(summary_sub(15.42, 4900, 40.5, 389), "CPU 15.4% at 4.90 GHz \u{b7} memory 40.5% \u{b7} 389 processes");
        assert_eq!(summary_sub(0.0, 0, 0.0, 1), "CPU 0.0% \u{b7} memory 0.0% \u{b7} 1 process", "no speed reading: no speed");
    }

}
