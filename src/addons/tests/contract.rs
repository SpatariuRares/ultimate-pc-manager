//! The contract every registered add-on keeps. Each test loops over the
//! registry, so a new add-on is covered without new tests.

use super::*;

mod off_and_close;

/// The registry the contract runs on: the real one plus the fake
/// add-on, added the way any new add-on is (one registry line).
fn registry() -> Vec<Entry> {
    crate::addons::fake::test_registry()
}

/// A test host on that registry.
fn host(section: &serde_json::Value) -> (AddonHost, std::sync::Arc<crate::platform::RecordingRunner>) {
    AddonHost::for_tests_with(registry(), section)
}

fn addon_ids() -> Vec<&'static str> {
    registry().iter().filter(|e| matches!(e, Entry::Addon(_))).map(|e| e.id()).collect()
}

#[test]
fn the_feature_tier_lines_name_no_addon() {
    let ids = addon_ids();
    for (id, _) in FEATURE_TIERS {
        assert!(!ids.contains(id), "{id} is an add-on: its tier belongs to its registry row");
    }
}

#[test]
fn power_freq_alerts_ship_free() {
    assert_eq!(tier_of(crate::addons::power_freq::alerts::TIER_ID), Tier::Free);
}

#[test]
fn power_freq_pins_ship_free() {
    assert_eq!(tier_of(crate::addons::power_freq::PINS_TIER_ID), Tier::Free);
}

#[test]
fn every_addon_is_free() {
    for entry in crate::addons::registry() {
        if let Entry::Addon(a) = entry {
            assert_eq!(a.tier(), Tier::Free, "{}", a.id());
        }
    }
    assert_eq!(tier_of("not-in-the-table"), Tier::Free);
}

#[test]
fn a_new_addon_is_covered_without_new_tests() {
    assert!(addon_ids().contains(&"fake"), "the fake add-on's registry line puts it under the contract");
}

/// A section where only `id` is on.
fn alone(id: &str) -> serde_json::Value {
    let mut section = json!({});
    for other in addon_ids() {
        section[other] = json!({ "enabled": other == id });
    }
    section
}

/// Uses every hook the host routes for `id`: `[refresh, sample, page,
/// status-bar area]`.
fn use_every_hook(host: &mut AddonHost, id: &str) -> Vec<bool> {
    let mut routed = vec![host.refresh(id), host.on_sample(&busy_sample()).contains(&id)];
    // egui may run a frame's closure twice (layout passes): note
    // whether the page was drawn at all.
    let (mut drawn, mut status) = (false, false);
    frame(|ui, page| {
        drawn |= host.ui(id, ui, page);
        host.summary_tiles(ui, page);
        host.settings_sections(ui, page);
        status |= host.status_bar_areas(ui, page).contains(&id);
    });
    routed.push(drawn);
    routed.push(status);
    routed
}

/// A sample from a big, busy PC: many cores, processes and adapters.
fn busy_sample() -> Snapshot {
    use crate::sampler::{NetRow, ProcRow};
    Snapshot {
        cpu_total: 37.5,
        cpu_per_core: (0..64).map(|i| (i % 100) as f32).collect(),
        cpu_freq_mhz: 3_400,
        cpu_freqs: (0..64).map(|i| 2_000 + i * 37).collect(),
        procs: (0..600).map(|i| ProcRow { pid: i, name: format!("proc{i}.exe"), cpu: (i % 7) as f32, ..Default::default() }).collect(),
        net: (0..4).map(|i| NetRow { rx_bps: 1e6, tx_bps: 2e5, ..Default::default() }).collect(),
        mem_total: 64 << 30,
        mem_used: 20 << 30,
        ..Default::default()
    }
}

#[test]
fn the_sample_hook_stays_within_its_budget() {
    const RUNS: u32 = 500;
    let sample = busy_sample();
    for id in addon_ids() {
        let (mut host, _) = host(&alone(id));
        host.on_sample(&sample); // first sample: allocations
        let t = std::time::Instant::now();
        for _ in 0..RUNS {
            host.on_sample(&sample);
        }
        let each = t.elapsed() / RUNS;
        assert!(each < SAMPLE_HOOK_BUDGET, "{id} took {each:?} per sample (budget {SAMPLE_HOOK_BUDGET:?})");
    }
}

#[test]
fn ids_are_stable_lowercase_and_unique() {
    let ids = addon_ids();
    assert_eq!(ids, addon_ids(), "the same ids every time");
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        assert!(!id.is_empty());
        assert!(id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'), "{id} is not lowercase");
        assert!(seen.insert(id), "duplicate id {id}");
    }
}

#[test]
fn only_an_addon_that_is_on_and_has_a_page_menu_shows_it_in_the_header() {
    let drawn = |section: &serde_json::Value, id: &str| {
        let (mut host, _) = host(section);
        let mut shown = false;
        frame(|ui, page| shown |= host.header_menu(id, ui, page));
        shown
    };
    assert!(drawn(&alone("disk-space"), "disk-space"), "Disk Space has its menu");
    assert!(!drawn(&alone("power-freq"), "disk-space"), "off: no menu");
    assert!(!drawn(&alone("disk-space"), "processes"), "a core page has none");
    assert!(!drawn(&json!({}), "unknown"));
}

#[test]
fn only_an_addon_that_is_on_and_asks_for_it_shows_its_menu_in_the_menu_bar() {
    let drawn = |section: &serde_json::Value, id: &str| {
        let (mut host, _) = host(section);
        let (mut bar, mut header) = (false, false);
        frame(|ui, page| {
            bar |= host.menu_bar_menu(id, ui, page);
            header |= host.header_menu(id, ui, page);
        });
        (bar, header)
    };
    assert_eq!(drawn(&alone("benchmarks"), "benchmarks"), (true, false), "Benchmarks: in the menu bar only");
    assert_eq!(drawn(&alone("disk-space"), "disk-space"), (false, true), "Disk Space: in the header only");
    assert_eq!(drawn(&alone("disk-space"), "benchmarks"), (false, false), "off: no menu");
    assert_eq!(drawn(&alone("benchmarks"), "processes"), (false, false), "a core page has none");
}

#[test]
fn only_an_addon_that_is_on_and_has_a_subtitle_shows_it_next_to_the_title() {
    let subtitle = |section: &serde_json::Value, id: &str| host(section).0.subtitle(id);
    assert_eq!(subtitle(&alone("connections"), "connections"), Some("Connection Management"));
    assert_eq!(subtitle(&alone("disk-space"), "connections"), None, "off: no subtitle");
    assert_eq!(subtitle(&alone("disk-space"), "disk-space"), None, "Disk Space has none");
    assert_eq!(subtitle(&alone("disk-space"), "processes"), None, "a core page has none");
}

#[test]
fn only_an_addon_that_is_on_draws_its_header_status() {
    let drawn = |section: &serde_json::Value, id: &str| {
        let (mut host, _) = host(section);
        let mut shown = false;
        frame(|ui, page| shown |= host.header_status(id, ui, page));
        shown
    };
    assert!(drawn(&alone("connections"), "connections"));
    assert!(!drawn(&alone("disk-space"), "connections"), "off: nothing");
    assert!(!drawn(&json!({}), "unknown"));
}

#[test]
fn starting_launches_no_program() {
    let (_, runner) = host(&json!({}));
    assert!(runner.launches().is_empty(), "all add-ons started");
    for id in addon_ids() {
        let (host, runner) = host(&alone(id));
        assert!(host.is_enabled(id));
        assert!(runner.launches().is_empty(), "{id} launched a program on start");
    }
}

#[test]
fn an_addon_that_is_off_gets_no_work_and_launches_no_program() {
    for id in addon_ids() {
        let (mut host, runner) = host(&alone(id));
        assert!(host.set_enabled(id, false));
        assert_eq!(use_every_hook(&mut host, id), vec![false, false, false, false], "{id} got work while off");
        assert!(runner.launches().is_empty(), "{id} launched a program while off");
    }
}

#[test]
fn turning_off_and_on_keeps_its_settings() {
    for id in addon_ids() {
        let mine = json!({ "kept": id, "n": [1, 2] });
        let section = json!({ id: { "enabled": true, "settings": mine } });
        let (mut host, _) = host(&section);
        let before = host.settings(id).unwrap();
        assert!(before.get("kept").is_some(), "{id} lost settings it does not know: {before}");
        host.set_enabled(id, false);
        host.set_enabled(id, true);
        host.sync_settings();
        assert_eq!(host.settings(id), Some(before.clone()), "{id}");
        let mut saved = json!({});
        host.write_section(&mut saved);
        assert_eq!(saved[id]["settings"], before, "{id}");
    }
}

#[test]
fn with_no_operation_running_it_turns_off_at_once() {
    for id in addon_ids() {
        let (mut host, _) = host(&alone(id));
        assert!(host.set_enabled(id, false));
        assert!(!host.is_enabled(id), "{id}");
        assert!(!host.is_stopping(id), "{id} waits for nothing");
    }
}

#[test]
fn no_addon_keeps_a_thread_while_off() {
    for id in addon_ids() {
        let (mut host, _) = host(&alone(id));
        use_every_hook(&mut host, id);
        host.set_enabled(id, false);
        if host.off_question().is_some() {
            host.answer_off(OffAnswer::Discard);
        }
        assert!(!host.visible().contains(&id), "{id} is not shown");
        assert_eq!(host.threads(id), 0, "{id} keeps a thread while off");
    }
}

#[test]
fn installed_apps_and_drivers_each_work_with_the_other_off() {
    for (on, off) in [("installed-apps", "drivers"), ("drivers", "installed-apps")] {
        let (mut host, _) = host(&json!({ off: { "enabled": false } }));
        assert!(!host.is_enabled(off));
        assert!(use_every_hook(&mut host, on).iter().all(|&routed| routed), "{on} with {off} off");
    }
}

/// Waits (up to 5 s) until the host's sensor service runs no thread.
fn until_idle(host: &AddonHost, why: &str) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while host.context().sensors().threads() > 0 {
        assert!(std::time::Instant::now() < end, "sensor threads alive {why}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn no_sensor_thread_outlives_its_page_or_its_add_on() {
    for id in addon_ids() {
        let (mut host, _) = host(&alone(id));
        until_idle(&host, &format!("before the page of {id} was shown"));
        use_every_hook(&mut host, id);
        host.end_frame();
        host.end_frame(); // a frame without its page
        until_idle(&host, &format!("after the page of {id} closed"));
        use_every_hook(&mut host, id);
        assert!(host.set_enabled(id, false));
        until_idle(&host, &format!("after {id} was turned off"));
    }
}

#[test]
fn no_sensor_thread_outlives_a_summary_tile_or_its_add_on() {
    let id = "power-freq";
    let mut section = alone(id);
    section[id]["settings"] = json!({ "summary_tile": true });
    let (mut host, _) = host(&section);
    frame(|ui, page| host.summary_tiles(ui, page));
    host.end_frame();
    assert!(host.context().sensors().threads() > 0, "the tile reads the sensors");
    host.end_frame(); // Summary left
    until_idle(&host, "after Summary closed");
    frame(|ui, page| host.summary_tiles(ui, page));
    assert!(host.set_enabled(id, false));
    until_idle(&host, "after it was turned off");
}

#[test]
fn on_alone_it_starts_works_and_stops() {
    for id in addon_ids() {
        let (mut host, _) = host(&alone(id));
        assert_eq!(host.visible().iter().filter(|v| !host.is_core(v)).collect::<Vec<_>>(), vec![&id]);
        assert_eq!(use_every_hook(&mut host, id), vec![true, true, true, true], "{id}");
        assert!(host.set_enabled(id, false), "{id} stops");
        assert!(host.set_enabled(id, true), "{id} starts again");
    }
}
