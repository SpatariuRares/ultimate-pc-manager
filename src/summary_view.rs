//! Summary's view: everything the Summary page draws, built once per new
//! sample (and when the pause or the units change) and kept by the Summary
//! page. The page only draws it, so no snapshot, history or process list is
//! copied or sorted on every frame.
//!
//! A figure the app could not read is a gap (`None`), drawn as [`GAP`],
//! never as 0.

use crate::app::{status_parts, ProviderState};
use crate::core_page::{PageCtx, PerfHistory};
use crate::page_summary::summary_sub;
use std::collections::VecDeque;

use crate::perfdata::{counter, PERF_INFO};
use crate::metrics::{combine_adapters, cpu_speed_mhz, fmt_ghz, physical_disk_bps, DISKS_TOTAL};
use crate::sampler::ProcRow;
use crate::locale_format::Format;
use crate::i18n::{t as tr, tf, tn};
use crate::widgets::{auto_max, local_ip, pct, HISTORY};

/// How a figure with no reading is drawn.
pub const GAP: &str = "\u{2014}";

/// The newest [`HISTORY`] points of the sum of the Performance series
/// `keys`, which grow together (one point per sample each).
fn summed_history(ph: &PerfHistory, keys: &[&str]) -> VecDeque<f32> {
    let series: Vec<&VecDeque<f32>> = keys.iter().filter_map(|k| ph.get(*k)).collect();
    let len = series.iter().map(|h| h.len()).min().unwrap_or(0);
    let take = len.min(HISTORY);
    (len - take..len).map(|i| series.iter().map(|h| h[h.len() - len + i]).sum()).collect()
}

/// The Disk card: physical disk bytes, not process I/O.
fn disk_card(ctx: &PageCtx, waiting: bool) -> Card {
    let perf = &ctx.snapshot.perf;
    let read = !waiting && perf.answered(counter::DREAD) && perf.answered(counter::DWRITE);
    let rw = physical_disk_bps(&perf.disks).filter(|_| read);
    let history = summed_history(ctx.histories.perf, &[DISKS_TOTAL]);
    Card {
        metric: Metric::Disk,
        value: rw.map(|(r, w)| Format::active().rate(r + w)),
        sub: rw.map(|(r, w)| tf("summary.disk.readWrite", &[("read", &Format::active().rate(r)), ("write", &Format::active().rate(w))])),
        // The busiest disk's active time says how hard the disks work.
        pressure: (!waiting && perf.answered(counter::IDLE))
            .then(|| perf.disks.iter().map(|d| d.active).fold(None, |m: Option<f32>, a| Some(m.map_or(a, |m| m.max(a)))))
            .flatten()
            .map(|active| pressure(Metric::Disk, active)),
        max: auto_max(&history, 1_048_576.0),
        history: history.into(),
    }
}

/// The Network card: every adapter combined, with the adapter count.
fn network_card(ctx: &PageCtx, waiting: bool) -> Card {
    let all = combine_adapters(&ctx.snapshot.net);
    let history = summed_history(ctx.histories.perf, &["net.r", "net.s"]);
    let fmt_net = |bps: f64| fmt_net(ctx.settings.bits_per_second, bps);
    let (value, sub) = match (waiting, all.count) {
        (true, _) => (None, None),
        (false, 0) => (None, Some(tr("summary.network.noAdapter").to_string())),
        (false, k) => (Some(fmt_net(all.rx_bps + all.tx_bps)), Some(tn("summary.network.adapters", k as u64, &[]))),
    };
    // No adapter says how much it could carry, so the network has no pressure.
    Card { metric: Metric::Network, value, sub, pressure: None, max: auto_max(&history, 1024.0), history: history.into() }
}

/// A network rate in bits per second or bytes per second, as set.
fn fmt_net(bits_per_second: bool, bytes_per_sec: f64) -> String {
    let f = Format::active();
    if bits_per_second {
        let b = bytes_per_sec * 8.0;
        if b >= 1e9 {
            format!("{} Gbps", f.number(b / 1e9, 1))
        } else if b >= 1e6 {
            format!("{} Mbps", f.number(b / 1e6, 1))
        } else {
            format!("{} Kbps", f.number(b / 1e3, 0))
        }
    } else {
        f.rate(bytes_per_sec)
    }
}

/// Which resource a Summary row stands for (the page picks its colour).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Metric {
    #[default]
    Cpu,
    Memory,
    Disk,
    Network,
    /// Only in "who is using it": the GPUs have no row of their own.
    Gpu,
}

impl Metric {
    /// The row's title, as drawn at its start.
    pub fn title(self) -> &'static str {
        tr(match self {
            Metric::Cpu => "summary.metrics.cpu.title",
            Metric::Memory => "summary.metrics.memory.title",
            Metric::Disk => "summary.metrics.disk.title",
            Metric::Network => "summary.metrics.network.title",
            Metric::Gpu => "summary.metrics.gpu.title",
        })
    }

    // Each sentence about a resource is a whole key per resource: in a
    // translation the resource's noun takes its own article and agreement.

    /// "Your PC is busy: CPU at {value}".
    fn busy(self, value: &str) -> String {
        let key = match self {
            Metric::Cpu => "summary.metrics.cpu.busy",
            Metric::Memory => "summary.metrics.memory.busy",
            Metric::Disk => "summary.metrics.disk.busy",
            Metric::Network => "summary.metrics.network.busy",
            Metric::Gpu => "summary.metrics.gpu.busy",
        };
        tf(key, &[("value", &value)])
    }

    /// "Your PC is under load: the CPU is saturated".
    fn saturated(self) -> &'static str {
        tr(match self {
            Metric::Cpu => "summary.metrics.cpu.saturated",
            Metric::Memory => "summary.metrics.memory.saturated",
            Metric::Disk => "summary.metrics.disk.saturated",
            Metric::Network => "summary.metrics.network.saturated",
            Metric::Gpu => "summary.metrics.gpu.saturated",
        })
    }

    /// "Most CPU goes to {name} ({figure})".
    fn most_goes_to(self, name: &str, figure: &str) -> String {
        let key = match self {
            Metric::Cpu => "summary.metrics.cpu.mostGoesTo",
            Metric::Memory => "summary.metrics.memory.mostGoesTo",
            Metric::Disk => "summary.metrics.disk.mostGoesTo",
            Metric::Network => "summary.metrics.network.mostGoesTo",
            Metric::Gpu => "summary.metrics.gpu.mostGoesTo",
        };
        tf(key, &[("name", &name), ("figure", &figure)])
    }

    /// "No process is using the CPU", under an empty "who is using it" group.
    pub fn unused(self) -> &'static str {
        tr(match self {
            Metric::Cpu => "summary.metrics.cpu.unused",
            Metric::Memory => "summary.metrics.memory.unused",
            Metric::Disk => "summary.metrics.disk.unused",
            Metric::Network => "summary.metrics.network.unused",
            Metric::Gpu => "summary.metrics.gpu.unused",
        })
    }
}

/// How hard a resource is working, said in a word on its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pressure {
    Calm,
    Busy,
    Saturated,
}

impl Pressure {
    /// The word drawn on the row.
    pub fn word(self) -> &'static str {
        tr(match self {
            Pressure::Calm => "summary.pressure.calm",
            Pressure::Busy => "summary.pressure.busy",
            Pressure::Saturated => "summary.pressure.saturated",
        })
    }
}

/// How hard `metric` is working at `pct` percent (CPU utilization, memory
/// in use, the busiest disk's active time).
pub fn pressure(metric: Metric, pct: f32) -> Pressure {
    // (busy from, saturated from). Memory in use is not a load: a PC keeps
    // most of it busy on purpose, so it is judged only when close to full.
    let (busy, saturated) = match metric {
        Metric::Memory => (80.0, 92.0),
        _ => (60.0, 90.0),
    };
    if pct >= saturated {
        Pressure::Saturated
    } else if pct >= busy {
        Pressure::Busy
    } else {
        Pressure::Calm
    }
}

/// One of Summary's cards: the big value, the line under it and the graph.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Card {
    /// Which figure the card shows.
    pub metric: Metric,
    /// The big value; `None` is a gap.
    pub value: Option<String>,
    /// The line under the title; `None` is a gap.
    pub sub: Option<String>,
    /// How hard the resource is working; `None` without a percentage to
    /// judge by (the network, a failed counter, before the first sample).
    pub pressure: Option<Pressure>,
    /// The graph's points, newest last; NaN is a sample with no reading.
    pub history: Vec<f32>,
    /// The top of the graph's scale.
    pub max: f32,
}

impl Card {
    /// The big value as drawn ("—" for a gap).
    pub fn value_text(&self) -> &str {
        self.value.as_deref().unwrap_or(GAP)
    }

    /// The line under the title as drawn ("—" for a gap).
    pub fn sub_text(&self) -> &str {
        self.sub.as_deref().unwrap_or(GAP)
    }
}

/// The band above the cards: the provider state and the one-line summary.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Band {
    /// The provider state in words (the status bar's first part).
    pub headline: String,
    /// The one-line summary under the headline.
    pub sub: String,
    /// Updates are paused.
    pub paused: bool,
    /// The provider state the headline and the dot show (the status bar's).
    pub providers: ProviderState,
}

/// Summary's answer to "is the PC fine?": the headline at the top of the
/// page and the line that explains it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Verdict {
    /// The worst pressure among the rows; `None` with nothing to judge by.
    pub pressure: Option<Pressure>,
    pub headline: String,
    pub reason: String,
}

/// The verdict on `cards` (in the order drawn; the first wins a tie),
/// explained by the busiest process of the resource it is about. A calm
/// PC is explained by the band's one-line summary, `calm_reason`.
pub fn verdict(waiting: bool, cards: &[&Card], consumers: &[Consumers], calm_reason: &str) -> Verdict {
    if waiting {
        return Verdict { pressure: None, headline: tr("summary.verdict.waiting").into(), reason: String::new() };
    }
    let worst = cards.iter().filter_map(|c| c.pressure.map(|p| (p, *c))).fold(None, |w: Option<(Pressure, &Card)>, (p, c)| match w {
        Some((wp, _)) if wp >= p => w,
        _ => Some((p, c)),
    });
    let Some((pressure, card)) = worst else {
        return Verdict { pressure: None, headline: tr("summary.verdict.nothing").into(), reason: calm_reason.into() };
    };
    let headline = match pressure {
        Pressure::Calm => return Verdict { pressure: Some(pressure), headline: tr("summary.verdict.calm").into(), reason: calm_reason.into() },
        Pressure::Busy => card.metric.busy(card.value_text()),
        Pressure::Saturated => card.metric.saturated().to_string(),
    };
    let busiest = consumers.iter().find(|c| c.metric == card.metric).and_then(|c| c.top.first());
    let reason = match busiest {
        Some(p) => card.metric.most_goes_to(&p.name, &p.figure),
        None => card.sub_text().to_string(),
    };
    Verdict { pressure: Some(pressure), headline, reason }
}

/// One process in "who is using it".
#[derive(Clone, Debug, PartialEq)]
pub struct Consumer {
    pub pid: u32,
    pub name: String,
    /// How much of the resource it uses, as drawn ("86.5%", "12.0 GB").
    pub figure: String,
    /// The length of its bar, 0 to 1: its share of the whole resource, or
    /// for the disk (whose whole is not known) of the busiest process's I/O.
    pub share: f32,
}

/// The busiest processes of one resource, busiest first.
#[derive(Clone, Debug, PartialEq)]
pub struct Consumers {
    pub metric: Metric,
    pub top: Vec<Consumer>,
}

/// How many processes "who is using it" names per resource.
pub const CONSUMERS: usize = 3;

/// The `n` processes with the most `key` (more memory first on a tie),
/// without the idle process (pid 0) and processes that use none of it.
pub(crate) fn top_by(procs: &[ProcRow], n: usize, key: impl Fn(&ProcRow) -> f64) -> Vec<&ProcRow> {
    let mut top: Vec<&ProcRow> = procs.iter().filter(|p| p.pid != 0 && key(p) > 0.0).collect();
    top.sort_by(|a, b| key(b).partial_cmp(&key(a)).unwrap_or(std::cmp::Ordering::Equal).then(b.mem.cmp(&a.mem)));
    top.truncate(n);
    top
}

/// "Who is using it": the busiest processes for the CPU, memory, disk and
/// (when a process uses one) the GPU, without the app itself unless "Show
/// Task Manager in Reports" is on. Only the own-process part of Settings'
/// hiding applies here, not Hide Microsoft. Empty before the first sample.
fn consumers(ctx: &PageCtx, waiting: bool) -> Vec<Consumers> {
    if waiting {
        return Vec::new();
    }
    let own = crate::process_view::Hide::new(ctx.settings, std::process::id(), Default::default()).own_pid;
    let procs: Vec<ProcRow> = ctx.snapshot.procs.iter().filter(|p| Some(p.pid) != own).cloned().collect();
    // `whole`: what the key is a share of; `None` for the busiest's.
    let group = |metric: Metric, key: &dyn Fn(&ProcRow) -> f64, whole: Option<f64>, figure: &dyn Fn(&ProcRow) -> String| {
        let top = top_by(&procs, CONSUMERS, key);
        let whole = whole.or_else(|| top.first().map(|p| key(p))).filter(|w| *w > 0.0).unwrap_or(1.0);
        let top = top.into_iter().map(|p| Consumer { pid: p.pid, name: p.name.clone(), figure: figure(p), share: (key(p) / whole).clamp(0.0, 1.0) as f32 });
        Consumers { metric, top: top.collect() }
    };
    let memory = Some(ctx.snapshot.mem_total as f64).filter(|m| *m > 0.0);
    let mut all = vec![
        group(Metric::Cpu, &|p| p.cpu as f64, Some(100.0), &|p| Format::active().percent(p.cpu as f64, 1)),
        group(Metric::Memory, &|p| p.mem as f64, memory, &|p| Format::active().bytes(p.mem)),
        group(Metric::Disk, &|p| p.disk_read + p.disk_write, None, &|p| Format::active().rate(p.disk_read + p.disk_write)),
    ];
    let gpu = group(Metric::Gpu, &|p| p.gpu as f64, Some(100.0), &|p| Format::active().percent(p.gpu as f64, 1));
    if !gpu.top.is_empty() {
        all.push(gpu);
    }
    all
}

/// What the view was built with besides the sample: when one of these
/// changes, the view is rebuilt even without a new sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Built {
    /// Updates are paused.
    pub paused: bool,
    /// Network rates are shown in bits per second.
    pub bits_per_second: bool,
    /// "Show Task Manager in Reports": the app is in the top list.
    pub show_self: bool,
    /// The language the figures are written in.
    pub language: &'static str,
}

impl Built {
    /// The settings the view depends on.
    pub fn of(settings: &crate::settings::Settings) -> Self {
        Built { paused: settings.interval_ms() == 0, bits_per_second: settings.bits_per_second, show_self: settings.show_self_in_reports, language: crate::i18n::language() }
    }
}

/// Everything the Summary page draws.
#[derive(Clone, Debug, Default)]
pub struct SummaryView {
    /// No sample has arrived yet: every card is a gap (and the providers
    /// are not yet known to be healthy). The page reads the same fact from
    /// `band.providers` (`ProviderState::Waiting`).
    #[cfg_attr(not(test), allow(dead_code))]
    pub waiting: bool,
    pub cpu: Card,
    pub memory: Card,
    pub disk: Card,
    pub network: Card,
    /// The answer at the top of the page.
    pub verdict: Verdict,
    /// The line under the CPU card: "N logical processors · Speed X GHz".
    pub cpu_footer: String,
    /// The line under the Memory card: "Available X · Cached Y · Swap Z".
    pub memory_footer: String,
    pub band: Band,
    /// "Who is using it", one group per resource.
    pub consumers: Vec<Consumers>,
    /// Summary's tiles, mapped from Performance's device list.
    pub tiles: Vec<crate::summary_tiles::Tile>,
    pub built: Built,
}

impl SummaryView {
    /// The cards in the order drawn.
    pub fn cards(&self) -> [&Card; 4] {
        [&self.cpu, &self.memory, &self.disk, &self.network]
    }

    /// The view of the sample, histories and settings in `ctx`, with the
    /// latest sensor `frame` (GPU temperature and power, S.M.A.R.T.).
    pub fn build(ctx: &PageCtx, frame: Option<&crate::sensors::Frame>) -> Self {
        let s = ctx.snapshot;
        let built = Built::of(ctx.settings);
        let waiting = s.seq == 0;
        // Rounded to the 10 MHz the pages show, so that the card and the
        // band print the same digits. The machine's base clock is read only
        // when there is a performance level to apply it to.
        let clocks = ctx.availability.is_available(crate::availability::SystemFacility::CpuClocks);
        let speed_mhz = (!waiting && s.perf.answered(counter::PERF))
            .then(|| cpu_speed_mhz(base_mhz(s), Some(s.perf.cpu_perf_pct as f64)))
            .flatten()
            .map(|mhz| (mhz / 10.0).round() as u64 * 10)
            .filter(|_| clocks);
        let memory = pct(s.mem_used, s.mem_total);
        let providers = ProviderState::of(s);
        let [headline, ..] = status_parts(built.paused, providers, s.procs.len(), &local_ip(), s.seq);
        let band_sub = if waiting {
            tr("summary.verdict.waiting").to_string()
        } else {
            // No speed (0) leaves it out of the line.
            summary_sub(s.cpu_total, speed_mhz.unwrap_or(0), memory, s.procs.len())
        };
        // Before the first sample, no figure is a reading.
        fn live_if<T>(waiting: bool, value: T) -> Option<T> {
            (!waiting).then_some(value)
        }
        let live = |text: String| live_if(waiting, text);
        let mut view = SummaryView {
            waiting,
            cpu: Card {
                metric: Metric::Cpu,
                value: live(Format::active().percent(s.cpu_total as f64, 0)),
                // The CPU speed, the same figure as in the band; without
                // the clocks, nothing in place of a dash.
                sub: if clocks { speed_mhz.map(|mhz| fmt_ghz(mhz as f32)) } else { Some(String::new()) },
                pressure: live_if(waiting, ()).map(|_| pressure(Metric::Cpu, s.cpu_total)),
                history: ctx.histories.cpu.iter().copied().collect(),
                max: 100.0,
            },
            memory: Card {
                metric: Metric::Memory,
                value: live(Format::active().percent(memory, 0)),
                sub: live(format!("{} / {}", Format::active().bytes(s.mem_used), Format::active().bytes(s.mem_total))),
                pressure: live_if(waiting, ()).map(|_| pressure(Metric::Memory, memory as f32)),
                history: ctx.histories.mem.iter().copied().collect(),
                max: 100.0,
            },
            disk: disk_card(ctx, waiting),
            network: network_card(ctx, waiting),
            verdict: Verdict::default(),
            cpu_footer: cpu_footer(s.cpu_per_core.len(), speed_mhz, clocks),
            memory_footer: memory_footer(s),
            band: Band {
                headline,
                sub: band_sub,
                paused: built.paused,
                providers,
            },
            consumers: consumers(ctx, waiting),
            tiles: crate::summary_tiles::summary_tiles(ctx, frame),
            built,
        };
        view.verdict = verdict(waiting, &view.cards(), &view.consumers, &view.band.sub);
        view
    }
}

/// The CPU card's footer: the logical processor count and the shared CPU
/// speed, a gap for either figure that is missing. Without the processor's
/// clocks the speed is left out.
fn cpu_footer(processors: usize, speed_mhz: Option<u64>, clocks: bool) -> String {
    let count = if processors > 0 { processors.to_string() } else { GAP.to_string() };
    if !clocks {
        return tf("summary.cpu.processors", &[("count", &count)]);
    }
    let speed = speed_mhz.map_or_else(|| GAP.to_string(), |mhz| fmt_ghz(mhz as f32));
    tf("summary.cpu.processorsAndSpeed", &[("count", &count), ("speed", &speed)])
}

/// The Memory card's footer: available memory, the system cache and the
/// page file in use, a gap for each figure the sample could not read (all
/// of them before the first sample).
fn memory_footer(s: &crate::sampler::Snapshot) -> String {
    let read = |ok: bool, bytes: u64| if s.seq > 0 && ok { Format::active().bytes(bytes) } else { GAP.to_string() };
    let available = read(true, s.mem_avail);
    let cached = read(s.perf.answered(PERF_INFO), s.perf.cached);
    // Swap is sysinfo's page file in use, with the page-file counter as a
    // fallback: a gap only when neither read it.
    let swap = read(s.swap_total > 0 || s.perf.answered(counter::PAGEFILE), s.swap_used);
    tf("summary.memory.footer", &[("available", &available), ("cached", &cached), ("swap", &swap)])
}

/// The CPU's base frequency in MHz, from the machine's fixed facts the
/// sample carries (`None` when unknown).
fn base_mhz(s: &crate::sampler::Snapshot) -> Option<f64> {
    crate::metrics::base_clock_mhz(Some(crate::page_perf::machine_of(s, None).cpu.base_mhz as f64), None, None)
}

#[cfg(test)]
pub(crate) mod tests;
