//! The Performance page: the devices as tabs along the top (CPU, Memory,
//! physical disks, Network, GPUs, CPU Power) and the chosen device below —
//! its name and current value, its graph (for the CPU, a heat map of the
//! logical processors under it) and its figures in groups beside them.
//!
//! The graphs draw smooth curves with a glow, 16 pixels per update, and
//! squeeze older time to the left (a history multiplier of 15).

use std::collections::VecDeque;

use egui::{vec2, Align2, Color32, CornerRadius, FontFamily, FontId, Painter, Pos2, Rect, Sense, Ui};

use crate::app::{PerfItem, TaskApp};
use crate::availability::{Availability, SystemFacility};
use crate::core_page::{CorePage, PageCtx, PerfHistory};
use crate::platform::Action;
use crate::settings::Settings;
use crate::perfdata::{self, StaticInfo};
use crate::sampler::Snapshot;
use crate::theme::{self, Mode, Theme};
use crate::i18n::{t as tr, tf, tn};
use crate::locale_format::Format;
use crate::widgets::{cpu_brand, fmt_uptime, local_ip, refresh_button};

mod words;

/// Samples kept per series: the 57 samples a 920-pixel graph shows at
/// 16 pixels each, times a history multiplier of 15.
pub const PERF_HISTORY: usize = 900;
/// Pixels per update at the newest end of a full-size graph.
const PPU: f32 = 16.0;

static EMPTY: VecDeque<f32> = VecDeque::new();

/// The display face (Space Grotesk) used for titles, figures and device names.
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

fn text(size: f32) -> FontId {
    FontId::proportional(size)
}

// ------------------------------------------------------------- formatting

/// "22.4 GB", "318.8 MB", "384.0 KB", "512 B".
fn fmt_size(b: u64) -> String {
    let f = Format::active();
    let mut v = b as f64;
    if v < 1024.0 {
        return format!("{v:.0} B");
    }
    let mut unit = "B";
    for u in ["KB", "MB", "GB", "TB", "PB"] {
        if v < 1024.0 {
            break;
        }
        v /= 1024.0;
        unit = u;
    }
    format!("{} {unit}", f.number(v, 1))
}

/// Three significant digits: "9.93", "13.1", "193".
fn sig3(v: f64) -> String {
    let decimals = if v >= 100.0 {
        0
    } else if v >= 10.0 {
        1
    } else {
        2
    };
    Format::active().number(v, decimals)
}

/// "997 B/sec", "1.21 KB/sec", "13.1 MB/sec".
pub(crate) fn fmt_bytes_rate(bps: f64) -> String {
    let mut v = bps.max(0.0);
    if v < 1024.0 {
        return format!("{v:.0} B/sec");
    }
    let mut unit = "B";
    for u in ["KB", "MB", "GB", "TB"] {
        if v < 1024.0 {
            break;
        }
        v /= 1024.0;
        unit = u;
    }
    format!("{} {unit}/sec", sig3(v))
}

/// Bytes per second shown as bits: "9.93 Kbps", "1.20 Gbps".
pub(crate) fn fmt_bit_rate(bytes_per_sec: f64) -> String {
    let mut v = bytes_per_sec.max(0.0) * 8.0;
    if v < 1000.0 {
        return format!("{v:.0} bps");
    }
    let mut unit = "";
    for u in ["K", "M", "G", "T"] {
        if v < 1000.0 {
            break;
        }
        v /= 1000.0;
        unit = u;
    }
    format!("{} {unit}bps", sig3(v))
}

/// A power draw: "12.5 W" (Italian "12,5 W").
fn watts(v: f32) -> String {
    format!("{} W", Format::active().number(v as f64, 1))
}

fn pct1(v: f32) -> String {
    Format::active().percent(v as f64, 1)
}

/// A "Pressure:" line, only where the kernel reports it (Linux pressure
/// stall information: the share of the last 10 seconds some task waited).
fn pressure_row(st: &mut Stats, pressure: Option<f32>) {
    if let Some(p) = pressure {
        st.row(tr("performance.stats.pressure"), pct1(p));
    }
}

/// A memory pressure level as the page names it.
fn pressure_level(level: perfdata::PressureLevel) -> &'static str {
    match level {
        perfdata::PressureLevel::Normal => tr("performance.pressure.normal"),
        perfdata::PressureLevel::Warning => tr("performance.pressure.warning"),
        perfdata::PressureLevel::Critical => tr("performance.pressure.critical"),
    }
}

fn letters(d: &perfdata::DiskInfo) -> String {
    if d.letters.is_empty() {
        tf("performance.devices.disk", &[("number", &d.number)])
    } else {
        let l: Vec<String> = d.letters.iter().map(|c| format!("{c}:")).collect();
        tf("performance.devices.diskLetters", &[("number", &d.number), ("letters", &l.join(", "))])
    }
}

// ---------------------------------------------------------------- devices

#[derive(Clone, Copy)]
enum Icon {
    Cpu,
    Mem,
    Disk,
    Net,
    Gpu,
    Power,
}

/// One entry of the device list (Summary's tiles are mapped from it).
pub(crate) struct Dev {
    pub(crate) item: PerfItem,
    pub(crate) title: String,
    pub(crate) line1: String,
    pub(crate) line2: String,
    max: f32,
    color: Color32,
    icon: Icon,
}

/// A device's figures: the main ones (`top`), then the others (`table`,
/// labels ending in a colon), each also put in the group of the details
/// column it belongs to (see [`Stats::section`]).
#[derive(Default)]
pub(crate) struct Stats {
    pub(crate) top: Vec<(String, String)>,
    pub(crate) table: Vec<(String, String)>,
    /// The details column: groups in the order drawn, each with its figures
    /// (labels without the colon). Empty groups are not drawn.
    pub(crate) groups: Vec<(&'static str, Vec<(String, String)>)>,
    /// The group the next figures go to ("Now" until [`Stats::section`]).
    section: &'static str,
    /// Why the machine's fixed facts are not known; set, the facts are left
    /// out ([`Stats::fact_top`], [`Stats::fact_row`]) and said once.
    facts_unavailable: Option<String>,
}

impl Stats {
    /// Sets the groups of the details column in the order drawn.
    fn sections(&mut self, names: &[&'static str]) {
        self.groups = names.iter().map(|n| (*n, Vec::new())).collect();
    }
    /// The next figures go to the group `name`.
    fn section(&mut self, name: &'static str) {
        self.section = name;
    }
    fn group(&mut self, k: &str, v: &str) {
        let name = if self.section.is_empty() { tr("performance.groups.now") } else { self.section };
        let entry = (k.trim_end_matches(':').to_string(), v.to_string());
        match self.groups.iter_mut().find(|(n, _)| *n == name) {
            Some((_, rows)) => rows.push(entry),
            None => self.groups.push((name, vec![entry])),
        }
    }
    fn top(&mut self, k: &str, v: impl Into<String>) {
        let v = v.into();
        self.group(k, &v);
        self.top.push((k.into(), v));
    }
    fn row(&mut self, k: &str, v: impl Into<String>) {
        let v = v.into();
        self.group(k, &v);
        self.table.push((k.into(), v));
    }
    /// A figure from the machine's fixed facts: blank facts would read as a
    /// machine with nothing in it, so none is shown when they are unknown.
    fn fact_top(&mut self, k: &str, v: impl Into<String>) {
        if self.facts_unavailable.is_none() {
            self.top(k, v);
        }
    }
    /// A line of the table from the machine's fixed facts (see [`Stats::fact_top`]).
    fn fact_row(&mut self, k: &str, v: impl Into<String>) {
        if self.facts_unavailable.is_none() {
            self.row(k, v);
        }
    }
}

impl TaskApp {
    /// Appends the newest sample of every Performance series.
    pub fn push_perf(&mut self, s: &Snapshot) {
        let ph = &mut self.ph;
        let mut put = |k: String, v: f32| {
            let h = ph.entry(k).or_default();
            h.push_back(if v.is_finite() { v } else { 0.0 });
            while h.len() > PERF_HISTORY {
                h.pop_front();
            }
        };
        put("cpu".into(), s.cpu_total);
        put("cpu.k".into(), s.perf.kernel_total.min(s.cpu_total));
        for (i, v) in s.cpu_per_core.iter().enumerate() {
            put(format!("core{i}"), *v);
            put(format!("core{i}.k"), s.perf.kernel_per_core.get(i).copied().unwrap_or(0.0).min(*v));
        }
        let mem = if s.mem_total > 0 { s.mem_used as f32 * 100.0 / s.mem_total as f32 } else { 0.0 };
        put("mem".into(), mem);
        put("mem.hf".into(), s.perf.hard_faults);
        for d in &s.perf.disks {
            put(format!("disk{}.act", d.number), d.active);
            put(format!("disk{}.r", d.number), d.read_bps as f32);
            put(format!("disk{}.w", d.number), d.write_bps as f32);
        }
        let disks = crate::metrics::physical_disk_bps(&s.perf.disks).map_or(0.0, |(r, w)| r + w);
        put(crate::metrics::DISKS_TOTAL.into(), disks as f32);
        let adapters = crate::metrics::combine_adapters(&s.net);
        put("net.r".into(), adapters.rx_bps as f32);
        put("net.s".into(), adapters.tx_bps as f32);
        for g in &s.perf.gpus {
            put(format!("gpu{}", g.luid), g.util);
            for (n, v) in &g.engines {
                put(format!("gpu{}.e.{n}", g.luid), *v);
            }
            put(format!("gpu{}.ded", g.luid), g.dedicated as f32);
            put(format!("gpu{}.sh", g.luid), g.shared as f32);
        }
        if let Some(w) = s.perf.cpu_power_w {
            put("power".into(), w);
        }
        // A figure whose counter failed is a gap (NaN) in its series, not 0.
        let gap = |ph: &mut std::collections::BTreeMap<String, VecDeque<f32>>, key: &str| {
            if let Some(last) = ph.get_mut(key).and_then(|h| h.back_mut()) {
                *last = f32::NAN;
            }
        };
        if !s.perf.answered(perfdata::counter::KERNEL) {
            gap(&mut self.ph, "cpu.k");
        }
        if !(s.perf.answered(perfdata::counter::DREAD) && s.perf.answered(perfdata::counter::DWRITE)) {
            gap(&mut self.ph, crate::metrics::DISKS_TOTAL);
        }
    }
}

/// A choice Performance asks the app to save.
#[derive(Clone, PartialEq, Debug)]
pub enum PerfSetting {
    /// The selected device, by its key (see [`PerfItem::key`]).
    Device(String),
    /// Graphs per logical processor (true) or overall (false).
    Logical(bool),
    /// Kernel times drawn in the CPU graphs.
    Kernel(bool),
    /// GPU graphs by engine (true) or overall (false).
    GpuEngines(bool),
}

impl PerfSetting {
    /// Applies the choice to `settings` (the app saves them after).
    pub fn apply(self, settings: &mut Settings) {
        match self {
            PerfSetting::Device(key) => settings.perf_device = key,
            PerfSetting::Logical(on) => settings.perf_logical = on,
            PerfSetting::Kernel(on) => settings.perf_kernel = on,
            PerfSetting::GpuEngines(on) => settings.perf_gpu_engines = on,
        }
    }
}

/// The Performance page. Its own state is the device chosen; the series it
/// draws are the app's Performance history (shared with Summary).
#[derive(Default)]
pub struct PerformancePage {
    /// Chosen since the app started; until then the saved choice
    /// (`Settings::perf_device`) stands.
    chosen: Option<PerfItem>,
}

impl PerformancePage {
    fn selected(&self, settings: &Settings) -> PerfItem {
        self.chosen.unwrap_or_else(|| PerfItem::from_key(&settings.perf_device))
    }

    fn frame<'a>(&self, ctx: &'a PageCtx) -> Frame<'a> {
        Frame { ph: ctx.histories.perf, settings: ctx.settings, snap: ctx.snapshot, machine: machine_of(ctx.snapshot, None), perf: self.selected(ctx.settings), availability: ctx.availability }
    }

    /// The "Performance" menu added to the menu bar on this page.
    pub fn menu(&mut self, ui: &mut Ui, ctx: &PageCtx, actions: &mut Vec<Action>) {
        let frame = self.frame(ctx);
        ui.menu_button(tr("performance.title"), |ui| {
            ui.menu_button(tr("performance.menu.changeGraph"), |ui| {
                let logical = ctx.settings.perf_logical;
                if ui.button(format!("{}{}", if logical { "   " } else { "\u{2022} " }, tr("performance.menu.overall"))).clicked() {
                    actions.push(Action::PerfSetting(PerfSetting::Logical(false)));
                    ui.close();
                }
                if ui.button(format!("{}{}", if logical { "\u{2022} " } else { "   " }, tr("performance.menu.logical"))).clicked() {
                    actions.push(Action::PerfSetting(PerfSetting::Logical(true)));
                    ui.close();
                }
            });
            let mut k = ctx.settings.perf_kernel;
            if ui.checkbox(&mut k, tr("performance.menu.kernel")).changed() {
                actions.push(Action::PerfSetting(PerfSetting::Kernel(k)));
            }
            ui.separator();
            if ui.button(tr("performance.menu.copy")).clicked() {
                ui.ctx().copy_text(frame.copy_text());
                actions.push(Action::Say(tr("performance.menu.copied").into()));
                ui.close();
            }
        });
    }
}

impl CorePage for PerformancePage {
    fn draw(&mut self, ui: &mut Ui, ctx: &PageCtx, actions: &mut Vec<Action>) {
        let t = theme::of_ui(ui);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(26.0, 40.0), Sense::hover());
            if !crate::widgets::icons::draw(ui.painter(), r.center(), crate::addons::Core::Performance.id()) {
                crate::widgets::plain_icon(ui.painter(), r.center(), t.label);
            }
            ui.label(egui::RichText::new(tr("performance.title")).font(t.fonts.page_title.clone()).color(t.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if refresh_button(ui).clicked() {
                    actions.push(Action::Refresh);
                }
            });
        });
        ui.add_space(4.0);
        let before = actions.len();
        self.frame(ctx).page(ui, actions);
        // A click on a tile chooses the device at once, not after the app
        // has saved it.
        for a in &actions[before..] {
            if let Action::PerfSetting(PerfSetting::Device(key)) = a {
                self.chosen = Some(PerfItem::from_key(key));
            }
        }
    }
}

/// What the page reads while it draws: the sample, the settings, the
/// machine's facts and the Performance history, with the device chosen.
struct Frame<'a> {
    ph: &'a PerfHistory,
    settings: &'a Settings,
    snap: &'a Snapshot,
    machine: &'a StaticInfo,
    perf: PerfItem,
    /// The system facilities this system has.
    availability: Availability,
}

/// The machine's facts: `fixed` when set (tests), else the sample's, else
/// none known.
pub(crate) fn machine_of<'a>(snap: &'a Snapshot, fixed: Option<&'a StaticInfo>) -> &'a StaticInfo {
    static NONE: std::sync::OnceLock<StaticInfo> = std::sync::OnceLock::new();
    fixed.or(snap.machine.as_deref()).unwrap_or_else(|| NONE.get_or_init(StaticInfo::default))
}

/// The device list Performance shows and Summary's tiles are mapped from
/// (one source, so the two pages never disagree).
pub(crate) fn devices(settings: &Settings, snap: &Snapshot, machine: &StaticInfo, ph: &PerfHistory, availability: Availability) -> Vec<Dev> {
    Frame { ph, settings, snap, machine, perf: PerfItem::Cpu, availability }.devices()
}

#[cfg(test)]
impl TaskApp {
    /// The figures under the graphs of `item`, from the latest sample.
    pub(crate) fn stats(&self, item: PerfItem) -> Stats {
        Frame { ph: &self.ph, settings: &self.settings, snap: &self.snap, machine: self.machine(), perf: item, availability: self.availability }.stats(item)
    }
}

impl<'a> Frame<'a> {
    fn machine(&self) -> &StaticInfo {
        self.machine
    }

    /// The CPU's base frequency in MHz, from the machine's fixed facts
    /// (0 when unknown).
    fn base_mhz(&self) -> Option<f64> {
        crate::metrics::base_clock_mhz(Some(self.machine.cpu.base_mhz as f64), None, None)
    }

    /// The graph palette with the user's saved colours.
    fn graphs(&self) -> theme::GraphPalette {
        self.settings.theme().graphs
    }

    fn hist(&self, k: &str) -> &VecDeque<f32> {
        self.ph.get(k).unwrap_or(&EMPTY)
    }

    fn rate(&self, bps: f64) -> String {
        if self.settings.bits_per_second { fmt_bit_rate(bps) } else { fmt_bytes_rate(bps) }
    }

    fn net_interfaces(&self) -> usize {
        crate::metrics::combine_adapters(&self.snap.net).count.max(1)
    }

    /// The device list Performance shows and Summary's tiles are mapped
    /// from (one source, so the two pages never disagree).
    pub(crate) fn devices(&self) -> Vec<Dev> {
        let s = &self.snap;
        let info = self.machine();
        let mut v = vec![
            Dev {
                item: PerfItem::Cpu,
                title: tr("performance.devices.cpu").into(),
                line1: pct1(s.cpu_total),
                line2: tn("performance.devices.logicalProcessors", s.cpu_per_core.len() as u64, &[]),
                max: 100.0,
                color: self.graphs().cpu,
                icon: Icon::Cpu,
            },
            Dev {
                item: PerfItem::Memory,
                title: tr("performance.devices.memory").into(),
                line1: format!("{} / {}", fmt_size(s.mem_used), fmt_size(s.mem_total)),
                line2: pct1(if s.mem_total > 0 { s.mem_used as f32 * 100.0 / s.mem_total as f32 } else { 0.0 }),
                max: 100.0,
                color: self.graphs().memory,
                icon: Icon::Mem,
            },
        ];
        let mut numbers: Vec<u32> = info.disks.iter().map(|d| d.number).collect();
        for d in &s.perf.disks {
            if !numbers.contains(&d.number) {
                numbers.push(d.number);
            }
        }
        numbers.sort_unstable();
        for n in numbers {
            let live = s.perf.disks.iter().find(|d| d.number == n);
            let fixed = info.disks.iter().find(|d| d.number == n);
            v.push(Dev {
                item: PerfItem::Disk(n),
                title: fixed.map(|d| d.model.clone()).unwrap_or_else(|| tf("performance.devices.disk", &[("number", &n)])),
                line1: fixed.map(letters).unwrap_or_else(|| tf("performance.devices.disk", &[("number", &n)])),
                line2: pct1(live.map(|d| d.active).unwrap_or(0.0)),
                max: 100.0,
                color: self.graphs().disk,
                icon: Icon::Disk,
            });
        }
        let k = self.net_interfaces();
        let crate::metrics::Adapters { rx_bps: rx, tx_bps: tx, .. } = crate::metrics::combine_adapters(&s.net);
        v.push(Dev {
            item: PerfItem::Network,
            title: tr("performance.devices.network").into(),
            line1: tn("performance.devices.interfaces", k as u64, &[]),
            line2: tf("performance.devices.sentReceived", &[("sent", &self.rate(tx)), ("received", &self.rate(rx))]),
            max: auto_max(self.hist("net.r"), 1024.0),
            color: self.graphs().network,
            icon: Icon::Net,
        });
        for g in &info.gpus {
            let util = s.perf.gpus.iter().find(|l| l.luid == g.luid).map(|l| l.util).unwrap_or(0.0);
            v.push(Dev {
                item: PerfItem::Gpu(g.luid),
                title: g.name.clone(),
                line1: tr("performance.devices.gpuAdapter").into(),
                line2: pct1(util),
                max: 100.0,
                color: self.graphs().gpu,
                icon: Icon::Gpu,
            });
        }
        if s.perf.cpu_power_w.is_some() || !self.hist("power").is_empty() {
            v.push(Dev {
                item: PerfItem::Power,
                title: tr("performance.devices.cpuPower").into(),
                line1: tr("performance.devices.cpuPackage").into(),
                line2: watts(s.perf.cpu_power_w.unwrap_or(0.0)),
                max: auto_max(self.hist("power"), 10.0),
                color: self.graphs().power,
                icon: Icon::Power,
            });
        }
        v
    }

    /// Everything shown for the selected device, as plain text.
    fn copy_text(&self) -> String {
        let devs = self.devices();
        let Some(d) = devs.iter().find(|d| d.item == self.perf).or(devs.first()) else { return String::new() };
        let (title, sub) = self.detail_titles(d);
        let st = self.stats(d.item);
        let mut out = format!("{title}\n{sub}\n\n");
        for (k, v) in st.top.iter().chain(st.table.iter()) {
            out.push_str(&format!("{k}: {v}\n"));
        }
        out
    }

    /// Draws the device tabs and the chosen device below them.
    fn page(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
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
    fn detail_titles(&self, d: &Dev) -> (String, String) {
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

    pub(crate) fn stats(&self, item: PerfItem) -> Stats {
        let s = &self.snap;
        let info = self.machine();
        let pf = &s.perf;
        let mut st = Stats { facts_unavailable: self.availability.unavailable_text(SystemFacility::MachineInformation), ..Default::default() };
        let dash = "\u{2014}";
        match item {
            PerfItem::Cpu => {
                st.sections(&[tr("performance.groups.now"), tr("performance.groups.chip"), tr("performance.groups.power"), tr("performance.groups.system")]);
                let c = &info.cpu;
                // The shared rule; blank when either input is unknown.
                let speed = crate::metrics::cpu_speed_mhz(self.base_mhz(), Some(pf.cpu_perf_pct as f64));
                // Without the clocks (macOS needs root for them) the speed
                // figures are left out, not shown as a dash.
                let clocks = self.availability.is_available(SystemFacility::CpuClocks);
                st.top(tr("performance.stats.utilization"), pct1(s.cpu_total));
                if clocks {
                    st.top(tr("performance.stats.speed"), speed.map_or_else(|| dash.into(), |mhz| crate::metrics::fmt_ghz(mhz as f32)));
                }
                st.top(tr("performance.stats.processes"), s.procs.len().to_string());
                st.top(tr("performance.stats.threads"), pf.threads.to_string());
                st.top(tr("performance.stats.upTime"), fmt_uptime(s.uptime));
                let yes_no = |b: bool| if b { tr("performance.values.yes") } else { tr("performance.values.no") };
                // Without the firmware details (a Mac) their rows are left out, not dashed.
                let firmware = self.availability.is_available(SystemFacility::FirmwareDetails);
                if firmware {
                    st.section(tr("performance.groups.system"));
                    st.fact_row(tr("performance.stats.fastStartup"), c.fast_startup.map(yes_no).unwrap_or(dash));
                }
                st.section(tr("performance.groups.chip"));
                if clocks {
                    st.fact_row(if c.base_is_top { tr("performance.stats.maxSpeed") } else { tr("performance.stats.baseSpeed") }, if c.base_mhz > 0 { crate::metrics::fmt_ghz(c.base_mhz as f32) } else { dash.into() });
                }
                st.fact_row(tr("performance.stats.sockets"), c.sockets.max(1).to_string());
                st.fact_row(tr("performance.stats.physicalCores"), c.cores.to_string());
                if c.efficiency_cores > 0 {
                    st.fact_row(tr("performance.stats.performanceCores"), c.performance_cores.to_string());
                    st.fact_row(tr("performance.stats.efficiencyCores"), c.efficiency_cores.to_string());
                }
                st.row(tr("performance.stats.logicalProcessors"), s.cpu_per_core.len().to_string());
                st.fact_row(tr("performance.stats.virtualization"), c.virtualization.map(|v| if v { tr("performance.values.enabled") } else { tr("performance.values.disabled") }).unwrap_or(dash));
                st.section(tr("performance.groups.system"));
                st.fact_row(tr("performance.stats.virtualMachine"), yes_no(c.vm));
                st.section(tr("performance.groups.chip"));
                st.fact_row(tr("performance.stats.l1"), fmt_size(c.l1));
                st.fact_row(tr("performance.stats.l2"), fmt_size(c.l2));
                st.fact_row(tr("performance.stats.l3"), fmt_size(c.l3));
                if clocks {
                    st.section(tr("performance.groups.power"));
                    st.row(tr("performance.stats.frequencyDriver"), crate::sensors::power_plan::FREQUENCY_DRIVER);
                    st.fact_row(tr("performance.stats.frequencyGovernor"), if c.plan.is_empty() { dash.to_string() } else { c.plan.clone() });
                    st.fact_row(tr("performance.stats.powerPreference"), if c.overlay.is_empty() { dash.to_string() } else { c.overlay.clone() });
                }
                st.section(tr("performance.groups.system"));
                if self.availability.is_available(SystemFacility::ProcessHandleCounts) {
                    st.row(tr(words::HANDLES), pf.handles.to_string());
                }
                pressure_row(&mut st, pf.cpu_pressure);
            }
            PerfItem::Memory => {
                let m = &info.mem;
                st.sections(&[tr("performance.groups.now"), tr("performance.groups.swap"), tr("performance.groups.modules")]);
                st.top(tr("performance.stats.inUse"), fmt_size(s.mem_used));
                st.top(tr("performance.stats.available"), fmt_size(s.mem_avail));
                if self.availability.is_available(SystemFacility::CommitCharge) {
                    st.top(tr("performance.stats.committed"), fmt_size(pf.commit));
                }
                st.top(tr("performance.stats.cached"), fmt_size(pf.cached));
                st.section(tr("performance.groups.swap"));
                st.top(tr("performance.stats.swapUsed"), fmt_size(s.swap_used));
                st.top(tr("performance.stats.swapAvailable"), fmt_size(s.swap_total.saturating_sub(s.swap_used)));
                st.section(tr("performance.groups.modules"));
                if self.availability.is_available(SystemFacility::FirmwareDetails) {
                    st.fact_top(tr("performance.stats.speed"), m.speed_mts.map(|v| format!("{v} MT/s")).unwrap_or_else(|| dash.into()));
                    st.fact_top(tr("performance.stats.slotsUsed"), if m.slots > 0 { tf("performance.values.slotsOf", &[("used", &m.used_slots), ("total", &m.slots)]) } else { dash.into() });
                    st.fact_top(tr("performance.stats.formFactor"), m.form.unwrap_or(dash));
                    st.fact_top(tr("performance.stats.type"), m.kind.unwrap_or(dash));
                } else if let Some(kind) = m.kind {
                    // A Mac's hardware profile names the memory type only.
                    st.fact_top(tr("performance.stats.type"), kind);
                }
                st.section(tr("performance.groups.now"));
                st.top(tr("performance.stats.compressed"), fmt_size(s.compressed));
                st.section(tr("performance.groups.swap"));
                st.top(tr("performance.stats.pageIns"), pf.page_ins.to_string());
                st.top(tr("performance.stats.hardFaults"), tf("performance.values.pagesPerSecond", &[("count", &format!("{:.0}", pf.hard_faults))]));
                st.section(tr("performance.groups.now"));
                pressure_row(&mut st, pf.memory_pressure);
                if let Some(level) = pf.memory_pressure_level {
                    st.row(tr("performance.stats.pressure"), pressure_level(level));
                }
                if let Some(wired) = pf.wired {
                    st.row(tr("performance.stats.wired"), fmt_size(wired));
                }
            }
            PerfItem::Disk(n) => {
                let live = pf.disks.iter().find(|d| d.number == n).cloned().unwrap_or_default();
                let fixed = info.disks.iter().find(|d| d.number == n);
                st.sections(&[tr("performance.groups.now"), tr("performance.groups.sinceStart"), tr("performance.groups.drive")]);
                st.top(tr("performance.stats.readSpeed"), fmt_bytes_rate(live.read_bps));
                st.top(tr("performance.stats.writeSpeed"), fmt_bytes_rate(live.write_bps));
                st.section(tr("performance.groups.sinceStart"));
                st.top(tr("performance.stats.totalRead"), fmt_size(live.total_read));
                st.top(tr("performance.stats.totalWritten"), fmt_size(live.total_written));
                st.section(tr("performance.groups.now"));
                st.top(tr("performance.stats.activeTime"), pct1(live.active));
                st.top(tr("performance.stats.responseTime"), tf("performance.values.milliseconds", &[("value", &Format::active().number(live.resp_ms as f64, 2))]));
                st.section(tr("performance.groups.drive"));
                st.fact_top(tr("performance.stats.capacity"), fixed.map(|d| fmt_size(d.capacity)).unwrap_or_else(|| dash.into()));
                st.fact_top(tr("performance.stats.formatted"), fixed.filter(|d| d.formatted > 0).map(|d| fmt_size(d.formatted)).unwrap_or_else(|| tr("performance.values.unavailable").into()));
                st.fact_top(tr("performance.stats.systemDisk"), if fixed.map(|d| d.system).unwrap_or(false) { tr("performance.values.yes") } else { tr("performance.values.no") });
                st.fact_top(tr("performance.stats.type"), fixed.map(|d| d.bus).unwrap_or(dash));
                st.section(tr("performance.groups.now"));
                pressure_row(&mut st, pf.io_pressure);
            }
            PerfItem::Network => {
                let crate::metrics::Adapters { rx_bps: rx, tx_bps: tx, .. } = crate::metrics::combine_adapters(&s.net);
                let multiple = self.net_interfaces() > 1;
                st.sections(&[tr("performance.groups.now"), tr("performance.groups.sinceStart"), tr("performance.groups.interfaces")]);
                st.top(tr("performance.stats.receive"), self.rate(rx));
                st.top(tr("performance.stats.send"), self.rate(tx));
                st.section(tr("performance.groups.sinceStart"));
                st.top(tr("performance.stats.totalReceived"), fmt_size(s.net.iter().map(|n| n.total_rx).sum()));
                st.top(tr("performance.stats.totalSent"), fmt_size(s.net.iter().map(|n| n.total_tx).sum()));
                st.section(tr("performance.groups.interfaces"));
                st.top(tr("performance.stats.interfaceName"), tr("performance.values.allInterfaces"));
                st.top(tr("performance.stats.connectionType"), tr("performance.values.combined"));
                st.top(tr("performance.stats.hardwareAddress"), tr("performance.values.notAvailable"));
                st.top(tr("performance.stats.ipv4"), if multiple { tr("performance.values.multiple").to_string() } else { local_ip() });
                st.top(tr("performance.stats.ipv6"), if multiple { tr("performance.values.multiple") } else { dash });
                st.section(tr("performance.groups.now"));
                st.row(tr("performance.stats.receiveBits"), fmt_bit_rate(rx));
                st.row(tr("performance.stats.sendBits"), fmt_bit_rate(tx));
            }
            PerfItem::Gpu(l) => {
                let live = pf.gpus.iter().find(|g| g.luid == l).cloned().unwrap_or_default();
                let fixed = info.gpus.iter().find(|g| g.luid == l);
                let engine = |prefix: &str| {
                    live.engines
                        .iter()
                        .filter(|(n, _)| n.to_lowercase().starts_with(prefix))
                        .map(|(_, v)| *v)
                        .reduce(f32::max)
                        .map(pct1)
                        .unwrap_or_else(|| dash.into())
                };
                st.top(tr("performance.stats.utilization"), pct1(live.util));
                st.top(tr("performance.stats.clockSpeed"), dash);
                st.top(tr("performance.stats.powerDraw"), dash);
                st.top(
                    tr("performance.graphs.dedicated"),
                    format!("{} / {}", fmt_size(live.dedicated), fixed.map(|g| fmt_size(g.dedicated)).unwrap_or_else(|| dash.into())),
                );
                st.row(tr("performance.stats.sharedMemory"), fmt_size(live.shared));
                st.row(tr("performance.stats.videoEncode"), engine("video encode"));
                st.row(tr("performance.stats.videoDecode"), engine("video decode"));
                st.row(tr("performance.stats.temperature"), dash);
                st.section(tr("performance.groups.card"));
                st.row(tr("performance.stats.graphicsApi"), "Direct3D 12");
                st.row(tr("performance.stats.pciExpress"), tr("performance.values.unavailable"));
                st.fact_row(tr("performance.stats.driverVersion"), fixed.map(|g| g.driver.clone()).filter(|v| !v.is_empty()).unwrap_or_else(|| dash.into()));
                st.fact_row(tr("performance.stats.physicalLocation"), fixed.map(|g| g.location.clone()).filter(|v| !v.is_empty()).unwrap_or_else(|| dash.into()));
            }
            PerfItem::Power => {
                let h = self.hist("power");
                let avg = if h.is_empty() { 0.0 } else { h.iter().sum::<f32>() / h.len() as f32 };
                let peak = h.iter().copied().fold(0.0f32, f32::max);
                st.top(tr("performance.stats.powerDraw"), watts(pf.cpu_power_w.unwrap_or(0.0)));
                st.top(tr("performance.stats.average"), watts(avg));
                st.top(tr("performance.stats.peak"), watts(peak));
                st.top(tr("performance.stats.source"), tr("performance.values.energyMeter"));
            }
        }
        if let Some(why) = st.facts_unavailable.take() {
            st.section(tr("performance.groups.system"));
            st.row(tr("performance.stats.machineFacts"), why);
        }
        st
    }
}

// ---------------------------------------------------------------- drawing

struct GraphOpts {
    /// Horizontal guides across the graph.
    grid: bool,
    /// Pixels per update at the newest end.
    ppu: f32,
}

fn big() -> GraphOpts {
    GraphOpts { grid: true, ppu: PPU }
}

/// Words on a graph: the dark theme's label grey, as graphs stay dark.
fn graph_label() -> Color32 {
    Theme::of(Mode::Dark).label
}

/// The graph palette, the same in both modes.
fn graph_palette() -> theme::GraphPalette {
    Theme::of(Mode::Dark).graphs
}

fn auto_max(h: &VecDeque<f32>, floor: f32) -> f32 {
    (h.iter().copied().fold(0.0f32, f32::max) * 1.15).max(floor)
}

/// Two graphs one above the other; the first takes `share` of the height.
fn split(r: Rect, share: f32, gap: f32) -> (Rect, Rect) {
    let h = (r.height() - gap).max(0.0);
    let a = Rect::from_min_size(r.min, vec2(r.width(), h * share));
    let b = Rect::from_min_max(Pos2::new(r.left(), a.bottom() + gap), r.max);
    (a, b)
}

/// Distance from the right edge of a sample `age` updates old. The newest
/// samples get `ppu` pixels each; older ones are squeezed logarithmically so
/// the whole history fits ("compressed graph time").
fn time_map(width: f32, ppu: f32, n: f32) -> impl Fn(f32) -> f32 {
    let linear = width / ppu >= n;
    let mut c = 1.0f32;
    if !linear {
        let (mut lo, mut hi) = (1e-3f32, 1e6f32);
        for _ in 0..60 {
            let mid = (lo * hi).sqrt();
            let slope = width / (mid * (1.0 + n / mid).ln());
            if slope > ppu { lo = mid } else { hi = mid }
        }
        c = (lo * hi).sqrt();
    }
    let denom = (1.0 + n / c).ln();
    move |a: f32| if linear { a * ppu } else { width * (1.0 + a / c).ln() / denom }
}

fn catmull(p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2, t: f32) -> Pos2 {
    let t2 = t * t;
    let t3 = t2 * t;
    let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3);
    Pos2::new(f(p0.x, p1.x, p2.x, p3.x), f(p0.y, p1.y, p2.y, p3.y))
}

/// Line graph on the dark graph surface: optional horizontal guides, then
/// each series as a smooth line over a soft area. Series are drawn in order
/// (last on top).
fn plot(p: &Painter, rect: Rect, series: &[(&VecDeque<f32>, Color32)], max: f32, o: &GraphOpts) {
    let g = graph_palette();
    p.rect_filled(rect, CornerRadius::same(10), Theme::of(Mode::Dark).graph_bg);
    let inner = rect.shrink(1.0);
    if o.grid {
        crate::widgets::paint_guides(p, inner, g.grid);
    }
    let n = (PERF_HISTORY - 1) as f32;
    let map = time_map(inner.width(), o.ppu, n);
    let max = max.max(1e-6);
    let clip = p.with_clip_rect(inner);
    for (data, color) in series {
        if data.is_empty() {
            continue;
        }
        let y_of = |v: f32| inner.bottom() - 1.0 - (v / max).clamp(0.0, 1.0) * (inner.height() - 3.0);
        // Newest first, dropping points closer than a pixel to the last kept
        // one; a NaN point (no reading) breaks the line into runs.
        let mut runs: Vec<Vec<Pos2>> = vec![Vec::new()];
        for (age, v) in data.iter().rev().enumerate() {
            let x = inner.right() - map(age as f32);
            if v.is_nan() {
                if runs.last().is_some_and(|r| !r.is_empty()) {
                    runs.push(Vec::new());
                }
            } else {
                let pts = runs.last_mut().expect("a run");
                if let Some(last) = pts.last() {
                    if last.x - x < 1.0 && age + 1 < data.len() {
                        continue;
                    }
                }
                pts.push(Pos2::new(x, y_of(*v)));
            }
            if x < inner.left() {
                break;
            }
        }
        for mut pts in runs {
            if pts.len() < 2 {
                continue;
            }
            pts.reverse();
            let mut line = Vec::with_capacity(pts.len() * 3);
            for i in 0..pts.len() - 1 {
                let (p0, p1, p2, p3) = (pts[i.saturating_sub(1)], pts[i], pts[i + 1], pts[(i + 2).min(pts.len() - 1)]);
                let steps = (((p2.x - p1.x) / 3.0).ceil() as usize).clamp(1, 10);
                for k in 0..steps {
                    let q = catmull(p0, p1, p2, p3, k as f32 / steps as f32);
                    line.push(Pos2::new(q.x, q.y.clamp(inner.top(), inner.bottom() - 1.0)));
                }
            }
            line.push(*pts.last().unwrap());
            crate::widgets::paint_line_and_area(&clip, line, inner.bottom(), *color);
        }
    }
}

/// Name at the top left and value at the top right, inside a graph.
fn cell_title(p: &Painter, r: Rect, name: &str, value: &str) {
    let label = graph_label();
    let vw = p.layout_no_wrap(value.into(), text(11.0), label).size().x;
    p.text(r.left_top() + vec2(5.0, 3.0), Align2::LEFT_TOP, fit(p, name, &text(11.0), r.width() - vw - 18.0), text(11.0), label);
    p.text(r.right_top() + vec2(-5.0, 3.0), Align2::RIGHT_TOP, value, text(11.0), label);
}

/// One device's tab: its icon, colour, name and current figures, the whole
/// block one target to click, filled while chosen or under the pointer.
fn device_tab(ui: &mut Ui, d: &Dev, selected: bool) -> egui::Response {
    let t = theme::of_ui(ui);
    // The fill goes under the words, drawn once the block's size is known.
    let fill = ui.painter().add(egui::Shape::Noop);
    let block = egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            paint_icon(ui.painter(), r.center(), d.icon);
            // The device's colour, as on its graph.
            let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, d.color);
            ui.label(egui::RichText::new(&d.title).font(text(13.0)).color(t.text));
        });
        ui.label(egui::RichText::new(&d.line2).font(text(11.5)).color(t.soft));
    }));
    let rect = block.response.rect;
    let resp = ui.interact(rect, ui.id().with(("device-tab", d.item.key())), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let bg = if selected {
        Some(t.selected)
    } else if resp.hovered() {
        Some(t.hover)
    } else {
        None
    };
    if let Some(bg) = bg {
        ui.painter().set(fill, egui::epaint::RectShape::filled(rect, CornerRadius::same(8), bg));
    }
    resp
}

/// The samples the heat map of the logical processors shows per row.
const HEAT_COLUMNS: usize = 60;

/// The height of one row of the heat map for `n` logical processors.
fn heat_row(n: usize) -> f32 {
    match n {
        0..=16 => 16.0,
        17..=32 => 10.0,
        _ => 6.0,
    }
}

/// `a` turning into `b` as `k` goes from 0 to 1.
fn lerp_colour(a: Color32, b: Color32, k: f32) -> Color32 {
    let k = k.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

/// The details column: each group of figures under its heading.
fn stat_groups(ui: &mut Ui, st: &Stats) {
    let t = theme::of_ui(ui);
    for (name, rows) in st.groups.iter().filter(|(_, rows)| !rows.is_empty()) {
        egui::Frame::new().fill(t.panel).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::symmetric(16, 14)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(*name).font(text(12.0)).strong().color(t.label));
            for (k, v) in rows {
                let width = |s: &str| ui.painter().layout_no_wrap(s.to_string(), text(12.0), t.text).size().x;
                if width(k) + width(v) + 16.0 <= ui.available_width() {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(k).font(text(12.0)).color(t.soft));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(v).font(text(12.0)).color(t.text));
                        });
                    });
                } else {
                    // Too long for one line: the value goes under its label.
                    ui.label(egui::RichText::new(k).font(text(12.0)).color(t.soft));
                    ui.add(egui::Label::new(egui::RichText::new(v).font(text(12.0)).color(t.text)).wrap());
                }
            }
        });
        ui.add_space(10.0);
    }
}

/// Shortens `s` with an ellipsis until it fits `w` pixels.
pub fn fit(p: &Painter, s: &str, font: &FontId, w: f32) -> String {
    let width = |t: &str| p.layout_no_wrap(t.to_string(), font.clone(), Color32::PLACEHOLDER).size().x;
    if width(s) <= w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    for n in (1..chars.len()).rev() {
        let t = format!("{}\u{2026}", chars[..n].iter().collect::<String>().trim_end());
        if width(&t) <= w {
            return t;
        }
    }
    "\u{2026}".into()
}

/// The device's glyph (chip, memory stick, drive, network, graphics card,
/// bolt) in the theme's own colours.
fn paint_icon(p: &Painter, c: Pos2, icon: Icon) {
    let name = match icon {
        Icon::Cpu => "chip",
        Icon::Mem => "memory-stick",
        Icon::Disk => "drive",
        Icon::Net => "network",
        Icon::Gpu => "graphics-card",
        Icon::Power => "bolt",
    };
    crate::widgets::icons::draw_glyph(p, c, 16.0, name, crate::widgets::icons::Ink::Theme);
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::core_page::testing::{draw, draw_as};

    fn shows(texts: &[String], word: &str) -> bool {
        texts.iter().any(|t| t == word)
    }

    /// One frame of `page` in `ctx` with the given Performance history.
    fn frame_with(ctx: &egui::Context, page: &mut PerformancePage, settings: &Settings, snap: &Snapshot, ph: &PerfHistory, events: Vec<egui::Event>) -> (Vec<String>, Vec<Action>, egui::FullOutput) {
        let lent = crate::core_page::testing::Lent::default();
        let mut pc = lent.ctx(settings, snap);
        pc.histories.perf = ph;
        let mut actions = Vec::new();
        let out = crate::test_ui::run(ctx, (1400.0, 900.0), events, |ui| page.draw(ui, &pc, &mut actions));
        (crate::test_ui::texts(&out), actions, out)
    }

    /// The events of a click on the first text `word` drawn in `out`.
    fn click_on(out: &egui::FullOutput, word: &str) -> Vec<egui::Event> {
        let at = crate::test_ui::flat_shapes(out)
            .into_iter()
            .find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text() == word => Some(t.pos + vec2(6.0, 6.0)),
                _ => None,
            })
            .expect("the word is drawn");
        click_at(at)
    }

    /// A click at `at`.
    fn click_at(at: egui::Pos2) -> Vec<egui::Event> {
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        vec![egui::Event::PointerMoved(at), button(true), button(false)]
    }

    #[test]
    fn the_whole_device_tab_is_one_target_its_icon_and_its_line_under_the_name_included() {
        let ctx = crate::test_ui::context(Mode::Dark);
        let (settings, snap, ph) = (Settings::default(), Snapshot::default(), PerfHistory::new());
        let mut page = PerformancePage::default();
        let (_, _, first) = frame_with(&ctx, &mut page, &settings, &snap, &ph, vec![]);
        let name = crate::test_ui::flat_shapes(&first)
            .into_iter()
            .find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text() == "Memory" => Some(t.pos),
                _ => None,
            })
            .expect("the Memory tab");
        // Left of the name: the colour dot and the icon; under it, its figures.
        for at in [name + vec2(-24.0, 8.0), name + vec2(10.0, 24.0)] {
            let (_, actions, _) = frame_with(&ctx, &mut page, &settings, &snap, &ph, click_at(at));
            assert_eq!(actions, [Action::PerfSetting(PerfSetting::Device("memory".into()))], "a click at {at:?}");
            frame_with(&ctx, &mut page, &settings, &snap, &ph, vec![]);
        }
    }

    #[test]
    fn it_draws_the_device_list_and_the_cpu_from_a_snapshot_without_the_app() {
        let drawn = draw(&mut PerformancePage::default(), &Settings::default(), &Snapshot::default());
        for word in ["Performance", "CPU", "Memory", "Network", "% Utilization by logical processor"] {
            assert!(shows(&drawn.texts, word), "{word} is drawn");
        }
        assert!(!shows(&drawn.texts, tr("performance.graphs.hardFaults")), "the CPU is the device shown, not Memory");
        assert!(drawn.actions.is_empty(), "drawing alone asks for nothing");
    }

    /// The "Pressure:" value of `item` for a snapshot, if the page shows one.
    fn pressure_of(item: PerfItem, perf: crate::perfdata::PerfLive) -> Option<String> {
        let app = TaskApp::headless(crate::settings::Settings::default(), Snapshot { seq: 1, perf, ..Default::default() });
        app.stats(item).table.into_iter().find(|(k, _)| k == "Pressure:").map(|(_, v)| v)
    }

    #[test]
    fn the_cpu_memory_and_disk_panels_show_the_pressure_the_kernel_reports() {
        let perf = crate::perfdata::PerfLive { cpu_pressure: Some(3.2), memory_pressure: Some(0.5), io_pressure: Some(12.0), ..Default::default() };
        assert_eq!(pressure_of(PerfItem::Cpu, perf.clone()).as_deref(), Some("3.2%"));
        assert_eq!(pressure_of(PerfItem::Memory, perf.clone()).as_deref(), Some("0.5%"));
        assert_eq!(pressure_of(PerfItem::Disk(0), perf).as_deref(), Some("12.0%"));
    }

    #[test]
    fn a_kernel_without_pressure_leaves_the_panels_as_they_were() {
        for item in [PerfItem::Cpu, PerfItem::Memory, PerfItem::Disk(0)] {
            assert_eq!(pressure_of(item, Default::default()), None, "{item:?}: no row, not a blank one");
        }
    }

    #[test]
    fn a_value_too_long_for_its_row_goes_whole_under_its_label() {
        let long = "Linux CPU frequency scaling (cpufreq), a value much longer than the column";
        let st = Stats { groups: vec![("Power", vec![("Frequency driver".into(), long.into())])], ..Default::default() };
        let ctx = crate::test_ui::context(Mode::Dark);
        let out = crate::test_ui::run(&ctx, (300.0, 400.0), vec![], |ui| stat_groups(ui, &st));
        let texts = crate::test_ui::texts(&out);
        assert!(shows(&texts, "Frequency driver"), "{texts:?}");
        assert!(texts.concat().contains(long), "the whole value, wrapped: {texts:?}");
    }

    #[test]
    fn unavailable_machine_facts_show_the_unavailable_wording_and_no_blank_facts() {
        let facts = ["Sockets", "Physical cores", "Base speed", "L1 cache", "Virtual machine"];
        let here = Availability::this_system();
        let on_this_system = draw_as(&mut PerformancePage::default(), &Settings::default(), &Snapshot::default(), here).texts;
        assert_eq!(shows(&on_this_system, "Sockets"), here.is_available(SystemFacility::MachineInformation), "{on_this_system:?}");
        let without_facts = Availability::everything_without(&[SystemFacility::MachineInformation]);
        let drawn = draw_as(&mut PerformancePage::default(), &Settings::default(), &Snapshot::default(), without_facts);
        assert!(shows(&drawn.texts, "Not available on this system."), "{:?}", drawn.texts);
        assert!(shows(&drawn.texts, "Performance") && shows(&drawn.texts, "CPU"), "the page stays: {:?}", drawn.texts);
        for fact in facts {
            assert!(!shows(&drawn.texts, fact), "{fact} is left out: {:?}", drawn.texts);
        }
    }

    #[test]
    fn it_opens_on_the_device_saved_in_the_settings() {
        let mut settings = Settings::default();
        settings.perf_device = "memory".into();
        let drawn = draw(&mut PerformancePage::default(), &settings, &Snapshot::default());
        assert!(shows(&drawn.texts, tr("performance.graphs.hardFaults")), "Memory is shown");
        assert!(!shows(&drawn.texts, "% Utilization by logical processor"), "not the CPU");
    }

    #[test]
    fn a_click_on_a_device_shows_it_and_asks_the_app_to_save_the_choice() {
        let ctx = crate::test_ui::context(Mode::Dark);
        let (settings, snap, ph) = (Settings::default(), Snapshot::default(), PerfHistory::new());
        let mut page = PerformancePage::default();
        let (_, _, first) = frame_with(&ctx, &mut page, &settings, &snap, &ph, vec![]);
        let (_, actions, _) = frame_with(&ctx, &mut page, &settings, &snap, &ph, click_on(&first, "Memory"));
        assert_eq!(actions, [Action::PerfSetting(PerfSetting::Device("memory".into()))]);
        let (texts, actions, _) = frame_with(&ctx, &mut page, &settings, &snap, &ph, vec![]);
        assert!(shows(&texts, tr("performance.graphs.hardFaults")), "Memory stays shown with the saved setting not yet applied");
        assert!(actions.is_empty());
    }

    #[test]
    fn a_device_missing_for_a_moment_shows_the_cpu_and_keeps_the_saved_choice() {
        let mut settings = Settings::default();
        settings.perf_device = "power".into();
        let mut page = PerformancePage::default();
        let drawn = draw(&mut page, &settings, &Snapshot::default());
        assert!(shows(&drawn.texts, "% Utilization by logical processor"), "the CPU meanwhile");
        let mut live = Snapshot::default();
        live.perf.cpu_power_w = Some(12.5);
        let drawn = draw(&mut page, &settings, &live);
        assert!(shows(&drawn.texts, "CPU package power"), "the saved device once it exists");
    }

    #[test]
    fn the_cpu_graph_checkboxes_ask_for_the_settings_they_change_through_actions() {
        let ctx = crate::test_ui::context(Mode::Dark);
        let (settings, snap, ph) = (Settings::default(), Snapshot::default(), PerfHistory::new());
        let mut page = PerformancePage::default();
        let (texts, actions, first) = frame_with(&ctx, &mut page, &settings, &snap, &ph, vec![]);
        assert!(shows(&texts, "Logical processors") && shows(&texts, "Show kernel times"), "{texts:?}");
        assert!(actions.is_empty());
        let (_, actions, _) = frame_with(&ctx, &mut page, &settings, &snap, &ph, click_on(&first, "Logical processors"));
        assert_eq!(actions, [Action::PerfSetting(PerfSetting::Logical(false))]);
        let (_, _, next) = frame_with(&ctx, &mut page, &settings, &snap, &ph, vec![]);
        let (_, actions, _) = frame_with(&ctx, &mut page, &settings, &snap, &ph, click_on(&next, "Show kernel times"));
        assert_eq!(actions, [Action::PerfSetting(PerfSetting::Kernel(false))]);
    }

    #[test]
    fn the_heat_map_has_one_row_per_logical_processor_and_only_with_logical_processors_on() {
        let snap = Snapshot { cpu_per_core: vec![10.0, 90.0, 40.0], ..Default::default() };
        let ph: PerfHistory = (0..3).map(|i| (format!("core{i}"), (0..80).map(|j| (j % 100) as f32).collect::<VecDeque<f32>>())).collect();
        let ctx = crate::test_ui::context(Mode::Dark);
        let (texts, _, _) = frame_with(&ctx, &mut PerformancePage::default(), &Settings::default(), &snap, &ph, vec![]);
        for row in ["CPU 0", "CPU 1", "CPU 2"] {
            assert!(shows(&texts, row), "{row}: {texts:?}");
        }
        let mut overall = Settings::default();
        overall.perf_logical = false;
        let (texts, _, _) = frame_with(&ctx, &mut PerformancePage::default(), &overall, &snap, &ph, vec![]);
        assert!(!shows(&texts, "CPU 0") && !shows(&texts, "% Utilization by logical processor"), "{texts:?}");
    }

    #[test]
    fn the_cpu_figures_are_grouped_now_chip_power_and_system_without_colons() {
        let app = TaskApp::headless(Settings::default(), Snapshot { seq: 1, cpu_per_core: vec![1.0; 4], ..Default::default() });
        let st = app.stats(PerfItem::Cpu);
        let names: Vec<&str> = st.groups.iter().filter(|(_, rows)| !rows.is_empty()).map(|(n, _)| *n).collect();
        assert_eq!(names, ["Now", "Chip", "Power", "System"]);
        let group_of = |label: &str| st.groups.iter().find(|(_, rows)| rows.iter().any(|(k, _)| k == label)).map(|(n, _)| *n);
        assert_eq!(group_of("Utilization"), Some("Now"));
        assert_eq!(group_of("Logical processors"), Some("Chip"));
        assert_eq!(group_of("Virtual machine"), Some("System"), "the table's \"Virtual machine:\" without its colon");
        assert_eq!(st.groups.iter().map(|(_, r)| r.len()).sum::<usize>(), st.top.len() + st.table.len(), "every figure in one group");
    }

    #[test]
    fn refresh_is_asked_of_the_app() {
        let ctx = crate::test_ui::context(Mode::Dark);
        let (settings, snap, ph) = (Settings::default(), Snapshot::default(), PerfHistory::new());
        let mut page = PerformancePage::default();
        let (_, _, first) = frame_with(&ctx, &mut page, &settings, &snap, &ph, vec![]);
        let (_, actions, _) = frame_with(&ctx, &mut page, &settings, &snap, &ph, click_on(&first, "      Refresh"));
        assert_eq!(actions, [Action::Refresh]);
    }

    #[test]
    fn the_graph_draws_the_history_the_app_lends() {
        let (settings, snap) = (Settings::default(), Snapshot::default());
        let ctx = crate::test_ui::context(Mode::Dark);
        let shapes = |ph: &PerfHistory| {
            let (_, _, out) = frame_with(&ctx, &mut PerformancePage::default(), &settings, &snap, ph, vec![]);
            crate::test_ui::flat_shapes(&out).len()
        };
        let ph: PerfHistory = [("cpu".to_string(), (0..60).map(|i| (i % 50) as f32).collect::<VecDeque<f32>>())].into();
        assert!(shapes(&ph) > shapes(&PerfHistory::new()), "a history adds a line to the graph");
    }

    #[test]
    fn a_custom_cpu_colour_reaches_performance() {
        let (settings, cpu) = crate::test_ui::custom_cpu();
        let snap = Snapshot::default();
        assert_eq!(devices(&settings, &snap, machine_of(&snap, None), &PerfHistory::new(), Availability::everything())[0].color, cpu, "the CPU tile");
        let ctx = crate::test_ui::context(Mode::Dark);
        let (_, _, out) = frame_with(&ctx, &mut PerformancePage::default(), &settings, &snap, &PerfHistory::new(), vec![]);
        let drawn = crate::test_ui::colours(&out);
        assert!(drawn.contains(&cpu), "the CPU graph");
        assert!(!drawn.contains(&theme::GRAPHS.cpu), "no default CPU colour left");
    }

    /// Performance's "Speed" for a sample at `perf_pct`% of a `base_mhz`
    /// base clock, with sysinfo reporting 2.90 GHz, and Summary's view of it.
    fn speeds(base_mhz: u32, perf_pct: f32) -> (String, crate::summary_view::SummaryView) {
        let snap = Snapshot { seq: 1, cpu_freq_mhz: 2_900, perf: crate::perfdata::PerfLive { cpu_perf_pct: perf_pct, ..Default::default() }, ..Default::default() };
        let mut app = TaskApp::headless(crate::settings::Settings::default(), snap);
        app.machine_info = Some(crate::summary_view::tests::clocked(base_mhz));
        app.rebuild_summary();
        let stats = app.stats(PerfItem::Cpu);
        let speed = stats.top.iter().find(|(k, _)| k == "Speed").map(|(_, v)| v.clone()).expect("a Speed figure");
        (speed, app.summary_view().clone())
    }

    #[test]
    fn the_cpu_speed_is_the_base_clock_times_the_performance_level_and_blank_when_either_is_unknown() {
        assert_eq!(speeds(3_400, 110.0).0, "3.74 GHz", "base clock x performance level");
        assert_eq!(speeds(3_400, 0.0).0, "\u{2014}", "no performance level: blank, by the one shared rule");
        assert_eq!(speeds(0, 110.0).0, "\u{2014}", "no base clock: blank, by the one shared rule");
    }

    /// The CPU panel's figures and table of a 10-core Apple M4 snapshot (4
    /// performance and 6 efficiency cores), as the macOS facts give it.
    fn apple_m4_stats() -> (Figures, Figures) {
        apple_m4_stats_as(Availability::everything())
    }

    /// A panel's figures or table: `(name, value)` lines.
    type Figures = Vec<(String, String)>;

    /// The same on a system with only the facilities `availability` has.
    fn apple_m4_stats_as(availability: Availability) -> (Figures, Figures) {
        let snap = Snapshot { seq: 1, cpu_per_core: vec![5.0; 10], ..Default::default() };
        let mut app = TaskApp::headless(crate::settings::Settings::default(), snap);
        app.availability = availability;
        let cpu = crate::perfdata::CpuInfo { sockets: 1, cores: 10, performance_cores: 4, efficiency_cores: 6, l1: 1_966_080, l2: 20 << 20, ..Default::default() };
        app.machine_info = Some(crate::perfdata::StaticInfo { cpu, ..Default::default() });
        let stats = app.stats(PerfItem::Cpu);
        (stats.top, stats.table)
    }

    /// The Memory panel's figures of a Mac with LPDDR5 memory whose
    /// modules say nothing else.
    fn mac_memory_top() -> Vec<(String, String)> {
        mac_memory_top_as(Availability::everything())
    }

    /// The same on a system with only the facilities `availability` has.
    fn mac_memory_top_as(availability: Availability) -> Vec<(String, String)> {
        let mut app = TaskApp::headless(crate::settings::Settings::default(), Snapshot { seq: 1, ..Default::default() });
        app.availability = availability;
        let mem = crate::perfdata::MemInfo { kind: Some("LPDDR5"), ..Default::default() };
        app.machine_info = Some(crate::perfdata::StaticInfo { mem, ..Default::default() });
        app.stats(PerfItem::Memory).top
    }

    #[test]
    fn without_the_firmware_details_the_rows_they_fill_are_left_out_not_dashed() {
        let without_firmware = Availability::everything_without(&[SystemFacility::FirmwareDetails]);
        let (_, table) = apple_m4_stats_as(without_firmware);
        assert!(!table.iter().any(|(k, _)| k == "Fast Startup:"), "{table:?}");
        let top = mac_memory_top_as(without_firmware);
        for gone in ["Speed", "Slots used", "Form factor"] {
            assert!(!top.iter().any(|(k, _)| k == gone), "{gone} is left out: {top:?}");
        }
        assert!(top.iter().any(|(k, v)| k == "Type" && v == "LPDDR5"), "the type the profile names stays: {top:?}");
        assert!(!top.iter().any(|(_, v)| v == "\u{2014}"), "no dash: {top:?}");
    }

    #[test]
    fn without_handle_counts_the_cpu_panel_has_no_handles_row() {
        let (_, table) = apple_m4_stats();
        assert!(table.iter().any(|(k, _)| k == crate::i18n::t(words::HANDLES)), "kept where the system counts handles: {table:?}");
        let (_, table) = apple_m4_stats_as(Availability::everything_without(&[SystemFacility::ProcessHandleCounts]));
        assert!(!table.iter().any(|(k, _)| k == crate::i18n::t(words::HANDLES)), "{table:?}");
    }

    #[test]
    fn with_the_firmware_details_an_unknown_one_is_still_a_dash() {
        let (_, table) = apple_m4_stats();
        assert!(table.iter().any(|(k, v)| k == "Fast Startup:" && v == "\u{2014}"), "{table:?}");
        let top = mac_memory_top();
        assert!(top.iter().any(|(k, v)| k == "Slots used" && v == "\u{2014}"), "{top:?}");
    }

    #[test]
    fn a_hybrid_mac_shows_its_performance_and_efficiency_cores() {
        let (_, table) = apple_m4_stats();
        let row = |k: &str| table.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
        assert_eq!(row("Performance cores:").as_deref(), Some("4"));
        assert_eq!(row("Efficiency cores:").as_deref(), Some("6"));
        assert_eq!(row("Physical cores:").as_deref(), Some("10"));
        assert_eq!(row("Logical processors:").as_deref(), Some("10"));
    }

    #[test]
    fn a_processor_that_is_not_hybrid_shows_no_core_type_rows() {
        let snap = Snapshot { seq: 1, cpu_per_core: vec![5.0; 4], ..Default::default() };
        let mut app = TaskApp::headless(crate::settings::Settings::default(), snap);
        app.machine_info = Some(crate::perfdata::StaticInfo { cpu: crate::perfdata::CpuInfo { cores: 4, ..Default::default() }, ..Default::default() });
        let table = app.stats(PerfItem::Cpu).table;
        assert!(!table.iter().any(|(k, _)| k == "Performance cores:" || k == "Efficiency cores:"), "{table:?}");
    }

    #[test]
    fn without_the_processor_clocks_the_speed_figures_are_left_out_not_dashed() {
        let (top, table) = apple_m4_stats_as(Availability::everything_without(&[SystemFacility::CpuClocks]));
        assert!(!top.iter().any(|(k, _)| k == "Speed"), "{top:?}");
        for gone in ["Base speed:", "Frequency driver:", "Frequency governor:", "Power preference:"] {
            assert!(!table.iter().any(|(k, _)| k == gone), "{gone} is left out: {table:?}");
        }
        assert!(top.iter().any(|(k, _)| k == "Utilization"), "the rest stays");
    }

    #[test]
    fn summary_shows_the_cpu_speed_performance_shows() {
        let (performance, summary) = speeds(3_400, 110.0);
        assert_eq!(summary.cpu.sub_text(), performance);
    }

    /// Power & Freq's "Core Average" (Hz) for a CPU read at `perf_pct`% of a
    /// `base_mhz` base clock, as the page's frame carries it.
    fn core_average_speed_hz(base_mhz: u32, perf_pct: f32) -> Option<f64> {
        let sample = crate::sensors::cpu::CpuSample {
            base_mhz: Some(base_mhz as f64),
            performance_percent: Some(perf_pct as f64),
            ..Default::default()
        };
        let frame = crate::sensors::model::Frame::build(1, &[sample.readings(std::time::Instant::now(), crate::availability::Availability::everything())], Vec::new());
        frame.reading(crate::sensors::cpu::CORE_AVERAGE).and_then(|r| r.value)
    }
    /// The same inputs through the app: one fake processor provider, read
    /// by the sampler for the core pages and by a page for the sensors.
    /// Returns Performance's "Speed", Summary's view and the sensor
    /// pipeline's "Core Average" (Hz).
    fn speeds_through_the_app(base_mhz: u32, perf_pct: f32) -> (String, crate::summary_view::SummaryView, Option<f64>) {
        use crate::sensors::{fake, service::ProviderGroup, SensorService};
        let sample = crate::sensors::cpu::CpuSample { base_mhz: Some(base_mhz as f64), performance_percent: Some(perf_pct as f64), ..Default::default() };
        let service = SensorService::grouped(vec![(ProviderGroup::Counters, fake::provider("Windows counters", &fake::Script::cpu(sample)))]);
        let mut app = TaskApp::headless_over(crate::settings::Settings::default(), service.clone(), |snap: &mut Snapshot| snap.cpu_freq_mhz = 2_900);
        app.machine_info = Some(crate::summary_view::tests::clocked(base_mhz));
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while app.snap.seq == 0 {
            app.pull_samples();
            assert!(std::time::Instant::now() < end, "no sample");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        app.rebuild_summary();
        let speed = app.stats(PerfItem::Cpu).top.iter().find(|(k, _)| k == "Speed").map(|(_, v)| v.clone()).expect("a Speed figure");
        let page = service.interest();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let frame = loop {
            if let Some(frame) = page.latest() {
                break frame;
            }
            assert!(std::time::Instant::now() < end, "no sensor frame");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let hz = frame.reading(crate::sensors::cpu::CORE_AVERAGE).and_then(|r| r.value);
        (speed, app.summary_view().clone(), hz)
    }

    #[test]
    fn summary_performance_and_the_core_average_give_the_same_speed_for_the_same_inputs() {
        let (performance, summary, hz) = speeds_through_the_app(3_400, 110.0);
        let hz = hz.expect("a Core Average");
        assert_eq!(crate::metrics::fmt_ghz((hz / 1e6) as f32), performance);
        assert_eq!(summary.cpu.sub_text(), performance);
        assert_eq!(performance, "3.74 GHz");
    }
    #[test]
    fn the_speed_is_blank_on_summary_and_the_core_average_when_an_input_is_unknown() {
        for (base, pct) in [(3_400, 0.0), (0, 110.0)] {
            assert_eq!(speeds(base, pct).1.cpu.sub_text(), "\u{2014}", "Summary at {base} MHz x {pct}%");
            assert_eq!(speeds(base, pct).0, "\u{2014}", "Performance at {base} MHz x {pct}%");
            assert_eq!(core_average_speed_hz(base, pct), None,"Power & Freq at {base} MHz x {pct}%");
        }
    }
    #[test]
    fn with_italian_active_performance_writes_a_decimal_comma_and_switching_back_needs_no_restart() {
        let snap = Snapshot {
            seq: 1,
            cpu_total: 15.4,
            cpu_per_core: vec![20.0, 10.0],
            mem_total: 64 << 30,
            mem_used: 25 << 30,
            perf: crate::perfdata::PerfLive { cpu_perf_pct: 110.0, ..Default::default() },
            ..Default::default()
        };
        let mut app = TaskApp::headless(crate::settings::Settings::default(), snap);
        app.machine_info = Some(crate::summary_view::tests::clocked(3_400));
        let top = |app: &TaskApp, item: PerfItem, key: &str| app.stats(item).top.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()).unwrap_or_default();
        let sidebar = |app: &TaskApp| devices(&app.settings, &app.snap, app.machine(), &app.ph, app.availability).into_iter().map(|d| (d.line1, d.line2)).collect::<Vec<_>>();
        crate::i18n::apply_choice("it");
        assert_eq!(top(&app, PerfItem::Cpu, tr("performance.stats.utilization")), "15,4%");
        assert_eq!(top(&app, PerfItem::Cpu, tr("performance.stats.speed")), "3,74 GHz");
        assert_eq!(top(&app, PerfItem::Memory, tr("performance.stats.inUse")), "25,0 GB");
        assert_eq!(sidebar(&app)[1], ("25,0 GB / 64,0 GB".to_string(), "39,1%".to_string()));
        crate::i18n::apply_choice("");
        assert_eq!(top(&app, PerfItem::Cpu, tr("performance.stats.utilization")), "15.4%", "back in English on the next frame");
        assert_eq!(sidebar(&app)[1], ("25.0 GB / 64.0 GB".to_string(), "39.1%".to_string()));
    }

    /// Performance's combined Network device for `net`.
    fn network_device(net: Vec<crate::sampler::NetRow>) -> Dev {
        let mut app = TaskApp::headless(crate::settings::Settings::default(), Snapshot { seq: 1, net, ..Default::default() });
        app.settings.bits_per_second = false;
        devices(&app.settings, &app.snap, app.machine(), &app.ph, app.availability).into_iter().find(|d| d.item == PerfItem::Network).expect("a Network device")
    }

    #[test]
    fn performance_network_device_is_unchanged_by_the_shared_combining() {
        use crate::sampler::NetRow;
        let both = network_device(vec![
            NetRow { rx_bps: 1024.0, tx_bps: 2048.0, total_rx: 10, total_tx: 0 },
            NetRow { rx_bps: 1024.0, tx_bps: 0.0, total_rx: 0, total_tx: 5 },
            NetRow { ..Default::default() },
        ]);
        assert_eq!(both.line1, "2 network interfaces", "adapters that carried bytes");
        let two_kb = fmt_bytes_rate(2048.0);
        assert_eq!(both.line2, format!("S: {two_kb}  R: {two_kb}"), "sent and received summed over every adapter");
        assert_eq!(network_device(vec![]).line1, "1 network interface", "never fewer than one, as before");
    }

    /// The texts of one frame of the device `key` at the app's default
    /// window size (less the sidebar), with the pairs of texts that overlap
    /// and the texts that go past the page's right edge.
    fn at_default_size(key: &str) -> (Vec<String>, Vec<String>) {
        use crate::perfdata::{DiskInfo, GpuInfo, StaticInfo};
        let machine = StaticInfo {
            disks: vec![DiskInfo { number: 0, model: "Samsung SSD 990 PRO 2TB".into(), letters: vec!['C'], ..Default::default() }],
            gpus: vec![GpuInfo { luid: 7, name: "NVIDIA GeForce RTX 4070".into(), ..Default::default() }],
            ..Default::default()
        };
        let snap = Snapshot { seq: 1, cpu_per_core: vec![10.0; 8], machine: Some(std::sync::Arc::new(machine)), ..Default::default() };
        let mut settings = Settings::default();
        settings.perf_device = key.into();
        settings.perf_logical = true;
        let ctx = crate::test_ui::context(Mode::Dark);
        let lent = crate::core_page::testing::Lent::default();
        let ph = PerfHistory::new();
        let mut pc = lent.ctx(&settings, &snap);
        pc.histories.perf = &ph;
        let width = 1335.0 - 240.0;
        let out = crate::test_ui::run(&ctx, (width, 812.0), vec![], |ui| PerformancePage::default().draw(ui, &pc, &mut Vec::new()));
        let rects: Vec<(String, Rect)> = crate::test_ui::flat_shapes(&out)
            .into_iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) if !t.galley.text().trim().is_empty() => Some((t.galley.text().to_string(), t.visual_bounding_rect())),
                _ => None,
            })
            .collect();
        let mut wrong = Vec::new();
        for (i, (a, ra)) in rects.iter().enumerate() {
            if ra.right() > width + 0.5 {
                wrong.push(format!("{a:?} goes past the right edge"));
            }
            for (b, rb) in &rects[i + 1..] {
                if ra.shrink(1.0).intersects(rb.shrink(1.0)) {
                    wrong.push(format!("{a:?} overlaps {b:?}"));
                }
            }
        }
        (crate::test_ui::texts(&out), wrong)
    }

    #[test]
    fn with_italian_active_the_performance_page_speaks_italian() {
        crate::i18n::apply_choice("it");
        let (cpu, _) = at_default_size("cpu");
        let (memory, _) = at_default_size("memory");
        let (gpu, _) = at_default_size("gpu:7");
        crate::i18n::apply_choice("");
        for wanted in ["Prestazioni", "Memoria", "Rete", "% Utilizzo", "Mostra tempi del kernel", "Processori logici", "Adesso", "Socket", "Utilizzo"] {
            assert!(shows(&cpu, wanted), "{wanted} on the CPU panel: {cpu:?}");
        }
        assert!(!shows(&cpu, "Show kernel times") && !shows(&cpu, "Now"), "{cpu:?}");
        for wanted in ["In uso", "Disponibile", "Utilizzo memoria"] {
            assert!(shows(&memory, wanted), "{wanted} on the Memory panel: {memory:?}");
        }
        for wanted in ["Motori", "Complessivo", "Memoria GPU dedicata", "Scheda video"] {
            assert!(shows(&gpu, wanted), "{wanted} on the GPU panel: {gpu:?}");
        }
    }

    #[test]
    fn in_italian_no_performance_label_overlaps_another_or_leaves_the_page_at_the_default_size() {
        crate::i18n::apply_choice("it");
        let checked: Vec<(&str, Vec<String>)> = ["cpu", "memory", "disk:0", "network", "gpu:7"].into_iter().map(|k| (k, at_default_size(k).1)).collect();
        crate::i18n::apply_choice("");
        for (key, wrong) in checked {
            assert!(wrong.is_empty(), "{key}: {wrong:?}");
        }
    }

    #[test]
    fn with_italian_active_the_figures_are_named_and_grouped_in_italian() {
        let app = TaskApp::headless(Settings::default(), Snapshot { seq: 1, cpu_per_core: vec![1.0; 4], ..Default::default() });
        crate::i18n::apply_choice("it");
        let st = app.stats(PerfItem::Cpu);
        let net = app.stats(PerfItem::Network);
        crate::i18n::apply_choice("");
        let names: Vec<&str> = st.groups.iter().filter(|(_, rows)| !rows.is_empty()).map(|(n, _)| *n).collect();
        assert_eq!(names, ["Adesso", "Chip", "Alimentazione", "Sistema"]);
        assert!(st.table.iter().any(|(k, _)| k == "Processori logici:"), "{:?}", st.table);
        assert!(net.top.iter().any(|(k, v)| k == "Nome interfaccia" && v == "Tutte le interfacce"), "{:?}", net.top);
    }
}
