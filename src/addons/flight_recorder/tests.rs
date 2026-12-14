use super::*;
use trace::TRACE_EXTENSION;
use crate::platform::AddonContext;
use crate::sampler::Snapshot;

/// A two-core sample at `load` percent, a quarter of 100 bytes in use.
fn sample(load: f32) -> Snapshot {
    Snapshot { cpu_total: load, cpu_per_core: vec![load, load / 2.0], mem_total: 100, mem_used: 25, ..Default::default() }
}

const NORMAL: u64 = 1000;

fn started() -> FlightRecorder {
    let mut fr = FlightRecorder::default();
    fr.start(&AddonContext::recording().0);
    fr
}

#[test]
fn record_starts_the_recording_thread_and_nothing_runs_before() {
    let mut fr = started();
    fr.on_sample(&sample(10.0));
    assert!(!fr.is_recording(), "no thread before Record");
    assert_eq!(fr.record(NORMAL, &sample(10.0)), Ok(()));
    assert!(fr.is_recording());
    fr.stop();
}

#[test]
fn a_recording_reads_every_process_sample_and_nothing_else_does() {
    let mut fr = started();
    let reads = |fr: &mut FlightRecorder| match fr.offers(Asked::ProcessSampleReader) {
        Some(Capability::ProcessSampleReader(reader)) => reader.reads_process_samples(),
        _ => panic!("it offers to read the process samples"),
    };
    assert!(!reads(&mut fr), "not before Record");
    fr.record(NORMAL, &sample(10.0)).unwrap();
    assert!(reads(&mut fr), "its disk throughput is summed from the process list");
    fr.finish().expect("a trace");
    assert!(!reads(&mut fr), "nor after Stop");
}

#[test]
fn stop_hands_back_every_sample_from_zero_with_its_header() {
    let mut fr = started();
    fr.on_sample(&sample(10.0));
    fr.record(NORMAL, &sample(10.0)).unwrap();
    fr.on_sample(&sample(20.0));
    fr.on_sample(&sample(30.0));
    let trace = fr.finish().expect("a trace");
    assert!(!fr.is_recording(), "the thread is gone");
    assert_eq!(trace.header.interval_ms, NORMAL);
    assert_eq!(trace.header.memory_total_bytes, 100);
    assert_eq!(trace.header.panels[0].cells, ["CPU 0", "CPU 1"]);
    assert_eq!(trace.samples.len(), 2, "only the samples taken while recording");
    assert_eq!(trace.samples[0].t_ms, 0);
    assert_eq!(trace.samples[1].panels[0].series, vec![vec![30.0, 15.0]]);
    assert_eq!(trace.samples[1].memory_used_bytes, 25);
}

#[test]
fn a_hybrid_recording_keeps_its_efficiency_cores_through_save_and_replay() {
    let mut fr = started();
    // CPU 1 is the efficiency core.
    fr.history = LiveHistory::with_topology(crate::cpu_topology::CoreTopology::from_efficiency_classes(&[1, 0]));
    fr.record(NORMAL, &sample(10.0)).unwrap();
    fr.on_sample(&sample(40.0));
    let trace = fr.finish().expect("a trace");
    let saved = Trace::from_json(&trace.to_json()).unwrap();
    assert_eq!(layout::header_counts(&saved.header), (1, 1, 0));
    let replay = Replay::new(saved);
    let panels = layout::replay_panels(&replay, 0, false);
    let efficiency = panels.iter().find(|p| p.slot == layout::Slot::EfficiencyCores).expect("the Efficiency cores panel");
    assert_eq!((efficiency.cells.as_slice(), efficiency.names.as_slice()), ([20.0].as_slice(), ["CPU 1".to_string()].as_slice()));
    let performance = panels.iter().find(|p| p.slot == layout::Slot::PerformanceCores).unwrap();
    assert_eq!(performance.cells, [40.0]);
}

#[test]
fn the_sensors_read_at_record_are_named_in_the_header_and_recorded_in_every_sample() {
    use thermals::Sensor;
    let mut fr = started();
    let read = [Sensor { key: "cpu.temp".into(), name: "CPU: Package".into(), celsius: 61.0 }, Sensor { key: "gpu0.temp".into(), name: "GPU: GPU Temperature".into(), celsius: 49.0 }];
    fr.record_sensors(NORMAL, &sample(1.0), &read).unwrap();
    fr.on_sample(&sample(5.0));
    let trace = fr.finish().unwrap();
    let thermals = trace.header.panels.iter().find(|p| p.panel == trace::Panel::Thermals).expect("a Thermals panel");
    assert_eq!(thermals.cells, ["CPU: Package", "GPU: GPU Temperature"]);
    assert_eq!(trace.header.sensor_keys, ["cpu.temp", "gpu0.temp"]);
    assert_eq!(trace.samples[0].panels[1].series, vec![vec![61.0, 49.0]]);
    assert_eq!(replay::check(&trace), Ok(()));
    assert_eq!(fr.threads(), 0, "no thread left");
}

#[test]
fn without_temperature_sensors_the_trace_has_no_thermals_panel() {
    let mut fr = started();
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.on_sample(&sample(5.0));
    let trace = fr.finish().unwrap();
    assert!(trace.header.panels.iter().all(|p| p.panel != trace::Panel::Thermals), "the made-up CPU has no temperature");
    assert!(trace.header.sensor_keys.is_empty());
    assert_eq!(replay::check(&trace), Ok(()));
}

#[test]
fn a_second_recording_is_refused_with_a_message() {
    let mut fr = started();
    fr.record(NORMAL, &sample(1.0)).unwrap();
    assert_eq!(fr.record(NORMAL, &sample(1.0)), Err("A trace is already being recorded."));
    fr.stop();
}

/// A sample of a PC whose one GPU has a 3D and a video decode engine.
fn gpu_sample(load_3d: f32, decode: f32) -> Snapshot {
    let gpu = crate::perfdata::GpuLive { luid: 7, cells: vec![("3D".into(), load_3d), ("Video decode".into(), decode)], ..Default::default() };
    let mut s = sample(10.0);
    s.perf.gpus = vec![gpu];
    s
}

#[test]
fn a_mac_recording_holds_its_disk_gpu_memory_pressure_and_thermal_state() {
    use crate::sensors::model::{Device, Group, Reading, Unit};
    // A Mac's sample: the GPU's engines as the I/O Kit statistics give
    // them, the disks' throughput, and macOS's memory pressure level.
    let mac = |overall: f32| {
        let mut s = sample(10.0);
        let gpu = crate::perfdata::GpuLive { luid: 0, cells: vec![("Overall".into(), overall), ("3D".into(), overall / 2.0), ("Tiler".into(), 3.0)], ..Default::default() };
        s.perf.gpus = vec![gpu];
        s.disk_read_bps = 1_500_000.0;
        s.disk_write_bps = 250_000.0;
        s.perf.memory_pressure_level = Some(crate::perfdata::PressureLevel::Warning);
        s
    };
    let state = Reading::measure("system.thermal_state", Device::this_pc(), Group::General, "Thermal State", Unit::State(&["nominal", "fair", "serious", "critical"]), "test", std::time::Instant::now())
        .with(Some(2.0), "");
    let mut fr = started();
    fr.page_shown(&mac(40.0));
    fr.page_frame = Some(Arc::new(crate::sensors::Frame::build(1, &[vec![state]], Vec::new())));
    fr.record(NORMAL, &mac(40.0)).unwrap();
    fr.on_sample(&mac(60.0));
    let trace = Trace::from_json(&fr.finish().expect("a trace").to_json()).expect("saved and read back");
    let gpu = trace.header.panels.iter().find(|p| p.panel == trace::Panel::GpuCores).expect("a GPU cores panel");
    assert_eq!(gpu.cells, ["Overall", "3D", "Tiler"]);
    let s = &trace.samples[0];
    assert_eq!(s.panels.iter().find(|p| p.panel == trace::Panel::GpuCores).map(|p| p.series[0].clone()), Some(vec![60.0, 30.0, 3.0]));
    assert_eq!((s.figures.disk_read_bps, s.figures.disk_write_bps), (Some(1_500_000.0), Some(250_000.0)));
    assert_eq!(s.figures.memory_pressure.as_deref(), Some("Warning"));
    assert_eq!(s.figures.thermal_state.as_deref(), Some("serious"));
    assert_eq!(replay::check(&trace), Ok(()));
}

#[test]
fn a_linux_recording_holds_its_pressure_figures() {
    use crate::perfdata::counter;
    use crate::sensors::model::{CounterSet, Instance};
    // The pressure stall information a Linux PC counts: `some` for the
    // processor, memory and I/O, `full` for memory and I/O.
    let mut frame = crate::sensors::Frame::build(1, &[], Vec::new());
    frame.counters = vec![CounterSet::new(
        counter::PRESSURE,
        vec![Instance::new("cpu", 1.5), Instance::new("memory", 3.25), Instance::new("memory_full", 0.1), Instance::new("io", 7.5), Instance::new("io_full", 1.0)],
    )];
    let mut fr = started();
    fr.page_shown(&sample(1.0));
    fr.page_frame = Some(Arc::new(frame));
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.on_sample(&sample(5.0));
    let json = fr.finish().expect("a trace").to_json();
    assert!(json.contains("\"pressureCpuSome\""), "named in the file: {json}");
    let trace = Trace::from_json(&json).expect("saved and read back");
    let f = &trace.samples[0].figures;
    assert_eq!(
        (f.pressure_cpu_some, f.pressure_memory_some, f.pressure_memory_full, f.pressure_io_some, f.pressure_io_full),
        (Some(1.5), Some(3.25), Some(0.1), Some(7.5), Some(1.0))
    );
    assert_eq!(replay::check(&trace), Ok(()));
}

#[test]
fn a_trace_without_the_new_figures_still_reads_and_records_none_of_them() {
    let mut fr = started();
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.on_sample(&sample(5.0));
    let trace = fr.finish().unwrap();
    let s = &trace.samples[0];
    assert_eq!((s.figures.memory_pressure.as_deref(), s.figures.thermal_state.as_deref()), (None, None), "none read: none recorded");
    let json = trace.to_json();
    assert!(!json.contains("memoryPressure") && !json.contains("thermalState"), "absent, not null");
    assert!(!json.contains("pressureCpuSome") && !json.contains("pressureIoFull"), "no pressure read (Windows, macOS): none written");
    let mut old: serde_json::Value = serde_json::from_str(&json).unwrap();
    for sample in old["samples"].as_array_mut().unwrap() {
        let fields = sample.as_object_mut().unwrap();
        fields.remove("diskReadBps");
        fields.remove("diskWriteBps");
    }
    let read = Trace::from_json(&old.to_string()).expect("a trace written before the new figures");
    assert_eq!((read.samples[0].figures.disk_read_bps, read.samples[0].figures.disk_write_bps), (None, None));
}

#[test]
fn gpu_engines_are_taken_only_while_the_page_is_open_or_recording() {
    let mut fr = started();
    fr.on_sample(&gpu_sample(40.0, 5.0));
    assert!(fr.history.engines().is_none(), "page closed, not recording: no engines taken");
    fr.page_shown(&gpu_sample(40.0, 5.0));
    assert_eq!(fr.history.engines().map(|e| e.cells.clone()), Some(vec![("3D".into(), 40.0), ("Video decode".into(), 5.0)]), "taken as the page opens");
    fr.on_sample(&gpu_sample(60.0, 5.0));
    assert_eq!(fr.history.engines().unwrap().cells[0].1, 60.0);
    fr.page_hidden();
    fr.on_sample(&gpu_sample(90.0, 5.0));
    assert_eq!(fr.history.engines().unwrap().cells[0].1, 60.0, "closed again: no more taken");
}

#[test]
fn a_replay_takes_neither_the_gpu_engines_nor_the_sensors_for_the_page() {
    let path = trace_file("gating", &recorded_trace().to_json());
    let mut fr = started();
    fr.prepare_page(&gpu_sample(40.0, 5.0));
    assert!(fr.live_shown(), "shown live");
    fr.replay_picked(Ok(Some(path.to_string_lossy().into())));
    let _ = std::fs::remove_file(&path);
    assert!(!fr.live_shown());
    fr.on_sample(&gpu_sample(90.0, 5.0));
    fr.prepare_page(&gpu_sample(90.0, 5.0));
    assert_eq!(fr.history.engines().unwrap().cells[0].1, 40.0, "no engines taken during the replay");
    fr.close_replay();
    assert!(fr.live_shown(), "back to live");
    fr.on_sample(&gpu_sample(70.0, 5.0));
    assert_eq!(fr.history.engines().unwrap().cells[0].1, 70.0);
    fr.page_hidden();
    assert!(!fr.live_shown());
}

#[test]
fn refresh_takes_the_gpu_engines_again() {
    let mut fr = started();
    fr.prepare_page(&gpu_sample(40.0, 5.0));
    fr.prepare_page(&gpu_sample(55.0, 5.0));
    assert_eq!(fr.history.engines().unwrap().cells[0].1, 40.0, "drawn again, nothing new without a sample");
    fr.refresh();
    fr.prepare_page(&gpu_sample(55.0, 5.0));
    assert_eq!(fr.history.engines().unwrap().cells[0].1, 55.0, "Refresh reloads them");
}

#[test]
fn a_recording_holds_the_gpu_and_video_engines_page_closed() {
    let mut fr = started();
    fr.record(NORMAL, &gpu_sample(40.0, 5.0)).unwrap();
    fr.on_sample(&gpu_sample(70.0, 25.0));
    let trace = fr.finish().unwrap();
    let cells = |panel| trace.header.panels.iter().find(|h| h.panel == panel).map(|h| h.cells.clone());
    assert_eq!(cells(trace::Panel::GpuCores), Some(vec!["3D".to_string(), "Video decode".to_string()]));
    assert_eq!(cells(trace::Panel::MediaEngine), Some(vec!["Video decode".to_string()]));
    assert!(!trace.header.gpu.is_empty(), "the adapter is named");
    let values = |panel| trace.samples[0].panels.iter().find(|p| p.panel == panel).map(|p| p.series.clone());
    assert_eq!(values(trace::Panel::GpuCores), Some(vec![vec![70.0, 25.0]]));
    assert_eq!(values(trace::Panel::MediaEngine), Some(vec![vec![25.0]]));
    let back = replay::open_trace(&trace.to_json()).expect("a valid trace");
    let panels = layout::replay_panels(&Replay::new(back), 0, false);
    assert_eq!(panels.iter().find(|p| p.slot == layout::Slot::GpuCores).unwrap().cells, [70.0, 25.0], "shown in replay");
}

#[test]
fn a_pc_without_gpu_counters_records_no_engine_panels() {
    let mut fr = started();
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.on_sample(&sample(5.0));
    let trace = fr.finish().unwrap();
    assert_eq!(trace.header.panels.len(), 1, "cores only");
}

/// Lists this PC's GPU engines as the GPU cores and Media Engine
/// panels show them (expected on the RTX 4080 here: 14 and 3).
#[test]
#[ignore]
fn lists_this_pcs_gpu_engines() {
    use crate::perfdata::counter;
    let service = crate::sensors::SensorService::grouped(crate::sensors::provider::standard(crate::availability::Availability::everything()));
    let interest = service.interest_in(crate::sensors::service::ProviderGroup::Counters);
    interest.set_interval_ms(1000);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let frame = loop {
        if let Some(f) = interest.latest() {
            break f;
        }
        assert!(std::time::Instant::now() < end, "the counter providers gave no frame");
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let of = |key: &str| frame.counter(key).map(|c| c.instances.iter().map(|i| (i.name.clone(), i.value)).collect::<Vec<_>>()).unwrap_or_default();
    let gpus = crate::perfdata::gpu_adapters(&of(counter::GPU), &of(counter::GDED), &of(counter::GSH));
    let engines = layout::engines_of(&gpus, &crate::sensors::machine::read().gpus).expect("a GPU with engine counters");
    println!("{}: {} engines", engines.adapter, engines.cells.len());
    for (name, v) in &engines.cells {
        println!("  {name}: {v:.1}%");
    }
    println!("Media Engine: {:?}", engines.video().iter().map(|c| &c.0).collect::<Vec<_>>());
    assert!(!engines.cells.is_empty());
}

#[test]
fn record_is_off_while_a_trace_waits_unsaved_or_its_save_failed() {
    let mut fr = started();
    assert_eq!(fr.record_blocked(NORMAL), None);
    assert_eq!(fr.record_blocked(0), Some(tr(PAUSED)));
    fr.offer_save(one_sample_trace(), &mut Vec::new());
    assert_eq!(fr.record_blocked(NORMAL), Some(tr(SAVE_OR_DISCARD_FIRST)));
    assert_eq!(fr.record(NORMAL, &sample(1.0)), Err(tr(SAVE_OR_DISCARD_FIRST)));
    assert!(!fr.is_recording());
    fr.failure = Some(tr(ALREADY_EXISTS).into());
    assert_eq!(fr.record_blocked(NORMAL), Some(tr(SAVE_OR_DISCARD_FIRST)), "a failed save too");
    fr.discard_failed();
    assert_eq!(fr.record_blocked(NORMAL), None, "discarded, Record is back");
    assert_eq!(fr.record(NORMAL, &sample(1.0)), Ok(()));
    fr.stop();
}

#[test]
fn save_trace_replay_and_export_csv_dialogs_offer_their_file_types() {
    use crate::platform::{Dialog, CSV_FILE};
    let (ctx, runner) = AddonContext::recording();
    let mut fr = FlightRecorder::default();
    fr.start(&ctx);
    let trace = one_sample_trace();
    let save_default = fr.save_path(&trace).to_string_lossy().into_owned();
    fr.offer_save(trace, &mut Vec::new());
    fr.open_replay(&mut Vec::new());
    let csv_default = fr.prefs.trace_folder().join(export::file_name(fr.exportable().expect("the unsaved trace"))).to_string_lossy().into_owned();
    fr.export_csv(&mut Vec::new());
    assert_eq!(
        runner.dialogs(),
        vec![
            Dialog::Save { types: vec![trace::trace_file()], default: save_default },
            Dialog::Open { title: tr(PICKER_TITLE).into(), types: vec![trace::trace_file()], folder: fr.prefs.replay_folder().to_string_lossy().into_owned() },
            Dialog::Save { types: vec![CSV_FILE], default: csv_default },
        ],
        "Save offers trace files, Replay opens trace files, Export as CSV saves a CSV file"
    );
}

#[test]
fn replay_is_off_during_a_recording() {
    let path = trace_file("busy", &recorded_trace().to_json());
    let mut fr = started();
    assert_eq!(fr.replay_blocked(), None);
    fr.record(NORMAL, &sample(1.0)).unwrap();
    assert_eq!(fr.replay_blocked(), Some(tr(STOP_RECORDING_FIRST)));
    let said = fr.replay_picked(Ok(Some(path.to_string_lossy().into())));
    let _ = std::fs::remove_file(&path);
    assert_eq!(said, Some(tr(STOP_RECORDING_FIRST).to_string()));
    assert!(!fr.is_replaying() && fr.is_recording());
    fr.stop();
}

#[test]
fn record_is_refused_while_updates_are_paused() {
    let mut fr = started();
    assert_eq!(fr.record(0, &sample(1.0)), Err(tr(PAUSED)));
    assert!(!fr.is_recording());
}

#[test]
fn turning_off_during_a_recording_ends_its_thread_and_drops_it() {
    let mut fr = started();
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.on_sample(&sample(20.0));
    fr.stop();
    assert!(!fr.is_recording());
    assert!(fr.finish().is_none(), "its memory is freed");
    fr.start(&AddonContext::recording().0);
    fr.on_sample(&sample(30.0));
    assert!(!fr.is_recording(), "turned on again, it does not record by itself");
}

mod saving;
mod sensors;
mod turning_off;

use saving::{one_sample_trace, recorded_trace, trace_file};
