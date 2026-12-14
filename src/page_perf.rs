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

mod graph;
mod stats;
#[cfg(test)]
mod tests;
mod view;
mod words;

pub use graph::fit;
use graph::{auto_max, big, cell_title, device_tab, heat_row, lerp_colour, plot, split, stat_groups, GraphOpts, HEAT_COLUMNS};
pub(crate) use stats::Stats;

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
}
