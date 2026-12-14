//! What it needs, turning it off or closing the app with work to lose, its tile and the recording other pages ask for.

use super::*;

#[test]
fn it_needs_no_admin_internet_or_program_and_says_traces_take_disk_space() {
    let r = FlightRecorder::default().requirements();
    assert!(!r.admin && !r.network && r.programs.is_empty());
    assert_eq!(r.note, Some(crate::i18n::t(DISK_NOTE)));
}

#[test]
fn its_thread_runs_only_while_recording() {
    let mut fr = started();
    fr.on_sample(&sample(1.0));
    assert_eq!(fr.threads(), 0, "on, page closed, not recording: no thread");
    fr.record(NORMAL, &sample(1.0)).unwrap();
    assert_eq!(fr.threads(), 1);
    fr.finish();
    assert_eq!(fr.threads(), 0, "Stop ends it");
}

#[test]
fn a_recording_or_an_unsaved_trace_is_work_turning_off_would_lose() {
    let mut fr = started();
    assert_eq!(fr.unsaved_work(), None);
    fr.record(NORMAL, &sample(1.0)).unwrap();
    assert_eq!(fr.unsaved_work(), Some(tr(OFF_RECORDING)));
    fr.on_sample(&sample(5.0));
    let trace = fr.finish().unwrap();
    fr.offer_save(trace, &mut Vec::new());
    assert_eq!(fr.unsaved_work(), Some(tr(OFF_UNSAVED)), "its Save dialog was cancelled");
    fr.discard();
    assert_eq!(fr.unsaved_work(), None);
}

#[test]
fn save_before_turning_off_stops_the_recording_and_fails_when_the_dialog_is_cancelled() {
    let mut fr = started();
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.on_sample(&sample(5.0));
    assert!(!fr.save_work(), "no dialog in tests: not saved, so it stays on");
    assert!(!fr.is_recording());
    assert_eq!(fr.threads(), 0);
    assert!(fr.has_unsaved(), "the trace is kept to save later");
}

/// A host with only Flight Recorder, on, recording.
fn recording_host() -> crate::addons::AddonHost {
    let mut fr = FlightRecorder::default();
    fr.start(&AddonContext::recording().0);
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.on_sample(&sample(5.0));
    let entries = vec![crate::addons::Entry::Addon(Box::new(fr))];
    crate::addons::AddonHost::for_tests_with(entries, &serde_json::json!({})).0
}

#[test]
fn turning_off_during_a_recording_asks_then_discard_leaves_no_thread() {
    use crate::addons::OffAnswer;
    let mut host = recording_host();
    assert_eq!(host.threads("flight-recorder"), 1);
    host.set_enabled("flight-recorder", false);
    assert_eq!(host.off_question().map(|q| q.question), Some(tr(OFF_RECORDING)));
    assert_eq!(host.threads("flight-recorder"), 1, "still recording while it asks");
    assert!(host.answer_off(OffAnswer::Discard));
    assert!(!host.is_enabled("flight-recorder"));
    assert!(!host.visible().contains(&"flight-recorder"));
    assert_eq!(host.threads("flight-recorder"), 0);
}

#[test]
fn closing_the_app_during_a_recording_asks_and_discard_leaves_no_thread() {
    use crate::addons::OffAnswer;
    let mut host = recording_host();
    assert!(!host.request_close(), "the app stays open");
    assert_eq!(host.close_save_question().map(|q| q.question), Some(tr(OFF_RECORDING)));
    assert_eq!(host.threads("flight-recorder"), 1, "still recording while it asks");
    assert!(host.answer_close(OffAnswer::Discard), "the app closes");
    assert_eq!(host.threads("flight-recorder"), 0, "the recorder thread does not outlive closing");
}

#[test]
fn closing_the_app_with_an_unsaved_trace_asks_the_same_question() {
    let mut host = recording_host();
    host.request_close();
    // Save stops the recording; no dialog in tests, so it stays unsaved.
    assert!(!host.answer_close(crate::addons::OffAnswer::Save), "a save that did not happen keeps the app open");
    assert_eq!(host.threads("flight-recorder"), 0);
    assert!(!host.request_close());
    assert_eq!(host.close_save_question().map(|q| q.question), Some(tr(OFF_UNSAVED)));
}

#[test]
fn cancel_on_closing_the_app_keeps_the_recording_running() {
    let mut host = recording_host();
    host.request_close();
    assert!(!host.answer_close(crate::addons::OffAnswer::Cancel));
    assert_eq!(host.threads("flight-recorder"), 1);
    assert_eq!(host.close_save_question(), None);
    host.request_close();
    host.answer_close(crate::addons::OffAnswer::Discard);
}

#[test]
fn cancel_keeps_the_recording_running() {
    use crate::addons::OffAnswer;
    let mut host = recording_host();
    host.set_enabled("flight-recorder", false);
    host.answer_off(OffAnswer::Cancel);
    assert!(host.is_enabled("flight-recorder"));
    assert_eq!(host.threads("flight-recorder"), 1);
    host.set_enabled("flight-recorder", false);
    host.answer_off(OffAnswer::Discard);
    assert_eq!(host.threads("flight-recorder"), 0);
}

#[test]
fn turned_off_it_frees_the_trace_and_closes_the_replay_but_keeps_its_settings() {
    let path = trace_file("off", &recorded_trace().to_json());
    let mut fr = started();
    fr.load_settings(&serde_json::json!({ "traceFolder": "D:\\Traces", "summaryTile": false }));
    fr.replay_picked(Ok(Some(path.to_string_lossy().into())));
    let _ = std::fs::remove_file(&path);
    let before = fr.settings();
    fr.stop();
    assert!(!fr.is_replaying(), "the replay is closed");
    assert!(fr.exportable().is_none(), "no trace kept");
    fr.start(&AddonContext::recording().0);
    assert_eq!(fr.settings(), before, "its settings are back");
    assert_eq!(before["replayFolder"], serde_json::json!(std::env::temp_dir().to_string_lossy().trim_end_matches(['\\', '/'])));
}

#[test]
fn the_summary_tile_shows_only_while_recording_and_when_asked_for() {
    let mut fr = started();
    assert!(!fr.tile_shown(), "not recording");
    fr.record(NORMAL, &sample(1.0)).unwrap();
    assert!(fr.tile_shown());
    fr.load_settings(&serde_json::json!({ "summaryTile": false }));
    assert!(!fr.tile_shown(), "turned off in Settings");
    fr.load_settings(&serde_json::Value::Null);
    fr.stop_recording(&mut Vec::new());
    assert!(!fr.tile_shown(), "Stop on the tile ends the recording");
    assert_eq!(fr.threads(), 0);
    assert!(fr.has_unsaved(), "and offers to save it (cancelled here)");
}

#[test]
fn another_page_can_record_only_while_record_is_on() {
    assert_eq!(recording_state(true, false, None), Recording::Running);
    assert_eq!(recording_state(false, false, None), Recording::Ready);
    assert_eq!(recording_state(false, false, Some(tr(PAUSED))), Recording::Locked(tr(PAUSED)));
    assert_eq!(recording_state(false, false, Some(tr(SAVE_OR_DISCARD_FIRST))), Recording::Locked(tr(SAVE_OR_DISCARD_FIRST)));
    assert_eq!(recording_state(false, true, None), Recording::Locked(tr(CLOSE_REPLAY_FIRST)), "a replay is open");
}

#[test]
fn another_page_starts_a_recording_with_the_sensors_and_stops_it() {
    let mut fr = started();
    let (settings, s) = (crate::settings::Settings::default(), sample(1.0));
    let mut page = PageContext::new(&settings, &s);
    assert_eq!(fr.sensor_recording(NORMAL), Recording::Ready);
    assert_eq!(fr.set_sensor_recording(true, &mut page), Ok(()));
    assert!(fr.is_recording());
    assert!(fr.recording_sensors.is_some(), "the recording holds its sensor interest");
    assert_eq!(fr.threads(), 1);
    assert_eq!(fr.sensor_recording(NORMAL), Recording::Running);
    assert_eq!(fr.set_sensor_recording(true, &mut page), Err(tr(ALREADY_RECORDING)));
    assert_eq!(fr.set_sensor_recording(false, &mut page), Ok(()));
    assert!(!fr.is_recording());
    assert_eq!(fr.threads(), 0);
    assert!(fr.has_unsaved(), "Stop offers to save it (no dialog in tests)");
    assert_eq!(fr.sensor_recording(NORMAL), Recording::Locked(tr(SAVE_OR_DISCARD_FIRST)));
}

#[test]
fn its_own_record_and_stop_still_behave_as_before() {
    let mut fr = started();
    assert_eq!(fr.record(NORMAL, &sample(1.0)), Ok(()));
    assert_eq!(fr.record(NORMAL, &sample(1.0)), Err(tr(ALREADY_RECORDING)));
    assert!(fr.recording_sensors.is_some());
    assert_eq!(fr.sensor_recording(NORMAL), Recording::Running, "another page sees its own recording");
    fr.stop_recording(&mut Vec::new());
    assert!(!fr.is_recording());
    assert!(fr.recording_sensors.is_none());
    assert_eq!(fr.threads(), 0);
    assert!(fr.has_unsaved());
    assert_eq!(fr.record_blocked(NORMAL), Some(tr(SAVE_OR_DISCARD_FIRST)));
}

/// A page that notes what the host told it about the sensor recording.
struct Watcher(std::sync::Arc<std::sync::Mutex<Option<Recording>>>);

impl crate::addons::Addon for Watcher {
    fn id(&self) -> &'static str {
        "watcher"
    }
    fn name(&self) -> &'static str {
        "Watcher"
    }
    fn description(&self) -> &'static str {
        "Watches the recording."
    }
    fn requirements(&self) -> crate::addons::Requirements {
        crate::addons::Requirements::default()
    }
    fn consumption(&self) -> crate::addons::Consumption {
        crate::addons::Consumption { cpu: crate::addons::Declared::NONE, network: crate::addons::Declared::NONE, disk: crate::addons::Declared::NONE, when: "Never" }
    }
    fn ui(&mut self, _: &mut egui::Ui, page: &mut PageContext) {
        *self.0.lock().unwrap() = Some(page.recording);
    }
}

/// A host with a recording running and a page that watches it.
fn host_with_a_watching_page() -> (crate::addons::AddonHost, std::sync::Arc<std::sync::Mutex<Option<Recording>>>) {
    let mut fr = FlightRecorder::default();
    fr.start(&AddonContext::recording().0);
    fr.record(NORMAL, &sample(1.0)).unwrap();
    let told = std::sync::Arc::<std::sync::Mutex<Option<Recording>>>::default();
    let entries = vec![crate::addons::Entry::Addon(Box::new(fr)), crate::addons::Entry::Addon(Box::new(Watcher(told.clone())))];
    (crate::addons::AddonHost::for_tests_with(entries, &serde_json::json!({})).0, told)
}

/// What the host tells the page "watcher" when it draws it.
fn recording_told(host: &mut crate::addons::AddonHost, told: &std::sync::Mutex<Option<Recording>>) -> Option<Recording> {
    let (settings, s) = (crate::settings::Settings::default(), sample(1.0));
    let _ = egui::Context::default().run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            host.ui("watcher", ui, &mut PageContext::new(&settings, &s));
        });
    });
    told.lock().unwrap().take()
}

#[test]
fn the_host_says_off_once_it_is_turned_off() {
    let (mut host, told) = host_with_a_watching_page();
    let (settings, s) = (crate::settings::Settings::default(), sample(1.0));
    let record = |host: &mut crate::addons::AddonHost| host.record_sensors(true, &mut PageContext::new(&settings, &s));
    assert_eq!(recording_told(&mut host, &told), Some(Recording::Running), "another page is told it records");
    assert_eq!(record(&mut host), Err(tr(ALREADY_RECORDING)), "it answers while it is on");
    host.set_enabled("flight-recorder", false);
    host.answer_off(crate::addons::OffAnswer::Discard);
    assert_eq!(recording_told(&mut host, &told), Some(Recording::Off), "another page is told it is off");
    assert_eq!(record(&mut host), Err(crate::i18n::t(crate::addons::RECORDING_OFF)), "the host says off");
}

#[test]
fn the_summary_tile_line_has_the_time_and_samples() {
    assert_eq!(tile_line(3_723_000, 12), "01:02:03  \u{2022}  12 samples");
    assert_eq!(tile_line(0, 14_400), "00:00:00  \u{2022}  14,400 samples", "the page's number format");
}

#[test]
fn its_page_has_no_status_bar_controls_busiest_moments_or_clear() {
    for source in crate::test_sources::shipped("src/addons/flight_recorder.rs") {
        let code = crate::test_ui::non_test_code(&source.text);
        for gone in ["fn status_bar(", "Busiest moments", "\"Clear\"", "RecSample", "to_csv"] {
            // The CSV export is its own module; only the page lost its CSV.
            if gone == "to_csv" && source.path == "src/addons/flight_recorder/export.rs" {
                continue;
            }
            assert!(!code.contains(gone), "{} still has {gone}", source.path);
        }
    }
}

#[test]
fn the_platform_keeps_no_recorder_code() {
    for crate::test_sources::Source { path: file, text: src, .. } in &crate::test_sources::shipped("src/app.rs") {
        for word in ["Recorder", "recorder", "RecSample", "RECORD_LIMIT"] {
            let code = crate::test_ui::non_test_code(src);
            let hits = code.lines().filter(|l| l.contains(word)).count();
            assert_eq!(hits, 0, "{file} still mentions {word}");
        }
    }
}
