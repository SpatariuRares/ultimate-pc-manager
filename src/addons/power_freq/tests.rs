use super::*;
use crate::platform::AddonContext;
use crate::sampler::Snapshot;
use crate::settings::Settings;
use std::time::{Duration, Instant};

fn draw(p: &mut PowerFreq) {
    let (settings, snap) = (Settings::default(), Snapshot::default());
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let mut page = PageContext::new(&settings, &snap);
            // As the host draws the page: its sensors come from the host's leases.
            page.lease = p.context.as_ref().map(|c| c.leases().lease(crate::addons::leases::Surface::Page("power-freq")));
            p.ui(ui, &mut page)
        });
    });
}

/// Alerts and pins as if their [`crate::addons::FEATURE_TIERS`] lines said Paid.
fn paid_features(id: &str) -> Tier {
    if id == alerts::TIER_ID || id == PINS_TIER_ID {
        Tier::Paid
    } else {
        crate::addons::tier_of(id)
    }
}

#[test]
fn alerts_and_pins_follow_their_tier_lines() {
    let (ctx, _) = AddonContext::recording();
    let mut shipped = PowerFreq::default();
    shipped.start(&ctx);
    assert_eq!(shipped.alerts_offered(), crate::addons::tier_of("power-freq.alerts") == Tier::Free);
    assert_eq!(shipped.pins_offered(), crate::addons::tier_of("power-freq.pins") == Tier::Free);
    shipped.stop();
    let mut p = PowerFreq { tiers: Tiers(paid_features), ..PowerFreq::default() };
    p.load_settings(&serde_json::json!({ "alerts": [always_triggered()], "pinned": [BASE_HZ] }));
    p.start(&ctx);
    assert!(!p.alerts_offered() && !p.pins_offered());
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(p.threads(), 0, "a Paid alerts line: saved alerts are not watched");
    p.add_alert();
    assert_eq!(p.alerts().len(), 1, "nor added");
    p.toggle_pin(CORE_AVERAGE);
    assert!(!p.is_pinned(CORE_AVERAGE), "a Paid pins line: nothing is pinned");
    assert_eq!(p.settings()["pinned"], serde_json::json!([BASE_HZ]), "the saved choices are kept");
    p.stop();
}

fn until(what: &str, mut cond: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !cond() {
        assert!(Instant::now() < end, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Draws the page until the first frame arrived.
fn shown(p: &mut PowerFreq) {
    until("the first frame", || {
        draw(p);
        p.stats.min_max(CORE_AVERAGE).is_some()
    });
}

#[test]
fn record_with_flight_recorder_follows_flight_recorders_state() {
    use crate::addons::flight_recorder::PAUSED;
    assert_eq!(record_action(Recording::Ready), RecordAction::Record(None));
    assert_eq!(record_action(Recording::Off), RecordAction::Record(Some(tr(FLIGHT_RECORDER_OFF))), "off, saying why");
    assert_eq!(record_action(Recording::Locked(PAUSED)), RecordAction::Record(Some(tr(PAUSED))), "locked, saying why");
    assert_eq!(record_action(Recording::Running), RecordAction::Recording, "Recording… with Stop");
}

#[test]
fn pressing_the_action_asks_the_host_to_start_or_stop_the_recording() {
    let mut p = PowerFreq::default();
    assert_eq!(p.record_request(), None, "Flight Recorder is off until the host says otherwise");
    p.recording = Recording::Ready;
    assert_eq!(p.record_request(), Some(Action::RecordSensors(true)));
    p.recording = Recording::Running;
    assert_eq!(p.record_request(), Some(Action::RecordSensors(false)));
    p.recording = Recording::Locked(crate::addons::flight_recorder::SAVE_OR_DISCARD_FIRST);
    assert_eq!(p.record_request(), None);
}

#[test]
fn restart_as_administrator_reopens_this_page_elevated() {
    let (ctx, runner) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.start(&ctx);
    assert!(p.restart_as_administrator().is_err(), "the test executor launches nothing");
    let args = vec!["--page".to_string(), "power-freq".to_string()];
    assert_eq!(runner.launches(), vec![crate::platform::Launch::Elevated(args)]);
}

#[cfg(target_os = "linux")]
#[test]
fn on_linux_the_manual_smart_probe_asks_the_disk_provider_for_one_read_without_restarting() {
    let (ctx, runner) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.start(&ctx);
    let before = crate::sensors::disk::probe_requests();
    assert_eq!(p.manual_smart_probe(), Ok(()));
    assert!(crate::sensors::disk::probe_requests() > before, "one probe asked for");
    assert!(runner.launches().is_empty(), "the app is not restarted: the disk provider runs smartctl through pkexec");
    assert_eq!(p.settings()["smart_probe"], serde_json::Value::Bool(true), "consent saved");
    assert!(!tr(SMART_PROBE_WARNING).contains("Windows"), "{}", tr(SMART_PROBE_WARNING));
}

#[cfg(target_os = "macos")]
#[test]
fn on_macos_the_smart_probe_warning_names_the_mac_not_another_system() {
    assert!(!tr(SMART_PROBE_WARNING).contains("Windows"), "{}", tr(SMART_PROBE_WARNING));
    assert!(tr(SMART_PROBE_WARNING).contains("the Mac"), "{}", tr(SMART_PROBE_WARNING));
}

#[cfg(not(target_os = "linux"))]
#[test]
fn the_manual_smart_probe_remembers_the_consent_and_asks_for_administrator() {
    let (ctx, runner) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.start(&ctx);
    assert!(runner.launches().is_empty(), "nothing probes until the user asks");
    assert!(p.manual_smart_probe().is_err(), "the test executor launches nothing");
    let args = vec!["--page".to_string(), "power-freq".to_string()];
    assert_eq!(runner.launches(), vec![crate::platform::Launch::Elevated(args)], "not elevated: reopens this page elevated");
    assert_eq!(p.settings()["smart_probe"], serde_json::Value::Bool(true), "consent saved for the elevated copy");
}

#[test]
fn get_amds_add_on_opens_amds_page() {
    let (ctx, runner) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.start(&ctx);
    let _ = p.get_amd_addon();
    assert_eq!(runner.launches(), vec![crate::platform::Launch::Open(crate::sensors::amd_addon::AMD_URL.into())]);
}

#[test]
fn turning_it_on_reads_no_sensor_until_its_page_is_shown() {
    let (ctx, runner) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.start(&ctx);
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(ctx.sensors().threads(), 0);
    assert!(runner.launches().is_empty(), "starting launches nothing");
}

#[test]
fn the_sensors_run_while_the_page_is_shown_and_stop_when_it_is_hidden() {
    let (ctx, _) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.start(&ctx);
    shown(&mut p);
    assert!(ctx.sensors().threads() > 0);
    ctx.leases().end_frame();
    ctx.leases().end_frame(); // the host drops the page's sensors one frame after
    p.page_hidden();
    until("no sensor thread", || ctx.sensors().threads() == 0);
    assert_eq!(p.stats.min_max(CORE_AVERAGE), None, "nobody else holds interest: the statistics are gone");
}

#[test]
fn statistics_survive_leaving_and_reopening_the_page_while_someone_holds_interest() {
    let (ctx, _) = AddonContext::recording();
    let recorder = ctx.sensors().interest(); // e.g. the Flight Recorder
    let mut p = PowerFreq::default();
    p.start(&ctx);
    shown(&mut p);
    let since = p.stats.since();
    p.page_hidden();
    draw(&mut p);
    assert!(p.stats.min_max(CORE_AVERAGE).is_some(), "reopened: the statistics went on");
    assert_eq!(p.stats.since(), since, "same epoch");
    drop(recorder);
}

#[test]
fn reset_statistics_starts_a_new_epoch_now() {
    let (ctx, _) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.start(&ctx);
    shown(&mut p);
    let before = crate::platform::local_secs();
    p.reset_statistics();
    assert!(p.stats.since() >= before, "the epoch is the reset's time");
    assert!(p.stats.since_text().starts_with("since "));
}

#[test]
fn turning_it_off_stops_the_sensors_and_forgets_min_and_max() {
    let (ctx, _) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.start(&ctx);
    shown(&mut p);
    p.stop();
    ctx.leases().release("power-freq"); // as the host does when it turns an add-on off
    until("no sensor thread", || ctx.sensors().threads() == 0);
    assert_eq!(p.stats.min_max(CORE_AVERAGE), None);
}

#[test]
fn the_page_waits_for_the_first_answer_of_every_sensor() {
    assert_eq!(tree(None, &Stats::default()), None);
}

#[test]
fn the_page_shows_the_hardware_monitoring_chips_temperatures_fans_and_voltages_with_their_labels() {
    use crate::sensors::hwmon::{fixture::Tree, Hwmon};
    let tree_on_disk = Tree::desktop();
    let root = tree_on_disk.root();
    let service = crate::sensors::SensorService::new(vec![std::sync::Arc::new(move || Box::new(Hwmon::at(root.clone(), "Test CPU")))]);
    let interest = service.interest();
    until("a frame", || interest.latest().is_some());
    let frame = interest.latest().unwrap();
    let rows = tree(Some(&frame), &Stats::default()).unwrap();
    let shown: Vec<(u8, &str, &str)> = rows.iter().map(|r| (r.depth, r.sensor.as_str(), r.value.as_str())).collect();
    for row in [
        (1, "Test CPU", ""),
        (3, "CPU Package", "45.2 °C"),
        (3, "Tccd1", "38.0 °C"),
        (1, "nct6798", ""),
        (3, "SYSTIN", "32.0 °C"),
        (3, "nct6798 Temperature 2", "40.5 °C"),
        (3, "Vcore", "1.032 V"),
        (3, "nct6798 Fan 1", "1,200 RPM"),
        (3, "CPU Fan", "850 RPM"),
    ] {
        assert!(shown.iter().any(|s| s.0 == row.0 && s.1 == row.1 && (row.2.is_empty() || s.2 == row.2)), "no row {row:?} in {shown:?}");
    }
}

/// The page's rows with the power-supply tree `tree` as the system's.
#[cfg(target_os = "linux")]
fn power_supply_rows(supplies: crate::sensors::hwmon::fixture::Tree) -> Vec<(u8, String, String)> {
    use crate::sensors::power::PowerStatusProvider;
    let root = supplies.root();
    let service = crate::sensors::SensorService::new(vec![std::sync::Arc::new(move || Box::new(PowerStatusProvider::at(root.clone())))]);
    let interest = service.interest();
    until("a frame", || interest.latest().is_some());
    let frame = interest.latest().unwrap();
    tree(Some(&frame), &Stats::default()).unwrap().into_iter().map(|r| (r.depth, r.sensor, r.value)).collect()
}

#[cfg(target_os = "linux")]
fn has(rows: &[(u8, String, String)], depth: u8, sensor: &str, value: &str) -> bool {
    rows.iter().any(|r| r.0 == depth && r.1 == sensor && (value.is_empty() || r.2 == value))
}

#[test]
#[cfg(target_os = "linux")]
fn the_page_shows_a_linux_batterys_charge_rate_and_health_from_its_energy_figures() {
    use crate::sensors::hwmon::fixture::Tree;
    // A laptop battery reporting energy (µWh, µW), draining.
    let rows = power_supply_rows(
        Tree::empty()
            .file("sys/class/power_supply/AC/type", "Mains")
            .file("sys/class/power_supply/AC/online", "0")
            .file("sys/class/power_supply/BAT0/type", "Battery")
            .file("sys/class/power_supply/BAT0/present", "1")
            .file("sys/class/power_supply/BAT0/model_name", "5B10W13930")
            .file("sys/class/power_supply/BAT0/status", "Discharging")
            .file("sys/class/power_supply/BAT0/capacity", "76")
            .file("sys/class/power_supply/BAT0/energy_now", "34200000")
            .file("sys/class/power_supply/BAT0/energy_full", "45000000")
            .file("sys/class/power_supply/BAT0/energy_full_design", "50000000")
            .file("sys/class/power_supply/BAT0/power_now", "12000000"),
    );
    for (depth, sensor, value) in [(1, "5B10W13930", ""), (3, "Battery Charge", "76 %"), (3, "Charging", "No"), (3, "Charge Rate", "draining at 12 W"), (3, "Condition", "90 %")] {
        assert!(has(&rows, depth, sensor, value), "no row {:?} in {rows:?}", (depth, sensor, value));
    }
}

#[test]
#[cfg(target_os = "linux")]
fn the_page_shows_a_linux_batterys_charge_rate_and_health_from_its_charge_figures() {
    use crate::sensors::hwmon::fixture::Tree;
    // A battery reporting charge (µAh, µA, µV) and no capacity file, charging.
    let rows = power_supply_rows(
        Tree::empty()
            .file("sys/class/power_supply/BAT1/type", "Battery")
            .file("sys/class/power_supply/BAT1/status", "Charging")
            .file("sys/class/power_supply/BAT1/charge_now", "2000000")
            .file("sys/class/power_supply/BAT1/charge_full", "4000000")
            .file("sys/class/power_supply/BAT1/charge_full_design", "5000000")
            .file("sys/class/power_supply/BAT1/current_now", "2000000")
            .file("sys/class/power_supply/BAT1/voltage_now", "12500000"),
    );
    for (depth, sensor, value) in [(1, "Battery", ""), (3, "Battery Charge", "50 %"), (3, "Charging", "Yes"), (3, "Charge Rate", "charging at 25 W"), (3, "Condition", "80 %")] {
        assert!(has(&rows, depth, sensor, value), "no row {:?} in {rows:?}", (depth, sensor, value));
    }
}

#[test]
#[cfg(target_os = "linux")]
fn a_linux_desktop_without_battery_shows_no_battery_rows() {
    use crate::sensors::hwmon::fixture::Tree;
    // A desktop: mains power and a wireless mouse's battery, no system battery.
    let rows = power_supply_rows(
        Tree::empty()
            .file("sys/class/power_supply/AC/type", "Mains")
            .file("sys/class/power_supply/AC/online", "1")
            .file("sys/class/power_supply/hidpp_battery_0/type", "Battery")
            .file("sys/class/power_supply/hidpp_battery_0/scope", "Device")
            .file("sys/class/power_supply/hidpp_battery_0/capacity", "40"),
    );
    assert!(rows.iter().all(|r| !["Battery Charge", "Charging", "Charge Rate", "Condition", "Battery"].contains(&r.1.as_str())), "{rows:?}");
    assert!(rows.iter().all(|r| r.2 != "No battery in this PC"), "{rows:?}");
}

#[test]
fn the_tree_shows_this_pc_the_cpu_its_groups_and_min_max() {
    let (ctx, _) = AddonContext::recording();
    let interest = ctx.sensors().interest();
    until("a frame", || interest.latest().is_some());
    let frame = interest.latest().unwrap();
    let mut stats = Stats::default();
    stats.observe(&frame);
    let rows = tree(Some(&frame), &stats).unwrap();
    let at = |name: &str| rows.iter().find(|r| r.sensor == name).unwrap_or_else(|| panic!("no row {name}"));
    assert_eq!((rows[0].depth, rows[0].sensor.as_str()), (0, "This PC"));
    assert_eq!(at("Test CPU").depth, 1);
    let groups: Vec<_> = rows.iter().filter(|r| r.depth == 2).map(|r| r.sensor.as_str()).collect();
    assert_eq!(groups, vec!["Utilization", "Clocks", "Limits", "Idle states", "Levels (Energy Perf)", "General"]);
    assert_eq!(at("Package Limit Reasons").value, "none");
    assert_eq!(at("Package C1").value, "80 %");
    assert_eq!(at("Governor").value, "Ultimate Performance");
    assert_eq!(at("Energy Performance Preference").value, "0 %");
    assert_eq!(at("Base Frequency").value, "4.70 GHz");
    let avg = at("Core Average");
    assert_eq!((avg.value.as_str(), avg.min.as_str(), avg.max.as_str()), ("5.17 GHz", "5.17 GHz", "5.17 GHz"));
    let parked = at("CPU 3 Parked");
    assert_eq!((parked.value.as_str(), parked.min.as_str()), ("Parked", ""), "a state has no Min/Max");
    assert_eq!(at("CPU 0 Max Clock").value, "5.10 GHz");
}

mod alerts_and_host;
mod page_and_settings;
mod status_band;
mod tile;
mod view;

use alerts_and_host::always_triggered;
use page_and_settings::requirements_here;
#[cfg(target_os = "linux")]
use page_and_settings::settings_words;
use status_band::made_up_frame;
