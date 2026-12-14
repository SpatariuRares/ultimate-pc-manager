use super::super::trace::{PanelHeader, PanelSample, Sample, Trace};
use super::*;

#[test]
fn the_texts_that_name_the_system_are_the_running_systems_own() {
    let engines = tr(EXPLANATION).strip_prefix("Record captures every series on this page while you work elsewhere in the app. CPU cores are shown individually; GPU, Neural Engine, and Media Engine grids show the hardware engines ");
    #[cfg(windows)]
    {
        assert_eq!(engines, Some("Windows reports."), "as it was");
        assert_eq!(tr(NPU_NOTE), "One cell per NPU DXCore reports. Dashed: engine clock. Dotted: NPU temperature, where reported.", "as it was");
        assert_eq!(tr(NO_NPU_NOTE), "No NPU adapter reported by DXCore: the panel stays empty, not at 0%.", "as it was");
        assert_eq!(tr(SAVE_HINT), "Stop opens Windows' Save dialog on a dated name. Cancel it and the trace waits here as unsaved.", "as it was");
        assert_eq!(gpu_note(14, false, false), "All 14 engines Windows reports.", "as it was");
        assert_eq!(gpu_note(1, false, false), "The 1 engine Windows reports.", "as it was");
    }
    #[cfg(target_os = "macos")]
    {
        assert_eq!(engines, Some("macOS reports."), "as it was");
        assert_eq!(tr(NPU_NOTE), "One cell per NPU the system reports. Dashed: engine clock. Dotted: NPU temperature, where reported.", "as it was");
        assert_eq!(tr(NO_NPU_NOTE), "macOS reports no Neural Engine load without root: the panel stays empty, not at 0%.", "as it was");
        assert_eq!(tr(SAVE_HINT), "Stop opens the Save panel on a dated name. Cancel it and the trace waits here as unsaved.", "as it was");
        assert_eq!(gpu_note(14, false, false), "All 14 engines macOS reports.");
    }
    #[cfg(target_os = "linux")]
    {
        assert_eq!(engines, Some("the system reports."));
        assert_eq!(tr(NPU_NOTE), "One cell per NPU the system reports. Dashed: engine clock. Dotted: NPU temperature, where reported.");
        assert_eq!(tr(NO_NPU_NOTE), "No NPU reported by the system: the panel stays empty, not at 0%.");
        assert_eq!(tr(SAVE_HINT), "Stop opens the Save dialog on a dated name. Cancel it and the trace waits here as unsaved.");
        assert_eq!(gpu_note(14, false, false), "All 14 engines the system reports.");
    }
}
use crate::cpu_topology::CoreTopology;
use crate::sensors::npu::NpuSample;

#[test]
fn the_recordings_limit_line_names_the_samples_and_the_hours_at_one_second() {
    assert_eq!(limit_line(14_400), "14,400 samples (4 hours at 1 s)");
    assert_eq!(limit_line(3_600), "3,600 samples (1 hour at 1 s)");
    assert_eq!(limit_line(900), "900 samples (0.25 hours at 1 s)");
}

#[test]
fn the_hardware_line_counts_cores_and_gpu_engines() {
    assert_eq!(hardware_line(12, 0, 14), "12 performance cores  \u{2022}  0 efficiency cores  \u{2022}  14 GPU engines");
}

fn header(machine: &str, panels: &[(Panel, usize)]) -> Header {
    let mut h = Header::new(machine, 0, 1000, 100, 0);
    h.panels = panels.iter().map(|&(panel, n)| PanelHeader { panel, cells: (0..n).map(|i| format!("c{i}")).collect() }).collect();
    h
}

#[test]
fn the_heading_is_this_machine_live_and_the_traces_machine_in_a_replay() {
    assert_eq!(machine_heading(None), "This machine");
    let named = Replay::new(Trace::new(header("RARES-PC", &[])));
    assert_eq!(machine_heading(Some(&named)), "RARES-PC");
    let nameless = Replay::new(Trace::new(header("  ", &[])));
    assert_eq!(machine_heading(Some(&nameless)), "Unknown machine");
}

#[test]
fn a_traces_counts_come_from_its_header() {
    let h = header("PC", &[(Panel::PerformanceCores, 8), (Panel::EfficiencyCores, 4), (Panel::GpuCores, 14)]);
    assert_eq!(header_counts(&h), (8, 4, 14));
    assert_eq!(header_counts(&header("PC", &[(Panel::PerformanceCores, 12)])), (12, 0, 0));
}

#[test]
fn the_mode_card_says_live_recording_or_replay() {
    assert_eq!(Mode::of(false, false).word(), "LIVE");
    assert_eq!(Mode::of(true, false).word(), "RECORDING");
    assert_eq!(Mode::of(false, true).word(), "REPLAY");
}

#[test]
fn the_live_indicator_shows_unless_a_trace_is_replayed() {
    assert!(Mode::Live.is_live());
    assert!(Mode::Recording.is_live(), "a recording shows live data");
    assert!(!Mode::Replay.is_live());
}

#[test]
fn the_grid_is_six_panels_in_order() {
    let titles: Vec<&str> = slots(0).into_iter().map(Slot::title).collect();
    assert_eq!(titles, ["Performance cores", "GPU cores", "Neural Engine", "Media Engine", "Thermals", "Memory"]);
}

#[test]
fn efficiency_cores_show_only_on_a_hybrid_processor() {
    let titles: Vec<&str> = slots(4).into_iter().map(Slot::title).collect();
    assert_eq!(titles, ["Performance cores", "Efficiency cores", "GPU cores", "Neural Engine", "Media Engine", "Thermals", "Memory"]);
}

const GB: u64 = 1024 * 1024 * 1024;

/// A sample of this PC: two cores, 2.0 and 4.0 GHz, 16 of 64 GB in use.
fn snapshot(load: f32) -> Snapshot {
    Snapshot { cpu_total: load, cpu_per_core: vec![load, load / 2.0], cpu_freqs: vec![2000, 4000], mem_total: 64 * GB, mem_used: 16 * GB, ..Default::default() }
}

fn view(panels: &[PanelView], slot: Slot) -> &PanelView {
    panels.iter().find(|p| p.slot == slot).expect("the panel")
}

#[test]
fn live_performance_cores_show_a_cell_per_logical_core_load_and_clock() {
    let mut history = LiveHistory::default();
    history.push(&snapshot(10.0));
    history.push(&snapshot(30.0));
    let panels = live_panels(&history, &snapshot(30.0), false);
    let cores = view(&panels, Slot::PerformanceCores);
    assert_eq!(cores.value, "30.0%");
    assert_eq!(cores.cells, [30.0, 15.0]);
    assert_eq!(cores.names, ["CPU 0", "CPU 1"], "named as a trace names them");
    assert_eq!(cores.series[0], Series { line: Line::Solid, values: vec![10.0, 30.0], max: 100.0 });
    assert_eq!(cores.series[1].line, Line::Dashed);
    assert_eq!(cores.series[1].values, [3.0, 3.0], "the average clock, GHz");
    assert_eq!(cores.series.len(), 2, "no temperature yet");
}

#[test]
fn live_memory_shows_used_of_total() {
    let mut history = LiveHistory::default();
    history.push(&snapshot(10.0));
    let panels = live_panels(&history, &snapshot(10.0), false);
    let memory = view(&panels, Slot::Memory);
    assert_eq!(memory.value, "16.0 GB of 64.0 GB");
    assert_eq!(memory.series, [Series { line: Line::Solid, values: vec![25.0], max: 100.0 }]);
    assert_eq!(memory.cells, [25.0]);
}

#[test]
fn panels_with_data_say_what_they_show_under_and_beside_the_title() {
    let panels = live_panels(&LiveHistory::default(), &snapshot(10.0), false);
    let cores = view(&panels, Slot::PerformanceCores);
    assert_eq!(cores.sub, "2 logical processors");
    assert_eq!(cores.note, "One cell per logical core, brighter = busier. Dashed: effective clock. No CPU temperature sensor read here.");
    let memory = view(&panels, Slot::Memory);
    assert_eq!(memory.sub, "64.0 GB");
    assert_eq!(memory.note, "In use as a share of installed memory.");
    let gpu = view(&panels, Slot::GpuCores);
    assert_eq!((gpu.sub.as_str(), gpu.note.as_str()), ("", ""), "an empty panel says nothing yet");
    let replay = replay_panels(&Replay::new(three_core_trace()), 0, false);
    assert_eq!(view(&replay, Slot::PerformanceCores).sub, "3 logical processors", "the trace's cores");
    assert_eq!(view(&replay, Slot::Memory).sub, "8.0 GB");
}

#[test]
fn the_other_panels_are_there_but_empty_for_now() {
    let panels = live_panels(&LiveHistory::default(), &snapshot(10.0), false);
    assert_eq!(panels.iter().map(|p| p.slot).collect::<Vec<_>>(), slots(0));
    for slot in [Slot::GpuCores, Slot::NeuralEngine, Slot::MediaEngine, Slot::Thermals] {
        let p = view(&panels, slot);
        assert_eq!(p.value, "\u{2013}");
        assert!(p.series.is_empty() && p.cells.is_empty(), "{slot:?} has no data yet");
    }
}

/// An RTX 4080 (luid 1) with its 14 engines as Windows reports them,
/// beside a smaller adapter (luid 2) with more engine counters.
fn two_adapters() -> (Vec<GpuLive>, Vec<GpuInfo>) {
    let names = ["3D", "Legacy overlay", "Video decode", "Copy 1", "Copy 2", "Security", "Video encode 1", "Video encode 2", "Ofa 0", "Vr", "Copy 3", "Copy 4", "Copy 5", "Copy 6"];
    let cells = names.iter().enumerate().map(|(i, n)| (n.to_string(), if i == 0 { 45.0 } else if i == 2 { 12.0 } else { 0.0 })).collect();
    let big = GpuLive { luid: 1, cells, ..Default::default() };
    let small = GpuLive { luid: 2, cells: (0..16).map(|i| (format!("3D {i}"), 1.0)).collect(), ..Default::default() };
    let infos = vec![
        GpuInfo { luid: 2, name: "Integrated graphics".into(), dedicated: 512 << 20, ..Default::default() },
        GpuInfo { luid: 1, name: "NVIDIA GeForce RTX 4080".into(), dedicated: 16 << 30, ..Default::default() },
    ];
    (vec![small, big], infos)
}

#[test]
fn the_gpu_shown_is_the_adapter_with_the_most_dedicated_memory() {
    let (live, infos) = two_adapters();
    let engines = engines_of(&live, &infos).expect("a GPU");
    assert_eq!(engines.adapter, "NVIDIA GeForce RTX 4080");
    assert_eq!(engines.cells.len(), 14, "every engine Windows reports");
    assert!(engines_of(&[], &infos).is_none(), "no GPU counters, no engines");
    let unknown = engines_of(&live[1..], &[]).expect("an adapter DXGI does not list");
    assert_eq!(unknown.adapter, "GPU");
}

#[test]
fn the_video_engines_are_the_decode_and_encode_ones() {
    let (live, infos) = two_adapters();
    let video = engines_of(&live, &infos).unwrap().video();
    let names: Vec<&str> = video.iter().map(|c| c.0.as_str()).collect();
    assert_eq!(names, ["Video decode", "Video encode 1", "Video encode 2"]);
    assert_eq!(media_sub(&video.iter().map(|c| c.0.clone()).collect::<Vec<_>>()), "Video decode, video encode \u{d7}2");
}

#[test]
fn live_gpu_cores_show_a_cell_per_engine_and_the_busiest_as_value() {
    let (live, infos) = two_adapters();
    let mut history = LiveHistory::default();
    history.push_engines(engines_of(&live, &infos));
    let panels = live_panels(&history, &snapshot(10.0), false);
    let gpu = view(&panels, Slot::GpuCores);
    assert_eq!(gpu.cells.len(), 14);
    assert_eq!(gpu.names[2], "Video decode");
    assert_eq!(gpu.cells[0], 45.0);
    assert_eq!(gpu.value, "45.0%", "the busiest engine, as Task Manager");
    assert_eq!(gpu.series, [Series { line: Line::Solid, values: vec![45.0], max: 100.0 }]);
    assert_eq!(gpu.sub, "NVIDIA GeForce RTX 4080");
    assert_eq!(gpu.note, format!("All 14 engines {} reports.", tr(SYSTEM_WORDS.gpu_engines_by)), "no clock or temperature read: not named");
    let media = view(&panels, Slot::MediaEngine);
    assert_eq!(media.names, ["Video decode", "Video encode 1", "Video encode 2"]);
    assert_eq!(media.cells, [12.0, 0.0, 0.0]);
    assert_eq!(media.value, "12.0%");
    assert_eq!(media.series[0].values, [12.0]);
    assert_eq!(media.sub, "Video decode, video encode \u{d7}2");
    assert_eq!(media.note, "The video engines, also counted among the GPU engines.");
}

/// A sensor frame: the CPU at `cpu` °C, the RTX 4080 at 2.5 GHz and 47 °C.
fn sensor_frame(seq: u64, cpu: Option<f64>) -> crate::sensors::Frame {
    use crate::sensors::model::{Device, Group, Reading, Unit};
    let at = std::time::Instant::now();
    let (c, g) = (Device::cpu("Ryzen 7"), Device::gpu("rtx", "NVIDIA GeForce RTX 4080"));
    let readings = vec![
        Reading::measure("cpu.package.temperature_c", c, Group::Temperatures, "Package", Unit::Celsius, "test", at).with(cpu, "not read"),
        Reading::measure("gpu.rtx.temperature.gpu_c", g.clone(), Group::Temperatures, "GPU Temperature", Unit::Celsius, "test", at).with(Some(47.0), ""),
        Reading::measure("gpu.rtx.clock.graphics_hz", g, Group::Clocks, "Graphics Clock", Unit::Hz, "test", at).with(Some(2.5e9), ""),
    ];
    crate::sensors::Frame::build(seq, &[readings], Vec::new())
}

#[test]
fn live_gpu_cores_draw_the_gpu_clock_and_temperature_where_the_sensors_give_them() {
    let (live, infos) = two_adapters();
    let mut history = LiveHistory::default();
    history.push_engines(engines_of(&live, &infos));
    history.push_sensors(Some(&sensor_frame(1, Some(60.0))));
    history.push_sensors(Some(&sensor_frame(1, Some(60.0))));
    let panels = live_panels(&history, &snapshot(10.0), false);
    let gpu = view(&panels, Slot::GpuCores);
    assert_eq!(gpu.series.iter().map(|s| s.line).collect::<Vec<_>>(), [Line::Solid, Line::Dashed, Line::Third]);
    assert_eq!(gpu.series[1].values, [2.5, 2.5], "the GPU clock, GHz");
    assert_eq!(gpu.series[2].values, [47.0, 47.0], "the GPU temperature");
    assert_eq!(gpu.note, format!("All 14 engines {} reports. Dashed: GPU clock. Dotted: GPU temperature.", tr(SYSTEM_WORDS.gpu_engines_by)), "the prototype's note");
    let cores = view(&panels, Slot::PerformanceCores);
    assert_eq!(cores.series[2], Series { line: Line::Third, values: vec![60.0, 60.0], max: 100.0 }, "the CPU temperature, dotted");
    assert_eq!(cores.note, "One cell per logical core, brighter = busier. Dashed: effective clock. Dotted: CPU temperature.");
}

#[test]
fn without_a_cpu_temperature_the_cores_say_so_and_draw_none() {
    let mut history = LiveHistory::default();
    history.push(&snapshot(10.0));
    history.push_sensors(Some(&sensor_frame(1, None)));
    let cores = view(&live_panels(&history, &snapshot(10.0), false), Slot::PerformanceCores).clone();
    assert!(cores.series.iter().all(|s| s.line != Line::Third));
    assert!(cores.note.ends_with("No CPU temperature sensor read here."));
}

#[test]
fn a_replay_draws_the_recorded_clock_and_temperature_and_leaves_out_one_never_read() {
    let mut trace = three_core_trace();
    trace.header.gpu = "NVIDIA GeForce RTX 4080".into();
    trace.header.panels.push(PanelHeader { panel: Panel::GpuCores, cells: vec!["3D".into()] });
    for s in &mut trace.samples {
        // Load, then a clock never read (0), then the temperature.
        s.panels[0].series = vec![s.panels[0].series[0].clone(), vec![0.0; 3], vec![55.0; 3]];
        s.panels.push(PanelSample { panel: Panel::GpuCores, series: vec![vec![30.0], vec![2.5], vec![47.0]] });
    }
    let panels = replay_panels(&Replay::new(trace), 2000, false);
    let cores = view(&panels, Slot::PerformanceCores);
    assert_eq!(cores.series.iter().map(|s| s.line).collect::<Vec<_>>(), [Line::Solid, Line::Third], "the temperature stays dotted");
    assert_eq!(cores.note, "One cell per logical core, brighter = busier. Dotted: CPU temperature.");
    let gpu = view(&panels, Slot::GpuCores);
    assert_eq!(gpu.series[1].values, [2.5, 2.5, 2.5]);
    assert_eq!(gpu.note, format!("The 1 engine {} reports. Dashed: GPU clock. Dotted: GPU temperature.", tr(SYSTEM_WORDS.gpu_engines_by)));
}

#[test]
fn a_replay_shows_the_traces_temperatures_in_its_thermals_panel() {
    let mut trace = three_core_trace();
    trace.header.panels.push(PanelHeader { panel: Panel::Thermals, cells: vec!["CPU".into()] });
    for s in &mut trace.samples {
        s.panels.push(PanelSample { panel: Panel::Thermals, series: vec![vec![61.0]] });
    }
    let panels = replay_panels(&Replay::new(trace), 0, true);
    assert_eq!(view(&panels, Slot::Thermals).value, "141.8 \u{00b0}F");
    assert_eq!(view(&replay_panels(&Replay::new(three_core_trace()), 0, false), Slot::Thermals).value, "\u{2013}", "none recorded");
}

#[test]
fn a_gpu_without_video_engines_leaves_media_engine_empty() {
    let mut history = LiveHistory::default();
    history.push_engines(Some(Engines { adapter: "GPU".into(), cells: vec![("3D".into(), 5.0)] }));
    let panels = live_panels(&history, &snapshot(10.0), false);
    assert_eq!(view(&panels, Slot::GpuCores).cells, [5.0]);
    assert_eq!(view(&panels, Slot::MediaEngine).value, "\u{2013}");
}

fn npu(name: &str, load: f64, ghz: Option<f64>, temp: Option<f64>) -> NpuSample {
    NpuSample { name: name.into(), utilization_percent: Some(load), engine_hz: ghz.map(|g| g * 1e9), temperature_c: temp, ..Default::default() }
}

#[test]
fn the_neural_engine_says_no_npu_in_this_pc_instead_of_an_empty_panel() {
    let mut history = LiveHistory::default();
    assert_eq!(view(&live_panels(&history, &snapshot(1.0), false), Slot::NeuralEngine).value, "\u{2013}", "the sensors have not answered yet");
    history.push_npus(Vec::new());
    let panels = live_panels(&history, &snapshot(1.0), false);
    let neural = view(&panels, Slot::NeuralEngine);
    assert_eq!(neural.sub, "No NPU in this PC");
    assert_eq!(neural.value, "Unavailable");
    assert_eq!(neural.note, tr(NO_NPU_NOTE), "the running system's words");
    assert!(neural.series.is_empty() && neural.cells.is_empty(), "empty, not at 0%");
}

#[test]
fn the_neural_engine_shows_each_npus_activity_clock_and_temperature() {
    let mut history = LiveHistory::default();
    history.push_npus(vec![npu("Intel(R) AI Boost", 20.0, Some(1.4), Some(48.0))]);
    history.push_npus(vec![npu("Intel(R) AI Boost", 60.0, Some(1.4), Some(50.0))]);
    let panels = live_panels(&history, &snapshot(1.0), false);
    let neural = view(&panels, Slot::NeuralEngine);
    assert_eq!(neural.sub, "Intel(R) AI Boost");
    assert_eq!(neural.value, "60.0%");
    assert_eq!(neural.cells, [60.0]);
    assert_eq!(neural.names, ["Intel(R) AI Boost"]);
    assert_eq!(neural.note, tr(NPU_NOTE));
    assert_eq!(neural.series[0], Series { line: Line::Solid, values: vec![20.0, 60.0], max: 100.0 });
    assert_eq!((neural.series[1].line, neural.series[1].values.clone()), (Line::Dashed, vec![1.4, 1.4]), "the engine clock, GHz");
    assert_eq!(neural.series[2], Series { line: Line::Third, values: vec![48.0, 50.0], max: 100.0 });
}

#[test]
fn an_npu_without_clock_or_temperature_draws_only_its_load() {
    let mut history = LiveHistory::default();
    history.push_npus(vec![npu("NPU", 10.0, None, None)]);
    let neural = view(&live_panels(&history, &snapshot(1.0), false), Slot::NeuralEngine).clone();
    assert_eq!(neural.series.len(), 1);
}

#[test]
fn a_replay_shows_the_traces_npu_even_on_a_pc_without_one() {
    let mut trace = three_core_trace();
    trace.header.panels.push(PanelHeader { panel: Panel::NeuralEngine, cells: vec!["Intel(R) AI Boost".into()] });
    for (i, s) in trace.samples.iter_mut().enumerate() {
        s.panels.push(PanelSample { panel: Panel::NeuralEngine, series: vec![vec![10.0 * i as f32], vec![1.4], vec![45.0]] });
    }
    let panels = replay_panels(&Replay::new(trace), 2000, false);
    let neural = view(&panels, Slot::NeuralEngine);
    assert_eq!(neural.cells, [20.0]);
    assert_eq!(neural.names, ["Intel(R) AI Boost"]);
    assert_eq!((neural.sub.as_str(), neural.value.as_str(), neural.note.as_str()), ("Intel(R) AI Boost", "20.0%", tr(NPU_NOTE)));
    assert_eq!(neural.series[0].values, [0.0, 10.0, 20.0]);
    assert_eq!(neural.series[2].values, [45.0, 45.0, 45.0]);
}

#[test]
fn a_replayed_npu_without_clock_or_temperature_draws_only_its_load() {
    let mut trace = three_core_trace();
    trace.header.panels.push(PanelHeader { panel: Panel::NeuralEngine, cells: vec!["NPU".into()] });
    for s in &mut trace.samples {
        s.panels.push(PanelSample { panel: Panel::NeuralEngine, series: vec![vec![5.0], vec![0.0], vec![0.0]] });
    }
    let panels = replay_panels(&Replay::new(trace), 2000, false);
    assert_eq!(view(&panels, Slot::NeuralEngine).series.len(), 1, "never reported: absent, not a line at 0");
}

#[test]
fn a_replay_of_a_pc_without_an_npu_says_so() {
    let mut trace = three_core_trace();
    trace.header.panels.push(PanelHeader { panel: Panel::NeuralEngine, cells: vec![] });
    for s in &mut trace.samples {
        s.panels.push(PanelSample { panel: Panel::NeuralEngine, series: vec![vec![]] });
    }
    let panels = replay_panels(&Replay::new(trace), 0, false);
    let neural = view(&panels, Slot::NeuralEngine);
    assert_eq!((neural.sub.as_str(), neural.value.as_str()), ("No NPU in this PC", "Unavailable"));
    assert!(neural.series.is_empty());
}

/// A hybrid sample: CPU 0 and 1 performance cores at 40 and 20 %, 4.0
/// GHz; CPU 2 an efficiency core at 90 %, 2.0 GHz.
fn hybrid_sample() -> Snapshot {
    Snapshot { cpu_total: 50.0, cpu_per_core: vec![40.0, 20.0, 90.0], cpu_freqs: vec![4000, 4000, 2000], mem_total: 64 * GB, mem_used: 16 * GB, ..Default::default() }
}

fn hybrid_history() -> LiveHistory {
    LiveHistory::with_topology(CoreTopology::from_efficiency_classes(&[1, 1, 0]))
}

#[test]
fn live_cores_of_a_hybrid_processor_split_into_performance_and_efficiency_panels() {
    let mut history = hybrid_history();
    history.push(&hybrid_sample());
    let panels = live_panels(&history, &hybrid_sample(), false);
    assert_eq!(panels.iter().map(|p| p.slot).collect::<Vec<_>>(), slots(1));
    let performance = view(&panels, Slot::PerformanceCores);
    assert_eq!((performance.cells.as_slice(), performance.names.as_slice()), ([40.0, 20.0].as_slice(), ["CPU 0", "CPU 1"].map(String::from).as_slice()));
    assert_eq!(performance.value, "30.0%");
    assert_eq!(performance.series[0].values, [30.0]);
    assert_eq!(performance.series[1].values, [4.0], "the performance cores' clock, GHz");
    assert_eq!(performance.sub, "2 logical processors");
    let efficiency = view(&panels, Slot::EfficiencyCores);
    assert_eq!((efficiency.cells.as_slice(), efficiency.names.as_slice()), ([90.0].as_slice(), ["CPU 2".to_string()].as_slice()), "named by its logical index");
    assert_eq!(efficiency.value, "90.0%");
    assert_eq!(efficiency.series[0].values, [90.0]);
    assert_eq!(efficiency.series[1].values, [2.0]);
    assert_eq!(efficiency.sub, "1 logical processor");
    assert_eq!(efficiency.note, "One cell per logical core, brighter = busier. Dashed: effective clock. No CPU temperature sensor read here.");
    assert_eq!(live_counts(&history, &hybrid_sample()), (2, 1));
}

#[test]
fn with_zero_efficiency_cores_there_is_no_efficiency_panel() {
    let history = LiveHistory::with_topology(CoreTopology::from_efficiency_classes(&[0, 0]));
    let panels = live_panels(&history, &snapshot(10.0), false);
    assert!(panels.iter().all(|p| p.slot != Slot::EfficiencyCores));
    assert_eq!(view(&panels, Slot::PerformanceCores).cells, [10.0, 5.0]);
    assert_eq!(live_counts(&history, &snapshot(10.0)), (2, 0));
}

#[test]
fn a_hybrid_trace_shows_its_efficiency_cores_in_a_replay() {
    let hybrid = CoreTopology::from_efficiency_classes(&[1, 1, 0]);
    let mut trace = Trace::new(Header::new("LAPTOP", 0, 1000, 8 * GB, 3).split_cores(&hybrid));
    trace.samples.push(Sample {
        t_ms: 0,
        panels: vec![PanelSample { panel: Panel::PerformanceCores, series: vec![vec![40.0, 20.0]] }, PanelSample { panel: Panel::EfficiencyCores, series: vec![vec![90.0]] }],
        memory_used_bytes: GB,
        hottest_c: None,
        figures: Default::default(),
    });
    let replay = Replay::new(trace);
    assert_eq!(header_counts(&replay.trace().header), (2, 1, 0));
    let panels = replay_panels(&replay, 0, false);
    let efficiency = view(&panels, Slot::EfficiencyCores);
    assert_eq!(efficiency.cells, [90.0]);
    assert_eq!(efficiency.names, ["CPU 2"]);
    assert_eq!(efficiency.sub, "1 logical processor");
    assert_eq!(view(&panels, Slot::PerformanceCores).cells, [40.0, 20.0]);
}

/// A trace of another machine: three cores and 8 GB; samples at 0,
/// 1000 and 2000 ms with the cores at n, n/2 and 0, and 1, 2, 3 GB in use.
fn three_core_trace() -> Trace {
    let mut trace = Trace::new(header("OTHER-PC", &[(Panel::PerformanceCores, 3)]));
    trace.header.memory_total_bytes = 8 * GB;
    for (i, n) in [20.0f32, 40.0, 60.0].into_iter().enumerate() {
        trace.samples.push(Sample {
            t_ms: i as u64 * 1000,
            panels: vec![PanelSample { panel: Panel::PerformanceCores, series: vec![vec![n, n / 2.0, 0.0]] }],
            memory_used_bytes: (i as u64 + 1) * GB,
            hottest_c: None,
            figures: Default::default(),
        });
    }
    trace
}

#[test]
fn a_replay_shows_the_traces_cells_and_its_charts_up_to_the_position() {
    let replay = Replay::new(three_core_trace());
    let panels = replay_panels(&replay, 1000, false);
    let cores = view(&panels, Slot::PerformanceCores);
    assert_eq!(cores.cells, [40.0, 20.0, 0.0], "the trace's three cores, not this PC's");
    assert_eq!(cores.names, ["c0", "c1", "c2"]);
    assert_eq!(cores.value, "20.0%");
    assert_eq!(cores.series, [Series { line: Line::Solid, values: vec![10.0, 20.0], max: 100.0 }], "only the load was recorded");
    let memory = view(&panels, Slot::Memory);
    assert_eq!(memory.value, "2.0 GB of 8.0 GB");
    assert_eq!(memory.series[0].values, [12.5, 25.0]);
    assert_eq!(memory.cells, [25.0]);
    assert_eq!(view(&panels, Slot::GpuCores).value, "\u{2013}", "not in the trace");
}

#[test]
fn a_replay_of_a_linux_trace_shows_its_pressure_figures_at_the_position() {
    let mut trace = three_core_trace();
    let f = &mut trace.samples[1].figures;
    (f.pressure_cpu_some, f.pressure_memory_some, f.pressure_memory_full, f.pressure_io_some, f.pressure_io_full) = (Some(1.5), Some(3.3), Some(0.1), Some(7.5), Some(1.0));
    let replay = Replay::new(trace);
    assert_eq!(replay_pressure(&replay, 0), None, "none recorded at 00:00: no line");
    assert_eq!(
        replay_pressure(&replay, 1000).as_deref(),
        Some("Pressure stall, last 10 s: CPU some 1.5% \u{b7} Memory some 3.3% \u{b7} Memory full 0.1% \u{b7} I/O some 7.5% \u{b7} I/O full 1.0%")
    );
    let mut only = three_core_trace();
    only.samples[1].figures.pressure_cpu_some = Some(2.0);
    assert_eq!(replay_pressure(&Replay::new(only), 1000).as_deref(), Some("Pressure stall, last 10 s: CPU some 2.0%"), "a figure not read is left out");
}

#[test]
fn a_replay_shows_other_panels_its_trace_holds() {
    let mut trace = three_core_trace();
    trace.header.panels.push(PanelHeader { panel: Panel::GpuCores, cells: vec!["3D".into(), "Copy".into()] });
    for s in &mut trace.samples {
        s.panels.push(PanelSample { panel: Panel::GpuCores, series: vec![vec![50.0, 10.0], vec![1.0, 1.0]] });
    }
    let panels = replay_panels(&Replay::new(trace), 2000, false);
    let gpu = view(&panels, Slot::GpuCores);
    assert_eq!(gpu.cells, [50.0, 10.0]);
    assert_eq!(gpu.names, ["3D", "Copy"]);
    assert_eq!(gpu.series.len(), 2);
    assert_eq!(gpu.series[1].line, Line::Dashed);
}

#[test]
fn a_replay_shows_the_traces_gpu_engines_and_video_engines() {
    let mut trace = three_core_trace();
    trace.header.gpu = "NVIDIA GeForce RTX 4080".into();
    trace.header.panels.push(PanelHeader { panel: Panel::GpuCores, cells: vec!["3D".into(), "Video decode".into()] });
    trace.header.panels.push(PanelHeader { panel: Panel::MediaEngine, cells: vec!["Video decode".into()] });
    for (i, s) in trace.samples.iter_mut().enumerate() {
        let decode = 10.0 * i as f32;
        s.panels.push(PanelSample { panel: Panel::GpuCores, series: vec![vec![60.0, decode]] });
        s.panels.push(PanelSample { panel: Panel::MediaEngine, series: vec![vec![decode]] });
    }
    let panels = replay_panels(&Replay::new(trace), 1000, false);
    let gpu = view(&panels, Slot::GpuCores);
    assert_eq!(gpu.cells, [60.0, 10.0]);
    assert_eq!(gpu.value, "60.0%", "the busiest engine");
    assert_eq!(gpu.series[0].values, [60.0, 60.0], "the busiest engine over time");
    assert_eq!((gpu.sub.as_str(), gpu.note.as_str()), ("NVIDIA GeForce RTX 4080", format!("All 2 engines {} reports.", tr(SYSTEM_WORDS.gpu_engines_by)).as_str()));
    let media = view(&panels, Slot::MediaEngine);
    assert_eq!(media.names, ["Video decode"]);
    assert_eq!(media.value, "10.0%");
    assert_eq!((media.sub.as_str(), media.note.as_str()), ("Video decode", tr(MEDIA_NOTE)));
    let (_, _, engines) = header_counts(&Replay::new(three_core_trace()).trace().header);
    assert_eq!(engines, 0);
}
