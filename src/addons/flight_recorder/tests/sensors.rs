//! The neural engine and the shared sensors, live and while recording.

use super::*;

/// Feeds samples (page shown) until the sensors have answered once.
fn until_npus_known(fr: &mut FlightRecorder) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while fr.history.npus().is_none() {
        draw_leased(fr);
        assert!(std::time::Instant::now() < end, "the sensors never answered");
        std::thread::sleep(std::time::Duration::from_millis(5));
        fr.on_sample(&sample(1.0));
    }
}

/// Draws the page as the host does: its sensors come from the leases of
/// the add-on's context.
fn draw_leased(fr: &mut FlightRecorder) {
    let (settings, snap) = (crate::settings::Settings::default(), sample(1.0));
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let mut page = PageContext::new(&settings, &snap);
            page.lease = fr.context.as_ref().map(|c| c.leases().lease(crate::addons::leases::Surface::Page("flight-recorder")));
            fr.ui(ui, &mut page);
        });
    });
}

#[test]
fn the_neural_engine_is_recorded_from_the_shared_sensors_and_this_pc_has_none() {
    let mut fr = started();
    until_npus_known(&mut fr);
    let live = layout::live_panels(&fr.history, &sample(1.0), false);
    assert_eq!(live.iter().find(|p| p.slot == layout::Slot::NeuralEngine).unwrap().sub, "No NPU in this PC", "the test sensors have no NPU");
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.page_hidden();
    fr.on_sample(&sample(2.0));
    let trace = fr.finish().unwrap();
    let neural = trace.header.panels.iter().find(|p| p.panel == trace::Panel::NeuralEngine).expect("the Neural Engine is in the trace");
    assert!(neural.cells.is_empty());
    assert_eq!(trace.samples[0].panels.iter().filter(|p| p.panel == trace::Panel::NeuralEngine).count(), 1);
    assert_eq!(replay::check(&trace), Ok(()));
}

/// A host with Flight Recorder alone.
fn recorder_host() -> crate::addons::AddonHost {
    let entries = vec![crate::addons::Entry::Addon(Box::<FlightRecorder>::default())];
    crate::addons::AddonHost::for_tests_with(entries, &serde_json::json!({})).0
}

/// One frame with the page drawn through the host, then the frame ends.
fn draw_through(host: &mut crate::addons::AddonHost) {
    crate::addons::draw_page_with(host, "flight-recorder", &sample(1.0));
}

#[test]
fn the_live_page_holds_no_sensor_interest_of_its_own() {
    let mut host = recorder_host();
    draw_through(&mut host);
    assert!(crate::addons::sensor_threads(&host) > 0, "the page reads the sensors while drawn");
    // Only the host's lease keeps the service running for the page.
    host.context.leases().release("flight-recorder");
    crate::addons::until("no sensor thread", || crate::addons::sensor_threads(&host) == 0);
}

#[test]
fn leaving_the_page_while_nothing_records_stops_the_service() {
    let mut host = recorder_host();
    for _ in 0..3 {
        draw_through(&mut host);
    }
    assert!(crate::addons::sensor_threads(&host) > 0);
    host.end_frame(); // the first frame without the page
    crate::addons::until("no sensor thread", || crate::addons::sensor_threads(&host) == 0);
}

#[test]
fn a_recording_keeps_the_service_running_after_the_page_is_hidden_and_stop_ends_it() {
    let mut host = recorder_host();
    draw_through(&mut host);
    let (settings, snap) = (crate::settings::Settings::default(), sample(1.0));
    let mut page = PageContext::new(&settings, &snap);
    assert_eq!(host.record_sensors(true, &mut page), Ok(()));
    draw_through(&mut host);
    host.end_frame(); // the page is hidden
    host.end_frame();
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(crate::addons::sensor_threads(&host) > 0, "the recording keeps the service running");
    assert_eq!(host.record_sensors(false, &mut page), Ok(()));
    crate::addons::until("no sensor thread after Stop", || crate::addons::sensor_threads(&host) == 0);
}

#[test]
fn refresh_on_the_page_reads_the_sensors_at_once() {
    let mut host = recorder_host();
    draw_through(&mut host);
    // Only the host's lease for the page exists; its update interval is far
    // away, so nothing reads by itself while this test waits.
    let page = host.context.leases().held_by("flight-recorder").expect("the host keeps the sensors for the page");
    page.set_interval_ms(600_000);
    crate::addons::until("a frame", || page.latest().is_some());
    let before = page.latest().unwrap().seq;
    assert!(host.refresh("flight-recorder"));
    crate::addons::until("a newer frame", || page.latest().is_some_and(|f| f.seq > before));
}

#[test]
fn the_sensors_run_only_while_the_page_is_shown_or_a_recording_runs() {
    let mut fr = started();
    let service = fr.context.clone().unwrap();
    let idle = |why: &str| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while service.sensors().threads() > 0 {
            assert!(std::time::Instant::now() < end, "sensor threads alive {why}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    fr.on_sample(&sample(1.0));
    idle("before the page was shown");
    until_npus_known(&mut fr);
    fr.record(NORMAL, &sample(1.0)).unwrap();
    fr.page_hidden();
    service.leases().end_frame(); // the host ends the page's lease
    service.leases().end_frame();
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert!(service.sensors().threads() > 0, "the recording keeps reading the NPU");
    fr.finish();
    idle("after Stop with the page hidden");
}

/// Real sensors (DXCore): this PC has no NPU, so the panel says so.
/// `cargo test --release flight_recorder::tests::lists_this_pcs_npu -- --ignored --nocapture`
#[test]
#[ignore]
fn lists_this_pcs_npu() {
    let mut fr = FlightRecorder::default();
    fr.start(&AddonContext::system(crate::availability::Availability::this_system()));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while fr.history.npus().is_none() {
        draw_leased(&mut fr);
        assert!(std::time::Instant::now() < end, "the sensors never answered");
        std::thread::sleep(std::time::Duration::from_millis(50));
        fr.on_sample(&sample(1.0));
    }
    println!("NPUs: {:?}", fr.history.npus());
    let live = layout::live_panels(&fr.history, &sample(1.0), false);
    let neural = live.iter().find(|p| p.slot == layout::Slot::NeuralEngine).unwrap();
    println!("Neural Engine: {} | {} | {}", neural.sub, neural.value, neural.note);
    assert_eq!((neural.sub.as_str(), neural.value.as_str()), ("No NPU in this PC", "Unavailable"), "expected: no NPU on this PC");
    fr.stop();
}

#[test]
fn reading_the_npu_while_recording_stays_within_the_sample_budget() {
    let mut fr = started();
    until_npus_known(&mut fr);
    fr.record(NORMAL, &sample(1.0)).unwrap();
    let n = 200;
    let t = std::time::Instant::now();
    for i in 0..n {
        fr.on_sample(&sample(i as f32 % 100.0));
    }
    let each = t.elapsed() / n;
    fr.stop();
    assert!(each < crate::addons::SAMPLE_HOOK_BUDGET, "{each:?} per sample");
}
