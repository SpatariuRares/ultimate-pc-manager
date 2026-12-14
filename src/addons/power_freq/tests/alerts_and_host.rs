//! Alerts, and the sensor service as the host runs it for the page and the tile.

use super::*;

/// An alert the made-up CPU always triggers: Core Average above 0 Hz,
/// at once.
pub(super) fn always_triggered() -> serde_json::Value {
    serde_json::json!({ "metric": CORE_AVERAGE, "comparison": "above", "threshold": 0.0, "duration_s": 0 })
}

#[test]
fn one_alert_keeps_the_sensors_running_with_the_page_closed_and_none_without() {
    let (ctx, _) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.start(&ctx);
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(ctx.sensors().threads(), 0, "no alert: no background work");
    assert_eq!(p.threads(), 0);
    p.add_alert();
    until("a sensor thread for the alert", || ctx.sensors().threads() > 0);
    assert_eq!(p.threads(), 1, "the watcher, page never shown");
    p.delete_alert(0);
    until("no sensor thread", || ctx.sensors().threads() == 0);
    assert_eq!(p.threads(), 0);
}

/// A host with Power & Freq alone (and `section` as saved settings).
fn power_freq_host(section: &serde_json::Value) -> crate::addons::AddonHost {
    let entries = vec![crate::addons::Entry::Addon(Box::<PowerFreq>::default())];
    crate::addons::AddonHost::for_tests_with(entries, section).0
}

/// One frame through the host with the page and/or the tile drawn.
fn draw_surfaces(host: &mut crate::addons::AddonHost, page_shown: bool, tile_shown: bool) {
    let (settings, snap) = (Settings::default(), Snapshot::default());
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            if page_shown {
                host.ui("power-freq", ui, &mut PageContext::new(&settings, &snap));
            }
            if tile_shown {
                host.summary_tiles(ui, &mut PageContext::new(&settings, &snap));
            }
        });
    });
    host.end_frame();
}

fn tile_host() -> crate::addons::AddonHost {
    power_freq_host(&serde_json::json!({ "power-freq": { "settings": { "summary_tile": true } } }))
}

#[test]
fn the_host_stops_the_service_one_frame_after_the_tile_is_no_longer_drawn() {
    let mut host = tile_host();
    for _ in 0..3 {
        draw_surfaces(&mut host, false, true);
        assert!(host.context.sensors().threads() > 0, "drawn in every frame");
    }
    host.end_frame(); // the first frame without the tile
    until("no sensor thread", || host.context.sensors().threads() == 0);
}

#[test]
fn with_page_and_tile_shown_hiding_one_keeps_the_service_and_hiding_both_stops_it() {
    let mut host = tile_host();
    draw_surfaces(&mut host, true, true);
    draw_surfaces(&mut host, false, true); // page hidden
    draw_surfaces(&mut host, false, true);
    std::thread::sleep(Duration::from_millis(30));
    assert!(host.context.sensors().threads() > 0, "the tile still looks");
    draw_surfaces(&mut host, true, false); // the tile is hidden, the page is back
    draw_surfaces(&mut host, true, false);
    std::thread::sleep(Duration::from_millis(30));
    assert!(host.context.sensors().threads() > 0, "the page still looks");
    host.end_frame();
    until("no sensor thread", || host.context.sensors().threads() == 0);
}

/// Power & Freq inside a host, with a handle on it to look at what its
/// statistics show.
struct Hosted(std::sync::Arc<std::sync::Mutex<PowerFreq>>);

impl Addon for Hosted {
    fn id(&self) -> &'static str {
        "power-freq"
    }
    fn name(&self) -> &'static str {
        "Power & Freq"
    }
    fn description(&self) -> &'static str {
        "Power & Freq, hosted for a test."
    }
    fn requirements(&self) -> Requirements {
        self.0.lock().unwrap().requirements()
    }
    fn consumption(&self) -> Consumption {
        self.0.lock().unwrap().consumption()
    }
    fn start(&mut self, context: &AddonContext) {
        self.0.lock().unwrap().start(context);
    }
    fn stop(&mut self) {
        self.0.lock().unwrap().stop();
    }
    fn load_settings(&mut self, saved: &serde_json::Value) {
        self.0.lock().unwrap().load_settings(saved);
    }
    fn page_hidden(&mut self) {
        self.0.lock().unwrap().page_hidden();
    }
    fn summary_hidden(&mut self) {
        self.0.lock().unwrap().summary_hidden();
    }
    fn summary(&mut self, ui: &mut Ui, page: &mut PageContext) {
        self.0.lock().unwrap().summary(ui, page);
    }
    fn ui(&mut self, ui: &mut Ui, page: &mut PageContext) {
        self.0.lock().unwrap().ui(ui, page);
    }
}

/// A host with Power & Freq (its Summary tile on) and a handle on it.
fn hosted_with_tile() -> (crate::addons::AddonHost, std::sync::Arc<std::sync::Mutex<PowerFreq>>) {
    let power_freq = std::sync::Arc::default();
    let entries = vec![crate::addons::Entry::Addon(Box::new(Hosted(std::sync::Arc::clone(&power_freq))))];
    let section = serde_json::json!({ "power-freq": { "settings": { "summary_tile": true } } });
    (crate::addons::AddonHost::for_tests_with(entries, &section).0, power_freq)
}

#[test]
fn power_freq_is_told_what_the_recorder_can_do_before_its_page_is_drawn() {
    use crate::addons::Recording;
    let power_freq = std::sync::Arc::<std::sync::Mutex<PowerFreq>>::default();
    let entries = vec![
        crate::addons::Entry::Addon(Box::<crate::addons::flight_recorder::FlightRecorder>::default()),
        crate::addons::Entry::Addon(Box::new(Hosted(std::sync::Arc::clone(&power_freq)))),
    ];
    let mut host = crate::addons::AddonHost::for_tests_with(entries, &serde_json::json!({})).0;
    let told = |host: &mut crate::addons::AddonHost| {
        draw_surfaces(host, true, false);
        power_freq.lock().unwrap().recording
    };
    assert_eq!(told(&mut host), Recording::Ready, "the recorder is on and can start");
    let (settings, snap) = (Settings::default(), Snapshot::default());
    assert_eq!(host.record_sensors(true, &mut PageContext::new(&settings, &snap)), Ok(()));
    assert_eq!(told(&mut host), Recording::Running, "told in the frame that draws it");
    host.set_enabled("flight-recorder", false);
    host.answer_off(crate::addons::OffAnswer::Discard);
    assert_eq!(told(&mut host), Recording::Off, "the recorder is off");
}

#[test]
fn statistics_survive_the_page_to_the_tile_and_reset_when_neither_is_shown() {
    let (mut host, power_freq) = hosted_with_tile();
    let min_max = || power_freq.lock().unwrap().stats.min_max(CORE_AVERAGE);
    until("the page has statistics", || {
        draw_surfaces(&mut host, true, false);
        min_max().is_some()
    });
    let since = power_freq.lock().unwrap().stats.since();
    draw_surfaces(&mut host, true, true);
    draw_surfaces(&mut host, false, true); // the page is left
    draw_surfaces(&mut host, false, true);
    assert!(min_max().is_some(), "the tile went on with the page's statistics");
    assert_eq!(power_freq.lock().unwrap().stats.since(), since, "same epoch");
    draw_surfaces(&mut host, false, false); // Summary is left too
    until("no sensor thread", || host.context.sensors().threads() == 0);
    assert_eq!(min_max(), None, "neither is shown: the statistics are gone");
}

#[test]
fn reset_statistics_works_with_only_the_tile_shown() {
    let (mut host, power_freq) = hosted_with_tile();
    until("the tile has statistics", || {
        draw_surfaces(&mut host, false, true);
        power_freq.lock().unwrap().stats.min_max(CORE_AVERAGE).is_some()
    });
    std::thread::sleep(Duration::from_millis(1100)); // the epoch is in whole seconds
    let before = crate::platform::local_secs();
    power_freq.lock().unwrap().reset_statistics();
    assert!(power_freq.lock().unwrap().stats.since() >= before, "the epoch is the reset's time");
}

#[test]
fn the_host_runs_the_sensors_while_the_page_is_drawn_and_has_none_a_frame_after() {
    let mut host = power_freq_host(&serde_json::json!({}));
    for _ in 0..3 {
        draw_surfaces(&mut host, true, false);
        assert!(host.context.sensors().threads() > 0);
    }
    host.end_frame();
    until("no sensor thread", || host.context.sensors().threads() == 0);
}

#[test]
fn turning_it_off_through_the_host_stops_a_service_only_its_page_kept() {
    let mut host = power_freq_host(&serde_json::json!({}));
    draw_surfaces(&mut host, true, false);
    assert!(host.context.sensors().threads() > 0);
    host.set_enabled("power-freq", false);
    until("no sensor thread", || host.context.sensors().threads() == 0);
}

#[test]
fn an_alert_keeps_the_service_running_after_the_page_is_hidden() {
    let power_freq = std::sync::Arc::<std::sync::Mutex<PowerFreq>>::default();
    let entries = vec![crate::addons::Entry::Addon(Box::new(Hosted(std::sync::Arc::clone(&power_freq))))];
    let section = serde_json::json!({ "power-freq": { "settings": { "alerts": [always_triggered()] } } });
    let mut host = crate::addons::AddonHost::for_tests_with(entries, &section).0;
    draw_surfaces(&mut host, true, false);
    // The watcher's thread takes its own interest when it starts: wait
    // until it has (it evaluated a frame) before the page lets go of its.
    until("the alert's watcher has a frame", || power_freq.lock().unwrap().watcher.as_ref().is_some_and(|w| w.frame().is_some()));
    host.end_frame(); // the page is not drawn any more
    std::thread::sleep(Duration::from_millis(50));
    assert!(host.context.sensors().threads() > 0, "the alert still watches");
    host.set_enabled("power-freq", false);
    until("no sensor thread", || host.context.sensors().threads() == 0);
}

#[test]
fn saved_alerts_watch_from_the_start_and_stop_when_it_is_turned_off() {
    let (ctx, _) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.load_settings(&serde_json::json!({ "alerts": [always_triggered()] }));
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(ctx.sensors().threads(), 0, "off: nothing runs");
    p.start(&ctx);
    until("a sensor thread for the alert", || ctx.sensors().threads() > 0);
    p.stop();
    assert_eq!(p.threads(), 0, "off: its watcher ended");
    until("no sensor thread", || ctx.sensors().threads() == 0);
}

#[test]
fn a_triggered_alert_shows_one_notification() {
    let (ctx, runner) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.load_settings(&serde_json::json!({ "alerts": [always_triggered()] }));
    p.start(&ctx);
    let notes = || runner.launches().into_iter().filter(|l| matches!(l, crate::platform::Launch::Notify { .. })).collect::<Vec<_>>();
    until("the notification", || !notes().is_empty());
    std::thread::sleep(Duration::from_millis(600));
    match &notes()[..] {
        [crate::platform::Launch::Notify { title, body }] => {
            assert!(title.starts_with("Alert: Core Average"), "{title}");
            assert!(body.starts_with("Above 0 MHz for 0 s (now "), "{body}");
        }
        other => panic!("one notification expected, got {other:?}"),
    }
    assert!(p.alerted(CORE_AVERAGE), "its row is highlighted");
    assert!(!p.alerted(BASE_HZ));
}

#[cfg(target_os = "linux")]
#[test]
fn a_notification_that_cannot_show_still_leaves_the_alert_triggered_with_its_time_and_says_why() {
    let (ctx, runner) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.load_settings(&serde_json::json!({ "alerts": [always_triggered()] }));
    p.start(&ctx);
    assert_eq!(p.notification_problem(), None, "nothing said before a notification failed");
    until("the alert", || p.alerted(CORE_AVERAGE));
    let tracked = p.watcher.as_ref().map(|w| w.tracked()).unwrap_or_default();
    assert!(tracked[0].status.last_triggered.is_some(), "its last-triggered time is kept: {tracked:?}");
    runner.fail_notifications("This desktop has no notification service.");
    let words = settings_words(&mut p);
    assert!(words.iter().any(|w| w == "This desktop has no notification service."), "{words:?}");
    assert!(words.iter().any(|w| w.starts_with("Triggered · today at ")), "{words:?}");
    p.stop();
}

#[test]
fn alerts_are_listed_edited_deleted_and_saved_under_alerts() {
    let (ctx, _) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.load_settings(&serde_json::json!({ "other": 1 }));
    p.start(&ctx);
    p.add_alert();
    p.add_alert();
    p.alerts[1].comparison = alerts::Comparison::Below;
    p.alerts[1].threshold = alerts::stored(Unit::Celsius, 50.0, true);
    p.alerts[1].duration_s = 30;
    let saved = p.settings();
    assert_eq!(saved["other"], 1, "other settings are kept");
    assert_eq!(saved["alerts"][0], serde_json::json!({ "metric": PACKAGE_TEMPERATURE, "comparison": "above", "threshold": 90.0, "duration_s": 10 }));
    assert_eq!(saved["alerts"][1]["comparison"], "below");
    assert!((saved["alerts"][1]["threshold"].as_f64().unwrap() - 10.0).abs() < 1e-9, "50 °F is stored as 10 °C");
    let mut again = PowerFreq::default();
    again.load_settings(&saved);
    assert_eq!(again.alerts(), p.alerts(), "listed again after a restart");
    again.delete_alert(0);
    again.delete_alert(0);
    let saved = again.settings();
    assert!(saved.get("alerts").is_none(), "no alert left: the key goes");
    assert_eq!(saved["other"], 1);
    p.stop();
}

#[test]
fn settings_with_alerts_still_round_trip_the_earlier_keys() {
    let saved = serde_json::json!({
        "selected": "cpu.core3.parked",
        "collapsed": ["d:cpu"],
        "summary_tile": true,
        "show_unavailable": false,
        "smart_probe": true,
        "history_window_s": 120,
        "alerts": [always_triggered()],
        "other": 1
    });
    let mut p = PowerFreq::default();
    p.load_settings(&saved);
    assert_eq!(p.prefs, Prefs { summary_tile: true, show_unavailable: false, smart_probe: true, history_window_s: 120 });
    assert_eq!(p.alerts().len(), 1);
    assert_eq!(p.settings(), saved, "written back under the same keys");
    assert!(PowerFreq::default().settings().is_null(), "untouched: still nothing saved");
}

#[test]
fn settings_with_pins_still_round_trip_the_earlier_keys() {
    let saved = serde_json::json!({
        "selected": "cpu.core3.parked",
        "collapsed": ["d:cpu"],
        "summary_tile": true,
        "show_unavailable": false,
        "smart_probe": true,
        "history_window_s": 120,
        "alerts": [always_triggered()],
        "pinned": [PACKAGE_TEMPERATURE, CORE_AVERAGE],
        "other": 1
    });
    let mut p = PowerFreq::default();
    p.load_settings(&saved);
    assert_eq!(p.prefs, Prefs { summary_tile: true, show_unavailable: false, smart_probe: true, history_window_s: 120 });
    assert_eq!(p.alerts().len(), 1);
    assert_eq!(p.pinned(), [PACKAGE_TEMPERATURE.to_string(), CORE_AVERAGE.to_string()]);
    assert_eq!(p.settings(), saved, "written back under the same keys");
    let mut pinned_only = PowerFreq::default();
    pinned_only.toggle_pin(CORE_AVERAGE);
    assert_eq!(pinned_only.settings()["pinned"], serde_json::json!([CORE_AVERAGE]), "a pin alone is saved");
}

#[test]
fn its_graph_window_is_saved_only_when_not_the_default_minute() {
    let mut p = PowerFreq::default();
    p.load_settings(&serde_json::json!({ "history_window_s": 120, "summary_tile": true }));
    assert_eq!(p.prefs.history_window(), Duration::from_secs(120));
    assert_eq!(p.settings()["history_window_s"], 120, "written back");
    p.prefs.history_window_s = DEFAULT_HISTORY_WINDOW_S;
    assert!(p.settings().get("history_window_s").is_none(), "back to a minute: not written");
    assert_eq!(PowerFreq::default().prefs.history_window(), Duration::from_secs(60), "a minute by default");
}

#[test]
fn untouched_it_keeps_no_settings_and_shows_everything_without_a_tile() {
    let p = PowerFreq::default();
    assert!(p.settings().is_null());
    assert_eq!(p.prefs, Prefs { summary_tile: false, show_unavailable: true, smart_probe: false, history_window_s: 60 });
    let mut broken = PowerFreq::default();
    broken.load_settings(&serde_json::json!({ "collapsed": 3, "summary_tile": "yes" }));
    assert_eq!(broken.prefs, Prefs::default(), "unreadable fields give their defaults");
    assert!(broken.view.collapsed.is_empty());
}

#[test]
fn copy_reading_copies_the_selected_sensor() {
    let (ctx, _) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.start(&ctx);
    shown(&mut p);
    let frame = ctx.leases().ask(crate::addons::leases::Surface::Page("power-freq")).latest().unwrap();
    let action = p.copy_reading(&frame);
    let want = format!("Core Average (Test CPU › Clocks): 5.17 GHz, Min 5.17 GHz, Avg 5.17 GHz, Max 5.17 GHz, {}, read from {}", p.stats.since_text(), crate::sensors::cpu::SOURCE);
    assert!(
        matches!(&action, Some(crate::platform::Action::Copy(t)) if *t == want),
        "got {:?}",
        action.map(|_| ())
    );
}
