//! Saving a trace, its file dialogs, replaying it and exporting it.

use super::*;

#[test]
fn a_saved_trace_is_its_json() {
    let mut fr = started();
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.on_sample(&sample(5.0));
    let trace = fr.finish().unwrap();
    let dir = std::env::temp_dir().join(format!("fr-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.upmtrace");
    let saved = save_trace(&path, &trace);
    let back = std::fs::read_to_string(&path).map(|t| Trace::from_json(&t));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(saved, Ok(()));
    assert_eq!(back.unwrap().unwrap(), trace);
}

#[test]
fn a_trace_without_samples_is_not_saved() {
    let trace = Trace::new(Header::new("PC", 0, NORMAL, 1, 1));
    let path = std::env::temp_dir().join(format!("fr-empty-{}.upmtrace", std::process::id()));
    assert_eq!(save_trace(&path, &trace), Err("The recording captured no samples.".to_string()));
    assert!(!path.exists());
}

/// A trace of one sample, as Stop hands back.
pub(super) fn one_sample_trace() -> Trace {
    let mut fr = started();
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.on_sample(&sample(5.0));
    fr.finish().unwrap()
}

/// A fresh scratch folder for one test (removed by the test).
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fr-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The names of the files in `dir`.
fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

#[test]
fn a_path_that_already_exists_is_refused_and_left_alone() {
    let dir = scratch("exists");
    let path = dir.join("t.upmtrace");
    std::fs::write(&path, "earlier").unwrap();
    let saved = save_trace(&path, &one_sample_trace());
    let kept = std::fs::read_to_string(&path).unwrap();
    let names = files_in(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(saved, Err("A recording already exists at that path.".to_string()));
    assert_eq!(kept, "earlier");
    assert_eq!(names, ["t.upmtrace"], "no temporary file left");
}

#[test]
fn a_trace_too_large_to_save_safely_is_refused_and_writes_nothing() {
    let dir = scratch("large");
    let path = dir.join("t.upmtrace");
    let trace = one_sample_trace();
    let saved = save_trace_within(&path, &trace, 10);
    let names = files_in(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(saved, Err("The recording is too large to save safely.".to_string()));
    assert!(names.is_empty(), "nothing written: {names:?}");
}

#[test]
fn a_missing_folder_is_created_and_one_that_cannot_be_is_reported() {
    let dir = scratch("folder");
    let nested = dir.join("a").join("b").join("t.upmtrace");
    let made = save_trace(&nested, &one_sample_trace());
    std::fs::write(dir.join("file"), "x").unwrap();
    let blocked = save_trace(&dir.join("file").join("t.upmtrace"), &one_sample_trace());
    let nested_exists = nested.exists();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(made, Ok(()));
    assert!(nested_exists);
    assert_eq!(blocked, Err("The recording folder could not be created.".to_string()));
}

#[test]
fn a_failed_write_leaves_no_partial_file() {
    let dir = scratch("partial");
    let path = dir.join("t.upmtrace");
    // The temporary file's place is taken by a folder: it cannot be written.
    std::fs::create_dir_all(temp_path(&path)).unwrap();
    let saved = save_trace(&path, &one_sample_trace());
    let final_exists = path.exists();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(saved, Err("The recording file could not be written.".to_string()));
    assert!(!final_exists, "no half-written trace at the chosen path");
}

#[test]
fn a_saved_trace_leaves_only_its_file() {
    let dir = scratch("only");
    let saved = save_trace(&dir.join("t.upmtrace"), &one_sample_trace());
    let names = files_in(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(saved, Ok(()));
    assert_eq!(names, ["t.upmtrace"]);
}

#[test]
fn a_failed_save_asks_to_discard_and_discard_drops_the_trace() {
    let dir = scratch("discard");
    let path = dir.join("t.upmtrace");
    std::fs::write(&path, "earlier").unwrap();
    let mut fr = started();
    let mut actions = Vec::new();
    fr.save_to(&path, one_sample_trace(), &mut actions);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(fr.save_failure(), Some("A recording already exists at that path."));
    assert!(fr.has_unsaved(), "the trace is kept until the user decides");
    fr.discard_failed();
    assert_eq!(fr.save_failure(), None);
    assert!(!fr.has_unsaved(), "Discard drops the trace");
}

#[test]
fn cancel_on_a_failed_save_keeps_the_trace_unsaved() {
    let dir = scratch("cancel");
    let path = dir.join("t.upmtrace");
    std::fs::write(&path, "earlier").unwrap();
    let mut fr = started();
    let mut actions = Vec::new();
    fr.save_to(&path, one_sample_trace(), &mut actions);
    fr.cancel_failed();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(fr.save_failure(), None);
    assert!(fr.has_unsaved(), "Cancel keeps it as an unsaved trace to save later");
}

#[test]
fn a_successful_save_says_where_and_keeps_nothing_unsaved() {
    let dir = scratch("ok");
    let path = dir.join("t.upmtrace");
    let mut fr = started();
    let mut actions = Vec::new();
    fr.save_to(&path, one_sample_trace(), &mut actions);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(fr.save_failure(), None);
    assert!(!fr.has_unsaved());
    assert!(matches!(&actions[..], [Action::Say(s)] if s.starts_with("Saved ")));
}

#[test]
fn the_save_messages_read_as_written() {
    assert_eq!(tr(SAVE_FAILED), "The Flight Recorder trace could not be saved. Close and discard the captured trace?");
    assert_eq!(tr(UNSAVED), "Unsaved Flight Recorder trace");
    assert_eq!((tr(DISCARD), tr(CANCEL)), ("Discard", "Cancel"));
}

#[test]
fn the_save_dialog_offers_a_name_dated_at_the_recordings_start() {
    let mut fr = started();
    fr.load_settings(&serde_json::json!({ "traceFolder": "D:\\Traces" }));
    let mut trace = one_sample_trace();
    trace.header.recorded = "2026-11-15T21:04:30".into();
    assert_eq!(fr.save_path(&trace), PathBuf::from("D:\\Traces").join(format!("flight-recorder_20261115_2104.{TRACE_EXTENSION}")));
}

#[test]
fn stop_without_a_dialog_keeps_the_trace_unsaved() {
    let mut fr = started();
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.on_sample(&sample(5.0));
    let trace = fr.finish().unwrap();
    let mut actions = Vec::new();
    fr.offer_save(trace, &mut actions);
    assert!(fr.unsaved.is_some(), "a cancelled Save dialog keeps the trace");
    assert!(actions.is_empty());
}

#[test]
fn a_file_dialog_that_cannot_be_shown_says_why_instead_of_cancelling_silently() {
    let reason = "the desktop's file chooser could not be reached";
    let mut fr = FlightRecorder::default();
    fr.start(&AddonContext::recording().0.with_failing_dialogs(reason));
    let shown = crate::platform::not_shown(reason);
    let mut actions = Vec::new();
    fr.offer_save(one_sample_trace(), &mut actions);
    assert!(fr.unsaved.is_some(), "the trace stays unsaved");
    assert_eq!(said(&actions), [shown.as_str()], "Stop's Save dialog");
    let mut actions = Vec::new();
    fr.export_csv(&mut actions);
    assert_eq!(said(&actions), [shown.as_str()], "Export as CSV");
    let mut actions = Vec::new();
    fr.open_replay(&mut actions);
    assert_eq!(said(&actions), [format!("{} {shown}", tr(replay::PICKER_FAILED))], "Replay's picker");
}

/// What `actions` said, in order.
fn said(actions: &[Action]) -> Vec<String> {
    actions.iter().filter_map(|a| if let Action::Say(s) = a { Some(s.clone()) } else { None }).collect()
}

#[cfg(target_os = "linux")]
#[test]
fn on_linux_stop_offers_to_save_a_dated_trace_in_the_documents_folder() {
    use crate::platform::Dialog;
    let entries = vec![crate::addons::Entry::Addon(Box::<FlightRecorder>::default())];
    let (mut host, runner) = crate::addons::AddonHost::for_tests_with(entries, &serde_json::json!({}));
    let (settings, snap) = (crate::settings::Settings::default(), sample(1.0));
    let mut page = PageContext::new(&settings, &snap);
    assert_eq!(host.record_sensors(true, &mut page), Ok(()));
    assert_eq!(host.record_sensors(false, &mut page), Ok(()), "Stop");
    let dialogs = runner.dialogs();
    let [Dialog::Save { types, default }] = dialogs.as_slice() else { panic!("Stop asks one Save dialog: {dialogs:?}") };
    assert_eq!(types, &vec![trace::trace_file()]);
    let default = Path::new(default);
    // The XDG documents folder (XDG_DOCUMENTS_DIR, else ~/Documents);
    // without one, the temporary folder.
    let documents = crate::app_folders::documents().filter(|d| d.is_dir()).unwrap_or_else(std::env::temp_dir);
    assert_eq!(default.parent(), Some(documents.as_path()), "the default folder");
    let name = default.file_name().unwrap().to_string_lossy();
    assert!(name.starts_with("flight-recorder_") && name.ends_with(&format!(".{TRACE_EXTENSION}")), "a dated trace name: {name}");
}

#[test]
fn a_trace_saved_where_the_dialog_chose_replays_the_recorded_figures_and_exports_to_the_chosen_csv() {
    let dir = scratch("save-replay-export");
    let mut fr = started();
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.on_sample(&sample(40.0));
    fr.on_sample(&sample(60.0));
    let trace = fr.finish().unwrap();
    let saved = dir.join("my slowdown.upmtrace");
    let mut actions = Vec::new();
    fr.save_chosen(trace, Some(saved.to_string_lossy().into()), &mut actions);
    assert!(!fr.has_unsaved(), "saved");
    assert_eq!(files_in(&dir), ["my slowdown.upmtrace"]);
    assert!(matches!(actions.as_slice(), [Action::Say(s)] if *s == format!("Saved {}", saved.display())));

    let mut replaying = started();
    assert_eq!(replaying.replay_picked(Ok(Some(saved.to_string_lossy().into()))), None);
    let replay = replaying.replay.as_ref().expect("replaying the saved trace");
    let cpu = |ms| replay.cells_at(ms).into_iter().find(|(p, _)| *p == trace::Panel::PerformanceCores).unwrap().1;
    assert_eq!(cpu(0), [("CPU 0".to_string(), 40.0), ("CPU 1".to_string(), 20.0)], "the figures recorded live");
    assert_eq!(cpu(NORMAL), [("CPU 0".to_string(), 60.0), ("CPU 1".to_string(), 30.0)]);

    let csv = dir.join("chosen.csv");
    let mut actions = Vec::new();
    replaying.export_chosen(Some(csv.to_string_lossy().into()), &mut actions);
    let text = std::fs::read_to_string(&csv).expect("the CSV is written where the dialog chose");
    let _ = std::fs::remove_dir_all(&dir);
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    assert!(lines.next().unwrap().starts_with("Time (ms)"));
    assert_eq!(lines.count(), 2, "one row per sample");
    assert!(matches!(actions.as_slice(), [Action::Say(s)] if *s == format!("Saved {}", csv.display())));
}

/// `trace` saved to a temporary file, whose path comes back.
pub(super) fn trace_file(name: &str, text: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("fr-replay-{name}-{}.upmtrace", std::process::id()));
    std::fs::write(&path, text).unwrap();
    path
}

pub(super) fn recorded_trace() -> Trace {
    let mut fr = started();
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.on_sample(&sample(5.0));
    fr.on_sample(&sample(7.0));
    fr.finish().unwrap()
}

#[test]
fn a_picker_that_cannot_open_says_so_and_replays_nothing() {
    let mut fr = started();
    assert_eq!(fr.replay_picked(Err("no chooser".into())), Some(format!("{} The file dialog could not be shown: no chooser.", tr(replay::PICKER_FAILED))));
    assert!(!fr.is_replaying());
}

#[test]
fn a_cancelled_picker_changes_nothing() {
    let mut fr = started();
    assert_eq!(fr.replay_picked(Ok(None)), None);
    assert!(!fr.is_replaying());
}

#[test]
fn a_saved_trace_replays_until_closed() {
    let trace = recorded_trace();
    let path = trace_file("good", &trace.to_json());
    let mut fr = started();
    let said = fr.replay_picked(Ok(Some(path.to_string_lossy().into())));
    let _ = std::fs::remove_file(&path);
    assert_eq!(said, None);
    assert!(fr.is_replaying());
    fr.close_replay();
    assert!(!fr.is_replaying(), "back to live");
}

#[test]
fn a_rejected_trace_shows_its_reason_and_none_of_its_data() {
    let mut trace = recorded_trace();
    trace.samples[0].t_ms = 7;
    let path = trace_file("late", &trace.to_json());
    let mut fr = started();
    let said = fr.replay_picked(Ok(Some(path.to_string_lossy().into())));
    let _ = std::fs::remove_file(&path);
    assert_eq!(said, Some("The trace must begin at timestamp zero.".to_string()));
    assert!(!fr.is_replaying());
}

#[test]
fn the_trace_open_in_replay_is_the_one_exported() {
    let trace = recorded_trace();
    let path = trace_file("export", &trace.to_json());
    let mut fr = started();
    fr.replay_picked(Ok(Some(path.to_string_lossy().into())));
    let _ = std::fs::remove_file(&path);
    assert_eq!(fr.exportable(), Some(&trace));
    fr.close_replay();
    assert_eq!(fr.exportable(), None, "closed, there is nothing to export");
}

#[test]
fn record_during_a_replay_is_refused_with_a_message() {
    let path = trace_file("rec", &recorded_trace().to_json());
    let mut fr = started();
    fr.replay_picked(Ok(Some(path.to_string_lossy().into())));
    let _ = std::fs::remove_file(&path);
    assert_eq!(fr.record(NORMAL, &sample(1.0)), Err("Close the replay before starting a recording."));
    assert!(!fr.is_recording());
}

#[test]
fn export_is_off_until_a_trace_has_been_recorded() {
    let mut fr = started();
    assert!(fr.exportable().is_none(), "nothing recorded yet");
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.on_sample(&sample(5.0));
    assert!(fr.exportable().is_none(), "the recording is still running");
    fr.stop();
}

#[test]
fn export_offers_the_trace_just_recorded_until_it_is_discarded() {
    let mut fr = started();
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.on_sample(&sample(5.0));
    let trace = fr.finish().unwrap();
    let mut actions = Vec::new();
    fr.offer_save(trace.clone(), &mut actions);
    assert_eq!(fr.exportable(), Some(&trace), "a stopped trace, even unsaved, can be exported");
    fr.discard();
    assert!(fr.exportable().is_none(), "a discarded trace is gone");
}

#[test]
fn turning_off_drops_the_trace_to_export() {
    let mut fr = started();
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.on_sample(&sample(5.0));
    let trace = fr.finish().unwrap();
    fr.offer_save(trace, &mut Vec::new());
    fr.stop();
    assert!(fr.exportable().is_none());
}
