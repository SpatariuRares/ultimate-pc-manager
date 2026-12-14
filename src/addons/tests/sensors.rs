//! The sensors the host holds for the pages and tiles drawn, and Refresh.

use super::*;

/// The sensors' update interval of the tests that look at what a read
/// brings: far longer than a test, so nothing reads by itself.
const LONG_INTERVAL_MS: u64 = 600_000;

/// The sequence number of the newest sensor frame a test add-on's
/// surface saw (0: none yet).
#[derive(Clone, Default)]
struct Seq(std::sync::Arc<std::sync::atomic::AtomicU64>);

impl Seq {
    /// Notes the latest frame of `sensors`, at the long interval.
    fn note(&self, sensors: &leases::Sensors) {
        sensors.set_interval_ms(LONG_INTERVAL_MS);
        if let Some(frame) = sensors.latest() {
            self.0.store(frame.seq, std::sync::atomic::Ordering::SeqCst);
        }
    }

    fn get(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// Where the page and the tile of a sensor-reading add-on note the frames
/// they saw.
#[derive(Clone, Default)]
struct Seen {
    page: Seq,
    tile: Seq,
}

/// Defines a test add-on whose page and Summary tile read the sensors
/// every time they draw and store nothing: the host decides how long the
/// sensors run.
macro_rules! sensor_reader {
    ($name:ident, $id:literal, $title:literal) => {
        #[derive(Default)]
        struct $name(Seen);

        impl Addon for $name {
            test_addon!($id, $title, "Reads sensors while drawn.");
            fn ui(&mut self, _: &mut egui::Ui, page: &mut PageContext) {
                if let Some(sensors) = page.sensors() {
                    self.0.page.note(&sensors);
                }
            }
            fn summary(&mut self, _: &mut egui::Ui, page: &mut PageContext) {
                if let Some(sensors) = page.sensors() {
                    self.0.tile.note(&sensors);
                }
            }
        }
    };
}

sensor_reader!(Looks, "looks", "Looks");
sensor_reader!(LooksToo, "looks-too", "Looks too");

/// Draws the Summary tiles for one frame and ends the frame.
fn draw_tiles(host: &mut AddonHost) {
    frame(|ui, page| host.summary_tiles(ui, page));
    host.end_frame();
}

/// The add-on `id` has a surface the host keeps sensors for, and the
/// service runs for it.
fn holds_sensors(host: &AddonHost, id: &'static str) -> bool {
    host.context.leases().held_by(id).is_some() && sensor_threads(host) > 0
}

#[test]
fn the_sensors_run_while_a_page_that_reads_them_is_drawn_every_frame_and_stop_one_frame_after() {
    let (mut host, _) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(Looks::default()))], &json!({}));
    for _ in 0..3 {
        draw_page(&mut host, "looks");
        assert!(sensor_threads(&host) > 0, "drawn in every frame");
    }
    host.end_frame(); // the first frame without the page
    until("no sensor thread", || sensor_threads(&host) == 0);
}

#[test]
fn hiding_one_of_two_pages_that_read_the_sensors_keeps_them_running_and_hiding_both_stops_them() {
    let entries = vec![Entry::Addon(Box::new(Looks::default())), Entry::Addon(Box::new(LooksToo::default()))];
    let (mut host, _) = AddonHost::for_tests_with(entries, &json!({}));
    draw_page(&mut host, "looks");
    draw_page(&mut host, "looks-too");
    draw_page(&mut host, "looks-too"); // "looks" is not drawn any more
    draw_page(&mut host, "looks-too");
    assert!(holds_sensors(&host, "looks-too"), "the other page still looks");
    host.end_frame();
    until("no sensor thread", || sensor_threads(&host) == 0);
}

#[test]
fn the_core_summary_runs_the_sensors_while_it_asks_every_frame_and_stops_one_frame_after() {
    let (mut host, _) = AddonHost::for_tests_with(Vec::new(), &json!({}));
    for _ in 0..3 {
        host.core_sensors(leases::Surface::Summary).latest();
        host.end_frame();
        assert!(sensor_threads(&host) > 0, "asked in every frame");
    }
    host.end_frame(); // the first frame without Summary
    until("no sensor thread", || sensor_threads(&host) == 0);
}

#[test]
fn the_host_says_when_the_core_summary_stops_asking() {
    let (mut host, _) = AddonHost::for_tests_with(Vec::new(), &json!({}));
    host.core_sensors(leases::Surface::Summary).latest();
    assert!(host.end_frame().is_empty(), "Summary asked in this frame");
    assert_eq!(host.end_frame(), vec![leases::Surface::Summary], "the first frame without Summary");
    assert!(host.end_frame().is_empty(), "told once");
}

#[test]
fn leaving_the_core_summary_keeps_the_sensors_an_add_on_page_still_reads() {
    let (mut host, _) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(Looks::default()))], &json!({}));
    host.core_sensors(leases::Surface::Summary).latest();
    draw_page(&mut host, "looks");
    draw_page(&mut host, "looks"); // Summary is not asked any more
    draw_page(&mut host, "looks");
    assert!(holds_sensors(&host, "looks"), "the add-on page still looks");
}

#[test]
fn a_page_that_does_not_read_the_sensors_starts_nothing() {
    let (mut host, _) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(Spy(Default::default())))], &json!({}));
    draw_page(&mut host, "spy");
    assert_eq!(sensor_threads(&host), 0, "no read was asked, so none runs");
}

#[test]
fn turning_an_addon_off_stops_the_sensors_it_alone_kept_running() {
    let (mut host, _) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(Looks::default()))], &json!({}));
    draw_page(&mut host, "looks");
    assert!(sensor_threads(&host) > 0);
    host.set_enabled("looks", false);
    until("no sensor thread", || sensor_threads(&host) == 0);
}

#[test]
fn turning_an_addon_off_leaves_the_sensors_another_page_still_reads() {
    let entries = vec![Entry::Addon(Box::new(Looks::default())), Entry::Addon(Box::new(LooksToo::default()))];
    let (mut host, _) = AddonHost::for_tests_with(entries, &json!({}));
    draw_page(&mut host, "looks");
    frame(|ui, page| {
        host.ui("looks-too", ui, page);
    });
    host.set_enabled("looks", false);
    assert!(holds_sensors(&host, "looks-too"), "the other add-on's page is still drawn");
}

/// Draws until the surface saw a frame, calls `refresh`, and waits for a
/// newer one. The update interval is far away: only the refresh reads.
fn refresh_brings_a_new_frame(host: &mut AddonHost, seq: &Seq, draw: impl Fn(&mut AddonHost), refresh: impl Fn(&mut AddonHost)) {
    until("the first frame", || {
        draw(host);
        seq.get() > 0
    });
    let before = seq.get();
    refresh(host);
    until("a frame newer than the one before Refresh", || {
        draw(host);
        seq.get() > before
    });
}

#[test]
fn refresh_reads_the_sensors_again_for_the_page_that_holds_them() {
    let seen = Seen::default();
    let (mut host, _) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(Looks(seen.clone())))], &json!({}));
    refresh_brings_a_new_frame(&mut host, &seen.page, |h| draw_page(h, "looks"), |h| assert!(h.refresh("looks")));
}

#[test]
fn refresh_reads_the_sensors_again_for_a_summary_tile_that_holds_them() {
    let seen = Seen::default();
    let (mut host, _) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(Looks(seen.clone())))], &json!({}));
    refresh_brings_a_new_frame(&mut host, &seen.tile, draw_tiles, |h| assert!(h.refresh("looks")));
}

#[test]
fn refresh_reads_the_sensors_again_for_the_core_summary_that_holds_them() {
    let seq = Seq::default();
    let (mut host, _) = AddonHost::for_tests_with(Vec::new(), &json!({}));
    let draw = |h: &mut AddonHost| {
        seq.note(&h.core_sensors(leases::Surface::Summary));
        h.end_frame();
    };
    refresh_brings_a_new_frame(&mut host, &seq, draw, |h| h.read_held_sensors());
}

#[test]
fn closing_the_app_stops_the_sensors_the_add_ons_pages_kept_running() {
    let (mut host, _) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(Looks::default()))], &json!({}));
    draw_page(&mut host, "looks");
    assert!(sensor_threads(&host) > 0);
    host.close();
    until("no sensor thread", || sensor_threads(&host) == 0);
}
