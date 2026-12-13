//! The panels' views, live and replayed, built from their cells and series.

use super::*;

/// A panel's overall value: engines as their busiest (as Task Manager),
/// the rest as their average.
fn overall(slot: Slot, values: &[f32]) -> f32 {
    if slot.is_engines() {
        busiest(values.iter().copied())
    } else {
        average(values)
    }
}

/// A panel from its named cells and its series (the clock and
/// temperature already left out where not read), live or replayed: its
/// value, what it covers beside the title (`gpu`, the GPU's name) and its
/// note, by one rule per slot. A Neural Engine without cells says there
/// is no NPU; another panel without cells is empty.
fn panel_view(slot: Slot, cells: Vec<(String, f32)>, series: Vec<Series>, gpu: &str) -> PanelView {
    if cells.is_empty() {
        return if slot == Slot::NeuralEngine { no_npu_view() } else { empty(slot) };
    }
    let (names, values): (Vec<String>, Vec<f32>) = cells.into_iter().unzip();
    let drawn = |line| series.iter().any(|s| s.line == line);
    let (sub, note) = match slot {
        Slot::PerformanceCores | Slot::EfficiencyCores => (cores_sub(values.len()), cores_note(drawn(Line::Dashed), drawn(Line::Third))),
        Slot::GpuCores => (if gpu.is_empty() { "GPU".to_owned() } else { gpu.to_owned() }, gpu_note(values.len(), drawn(Line::Dashed), drawn(Line::Third))),
        Slot::MediaEngine => (media_sub(&names), tr(MEDIA_NOTE).to_owned()),
        Slot::NeuralEngine => (names.join(", "), tr(NPU_NOTE).to_owned()),
        Slot::Thermals | Slot::Memory => (String::new(), String::new()),
    };
    PanelView { slot, value: format!("{:.1}%", overall(slot, &values)), series, cells: values, names, sub, note }
}

/// The NPUs' values as a trace records them, one per NPU: load %, engine
/// clock in GHz and temperature in °C (0 where not reported).
pub fn npu_series(npus: &[NpuSample]) -> [Vec<f32>; 3] {
    let of = |f: fn(&NpuSample) -> Option<f64>| npus.iter().map(|n| f(n).unwrap_or(0.0) as f32).collect::<Vec<f32>>();
    [of(|n| n.utilization_percent.map(|v| v.clamp(0.0, 100.0))), of(|n| n.engine_hz.map(|hz| hz / 1e9)), of(|n| n.temperature_c)]
}

/// The Neural Engine panel of a machine without an NPU: empty, saying so.
fn no_npu_view() -> PanelView {
    PanelView { sub: NO_NPU.into(), value: tr(UNAVAILABLE).into(), note: tr(NO_NPU_NOTE).into(), ..empty(Slot::NeuralEngine) }
}

/// The hardware line's live counts: performance and efficiency cores.
pub fn live_counts(history: &LiveHistory, s: &Snapshot) -> (usize, usize) {
    let n = s.cpu_per_core.len();
    let efficiency = history.topology().efficiency_count(n);
    (n - efficiency, efficiency)
}

/// The panels live: the cores (divided into Performance and Efficiency
/// cores on a hybrid processor) and Memory from the app's sample and the
/// last minute, the GPU's engines, the NPUs and the temperatures (in °F
/// when `fahrenheit`) as last taken; the others empty until their data
/// comes. A clock or temperature the sensors never gave is left out.
pub fn live_panels(history: &LiveHistory, s: &Snapshot, fahrenheit: bool) -> Vec<PanelView> {
    let e = history.extras;
    let temp = |read: bool, v: &VecDeque<f32>| read.then(|| temp_series(list(v)));
    let cores = |slot, load: &VecDeque<f32>, clock: &VecDeque<f32>, cells: Vec<f32>, names: Vec<String>| {
        let series = [Some(load_series(list(load))), Some(clock_series(list(clock))), temp(e.cpu_temp_c.is_some(), &history.cpu_temp_c)];
        panel_view(slot, names.into_iter().zip(cells).collect(), series.into_iter().flatten().collect(), "")
    };
    let split = split_cores(history.topology(), s);
    let efficiency = split.as_ref().map_or(0, |[_, e]| e.load.len());
    slots(efficiency)
        .into_iter()
        .map(|slot| match (slot, &split) {
            // Every core one class: the value is the CPU's total, as the sample has it.
            (Slot::PerformanceCores, None) => PanelView {
                value: format!("{:.1}%", s.cpu_total),
                ..cores(slot, &history.load, &history.clock_ghz, s.cpu_per_core.clone(), core_names(s.cpu_per_core.len()))
            },
            (Slot::PerformanceCores, Some([p, _])) => cores(slot, &history.load, &history.clock_ghz, p.load.clone(), p.names.clone()),
            (Slot::EfficiencyCores, Some([_, ef])) => cores(slot, &history.efficiency_load, &history.efficiency_clock_ghz, ef.load.clone(), ef.names.clone()),
            (Slot::Memory, _) => memory_view(list(&history.memory), s.mem_used, s.mem_total),
            (Slot::GpuCores, _) => match &history.engines {
                Some(engines) => {
                    let clock = e.gpu_clock_ghz.is_some().then(|| clock_series(list(&history.gpu_clock_ghz)));
                    let series = [Some(load_series(list(&history.gpu))), clock, temp(e.gpu_temp_c.is_some(), &history.gpu_temp_c)];
                    panel_view(slot, engines.cells.clone(), series.into_iter().flatten().collect(), &engines.adapter)
                }
                None => empty(slot),
            },
            (Slot::MediaEngine, _) => match &history.engines {
                Some(engines) => panel_view(slot, engines.video(), vec![load_series(list(&history.media))], ""),
                None => empty(slot),
            },
            (Slot::NeuralEngine, _) => match &history.npus {
                Some(npus) => {
                    let (clock, read_temp) = (npus.iter().any(|n| n.engine_hz.is_some()), npus.iter().any(|n| n.temperature_c.is_some()));
                    let series = [Some(load_series(list(&history.npu_load))), clock.then(|| clock_series(list(&history.npu_clock_ghz))), temp(read_temp, &history.npu_temp_c)];
                    let [load, ..] = npu_series(npus);
                    panel_view(slot, npus.iter().map(|n| n.name.clone()).zip(load).collect(), series.into_iter().flatten().collect(), "")
                }
                None => empty(slot),
            },
            (Slot::Thermals, _) => match &history.sensors {
                Some(sensors) => {
                    let (names, celsius): (Vec<String>, Vec<f32>) = sensors.iter().map(|s| (s.name.clone(), s.celsius)).unzip();
                    thermals::panel(&names, &celsius, list(&history.hottest_c), fahrenheit)
                }
                None => empty(slot),
            },
            (Slot::EfficiencyCores, None) => empty(slot),
        })
        .collect()
}

/// The panels at `at_ms` of a replay, from the trace alone (its cells, not
/// this PC's): each chart runs from 00:00 to the position; temperatures in
/// °F when `fahrenheit`. A clock or temperature recorded as 0 throughout
/// was never read: it is left out, not drawn at 0 (the load always stays).
pub fn replay_panels(replay: &Replay, at_ms: u64, fahrenheit: bool) -> Vec<PanelView> {
    let trace = replay.trace();
    let now = replay.sample_at(at_ms).t_ms;
    let upto: Vec<_> = trace.samples.iter().take_while(|s| s.t_ms <= now).collect();
    let (_, efficiency, _) = header_counts(&trace.header);
    let total = trace.header.memory_total_bytes;
    let cells_now = replay.cells_at(at_ms);
    slots(efficiency)
        .into_iter()
        .map(|slot| {
            if slot == Slot::Memory {
                let history = upto.iter().map(|s| percent(s.memory_used_bytes, total)).collect();
                return memory_view(history, upto.last().map_or(0, |s| s.memory_used_bytes), total);
            }
            if slot == Slot::Thermals {
                return thermals::replay_panel(replay, at_ms, fahrenheit).unwrap_or_else(|| empty(slot));
            }
            let Some(index) = trace.header.panels.iter().position(|h| Some(h.panel) == slot.panel()) else {
                return empty(slot);
            };
            // Every series over the cells, sample by sample.
            let series_count = upto.last().map_or(0, |s| s.panels.get(index).map_or(0, |p| p.series.len()));
            let series = (0..series_count.min(3))
                .map(|k| {
                    let values: Vec<f32> = upto.iter().map(|s| s.panels.get(index).and_then(|p| p.series.get(k)).map_or(0.0, |v| overall(slot, v))).collect();
                    match k {
                        0 => load_series(values),
                        1 => clock_series(values),
                        _ => temp_series(values),
                    }
                })
                .enumerate()
                .filter(|(k, s)| *k == 0 || s.values.iter().any(|&v| v != 0.0))
                .map(|(_, s)| s)
                .collect();
            let cells = cells_now.get(index).map(|(_, c)| c.clone()).unwrap_or_default();
            panel_view(slot, cells, series, &trace.header.gpu)
        })
        .collect()
}

/// The pressure stall figures (Linux) of the sample nearest `at_ms`, as the
/// REPLAY card shows them; `None` when that sample holds none (a trace from
/// Windows or macOS, or one written before they were kept).
pub fn replay_pressure(replay: &Replay, at_ms: u64) -> Option<String> {
    let figures = &replay.sample_at(at_ms).figures;
    let read: Vec<String> = figures.pressures().iter().filter_map(|(name, v)| v.map(|v| format!("{name} {v:.1}%"))).collect();
    // The figures' names are the kernel's (pressure stall information): they stay English.
    (!read.is_empty()).then(|| tf("flightRecorder.page.pressure", &[("figures", &read.join(" \u{b7} "))]))
}

/// A panel with no data yet.
fn empty(slot: Slot) -> PanelView {
    PanelView { slot, value: NO_VALUE.into(), series: Vec::new(), cells: Vec::new(), names: Vec::new(), sub: String::new(), note: String::new() }
}

/// The Memory panel: used of total, its percent over time, one cell.
fn memory_view(history: Vec<f32>, used: u64, total: u64) -> PanelView {
    PanelView {
        slot: Slot::Memory,
        value: tf("flightRecorder.panels.memoryValue", &[("used", &fmt_bytes(used)), ("total", &fmt_bytes(total))]),
        series: vec![load_series(history)],
        cells: vec![percent(used, total)],
        names: vec![tr("flightRecorder.panels.memoryInUse").into()],
        sub: fmt_bytes(total),
        note: tr(MEMORY_NOTE).into(),
    }
}

/// The solid series: a load in percent.
fn load_series(values: Vec<f32>) -> Series {
    Series { line: Line::Solid, values, max: 100.0 }
}

/// The dashed series: a clock, drawn against a fifth above its peak.
fn clock_series(values: Vec<f32>) -> Series {
    let max = values.iter().copied().fold(0.0f32, f32::max).max(0.1) * 1.2;
    Series { line: Line::Dashed, values, max }
}

/// The third series: a temperature in °C, drawn against 100.
fn temp_series(values: Vec<f32>) -> Series {
    Series { line: Line::Third, values, max: 100.0 }
}
