//! The hooks the host calls on the add-ons that are on: shown and hidden,
//! page requests, the status bar, samples and the command line.

use super::*;

#[test]
fn an_addon_is_told_once_when_its_summary_tile_stops_being_shown() {
    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let core = Entry::Core(Core::Summary);
    let (mut host, _) = AddonHost::for_tests_with(vec![core, Entry::Addon(Box::new(Spy(calls.clone())))], &json!({}));
    host.end_frame();
    for _ in 0..2 {
        frame(|ui, page| host.summary_tiles(ui, page));
        host.end_frame();
    }
    assert!(!calls.lock().unwrap().contains(&"tile hidden"), "Summary drawn in every frame");
    host.end_frame(); // another page
    host.end_frame();
    let calls = calls.lock().unwrap();
    assert_eq!(calls.iter().filter(|c| **c == "tile hidden").count(), 1, "told once");
    assert!(!calls.contains(&"hidden"), "its page was never shown");
}

#[test]
fn an_addon_is_told_once_when_its_page_stops_being_shown() {
    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let core = Entry::Core(Core::Summary);
    let (mut host, _) = AddonHost::for_tests_with(vec![core, Entry::Addon(Box::new(Spy(calls.clone())))], &json!({}));
    host.end_frame();
    assert!(calls.lock().unwrap().is_empty(), "never shown: nothing to tell");
    for _ in 0..2 {
        frame(|ui, page| {
            host.ui("spy", ui, page);
        });
        host.end_frame();
    }
    assert!(!calls.lock().unwrap().contains(&"hidden"), "shown in every frame");
    host.end_frame(); // a frame where another page was drawn
    host.end_frame();
    assert_eq!(calls.lock().unwrap().iter().filter(|c| **c == "hidden").count(), 1, "told once");
}

#[test]
fn page_requests_accept_an_addons_other_names() {
    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let core = Entry::Core(Core::Summary);
    let (mut host, _) = AddonHost::for_tests_with(vec![core, Entry::Addon(Box::new(Spy(calls)))], &json!({}));
    for request in ["spy", "Spy", "the-spy"] {
        assert_eq!(host.landing(Some(request), LAST_USED, SUMMARY), Landing::Page("spy"), "{request}");
    }
    host.set_enabled("spy", false);
    assert_eq!(host.landing(Some("the-spy"), LAST_USED, SUMMARY), Landing::AddonSettings(Some("spy")));
}

#[test]
fn power_and_freq_opens_by_its_name_and_by_its_alias() {
    let host = AddonHost::standard();
    for request in ["Power & Freq", "power-and-freq"] {
        assert_eq!(host.landing(Some(request), LAST_USED, SUMMARY), Landing::Page("power-freq"), "{request}");
    }
}

#[test]
fn the_status_bar_area_is_drawn_only_while_the_addon_is_on() {
    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let core = Entry::Core(Core::Summary);
    let (mut host, _) = AddonHost::for_tests_with(vec![core, Entry::Addon(Box::new(Spy(calls.clone())))], &json!({}));
    let mut reached = Vec::new();
    frame(|ui, page| reached = host.status_bar_areas(ui, page));
    assert_eq!(reached, vec!["spy"]);
    assert!(calls.lock().unwrap().iter().all(|c| *c == "status"), "only its area, no page");
    host.set_enabled("spy", false);
    calls.lock().unwrap().clear();
    frame(|ui, page| reached = host.status_bar_areas(ui, page));
    assert!(reached.is_empty());
    assert!(calls.lock().unwrap().is_empty(), "an add-on that is off draws nothing in the status bar");
}

#[test]
fn every_new_sample_reaches_an_addon_only_while_it_is_on_page_open_or_not() {
    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let core = Entry::Core(Core::Summary);
    let (mut host, _) = AddonHost::for_tests_with(vec![core, Entry::Addon(Box::new(Spy(calls.clone())))], &json!({}));
    let sample = Snapshot::default();
    assert_eq!(host.on_sample(&sample), vec!["spy"]);
    assert_eq!(host.on_sample(&sample), vec!["spy"]);
    assert_eq!(*calls.lock().unwrap(), vec!["sample", "sample"], "once per sample, no page drawn");
    host.set_enabled("spy", false);
    assert!(host.on_sample(&sample).is_empty());
    assert_eq!(calls.lock().unwrap().len(), 2, "an add-on that is off gets no sample");
    host.set_enabled("spy", true);
    host.on_sample(&sample);
    assert_eq!(calls.lock().unwrap().len(), 3, "turned on again, it gets samples again");
}

#[test]
fn the_command_line_reaches_only_addons_that_are_on() {
    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let core = Entry::Core(Core::Summary);
    let section = json!({ "spy": { "enabled": false } });
    let (mut host, _) = AddonHost::for_tests_with(vec![core, Entry::Addon(Box::new(Spy(calls.clone())))], &section);
    let args = vec!["app.exe".to_string(), "--scan".to_string()];
    assert!(host.command_line(&args).reached.is_empty());
    assert!(calls.lock().unwrap().is_empty(), "an add-on that is off ignores its flags");
    host.set_enabled("spy", true);
    assert_eq!(host.command_line(&args), CommandLine { reached: vec!["spy"], page: None, errors: vec![] });
    assert_eq!(*calls.lock().unwrap(), vec!["--scan"]);
}

#[test]
fn an_addon_flag_can_ask_for_its_page_only_while_it_is_on() {
    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let core = Entry::Core(Core::Summary);
    let section = json!({ "spy": { "enabled": false } });
    let (mut host, _) = AddonHost::for_tests_with(vec![core, Entry::Addon(Box::new(Spy(calls.clone())))], &section);
    let args = vec!["app.exe".to_string(), "--spy-page".to_string()];
    assert_eq!(host.command_line(&args).page, None, "off: ignored");
    host.set_enabled("spy", true);
    assert_eq!(host.command_line(&args).page, Some("spy"));
    assert_eq!(host.command_line(&args[..1]).page, None, "no flag, no page");
}

#[test]
fn optional_hooks_reach_an_addon_only_while_it_is_on() {
    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let core = Entry::Core(Core::Summary);
    let (mut host, _) = AddonHost::for_tests_with(vec![core, Entry::Addon(Box::new(Spy(calls.clone())))], &json!({}));
    let use_hooks =|host: &mut AddonHost| {
        host.refresh("spy");
        frame(|ui, page| {
            host.ui("spy", ui, page);
            host.summary_tiles(ui, page);
            host.settings_sections(ui, page);
        });
    };
    use_hooks(&mut host);
    assert_eq!(*calls.lock().unwrap(), vec!["refresh", "page", "summary", "settings"]);
    host.set_enabled("spy", false);
    use_hooks(&mut host);
    assert_eq!(calls.lock().unwrap().len(), 4, "an add-on that is off gets no hook");
}

#[test]
fn a_page_is_drawn_only_while_its_addon_is_on() {
    let mut host = AddonHost::standard();
    let mut drawn = Vec::new();
    frame(|ui, page| drawn.push(host.ui("benchmarks", ui, page)));
    host.set_enabled("benchmarks", false);
    frame(|ui, page| drawn.push(host.ui("benchmarks", ui, page)));
    frame(|ui, page| drawn.push(host.ui("summary", ui, page)));
    assert_eq!(drawn, vec![true, false, false]);
}

#[test]
fn refresh_reaches_only_an_addon_that_is_on() {
    let mut host = AddonHost::standard();
    assert!(host.refresh("benchmarks"));
    host.set_enabled("benchmarks", false);
    assert!(!host.refresh("benchmarks"));
    assert!(!host.refresh("summary"), "core pages refresh themselves");
    assert!(!host.refresh("nope"));
}
