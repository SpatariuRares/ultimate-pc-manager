//! The tree rows: their figures, stale readings, open and closed rows, hidden unavailable readings and find.

use super::super::*;
use crate::sensors::model::{Device, DeviceKind, Group, Reading, Unit};
use std::time::{Duration, Instant};

/// A CPU (temperature, clocks) and a disk (S.M.A.R.T.), read at `at`,
/// with Core Average at `ghz`.
fn frame(seq: u64, ghz: f64, at: Instant) -> Frame {
    let cpu = Device::cpu("CPU");
    let disk = Device::new(DeviceKind::Disk, "disk0", "SSD");
    let readings = vec![
        Reading::measure("cpu.t", cpu.clone(), Group::Temperatures, "Package", Unit::Celsius, "test", at).with(Some(45.0), ""),
        Reading::measure(CORE_AVERAGE, cpu.clone(), Group::Clocks, "Core Average", Unit::Hz, "test", at).with(Some(ghz * 1e9), ""),
        Reading::measure("cpu.p", cpu, Group::Clocks, "CPU 0 Parked", Unit::YesNo { yes: "Parked", no: "Active" }, "test", at)
            .with(Some(0.0), "")
            .counter(),
        Reading::measure("disk.spare", disk.clone(), Group::Smart, "Available Spare", Unit::Percent, "test", at).with(None, "needs administrator"),
        Reading::measure("disk.hours", disk, Group::Smart, "Power On Hours", Unit::Hours, "test", at).with(Some(12_345.0), "").counter(),
    ];
    Frame::build(seq, &[readings], Vec::new())
}

/// The rows of the frame after 2.98 and 5.10 GHz were seen, now at 4.72.
fn rows(view: &View) -> Vec<Row> {
    let t0 = Instant::now();
    // Three reads (statistics count each read once).
    let at = |seq: u64| t0 + Duration::from_millis(seq);
    let mut stats = Stats::default();
    for (seq, ghz) in [(1, 2.98), (2, 5.10), (3, 4.72)] {
        stats.observe(&frame(seq, ghz, at(seq)));
    }
    tree_view(Some(&frame(3, 4.72, at(3))), &stats, view).unwrap()
}

fn at<'a>(rows: &'a [Row], name: &str) -> &'a Row {
    rows.iter().find(|r| r.sensor == name).unwrap_or_else(|| panic!("no row {name}"))
}

fn names(rows: &[Row]) -> Vec<&str> {
    rows.iter().map(|r| r.sensor.as_str()).collect()
}

#[test]
fn a_group_row_sums_up_its_first_reading_with_min_and_max() {
    let rows = rows(&View::default());
    let clocks = at(&rows, "Clocks");
    assert_eq!((clocks.value.as_str(), clocks.min.as_str(), clocks.max.as_str()), ("4.72 GHz", "2.98 GHz", "5.10 GHz"));
    assert_eq!(clocks.group, Some(Group::Clocks), "the group row knows its icon");
    assert_eq!(clocks.expanded, Some(true));
}

#[test]
fn counters_show_only_their_value() {
    let rows = rows(&View::default());
    let hours = at(&rows, "Power On Hours");
    assert_eq!((hours.value.as_str(), hours.min.as_str(), hours.avg.as_str(), hours.max.as_str()), ("12,345 h", "", "", ""));
    let parked = at(&rows, "CPU 0 Parked");
    assert_eq!((parked.value.as_str(), parked.avg.as_str()), ("Active", ""), "a state has no Avg");
}

#[test]
fn a_sensor_row_shows_value_min_avg_and_max() {
    let rows = rows(&View::default());
    let avg = at(&rows, "Core Average");
    assert_eq!((avg.value.as_str(), avg.min.as_str(), avg.avg.as_str(), avg.max.as_str()), ("4.72 GHz", "2.98 GHz", "4.27 GHz", "5.10 GHz"));
}

#[test]
#[cfg(target_os = "linux")]
fn a_root_only_powercap_counter_shows_the_cpu_package_row_needing_permission() {
    use crate::sensors::provider::Provider;
    let zone = "sys/class/powercap/intel-rapl:0";
    let tree = crate::sensors::hwmon::fixture::Tree::empty()
        .file("proc/cpuinfo", "processor\t: 0\nmodel name\t: CPU\n")
        .file(&format!("{zone}/name"), "package-0")
        .folder(&format!("{zone}/energy_uj"));
    let now = Instant::now();
    // The processor's clocks come from another provider, as on a real PC.
    let clocks = vec![Reading::measure(CORE_AVERAGE, Device::cpu("CPU"), Group::Clocks, "Core Average", Unit::Hz, "test", now).with(Some(4.0e9), "")];
    let powers = crate::sensors::rapl::Rapl::at(tree.root()).read(now);
    let rows = tree_view(Some(&Frame::build(1, &[clocks, powers], Vec::new())), &Stats::default(), &View::default()).unwrap();
    let package = at(&rows, "CPU Package");
    assert_eq!((package.value.as_str(), package.unavailable), (crate::sensors::rapl::NEEDS_PERMISSION, true), "never empty, never a zero");
    assert!(names(&rows).contains(&"Powers"), "{:?}", names(&rows));
}

#[test]
fn an_unavailable_reading_shows_why_never_zero() {
    let rows = rows(&View::default());
    let spare = at(&rows, "Available Spare");
    assert_eq!((spare.value.as_str(), spare.unavailable), ("needs administrator", true));
}

#[test]
fn temperatures_follow_the_fahrenheit_setting() {
    let rows = rows(&View { fahrenheit: true, ..View::default() });
    assert_eq!(at(&rows, "Package").value, "113.0 °F");
    assert_eq!(at(&rows, "Package").min, "113.0 °F", "Min/Max too");
    assert_eq!(at(&rows, "Temperatures").value, "113.0 °F");
}

#[test]
fn a_reading_older_than_three_intervals_is_stale() {
    let read = Instant::now();
    let mut stats = Stats::default();
    let f = frame(1, 4.72, read);
    stats.observe(&f);
    let view = |after_ms: u64, interval_ms: u64| View { now: Some(read + Duration::from_millis(after_ms)), interval_ms, ..View::default() };
    let fresh = tree_view(Some(&f), &stats, &view(2_900, 1_000)).unwrap();
    assert_eq!(at(&fresh, "Core Average").value, "4.72 GHz");
    let old = tree_view(Some(&f), &stats, &view(3_100, 1_000)).unwrap();
    assert_eq!(at(&old, "Core Average").value, "4.72 GHz (stale)");
    assert!(at(&old, "Core Average").stale);
    let paused = tree_view(Some(&f), &stats, &view(60_000, 0)).unwrap();
    assert!(!at(&paused, "Core Average").stale, "paused readings are not stale");
}

#[test]
fn a_collapsed_group_hides_its_sensors_but_keeps_its_summary() {
    let mut view = View::default();
    view.collapsed.insert(at(&rows(&view), "Clocks").key.clone());
    let rows = rows(&view);
    assert_eq!(at(&rows, "Clocks").expanded, Some(false));
    assert_eq!(at(&rows, "Clocks").value, "4.72 GHz");
    assert!(!names(&rows).contains(&"Core Average"));
    assert!(names(&rows).contains(&"Package"), "other groups stay open");
}

#[test]
fn a_collapsed_device_hides_its_groups() {
    let mut view = View::default();
    view.collapsed.insert(at(&rows(&view), "CPU").key.clone());
    assert_eq!(names(&rows(&view)), vec!["This PC", "CPU", "SSD", "S.M.A.R.T.", "Available Spare", "Power On Hours"]);
}

#[test]
fn collapse_all_then_expand_all() {
    let at_ = Instant::now();
    let mut view = View::default();
    view.collapse_all(&frame(1, 4.72, at_));
    assert_eq!(names(&rows(&view)), vec!["This PC"]);
    view.expand_all();
    assert_eq!(rows(&view).len(), rows(&View::default()).len());
}

#[test]
fn toggling_a_row_opens_and_closes_it() {
    let mut view = View::default();
    let key = at(&rows(&view), "SSD").key.clone();
    view.toggle(&key);
    assert_eq!(at(&rows(&view), "SSD").expanded, Some(false));
    view.toggle(&key);
    assert_eq!(at(&rows(&view), "SSD").expanded, Some(true));
}

#[test]
fn hiding_unavailable_readings_drops_the_grey_rows_and_emptied_groups() {
    let view = View { hide_unavailable: true, ..View::default() };
    assert_eq!(
        names(&rows(&view)),
        vec!["This PC", "CPU", "Temperatures", "Package", "Clocks", "Core Average", "CPU 0 Parked", "SSD", "S.M.A.R.T.", "Power On Hours"]
    );
    let at_ = Instant::now();
    let cpu = Device::cpu("CPU");
    let grey = Reading::measure("cpu.v", cpu, Group::Voltages, "Core", Unit::Percent, "test", at_).with(None, "no provider on this PC");
    let mut frame = frame(1, 4.72, at_);
    frame = Frame::build(2, &[frame.readings().cloned().chain([grey]).collect()], Vec::new());
    let rows = tree_view(Some(&frame), &Stats::default(), &view).unwrap();
    assert!(!names(&rows).contains(&"Voltages"), "a group with nothing to show goes too");
    let mut closed = View { hide_unavailable: true, ..View::default() };
    closed.collapsed.insert(at(&rows, "CPU").key.clone());
    assert!(names(&rows_of(&frame, &closed)).contains(&"CPU"), "a closed device keeps its row");
}

fn rows_of(frame: &Frame, view: &View) -> Vec<Row> {
    tree_view(Some(frame), &Stats::default(), view).unwrap()
}

#[test]
fn a_device_with_nothing_to_read_is_one_row_saying_why() {
    let at_ = Instant::now();
    let npu = Device::new(DeviceKind::Npu, "npu", "NPU");
    let none = Reading::measure("npu.present", npu, Group::General, "NPU", Unit::YesNo { yes: "Present", no: "None" }, "test", at_)
        .with(None, "No NPU in this PC")
        .counter();
    let f = frame(1, 4.72, at_);
    let f = Frame::build(2, &[f.readings().cloned().chain([none]).collect()], Vec::new());
    let rows = rows_of(&f, &View::default());
    let npu = at(&rows, "NPU");
    assert_eq!((npu.value.as_str(), npu.unavailable, npu.empty, npu.kind), ("No NPU in this PC", true, true, Some(DeviceKind::Npu)));
    assert_eq!(rows.iter().filter(|r| r.sensor == "NPU").count(), 1, "nothing under it");
    let cpu = at(&rows, "CPU");
    assert_eq!((cpu.empty, cpu.kind), (false, Some(DeviceKind::Cpu)), "a device with values opens as before");
    assert_eq!(rows[0].kind, Some(DeviceKind::ThisPc));
}

#[test]
fn find_keeps_the_sensors_whose_name_matches_and_their_headings() {
    let mut view = View { find: "hours".into(), ..View::default() };
    view.collapsed.insert(at(&rows(&View::default()), "SSD").key.clone());
    assert_eq!(names(&rows(&view)), vec!["This PC", "SSD", "S.M.A.R.T.", "Power On Hours"], "a match shows through collapsed rows");
    let none = View { find: "hotspot".into(), ..View::default() };
    assert_eq!(names(&rows(&none)), vec!["This PC"]);
}
