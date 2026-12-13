//! The capabilities one add-on lends another: unsaved work, waiting to close,
//! sensor recording and Processes columns.

use super::*;

/// An add-on that reads the sensors and holds work closing would lose.
struct LooksAndKeeps(bool);

impl UnsavedWork for LooksAndKeeps {
    fn unsaved_work(&self) -> Option<&'static str> {
        self.0.then_some("Not saved.")
    }
    fn save_work(&mut self) -> bool {
        true
    }
}

impl Addon for LooksAndKeeps {
    test_addon!("keeps", "Keeps", "Reads sensors and holds work.");
    fn ui(&mut self, _: &mut egui::Ui, page: &mut PageContext) {
        if let Some(sensors) = page.sensors() {
            sensors.latest();
        }
    }
    fn offers(&mut self, asked: Asked) -> Option<Capability<'_>> {
        match asked {
            Asked::UnsavedWork => Some(Capability::UnsavedWork(self)),
            _ => None,
        }
    }
    fn stop(&mut self) {
        self.0 = false; // the work is gone
    }
}

#[test]
fn discarding_the_work_on_the_close_question_stops_the_sensors_the_add_on_kept_running() {
    let (mut host, _) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(LooksAndKeeps(true)))], &json!({}));
    draw_page(&mut host, "keeps");
    assert!(sensor_threads(&host) > 0);
    assert!(!host.request_close(), "it holds work");
    assert!(host.answer_close(OffAnswer::Discard));
    until("no sensor thread", || sensor_threads(&host) == 0);
}

/// An add-on with a series running: it gives a reason to wait before
/// the app closes.
struct Series(bool);

impl CloseWait for Series {
    fn close_reason(&self) -> Option<String> {
        self.0.then(|| "A series is running.".to_string())
    }
}

impl Addon for Series {
    test_addon!("series", "Series", "Runs a series.");
    fn ui(&mut self, _: &mut egui::Ui, _: &mut PageContext) {}
    fn offers(&mut self, asked: Asked) -> Option<Capability<'_>> {
        match asked {
            Asked::CloseWait => Some(Capability::CloseWait(self)),
            _ => None,
        }
    }
}

#[test]
fn an_add_on_that_waits_gives_its_reason_to_close_only_while_it_is_on_and_works() {
    let (mut host, _) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(Series(true)))], &json!({}));
    assert_eq!(host.close_questions(), vec!["A series is running.".to_string()]);
    host.set_enabled("series", false);
    assert!(host.close_questions().is_empty(), "off: closing does not wait for it");
    let (mut idle, _) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(Series(false)))], &json!({}));
    assert!(idle.close_questions().is_empty(), "nothing runs: closes without asking");
}

/// An add-on that records sensors for other pages: Ready, or Running
/// once asked to start.
struct Records(bool);

impl SensorRecorder for Records {
    fn sensor_recording(&self, _interval_ms: u64) -> Recording {
        if self.0 {
            Recording::Running
        } else {
            Recording::Ready
        }
    }
    fn set_sensor_recording(&mut self, on: bool, _page: &mut PageContext) -> Result<(), &'static str> {
        self.0 = on;
        Ok(())
    }
}

impl Addon for Records {
    test_addon!("records", "Records", "Records sensors.");
    fn ui(&mut self, _: &mut egui::Ui, _: &mut PageContext) {}
    fn offers(&mut self, asked: Asked) -> Option<Capability<'_>> {
        match asked {
            Asked::SensorRecorder => Some(Capability::SensorRecorder(self)),
            _ => None,
        }
    }
}

/// A recorder with its own id, Ready until it is asked to start; it
/// notes in the log that it was started.
struct NamedRecorder(&'static str, std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>);

impl SensorRecorder for NamedRecorder {
    fn sensor_recording(&self, _interval_ms: u64) -> Recording {
        Recording::Ready
    }
    fn set_sensor_recording(&mut self, on: bool, _page: &mut PageContext) -> Result<(), &'static str> {
        if on {
            self.1.lock().unwrap().push(self.0);
        }
        Ok(())
    }
}

impl Addon for NamedRecorder {
    fn id(&self) -> &'static str {
        self.0
    }
    fn name(&self) -> &'static str {
        self.0
    }
    fn description(&self) -> &'static str {
        "A named recorder."
    }
    fn requirements(&self) -> Requirements {
        Requirements::default()
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: Declared::NONE, network: Declared::NONE, disk: Declared::NONE, when: "Never" }
    }
    fn tier(&self) -> Tier {
        Tier::Free
    }
    fn ui(&mut self, _: &mut egui::Ui, _: &mut PageContext) {}
    fn offers(&mut self, asked: Asked) -> Option<Capability<'_>> {
        match asked {
            Asked::SensorRecorder => Some(Capability::SensorRecorder(self)),
            _ => None,
        }
    }
}

/// A recorder in an operation that cannot be interrupted: turned off,
/// it is stopping.
struct RecorderKeeping;

impl SensorRecorder for RecorderKeeping {
    fn sensor_recording(&self, _interval_ms: u64) -> Recording {
        Recording::Ready
    }
    fn set_sensor_recording(&mut self, _on: bool, _page: &mut PageContext) -> Result<(), &'static str> {
        Ok(())
    }
}

impl Addon for RecorderKeeping {
    test_addon!("keeping-recorder", "Keeping recorder", "Records and holds work.");
    fn ui(&mut self, _: &mut egui::Ui, _: &mut PageContext) {}
    fn offers(&mut self, asked: Asked) -> Option<Capability<'_>> {
        match asked {
            Asked::SensorRecorder => Some(Capability::SensorRecorder(self)),
            _ => None,
        }
    }
    fn uninterruptible(&self) -> bool {
        true
    }
}

/// A page that notes what the host told it about the sensor recording.
struct Shows(std::sync::Arc<std::sync::Mutex<Option<Recording>>>);

impl Addon for Shows {
    test_addon!("shows", "Shows", "Offers to record.");
    fn ui(&mut self, _: &mut egui::Ui, page: &mut PageContext) {
        *self.0.lock().unwrap() = Some(page.recording);
    }
}

/// What the page "shows" is told by `host` when it is drawn.
fn recording_shown_by(host: &mut AddonHost, told: &std::sync::Mutex<Option<Recording>>) -> Option<Recording> {
    frame(|ui, page| {
        host.ui("shows", ui, page);
    });
    told.lock().unwrap().take()
}

fn record(host: &mut AddonHost, on: bool) -> Result<(), &'static str> {
    let (settings, sample) = (Settings::default(), Snapshot::default());
    host.record_sensors(on, &mut PageContext::new(&settings, &sample))
}

/// What a Processes-column test add-on was asked: `(hidden, revealed pids)`.
type ColumnLog = std::sync::Arc<std::sync::Mutex<(u32, Vec<u32>)>>;

/// An add-on that offers a Processes column of its own; it has no page
/// of the kind Connections has.
struct Counts(ColumnLog);

impl ProcessColumnProvider for Counts {
    fn process_column(&self) -> ProcessColumn {
        ProcessColumn { title: "Counts", menu_item: "Go to counts" }
    }
    fn process_figures(&mut self, _settings: &Settings) -> Option<HashMap<u32, usize>> {
        Some(HashMap::from([(7, 3)]))
    }
    fn process_column_hidden(&mut self) {
        self.0.lock().unwrap().0 += 1;
    }
    fn reveal_process(&mut self, pid: u32) {
        self.0.lock().unwrap().1.push(pid);
    }
}

impl Addon for Counts {
    test_addon!("counts", "Counts", "Counts per process.");
    fn ui(&mut self, _: &mut egui::Ui, _: &mut PageContext) {}
    fn offers(&mut self, asked: Asked) -> Option<Capability<'_>> {
        match asked {
            Asked::ProcessColumn => Some(Capability::ProcessColumn(self)),
            _ => None,
        }
    }
}

fn counts_host() -> (AddonHost, ColumnLog) {
    let log = ColumnLog::default();
    let entries = vec![Entry::Addon(Box::new(Records(false))), Entry::Addon(Box::new(Counts(std::sync::Arc::clone(&log))))];
    (AddonHost::for_tests_with(entries, &json!({})).0, log)
}

#[test]
fn a_processes_column_comes_from_whichever_addon_offers_it_while_that_addon_is_on() {
    let (mut host, _) = counts_host();
    let column = ProcessColumn { title: "Counts", menu_item: "Go to counts" };
    assert_eq!(host.process_columns(), [("counts", column)]);
    assert_eq!(host.process_figures("counts", &Settings::default()), Some(HashMap::from([(7, 3)])));
    host.set_enabled("counts", false);
    assert!(host.process_columns().is_empty(), "no column while it is off");
    assert_eq!(host.process_figures("counts", &Settings::default()), None);
}

#[test]
fn go_to_a_process_reaches_the_offering_addon_only_while_it_is_on() {
    let (mut host, log) = counts_host();
    assert!(host.reveal_process("counts", 42));
    assert!(!host.reveal_process("records", 42), "an add-on that offers no column is not asked");
    host.set_enabled("counts", false);
    assert!(!host.reveal_process("counts", 42));
    assert_eq!(log.lock().unwrap().1, [42]);
}

#[test]
fn a_column_no_longer_drawn_is_told_to_drop_what_only_it_needs() {
    let (mut host, log) = counts_host();
    host.process_figures("counts", &Settings::default());
    host.end_frame();
    assert_eq!(log.lock().unwrap().0, 0, "still drawn in the last frame");
    host.end_frame();
    assert_eq!(log.lock().unwrap().0, 1);
}

#[test]
fn a_page_starts_and_stops_another_addons_sensor_recording_through_the_host() {
    let told = std::sync::Arc::default();
    let entries = vec![Entry::Addon(Box::new(Shows(std::sync::Arc::clone(&told)))), Entry::Addon(Box::new(Records(false)))];
    let (mut host, _) = AddonHost::for_tests_with(entries, &json!({}));
    assert_eq!(recording_shown_by(&mut host, &told), Some(Recording::Ready), "the page is told before it is drawn");
    assert_eq!(record(&mut host, true), Ok(()));
    assert_eq!(recording_shown_by(&mut host, &told), Some(Recording::Running), "the page follows the recorder's state");
    assert_eq!(record(&mut host, false), Ok(()));
    assert_eq!(recording_shown_by(&mut host, &told), Some(Recording::Ready));
}

#[test]
fn a_disabled_recorder_says_off() {
    let told = std::sync::Arc::default();
    let entries = vec![Entry::Addon(Box::new(Shows(std::sync::Arc::clone(&told)))), Entry::Addon(Box::new(Records(false)))];
    let (mut host, _) = AddonHost::for_tests_with(entries, &json!({}));
    host.set_enabled("records", false);
    assert_eq!(recording_shown_by(&mut host, &told), Some(Recording::Off), "off is told too");
    assert_eq!(record(&mut host, true), Err(crate::i18n::t(RECORDING_OFF)), "nothing starts while it is off");
}

#[test]
fn without_an_addon_that_records_sensors_the_recording_is_off() {
    let told = std::sync::Arc::default();
    let (mut host, _) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(Shows(std::sync::Arc::clone(&told))))], &json!({}));
    assert_eq!(recording_shown_by(&mut host, &told), Some(Recording::Off));
    assert_eq!(record(&mut host, true), Err(crate::i18n::t(RECORDING_OFF)));
}

#[test]
fn a_stopping_recorder_does_not_count() {
    let told = std::sync::Arc::default();
    let entries = vec![Entry::Addon(Box::new(Shows(std::sync::Arc::clone(&told)))), Entry::Addon(Box::new(RecorderKeeping))];
    let (mut host, _) = AddonHost::for_tests_with(entries, &json!({}));
    assert_eq!(recording_shown_by(&mut host, &told), Some(Recording::Ready), "on: it counts");
    host.set_enabled("keeping-recorder", false);
    assert_eq!(recording_shown_by(&mut host, &told), Some(Recording::Off), "stopping: it does not count");
    assert_eq!(record(&mut host, true), Err(crate::i18n::t(RECORDING_OFF)));
}

#[test]
fn with_two_recorders_the_first_in_registry_order_answers() {
    let log = std::sync::Arc::default();
    let entries = vec![Entry::Addon(Box::new(NamedRecorder("first", std::sync::Arc::clone(&log)))), Entry::Addon(Box::new(NamedRecorder("second", std::sync::Arc::clone(&log))))];
    let (mut host, _) = AddonHost::for_tests_with(entries, &json!({}));
    assert_eq!(record(&mut host, true), Ok(()));
    assert_eq!(*log.lock().unwrap(), ["first"]);
    host.set_enabled("first", false);
    assert_eq!(record(&mut host, true), Ok(()));
    assert_eq!(*log.lock().unwrap(), ["first", "second"], "with the first off, the next one answers");
}
