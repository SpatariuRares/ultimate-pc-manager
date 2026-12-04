//! Summary: the verdict (is the PC fine, and if not why), one row per
//! resource, the devices' tiles and who is using each resource. It owns its view (built once per new sample, and again when a
//! setting it shows changes) and the latest sensor frame its tiles read;
//! its sensors come from the host lease, asked every frame it is drawn.

use std::sync::Arc;

use egui::{vec2, RichText, Ui};

use crate::addons::AddonHost;
use crate::core_page::{CorePage, PageCtx, SampleSlot};
use crate::platform::{Action, PageContext};
use crate::sensors::Frame;
use crate::summary_view::{Built, Card, Consumers, Metric, Pressure, SummaryView};
use crate::theme::Theme;
use crate::widgets::parts::{Mark, StatusBand};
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

    /// The view, rebuilt first if the pause, the network units or "Show Task
    /// Manager in Reports" changed since it was built (the figures stay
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
        Some("Summary")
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
            // The answer first: is the PC fine, and if not, why.
            let verdict = &view.verdict;
            let mark = match verdict.pressure {
                Some(Pressure::Calm) => Mark::Tick,
                Some(Pressure::Busy) => Mark::Dot(t.amber),
                Some(Pressure::Saturated) => Mark::Dot(t.red),
                None => Mark::None,
            };
            StatusBand::new(mark, &verdict.headline).sub(&verdict.reason).actions_width(0.0).show(ui, |_, _| {});
            // The data sources' state ("Updates paused" when paused).
            ui.label(RichText::new(&view.band.headline).font(t.fonts.label.clone()).color(t.label));
            ui.add_space(14.0);
            heading(ui, &t, "Resources");
            for c in view.cards() {
                let detail = match c.metric {
                    Metric::Cpu => Some(view.cpu_footer.as_str()),
                    Metric::Memory => Some(view.memory_footer.as_str()),
                    _ => None,
                };
                resource_row(ui, &t, c, colour(c.metric), detail);
            }
            ui.add_space(14.0);
            // The devices' tiles, then the add-ons' after them.
            crate::summary_tiles::tile_row(ui, &view.tiles);
            if let Some(host) = host.as_deref_mut() {
                let mut page = PageContext::new(ctx.settings, ctx.snapshot);
                host.summary_tiles(ui, &mut page);
                actions.append(&mut page.actions);
            }
            ui.add_space(14.0);
            heading(ui, &t, "Who is using it");
            who_is_using_it(ui, &t, &view.consumers, actions);
        });
    }
}

/// A section heading.
fn heading(ui: &mut Ui, t: &Theme, text: &str) {
    ui.label(RichText::new(text).font(t.fonts.group_heading.clone()).color(t.text));
    ui.add_space(4.0);
}

/// One resource's row: its name, the pressure word, the last minute, the
/// figure, the line under it and, for the CPU and memory, their details.
fn resource_row(ui: &mut Ui, t: &Theme, c: &Card, color: egui::Color32, detail: Option<&str>) {
    ui.horizontal(|ui| {
        // The title with its colour key, in a fixed width so the rows line up.
        ui.allocate_ui(vec2(90.0, 20.0), |ui| {
            ui.set_width(90.0);
            crate::widgets::parts::legend_item(ui, c.metric.title(), color);
        });
        let word = c.pressure.map_or(crate::summary_view::GAP, Pressure::word);
        ui.add_sized(vec2(80.0, 20.0), egui::Label::new(RichText::new(word).color(t.soft)));
        graph(ui, vec2(180.0, 28.0), &c.history, c.max, color);
        ui.add_sized(vec2(100.0, 20.0), egui::Label::new(RichText::new(c.value_text()).color(t.text)));
        ui.label(RichText::new(c.sub_text()).font(t.fonts.label.clone()).color(t.label));
        if let Some(detail) = detail {
            ui.label(RichText::new(detail).font(t.fonts.label.clone()).color(t.label));
        }
    });
}

/// "Who is using it": per resource, its busiest processes, each a link to
/// the process on Processes, then a link to every process.
fn who_is_using_it(ui: &mut Ui, t: &Theme, groups: &[Consumers], actions: &mut Vec<Action>) {
    for g in groups {
        ui.horizontal(|ui| {
            ui.add_sized(vec2(90.0, 20.0), egui::Label::new(RichText::new(g.metric.title()).color(t.text)));
            if g.top.is_empty() {
                ui.label(RichText::new(format!("No process is using the {}", g.metric.noun())).color(t.label));
            }
            for p in &g.top {
                if ui.link(format!("{} {}", p.name, p.figure)).clicked() {
                    actions.push(Action::GoToProcess(p.pid));
                }
            }
        });
    }
    if ui.link("See every process").clicked() {
        actions.push(Action::OpenCore(crate::addons::Core::Processes));
    }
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
    let speed = if freq_mhz > 0 { format!(" at {}", crate::metrics::fmt_ghz(freq_mhz as f32)) } else { String::new() };
    let procs = if procs == 1 { "1 process".to_string() } else { format!("{procs} processes") };
    format!("CPU {cpu:.1}%{speed} \u{b7} memory {memory:.1}% \u{b7} {procs}")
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
        for wanted in ["Resources", "CPU", "Memory", "Disk", "Network", "15%", "Who is using it", "Code.exe 8.0%", "chrome.exe 5.6 GB", "See every process"] {
            assert!(has(&drawn.texts, wanted), "{wanted} is drawn: {:?}", drawn.texts);
        }
        assert!(drawn.actions.is_empty());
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
