//! The status band, the line under it and the KPI tiles.

use super::*;

#[test]
fn the_band_says_how_far_above_or_below_the_base_the_cores_run() {
    assert_eq!(band(Some(5.11e9), Some(4.70e9), None), "Cores run at 5.11 GHz, 9% above the 4.70 GHz base");
    assert_eq!(band(Some(2.35e9), Some(4.70e9), None), "Cores run at 2.35 GHz, 50% below the 4.70 GHz base");
    assert_eq!(band(Some(4.71e9), Some(4.70e9), None), "Cores run at 4.71 GHz, at the 4.70 GHz base");
    assert_eq!(band(Some(800.0e6), Some(4.70e9), None), "Cores run at 800 MHz, 83% below the 4.70 GHz base");
    assert_eq!(band(Some(5.11e9), None, None), "Cores run at 5.11 GHz");
    assert_eq!(band(None, Some(4.70e9), None), "The cores' clock is not available");
}

#[test]
fn below_the_base_the_band_says_the_limit_reason_when_one_is_known() {
    assert_eq!(band(Some(2.35e9), Some(4.70e9), Some("power")), "Cores run at 2.35 GHz, 50% below the 4.70 GHz base: power limit");
    assert_eq!(
        band(Some(2.35e9), Some(4.70e9), Some("thermal, power")),
        "Cores run at 2.35 GHz, 50% below the 4.70 GHz base: thermal, power limit"
    );
    assert_eq!(band(Some(2.35e9), Some(4.70e9), None), "Cores run at 2.35 GHz, 50% below the 4.70 GHz base", "no reason known");
    assert_eq!(band(Some(5.11e9), Some(4.70e9), Some("power")), "Cores run at 5.11 GHz, 9% above the 4.70 GHz base", "above the base: no cause");
    assert_eq!(band(Some(4.71e9), Some(4.70e9), Some("power")), "Cores run at 4.71 GHz, at the 4.70 GHz base", "at the base: no cause");
}

#[test]
fn the_status_band_takes_the_limit_reason_from_the_limits_group() {
    use crate::sensors::cpu::{CoreSample, CpuSample};
    let sample = |flags: u32| CpuSample {
        name: "Test CPU".into(),
        base_mhz: Some(4_700.0),
        performance_percent: Some(50.0),
        utilization_percent: Some(10.0),
        cores: (0..2).map(|_| CoreSample { performance_limit_percent: Some(50.0), limit_flags: Some(flags), ..Default::default() }).collect(),
    };
    let band_of = |flags| status(&Frame::build(1, &[sample(flags).readings(std::time::Instant::now(), crate::availability::Availability::everything())], Vec::new()), false).band;
    assert_eq!(band_of(0x2), "Cores run at 2.35 GHz, 50% below the 4.70 GHz base: power limit");
    assert_eq!(band_of(0), "Cores run at 2.35 GHz, 50% below the 4.70 GHz base", "nothing limits the cores");
}

pub(super) fn made_up_frame() -> std::sync::Arc<Frame> {
    let (ctx, _) = AddonContext::recording();
    let interest = ctx.sensors().interest();
    until("a frame", || interest.latest().is_some());
    interest.latest().unwrap()
}

#[test]
fn under_the_band_come_the_reported_clock_parked_processors_plan_and_power_source() {
    let s = status(&made_up_frame(), false);
    assert_eq!(s.band, "Cores run at 5.17 GHz, 10% above the 4.70 GHz base");
    assert_eq!(
        s.details,
        vec!["Reported 4.70 GHz", "1 logical processor parked", "Ultimate Performance", "Power source: no provider on this PC yet"]
    );
}

#[test]
fn the_package_temperature_joins_the_line_under_the_band_when_known() {
    let cpu = Device::cpu("AMD Ryzen 5 7600X");
    let at = Instant::now();
    let known = Frame::build(1, &[vec![Reading::measure(PACKAGE_TEMPERATURE, cpu.clone(), Group::Temperatures, "CPU Package", Unit::Celsius, "AMD Ryzen Master SDK", at).with(Some(71.5), "")]], Vec::new());
    assert_eq!(status(&known, false).details.last().map(String::as_str), Some("Package 71.5 °C"));
    assert_eq!(status(&known, true).details.last().map(String::as_str), Some("Package 160.7 °F"), "in the app's unit");
    let grey = Frame::build(1, &[vec![Reading::measure(PACKAGE_TEMPERATURE, cpu, Group::Temperatures, "CPU Package", Unit::Celsius, "AMD Ryzen Master SDK", at).with(None, crate::sensors::amd_addon::NEEDS_SDK)]], Vec::new());
    assert_eq!(status(&grey, false).details.len(), 4, "not known: not on the line");
    assert!(status(&grey, false).details.iter().all(|d| !d.starts_with("Package")));
}

#[test]
fn the_kpi_tiles_show_core_average_base_power_source_and_thermal_state_or_why_not() {
    let tiles = status(&made_up_frame(), false).tiles;
    let names: Vec<_> = tiles.iter().map(|t| t.0).collect();
    assert_eq!(names, vec!["Core Average", "Base frequency", "Power source", "Thermal state"]);
    assert_eq!((tiles[0].1.as_str(), tiles[1].1.as_str()), ("5.17 GHz", "4.70 GHz"));
    assert_eq!(tiles[3].1, "no provider on this PC yet", "a missing tile says why");
    assert_eq!(status(&made_up_frame(), false).missing, vec![false, false, true, true], "and is drawn grey");
}

#[test]
fn under_the_tiles_come_core_averages_min_max_and_the_logical_processors() {
    let frame = made_up_frame();
    let mut stats = Stats::default();
    stats.observe(&frame);
    let notes = tile_notes(&frame, &stats);
    assert_eq!(notes[0].as_deref(), Some("Min 5.17 GHz · Max 5.17 GHz"));
    assert!(notes[1].as_deref().is_some_and(|n| n.ends_with("logical processors")), "got {:?}", notes[1]);
    assert_eq!((notes[2].as_deref(), notes[3].as_deref()), (None, None), "no battery reading: nothing to add");
}

#[test]
fn a_gpu_heading_carries_its_clock_power_and_memory_line() {
    use crate::sensors::gpu::GpuSample;
    let card = Device::gpu("gpu0", "NVIDIA GeForce RTX 4080");
    let s = GpuSample { graphics_mhz: Some(2730.0), memory_mhz: Some(11201.0), power_w: Some(285.26), ..Default::default() };
    let frame = Frame::build(1, &[s.readings(&card, "NVML", "-", Instant::now())], Vec::new());
    let rows = tree(Some(&frame), &Stats::default()).unwrap();
    let heading = rows.iter().find(|r| r.sensor == "NVIDIA GeForce RTX 4080").unwrap();
    assert_eq!((heading.depth, heading.value.as_str()), (1, "Clock 2.73 GHz   Power 285.3 W   Memory 11.20 GHz"));
}

#[test]
fn page_requests_reach_it_by_its_alias() {
    assert!(PowerFreq::default().aliases().contains(&"power-and-freq"));
}

#[test]
fn the_platform_keeps_no_power_and_freq_code() {
    let platform = [crate::test_sources::shipped("src/app.rs"), crate::test_sources::shipped("src/page_perf.rs")].concat();
    for crate::test_sources::Source { path: file, text: src, .. } in &platform {
        for word in ["freq_hist", "power_info", concat!("Power", "Info"), "power_freq"] {
            assert!(!src.contains(word), "{file} still has {word}");
        }
    }
    for crate::test_sources::Source { path: file, text: addon, .. } in &crate::test_sources::shipped("src/addons/power_freq.rs") {
        assert!(!addon.contains(concat!("Power", "Info")), "the power info block left the add-on ({file})");
        assert!(!addon.contains(concat!("fn on_", "sample")), "the clock history lives in the sensor service ({file})");
    }
}
