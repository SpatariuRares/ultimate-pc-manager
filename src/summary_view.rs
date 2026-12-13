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
pub(crate) mod tests {
    use super::*;
    use crate::app::TaskApp;
    use crate::perfdata::PerfLive;
    use crate::sampler::Snapshot;
    use crate::settings::{Settings, SPEEDS};

    const GB: u64 = 1 << 30;

    /// A sample of a PC whose CPU runs at 110% of a 3.40 GHz base clock
    /// (sysinfo still reports a stale 2.90 GHz).
    fn sample() -> Snapshot {
        Snapshot {
            seq: 1,
            cpu_total: 15.4,
            cpu_per_core: vec![20.0, 10.0],
            cpu_freq_mhz: 2_900,
            mem_total: 64 * GB,
            mem_used: 25 * GB,
            perf: PerfLive { cpu_perf_pct: 110.0, ..Default::default() },
            procs: vec![ProcRow { pid: 16244, name: "Code.exe".into(), cpu: 8.0, mem: 4_300_000_000, ..Default::default() }],
            ..Default::default()
        }
    }

    /// The machine's fixed facts with a base clock of `base_mhz`.
    pub(crate) fn clocked(base_mhz: u32) -> crate::perfdata::StaticInfo {
        crate::perfdata::StaticInfo { cpu: crate::perfdata::CpuInfo { base_mhz, ..Default::default() }, ..Default::default() }
    }

    /// `snap` as read on a machine with a 3.40 GHz base clock.
    fn on_this_machine(mut snap: Snapshot) -> Snapshot {
        snap.machine = Some(std::sync::Arc::new(clocked(3_400)));
        snap
    }

    /// The Summary view of a headless app on `snap`, with a base clock of
    /// `base_mhz`.
    fn view_of(snap: Snapshot, base_mhz: u32) -> SummaryView {
        view_with(&Settings::default(), snap, base_mhz)
    }

    /// The same with the settings given.
    fn view_with(settings: &Settings, snap: Snapshot, base_mhz: u32) -> SummaryView {
        view_as(settings, snap, base_mhz, crate::availability::Availability::everything())
    }

    /// The same on a system with only the facilities `availability` has.
    fn view_as(settings: &Settings, mut snap: Snapshot, base_mhz: u32, availability: crate::availability::Availability) -> SummaryView {
        snap.machine = Some(std::sync::Arc::new(clocked(base_mhz)));
        let lent = crate::core_page::testing::Lent { availability, ..Default::default() };
        SummaryView::build(&lent.ctx(settings, &snap), None)
    }

    #[test]
    fn cpu_speed_is_the_base_clock_times_the_live_performance_level() {
        let view = view_of(sample(), 3_400);
        assert_eq!(view.cpu.sub_text(), "3.74 GHz", "3400 MHz x 110%, not sysinfo's 2.90 GHz");
        assert!(view.band.sub.contains("at 3.74 GHz"), "the band reads the same speed: {}", view.band.sub);
    }

    #[test]
    fn without_a_live_clock_or_a_base_clock_the_speed_is_a_gap_on_card_and_band() {
        let no_clock = Snapshot { perf: PerfLive { cpu_perf_pct: 0.0, ..Default::default() }, ..sample() };
        for (view, why) in [(view_of(no_clock, 3_400), "no live performance level"), (view_of(sample(), 0), "no base clock")] {
            assert_eq!(view.cpu.sub_text(), GAP, "{why}: the card shows a gap, not 0.00 GHz");
            assert!(!view.band.sub.contains("GHz"), "{why}: the band leaves the speed out: {}", view.band.sub);
        }
    }

    #[test]
    fn before_the_first_sample_every_card_is_a_gap_and_the_page_waits() {
        let view = view_of(Snapshot::default(), 3_400);
        assert!(view.waiting);
        for card in view.cards() {
            assert_eq!(card.value_text(), GAP, "{} shows no 0% / 0 B/s", card.metric.title());
            assert_eq!(card.sub_text(), GAP, "{} has no sub-line yet", card.metric.title());
        }
        assert_eq!(view.band.sub, "Waiting for the first sample");
    }

    #[test]
    fn paused_updates_keep_the_last_view() {
        let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
        feed.send(on_this_machine(sample())).expect("sent");
        app.pull_samples();
        let before = app.summary_view().clone();
        assert_eq!(before.cpu.value_text(), "15%", "the first sample reached the view");
        app.settings.speed = SPEEDS.iter().position(|s| s.1 == 0).expect("a Paused speed");
        feed.send(Snapshot { seq: 2, cpu_total: 99.0, ..on_this_machine(sample()) }).expect("sent");
        app.pull_samples();
        let paused = app.summary_view().clone();
        assert_eq!(paused.cards(), before.cards(), "paused, the figures stay those of the last sample");
        assert_eq!(paused.band.sub, before.band.sub);
        assert_eq!(paused.band.headline, "Updates paused", "the page says it is paused");
    }

    const MIB: f64 = 1_048_576.0;

    /// A sample whose processes did 500 MB/s of I/O (mostly network and
    /// device traffic) while the two physical disks read 4 MB/s and wrote
    /// 6 MB/s, and whose Ethernet (most bytes since boot) and Wi-Fi carry
    /// 2 MB/s together; a third adapter never carried a byte.
    fn traffic() -> Snapshot {
        use crate::perfdata::DiskLive;
        use crate::sampler::NetRow;
        Snapshot {
            disk_read_bps: 300.0 * MIB,
            disk_write_bps: 200.0 * MIB,
            perf: PerfLive {
                cpu_perf_pct: 110.0,
                disks: vec![
                    DiskLive { number: 0, read_bps: MIB, write_bps: 2.0 * MIB, ..Default::default() },
                    DiskLive { number: 1, read_bps: 3.0 * MIB, write_bps: 4.0 * MIB, ..Default::default() },
                ],
                ..Default::default()
            },
            net: vec![
                NetRow { rx_bps: 1_000_000.0, tx_bps: 250_000.0, total_rx: 90 * GB, total_tx: 10 * GB },
                NetRow { rx_bps: 500_000.0, tx_bps: 250_000.0, total_rx: GB, total_tx: GB },
                NetRow { ..Default::default() },
            ],
            ..sample()
        }
    }

    #[test]
    fn the_disk_card_sums_every_physical_disk_not_the_process_io() {
        let view = view_of(traffic(), 3_400);
        assert_eq!(view.disk.value_text(), "10.0 MB/s", "1+2+3+4 MB/s of disk bytes, not 500 MB/s of process I/O");
        assert_eq!(view.disk.sub_text(), "R 4.0 MB/s  W 6.0 MB/s");
    }

    #[test]
    fn the_network_card_combines_every_adapter_and_counts_them() {
        let view = view_of(traffic(), 3_400);
        assert_eq!(view.network.value_text(), "16.0 Mbps", "2 MB/s over both adapters, not Ethernet's 10.0 Mbps alone");
        assert_eq!(view.network.sub_text(), "2 adapters combined", "the adapter that never carried a byte is not counted");
    }

    #[test]
    fn with_no_adapter_the_network_card_is_a_gap() {
        let view = view_of(Snapshot { net: vec![], ..traffic() }, 3_400);
        assert_eq!(view.network.value_text(), GAP, "not 0 B/s");
        assert_eq!(view.network.sub_text(), "No adapter");
    }

    #[test]
    fn the_disk_and_network_graphs_follow_the_new_figures() {
        let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
        let mut second = traffic();
        second.seq = 2;
        second.perf.disks.truncate(1);
        second.net.truncate(1);
        for snap in [traffic(), second] {
            feed.send(snap).expect("sent");
            app.pull_samples();
        }
        let view = app.summary_view().clone();
        assert_eq!(view.disk.history, vec![(10.0 * MIB) as f32, (3.0 * MIB) as f32], "disk bytes per second");
        assert_eq!(view.network.history, vec![2_000_000.0, 1_250_000.0], "all adapters' bytes per second");
    }

    #[test]
    fn the_disk_card_is_a_gap_when_a_disk_counter_failed() {
        for failed in ["dread", "dwrite"] {
            let mut snap = traffic();
            snap.perf.unanswered = [failed].into_iter().collect();
            let view = view_of(snap, 3_400);
            assert_eq!(view.disk.value_text(), GAP, "{failed} failed: no stale or partial disk figure");
            assert_eq!(view.disk.sub_text(), GAP, "{failed} failed");
        }
    }

    /// A sample with 40 busy processes (pid 101..=140, CPU 1..=40) plus the
    /// idle process and the app itself, the busiest of all.
    fn crowded() -> Snapshot {
        let mut procs: Vec<ProcRow> = (1..=40)
            .map(|i| ProcRow { pid: 100 + i, name: format!("p{i}.exe"), cpu: i as f32, mem: 1_000, ..Default::default() })
            .collect();
        procs.push(ProcRow { pid: 0, name: "System Idle Process".into(), cpu: 95.0, ..Default::default() });
        procs.push(ProcRow { pid: std::process::id(), name: "tests.exe".into(), cpu: 99.0, ..Default::default() });
        Snapshot { procs, ..sample() }
    }

    /// The PIDs "who is using it" names for `metric`.
    fn users_of(view: &SummaryView, metric: Metric) -> Vec<u32> {
        view.consumers.iter().find(|c| c.metric == metric).map(|c| c.top.iter().map(|p| p.pid).collect()).unwrap_or_default()
    }

    #[test]
    fn who_is_using_it_names_the_three_busiest_processes_of_each_resource() {
        let mut snap = crowded();
        snap.procs.push(ProcRow { pid: 300, name: "writer.exe".into(), disk_write: 8.0 * MIB, ..Default::default() });
        snap.procs.push(ProcRow { pid: 301, name: "game.exe".into(), gpu: 55.0, mem: 9_000_000_000, ..Default::default() });
        let view = view_of(snap, 3_400);
        assert_eq!(users_of(&view, Metric::Cpu), vec![140, 139, 138]);
        assert_eq!(users_of(&view, Metric::Memory), vec![301, 101, 102], "most memory first; equal memory keeps the list order");
        assert_eq!(users_of(&view, Metric::Disk), vec![300], "only processes that read or write");
        assert_eq!(users_of(&view, Metric::Gpu), vec![301]);
        let cpu = &view.consumers[0].top[0];
        assert_eq!((cpu.name.as_str(), cpu.figure.as_str()), ("p40.exe", "40.0%"));
        let disk = &view.consumers.iter().find(|c| c.metric == Metric::Disk).expect("disk group").top[0];
        assert_eq!(disk.figure, "8.0 MB/s");
    }

    #[test]
    fn a_bar_is_the_share_of_the_whole_resource_and_on_the_disk_of_the_busiest() {
        let mut snap = crowded();
        snap.mem_total = 16_000_000_000;
        snap.procs.push(ProcRow { pid: 300, name: "writer.exe".into(), disk_write: 8.0 * MIB, ..Default::default() });
        snap.procs.push(ProcRow { pid: 302, name: "reader.exe".into(), disk_read: 2.0 * MIB, ..Default::default() });
        snap.procs.push(ProcRow { pid: 301, name: "game.exe".into(), gpu: 55.0, mem: 4_000_000_000, ..Default::default() });
        let view = view_of(snap, 3_400);
        let shares = |m: Metric| view.consumers.iter().find(|c| c.metric == m).expect("group").top.iter().map(|p| p.share).collect::<Vec<f32>>();
        assert_eq!(shares(Metric::Cpu), [0.40, 0.39, 0.38], "a share of the whole CPU");
        assert_eq!(shares(Metric::Memory)[0], 0.25, "4 of 16 GB");
        assert_eq!(shares(Metric::Gpu), [0.55]);
        assert_eq!(shares(Metric::Disk), [1.0, 0.25], "against the busiest, the whole disk being unknown");
    }

    #[test]
    fn without_a_process_on_the_gpu_there_is_no_gpu_group() {
        let view = view_of(crowded(), 3_400);
        assert!(view.consumers.iter().all(|c| c.metric != Metric::Gpu));
    }

    #[test]
    fn the_app_itself_and_the_idle_process_are_left_out_of_who_is_using_it() {
        let view = view_of(crowded(), 3_400);
        let cpu = users_of(&view, Metric::Cpu);
        assert!(!cpu.contains(&std::process::id()), "Show Task Manager in Reports is off");
        assert!(!cpu.contains(&0), "the idle process is left out");
        assert_eq!(cpu.len(), CONSUMERS, "the next busiest process takes the app's place");
    }

    #[test]
    fn the_app_itself_is_named_when_shown_in_reports() {
        // Hide Microsoft Services and Processes does not reach Summary.
        let mut settings = Settings::default();
        settings.show_self_in_reports = true;
        settings.hide_microsoft = true;
        let view = view_with(&settings, crowded(), 3_400);
        assert_eq!(users_of(&view, Metric::Cpu).first(), Some(&std::process::id()), "the busiest, so first");
    }

    #[test]
    fn a_tie_goes_to_the_process_with_more_memory() {
        let mut snap = crowded();
        snap.procs.push(ProcRow { pid: 200, name: "heavy.exe".into(), cpu: 40.0, mem: 9_000, ..Default::default() });
        assert_eq!(users_of(&view_of(snap, 3_400), Metric::Cpu), vec![200, 140, 139]);
    }

    #[test]
    fn before_the_first_sample_nobody_is_using_anything() {
        assert!(view_of(Snapshot::default(), 3_400).consumers.is_empty());
    }

    /// A card for `metric` at `pressure`, showing `value`.
    fn card(metric: Metric, pressure: Option<Pressure>, value: &str) -> Card {
        Card { metric, pressure, value: Some(value.into()), sub: Some(format!("{} line", metric.title())), ..Default::default() }
    }

    fn uses(metric: Metric, name: &str, figure: &str) -> Consumers {
        Consumers { metric, top: vec![Consumer { pid: 1, name: name.into(), figure: figure.into(), share: 0.5 }] }
    }

    #[test]
    fn a_percentage_turns_busy_at_60_and_saturated_at_90_and_memory_only_near_full() {
        for metric in [Metric::Cpu, Metric::Disk, Metric::Gpu] {
            assert_eq!([59.9, 60.0, 89.9, 90.0].map(|p| pressure(metric, p)), [Pressure::Calm, Pressure::Busy, Pressure::Busy, Pressure::Saturated], "{metric:?}");
        }
        assert_eq!([66.0, 80.0, 91.9, 92.0].map(|p| pressure(Metric::Memory, p)), [Pressure::Calm, Pressure::Busy, Pressure::Busy, Pressure::Saturated]);
    }

    #[test]
    fn a_calm_pc_says_so_with_the_band_line() {
        let (cpu, mem) = (card(Metric::Cpu, Some(Pressure::Calm), "5%"), card(Metric::Memory, Some(Pressure::Calm), "30%"));
        let v = verdict(false, &[&cpu, &mem], &[], "CPU 5.0% \u{b7} memory 30.0% \u{b7} 80 processes");
        assert_eq!(v.pressure, Some(Pressure::Calm));
        assert_eq!(v.headline, "Your PC is running smoothly");
        assert_eq!(v.reason, "CPU 5.0% \u{b7} memory 30.0% \u{b7} 80 processes");
    }

    #[test]
    fn the_worst_resource_makes_the_verdict_and_its_busiest_process_explains_it() {
        let cpu = card(Metric::Cpu, Some(Pressure::Busy), "72%");
        let mem = card(Metric::Memory, Some(Pressure::Saturated), "97%");
        let net = card(Metric::Network, None, "1 Mbps");
        let v = verdict(false, &[&cpu, &mem, &net], &[uses(Metric::Cpu, "rustc", "40.0%"), uses(Metric::Memory, "chrome", "12.0 GB")], "");
        assert_eq!(v.pressure, Some(Pressure::Saturated));
        assert_eq!(v.headline, "Your PC is under load: the memory is saturated");
        assert_eq!(v.reason, "Most memory goes to chrome (12.0 GB)");
    }

    #[test]
    fn on_a_tie_the_first_row_makes_the_verdict() {
        let cpu = card(Metric::Cpu, Some(Pressure::Busy), "72%");
        let disk = card(Metric::Disk, Some(Pressure::Busy), "40 MB/s");
        let v = verdict(false, &[&cpu, &disk], &[], "");
        assert_eq!(v.headline, "Your PC is busy: CPU at 72%");
        assert_eq!(v.reason, "CPU line", "no process to name: the row's own line");
    }

    #[test]
    fn without_a_reading_or_before_the_first_sample_there_is_no_verdict() {
        let net = card(Metric::Network, None, "1 Mbps");
        let v = verdict(false, &[&net], &[], "band");
        assert_eq!((v.pressure, v.headline.as_str()), (None, "Nothing to judge by yet"));
        let v = verdict(true, &[&net], &[], "band");
        assert_eq!((v.pressure, v.headline.as_str(), v.reason.as_str()), (None, "Waiting for the first sample", ""));
    }

    #[test]
    fn the_disk_pressure_is_the_busiest_disks_active_time_and_the_network_has_none() {
        let view = view_of(traffic(), 3_400);
        assert!(view.disk.pressure.is_some(), "the idle-time counter answered");
        assert_eq!(view.network.pressure, None);
        let failed = Snapshot { perf: PerfLive { unanswered: ["idle"].into_iter().collect(), ..traffic().perf }, ..traffic() };
        assert_eq!(view_of(failed, 3_400).disk.pressure, None, "no active time: nothing to judge by");
    }

    /// `sample()` with these performance counters failed.
    fn with_failed(counters: &[&'static str]) -> Snapshot {
        let s = sample();
        Snapshot { perf: PerfLive { unanswered: counters.iter().copied().collect(), ..s.perf.clone() }, ..s }
    }

    #[test]
    fn every_counter_answered_is_healthy() {
        let view = view_of(sample(), 3_400);
        assert_eq!(view.band.providers, ProviderState::Healthy);
        assert_eq!(view.band.headline, "Native providers healthy");
    }

    #[test]
    fn counters_a_healthy_pc_may_never_answer_keep_it_healthy() {
        let view = view_of(with_failed(&["perf", "compr", "pagefile"]), 3_400);
        assert_eq!(view.band.providers, ProviderState::Healthy);
        assert_eq!(view.cpu.sub_text(), GAP, "their own figures are still gaps");
    }

    #[test]
    fn some_failed_counters_are_degraded_and_their_figures_are_gaps() {
        // The speed counter failed: its stale 110% must not be applied.
        let view = view_of(with_failed(&["perf", "dread"]), 3_400);
        assert_eq!(view.band.providers, ProviderState::Degraded);
        assert_eq!(view.band.headline, "Native providers degraded");
        assert_eq!(view.cpu.sub_text(), GAP, "the speed whose counter failed is a gap, not a figure");
        assert!(!view.band.sub.contains("GHz"), "the band leaves the failed speed out: {}", view.band.sub);
        assert_eq!(view.cpu.value_text(), "15%", "figures from other sources are still shown");
    }

    #[test]
    fn no_counter_answered_is_unavailable() {
        let every: Vec<&'static str> = crate::perfdata::COUNTERS.iter().chain(crate::perfdata::OPTIONAL).copied().chain([PERF_INFO]).collect();
        let view = view_of(with_failed(&every), 3_400);
        assert_eq!(view.band.providers, ProviderState::Unavailable);
        assert_eq!(view.band.headline, "Native providers unavailable");
        assert_eq!(view.cpu.sub_text(), GAP);
    }

    #[test]
    fn the_status_bar_says_what_the_band_says() {
        let app = TaskApp::headless(Settings::default(), with_failed(&["dread"]));
        let [status, ..] = status_parts(false, ProviderState::of(&app.snap), 1, "", 1);
        assert_eq!(status, "Native providers degraded");
        assert_eq!(view_of(with_failed(&["dread"]), 3_400).band.headline, status);
    }

    #[test]
    fn the_cpu_footer_names_the_logical_processors_and_the_shared_speed() {
        let view = view_of(sample(), 3_400);
        assert_eq!(view.cpu_footer, "2 logical processors \u{b7} Speed 3.74 GHz");
    }

    #[test]
    fn without_a_speed_the_cpu_footer_shows_a_gap() {
        let view = view_of(sample(), 0);
        assert_eq!(view.cpu_footer, "2 logical processors \u{b7} Speed \u{2014}");
    }

    #[test]
    fn without_the_processor_clocks_the_card_and_footer_leave_the_speed_out() {
        use crate::availability::{Availability, SystemFacility};
        let view = view_as(&Settings::default(), sample(), 3_400, Availability::everything_without(&[SystemFacility::CpuClocks]));
        assert_eq!(view.cpu_footer, "2 logical processors");
        assert_eq!(view.cpu.sub_text(), "", "no dash where the speed would be");
    }

    /// `sample()` with 39 GB available, 12 GB cached and 2 GB of page file used.
    fn with_memory() -> Snapshot {
        let s = sample();
        Snapshot {
            mem_avail: 39 * GB,
            swap_total: 16 * GB,
            swap_used: 2 * GB,
            perf: PerfLive { cached: 12 * GB, ..s.perf.clone() },
            ..s
        }
    }

    #[test]
    fn the_memory_card_shows_available_cached_and_swap() {
        let view = view_of(with_memory(), 3_400);
        assert_eq!(view.memory_footer, "Available 39.0 GB \u{b7} Cached 12.0 GB \u{b7} Swap 2.0 GB");
    }

    #[test]
    fn swap_is_a_gap_when_no_source_read_the_page_file() {
        // sysinfo saw no page file and the page-file counter failed.
        let failed = Snapshot { swap_total: 0, swap_used: 0, perf: PerfLive { unanswered: ["pagefile"].into_iter().collect(), ..with_memory().perf }, ..with_memory() };
        let view = view_of(failed, 3_400);
        assert_eq!(view.memory_footer, "Available 39.0 GB \u{b7} Cached 12.0 GB \u{b7} Swap \u{2014}", "an unreadable page file is not 0 B");
    }

    #[test]
    fn swap_read_by_sysinfo_is_shown_when_only_the_page_file_counter_failed() {
        let failed = Snapshot { perf: PerfLive { unanswered: ["pagefile"].into_iter().collect(), ..with_memory().perf }, ..with_memory() };
        let view = view_of(failed, 3_400);
        assert_eq!(view.memory_footer, "Available 39.0 GB \u{b7} Cached 12.0 GB \u{b7} Swap 2.0 GB", "sysinfo read 2 GB of page file in use");
    }

    #[test]
    fn a_failed_performance_info_call_is_degraded_and_cached_is_a_gap() {
        let failed = Snapshot { perf: PerfLive { unanswered: [crate::perfdata::PERF_INFO].into_iter().collect(), ..with_memory().perf }, ..with_memory() };
        let view = view_of(failed, 3_400);
        assert_eq!(view.band.providers, ProviderState::Degraded, "healthy only when every source answered");
        assert_eq!(view.band.headline, "Native providers degraded");
        assert_eq!(view.memory_footer, "Available 39.0 GB \u{b7} Cached \u{2014} \u{b7} Swap 2.0 GB");
    }

    #[test]
    fn a_failed_disk_read_is_a_gap_in_the_disk_graph_not_zero() {
        let (mut app, feed) = TaskApp::fed(Settings::default(), Snapshot::default());
        let mut failed = traffic();
        failed.seq = 2;
        failed.perf.unanswered = ["dwrite"].into_iter().collect();
        for snap in [traffic(), failed] {
            feed.send(snap).expect("sent");
            app.pull_samples();
        }
        let history = app.summary_view().disk.history.clone();
        assert_eq!(history.len(), 2, "one point per sample");
        assert_eq!(history[0], (10.0 * MIB) as f32);
        assert!(history[1].is_nan(), "the failed sample is a gap, not 0 or a partial sum: {history:?}");
    }

    #[test]
    fn who_is_using_it_follows_show_task_manager_in_reports_at_once() {
        let mut app = TaskApp::headless(Settings::default(), crowded());
        app.rebuild_summary();
        assert!(!users_of(app.summary_view(), Metric::Cpu).contains(&std::process::id()));
        app.settings.show_self_in_reports = true;
        assert_eq!(users_of(app.summary_view(), Metric::Cpu).first(), Some(&std::process::id()), "rebuilt without waiting for a new sample");
    }
}
