//! The Summary tile, the power mode, the pins and the settings of earlier versions.

use super::*;

fn draw_summary(p: &mut PowerFreq) {
    let (settings, snap) = (Settings::default(), Snapshot::default());
    let ctx = egui::Context::default();
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let mut page = PageContext::new(&settings, &snap);
            // As the host draws the tile: its sensors come from the host's leases.
            page.lease = p.context.as_ref().map(|c| c.leases().lease(crate::addons::leases::Surface::Tile("power-freq")));
            p.summary(ui, &mut page)
        });
    });
}

#[test]
fn settings_add_ons_tells_what_it_needs_before_it_is_turned_on() {
    // Settings › Add-ons shows the running system's, before it is turned on.
    let (host, _) = crate::addons::AddonHost::for_tests(&serde_json::json!({ "power-freq": { "enabled": false } }));
    let d = crate::addons::overview::Overview::of(&host, Some("power-freq")).detail.unwrap();
    let here = requirements_here();
    assert_eq!(d.note, here.note);
    assert!(d.requirements.ends_with(&here.programs.iter().map(|p| format!("Runs {}", tr(*p))).collect::<Vec<_>>()), "{:?}", d.requirements);
}

#[test]
fn without_its_tile_summary_reads_no_sensor() {
    let (ctx, _) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.start(&ctx);
    draw_summary(&mut p);
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(ctx.sensors().threads(), 0);
}

#[test]
fn its_tile_keeps_the_sensors_running_with_the_page_closed_until_summary_is_left() {
    let (ctx, _) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.load_settings(&serde_json::json!({ "summary_tile": true }));
    p.start(&ctx);
    shown(&mut p);
    draw_summary(&mut p);
    ctx.leases().end_frame();
    ctx.leases().end_frame(); // the host drops the page's sensors
    p.page_hidden();
    draw_summary(&mut p);
    std::thread::sleep(Duration::from_millis(30));
    assert!(ctx.sensors().threads() > 0, "the tile still looks at the sensors");
    ctx.leases().end_frame();
    ctx.leases().end_frame(); // Summary is left: the host drops the tile's sensors
    p.summary_hidden();
    until("no sensor thread", || ctx.sensors().threads() == 0);
}

#[test]
fn turning_it_off_stops_the_sensors_of_its_tile_too() {
    let (ctx, _) = AddonContext::recording();
    let mut p = PowerFreq::default();
    p.load_settings(&serde_json::json!({ "summary_tile": true }));
    p.start(&ctx);
    draw_summary(&mut p);
    assert!(ctx.sensors().threads() > 0);
    p.stop();
    ctx.leases().release("power-freq"); // as the host does when it turns an add-on off
    until("no sensor thread", || ctx.sensors().threads() == 0);
}

#[test]
fn the_tile_still_shows_core_average_first() {
    assert_eq!(tile_lines(&made_up_frame(), false), vec!["Core Average: 5.17 GHz"], "nothing else read: only Core Average");
}

/// A CPU's Core Average and, when given, its package power and temperature.
fn cpu_readings(power: Option<f64>, temperature: Option<f64>) -> Vec<Reading> {
    let (at, cpu) = (Instant::now(), Device::cpu("CPU"));
    vec![
        Reading::measure(CORE_AVERAGE, cpu.clone(), Group::Clocks, "Core Average", Unit::Hz, "t", at).with(Some(5.11e9), ""),
        Reading::measure(PACKAGE_POWER, cpu.clone(), Group::Powers, "CPU Package", Unit::Watt, "t", at).with(power, "not read"),
        Reading::measure(PACKAGE_TEMPERATURE, cpu, Group::Temperatures, "Package", Unit::Celsius, "t", at).with(temperature, "not read"),
    ]
}

/// A card's readings with these Board Power and temperature.
fn gpu_readings(key: &str, name: &str, power_w: Option<f64>, temperature_c: Option<f64>) -> Vec<Reading> {
    let sample = crate::sensors::gpu::GpuSample { power_w, temperature_c, ..Default::default() };
    sample.readings(&Device::gpu(key, name), "t", "not read", Instant::now())
}

/// A disk's S.M.A.R.T. Health row: its words, or unread.
fn health(n: u32, words: Option<&str>) -> Vec<Reading> {
    let disk = Device::new(DeviceKind::Disk, &format!("disk{n}"), &format!("Disk {n}"));
    vec![Reading::state(&format!("disk{n}.smart.health"), disk, Group::Smart, "Health", "t", Instant::now()).with_text(words.map(String::from), "needs administrator")]
}

#[test]
fn the_tile_adds_the_package_power_and_temperature_only_when_read() {
    assert_eq!(
        tile_lines(&Frame::build(1, &[cpu_readings(Some(41.26), Some(50.0))], Vec::new()), true),
        vec!["Core Average: 5.11 GHz", "Package temperature: 122.0 °F", "Package power: 41.3 W"]
    );
    assert_eq!(tile_lines(&Frame::build(1, &[cpu_readings(Some(41.26), None)], Vec::new()), false), vec!["Core Average: 5.11 GHz", "Package power: 41.3 W"], "no temperature: no line");
    assert_eq!(tile_lines(&Frame::build(1, &[cpu_readings(None, None)], Vec::new()), false), vec!["Core Average: 5.11 GHz"]);
}

#[test]
fn the_tile_has_a_line_per_gpu_with_its_board_power_and_temperature() {
    let one = Frame::build(1, &[cpu_readings(None, None), gpu_readings("0", "RTX 4080", Some(285.3), Some(64.0))], Vec::new());
    assert_eq!(tile_lines(&one, false), vec!["Core Average: 5.11 GHz", "RTX 4080: 285.3 W, 64.0 °C"]);
    let two = Frame::build(
        1,
        &[cpu_readings(None, None), gpu_readings("0", "RTX 4080", Some(285.3), Some(64.0)), gpu_readings("1", "Radeon 780M", None, Some(51.0)), gpu_readings("2", "Basic Display", None, None)],
        Vec::new(),
    );
    assert_eq!(tile_lines(&two, true), vec!["Core Average: 5.11 GHz", "RTX 4080: 285.3 W, 147.2 °F", "Radeon 780M: 123.8 °F"], "a card with nothing read has no line");
}

/// Linux: Power & Freq on the test context (recording runner) whose power
/// profile service last answered `store` (the test's own, as the reader's
/// last answer is in the app).
#[cfg(target_os = "linux")]
fn power_mode_page(remember: fn(Option<crate::sensors::power_plan::Service>), current: fn() -> Option<crate::sensors::power_plan::Service>) -> (PowerFreq, std::sync::Arc<crate::platform::RecordingRunner>) {
    let (ctx, runner) = AddonContext::recording();
    let mut p = PowerFreq { power_mode: power_mode::Switcher::new(remember, current), ..PowerFreq::default() };
    p.start(&ctx);
    (p, runner)
}

#[cfg(target_os = "linux")]
#[test]
fn choosing_a_power_mode_on_the_page_sets_it_and_shows_what_the_service_then_reports() {
    use crate::platform::{Launch, When};
    use crate::sensors::power_plan::linux_tests::{answer, service};
    use std::sync::Mutex;
    static LAST: Mutex<Option<crate::sensors::power_plan::Service>> = Mutex::new(None);
    fn remember(s: Option<crate::sensors::power_plan::Service>) {
        *LAST.lock().unwrap() = s;
    }
    fn current() -> Option<crate::sensors::power_plan::Service> {
        LAST.lock().unwrap().clone()
    }
    remember(Some(service("balanced")));
    let (mut p, runner) = power_mode_page(remember, current);
    assert!(crate::test_ui::page_text(|ui, page| p.ui(ui, page)).contains("Balanced"), "the active mode next to Power mode");
    runner.prepare(When::Nth(0), 0, "()\n");
    runner.prepare(When::Nth(1), 0, &answer("power-saver"));
    assert!(p.choose_power_mode("power-saver"), "as the control does when Power saving is picked");
    until("the switch ends", || !p.power_mode.running());
    let set: Vec<String> = [
        "call", "--system", "--dest", "org.freedesktop.UPower.PowerProfiles", "--object-path", "/org/freedesktop/UPower/PowerProfiles",
        "--method", "org.freedesktop.DBus.Properties.Set", "org.freedesktop.UPower.PowerProfiles", "ActiveProfile", "<'power-saver'>",
    ]
    .map(String::from)
    .to_vec();
    let first = runner.launches().into_iter().next();
    assert!(matches!(&first, Some(Launch::Run { program, args, .. }) if program == "gdbus" && *args == set), "{first:?}");
    let text = crate::test_ui::page_text(|ui, page| p.ui(ui, page));
    assert!(text.contains("Power mode\nPower saving"), "the re-read mode: {text}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_refused_power_mode_on_the_page_says_nothing_was_changed() {
    use crate::platform::When;
    use crate::sensors::power_plan::linux_tests::service;
    use std::sync::Mutex;
    static LAST: Mutex<Option<crate::sensors::power_plan::Service>> = Mutex::new(None);
    fn remember(s: Option<crate::sensors::power_plan::Service>) {
        *LAST.lock().unwrap() = s;
    }
    fn current() -> Option<crate::sensors::power_plan::Service> {
        LAST.lock().unwrap().clone()
    }
    remember(Some(service("balanced")));
    let (mut p, runner) = power_mode_page(remember, current);
    runner.prepare(When::Nth(0), 1, "Error: GDBus.Error:org.freedesktop.DBus.Error.AccessDenied: Not authorized to perform operation\n");
    assert!(p.choose_power_mode("performance"));
    until("the switch ends", || !p.power_mode.running());
    let text = crate::test_ui::page_text(|ui, page| p.ui(ui, page));
    assert!(text.contains("Power mode\nBalanced"), "the mode stays: {text}");
    assert!(text.contains("The system did not allow changing the power mode. Nothing was changed."), "{text}");
}

#[cfg(target_os = "linux")]
#[test]
fn the_tile_shows_the_linux_power_mode_when_it_is_read() {
    let profile = |active: &str| Reading::state(crate::sensors::power_plan::PROFILE, Device::cpu("CPU"), Group::General, "Power Profile", "t", Instant::now()).with_text(Some(active.into()), "");
    let read = Frame::build(1, &[cpu_readings(None, None), vec![profile("Power saving")]], Vec::new());
    assert_eq!(tile_lines(&read, false), vec!["Core Average: 5.11 GHz", "Power mode: Power saving"]);
    assert_eq!(tile_lines(&Frame::build(1, &[cpu_readings(None, None)], Vec::new()), false), vec!["Core Average: 5.11 GHz"], "no service: no line");
}

#[test]
fn the_tile_says_healthy_or_the_first_smart_problem() {
    let healthy = Frame::build(1, &[cpu_readings(None, None), health(0, Some("Healthy")), health(1, None), health(2, Some("Healthy"))], Vec::new());
    assert_eq!(tile_lines(&healthy, false), vec!["Core Average: 5.11 GHz", "S.M.A.R.T.: Healthy"]);
    let problem = Frame::build(
        1,
        &[cpu_readings(None, None), health(0, Some("Healthy")), health(1, Some("Warning: SMART threshold exceeded (Reallocated Sectors)")), health(2, Some("Warning: spare below threshold"))],
        Vec::new(),
    );
    assert_eq!(tile_lines(&problem, false), vec!["Core Average: 5.11 GHz", "S.M.A.R.T.: Warning: SMART threshold exceeded (Reallocated Sectors)"]);
    let unread = Frame::build(1, &[cpu_readings(None, None), health(0, None)], Vec::new());
    assert_eq!(tile_lines(&unread, false), vec!["Core Average: 5.11 GHz"], "no disk read: no line");
}

#[test]
fn the_tile_has_no_line_for_a_value_this_pc_does_not_read() {
    let (at, cpu) = (Instant::now(), Device::cpu("CPU"));
    let nothing = vec![Reading::measure(CORE_AVERAGE, cpu, Group::Clocks, "Core Average", Unit::Hz, "t", at).with(None, "not read")];
    assert!(tile_lines(&Frame::build(1, &[nothing], Vec::new()), false).is_empty());
    assert!(tile_lines(&Frame::build(1, &[], Vec::new()), false).is_empty());
}

#[test]
fn pinned_sensors_follow_the_built_in_lines_in_their_order() {
    let frame = Frame::build(1, &[cpu_readings(Some(41.26), None), health(0, Some("Healthy"))], Vec::new());
    let pinned = vec![PACKAGE_POWER.to_string(), "disk7.smart.health".to_string(), PACKAGE_TEMPERATURE.to_string()];
    assert_eq!(
        pinned_lines(&frame, &pinned, false),
        vec!["CPU Package: 41.3 W", "disk7.smart.health: not on this PC", "Package: not read"],
        "in the pinned order; a missing id says so; a known but unread one gives its reason"
    );
    let mut tile = tile_lines(&frame, false);
    tile.extend(pinned_lines(&frame, &pinned, false));
    assert_eq!(tile[..3], ["Core Average: 5.11 GHz", "Package power: 41.3 W", "S.M.A.R.T.: Healthy"], "the #192 lines come first, unchanged");
    assert_eq!(tile.len(), 6);
    assert!(pinned_lines(&frame, &[], false).is_empty(), "nothing pinned: no extra line");
}

#[test]
fn a_pinned_temperature_follows_the_app_unit() {
    let frame = Frame::build(1, &[cpu_readings(None, Some(50.0))], Vec::new());
    assert_eq!(pinned_lines(&frame, &[PACKAGE_TEMPERATURE.to_string()], true), vec!["Package: 122.0 °F"]);
}

#[test]
fn pins_are_toggled_kept_in_order_and_saved_under_pinned() {
    let mut p = PowerFreq::default();
    p.load_settings(&serde_json::json!({ "other": 1 }));
    p.toggle_pin(PACKAGE_POWER);
    p.toggle_pin(CORE_AVERAGE);
    p.toggle_pin(BASE_HZ);
    assert!(p.is_pinned(CORE_AVERAGE));
    assert_eq!(p.pin_label(CORE_AVERAGE), UNPIN);
    assert_eq!(p.pin_label(PACKAGE_TEMPERATURE), PIN);
    p.toggle_pin(CORE_AVERAGE);
    assert!(!p.is_pinned(CORE_AVERAGE), "pressed again: unpinned");
    let saved = p.settings();
    assert_eq!(saved["pinned"], serde_json::json!([PACKAGE_POWER, BASE_HZ]), "ordered as pinned");
    assert_eq!(saved["other"], 1, "other settings are kept");
    let mut again = PowerFreq::default();
    again.load_settings(&saved);
    assert_eq!(again.pinned(), [PACKAGE_POWER.to_string(), BASE_HZ.to_string()], "pins survive a restart");
    again.toggle_pin(PACKAGE_POWER);
    again.toggle_pin(BASE_HZ);
    let saved = again.settings();
    assert!(saved.get("pinned").is_none(), "nothing pinned: the key goes");
    assert_eq!(saved["other"], 1);
}

#[test]
fn settings_saved_by_the_earlier_version_still_load() {
    let saved = serde_json::json!({
        "selected": "cpu.core3.parked",
        "collapsed": ["d:cpu", "g:cpu/Clocks"],
        "summary_tile": true,
        "show_unavailable": false,
        "smart_probe": true,
        "other": 1
    });
    let mut p = PowerFreq::default();
    p.load_settings(&saved);
    assert_eq!(p.selected(), "cpu.core3.parked");
    assert_eq!(p.view.collapsed, ["d:cpu".to_string(), "g:cpu/Clocks".to_string()].into_iter().collect());
    assert_eq!(p.prefs, Prefs { summary_tile: true, show_unavailable: false, smart_probe: true, ..Prefs::default() });
    assert_eq!(p.settings(), saved, "written back under the same keys");
}
