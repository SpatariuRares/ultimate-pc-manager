//! Tests for `crate::addons::benchmarks::gpu`.

use super::*;
use crate::addons::benchmarks::engine::{wait_idle, Engine, EngineState};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

fn card(name: &str, id: i64) -> Adapter {
    Adapter { name: name.into(), id }
}

/// A card where every dispatch of a million threads takes `per` GPU
/// seconds; it fails with `error` at the `fail_at`-th batch.
/// Every draw of a million pixels takes `per_draw` GPU seconds; drawing
/// fails with `draw_fail` and, once it starts, says so on `drawing`
/// then waits for `resume`.
struct Fake {
    per: f64,
    batches: u32,
    fail_at: Option<(u32, &'static str)>,
    started: Option<Sender<()>>,
    per_draw: f64,
    draws: u32,
    draw_fail: Option<&'static str>,
    drawing: Option<Sender<()>>,
    resume: Option<Receiver<()>>,
}

impl Fake {
    fn new(per: f64) -> Fake {
        Fake {
            per,
            batches: 0,
            fail_at: None,
            started: None,
            per_draw: 0.0001,
            draws: 0,
            draw_fail: None,
            drawing: None,
            resume: None,
        }
    }
}

impl Graphics for Fake {
    fn pixels(&self) -> u64 {
        1_000_000
    }
    fn draw(&mut self, draws: u32) -> Result<Option<f64>, String> {
        self.draws += 1;
        if let Some(s) = self.drawing.take() {
            s.send(()).unwrap();
        }
        if let Some(r) = self.resume.take() {
            r.recv().unwrap();
        }
        if let Some(error) = self.draw_fail {
            return Err(error.into());
        }
        Ok(Some(draws as f64 * self.per_draw))
    }
}

impl Compute for Fake {
    fn threads(&self) -> u64 {
        1_000_000
    }
    fn run(&mut self, dispatches: u32) -> Result<Option<f64>, String> {
        self.batches += 1;
        if let Some(s) = self.started.take() {
            s.send(()).unwrap();
        }
        if let Some((n, error)) = self.fail_at {
            if self.batches >= n {
                return Err(error.into());
            }
        }
        if self.per > 1e-6 {
            // Batches of a slow fake take wall time too.
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(Some(dispatches as f64 * self.per))
    }
}

fn run_fake(fake: Fake, seconds: f64) -> EngineState {
    let mut engine = Engine::default();
    let mut fake = fake;
    engine.start(vec![Unit::new("GPU", move |p| compute(p, &mut fake, seconds))]);
    wait_idle(&engine)
}

#[test]
fn the_chosen_card_is_tested_else_the_first_listed() {
    let cards = [card("AMD Radeon(TM) Graphics", 7), card("NVIDIA GeForce RTX 4080", 9)];
    assert_eq!(chosen(&cards, Some(9)).map(|a| a.name.as_str()), Some("NVIDIA GeForce RTX 4080"));
    assert_eq!(chosen(&cards, None).map(|a| a.name.as_str()), Some("AMD Radeon(TM) Graphics"));
    assert_eq!(chosen(&cards, Some(42)).map(|a| a.name.as_str()), Some("AMD Radeon(TM) Graphics"), "a card no longer listed");
    assert_eq!(chosen(&[], Some(9)), None);
}

fn found(name: &str, kind: Kind) -> Found {
    Found { name: name.into(), vendor: 0x10de, device: 0x2704, kind }
}

fn names(found: &[Found]) -> Vec<String> {
    listed(found).into_iter().map(|(a, _)| a.name).collect()
}

#[test]
fn software_adapters_are_not_listed() {
    let all = [
        found("llvmpipe (LLVM 17.0.6, 256 bits)", Kind::Software),
        found("Microsoft Basic Render Driver", Kind::Software),
        found("NVIDIA GeForce RTX 4080", Kind::Discrete),
        // A driver that reports a software renderer as an ordinary device.
        found("lavapipe", Kind::Other),
        found("SwiftShader Device (Subzero)", Kind::Integrated),
    ];
    assert_eq!(names(&all), ["NVIDIA GeForce RTX 4080"]);
    assert!(listed(&[found("llvmpipe", Kind::Software)]).is_empty(), "only software: nothing to list");
}

#[test]
fn a_discrete_card_comes_before_an_integrated_one() {
    let all = [
        found("AMD Radeon(TM) Graphics", Kind::Integrated),
        found("NVIDIA GeForce RTX 4080", Kind::Discrete),
        found("Second 4080", Kind::Discrete),
        found("Virtual GPU", Kind::Virtual),
    ];
    assert_eq!(names(&all), ["NVIDIA GeForce RTX 4080", "Second 4080", "AMD Radeon(TM) Graphics", "Virtual GPU"], "equal kinds keep the backend's order");
    let indexes: Vec<_> = listed(&all).into_iter().map(|(_, i)| i).collect();
    assert_eq!(indexes, [1, 2, 0, 3], "each card says where it is in the backend's list");
}

#[test]
fn two_equal_cards_get_different_ids_that_stay_the_same_between_listings() {
    let all = [found("NVIDIA GeForce RTX 4080", Kind::Discrete), found("NVIDIA GeForce RTX 4080", Kind::Discrete), found("AMD Radeon(TM) Graphics", Kind::Integrated)];
    let ids: Vec<_> = listed(&all).into_iter().map(|(a, _)| a.id).collect();
    assert_eq!(ids.len(), 3);
    assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2], "{ids:?}");
    assert!(ids.iter().all(|i| *i >= 0));
    let again: Vec<_> = listed(&all).into_iter().map(|(a, _)| a.id).collect();
    assert_eq!(ids, again);
}

#[test]
fn batches_use_gpu_timestamps_when_the_device_has_them_else_the_cpu_clock() {
    assert_eq!(timing_for(true, 1.0), Timing::Timestamps(1.0));
    assert_eq!(timing_for(false, 1.0), Timing::CpuClock, "no timestamp feature");
    assert_eq!(timing_for(true, 0.0), Timing::CpuClock, "a tick of no duration");
    assert_eq!(timing_for(true, f32::NAN), Timing::CpuClock);
}

#[test]
fn timestamps_become_seconds_and_a_backwards_clock_is_not_valid() {
    // 1,000,000 ticks of 10 ns: 10 ms.
    assert!((timestamp_seconds(500, 1_000_500, 10.0).unwrap() - 0.01).abs() < 1e-12);
    assert_eq!(timestamp_seconds(7, 7, 10.0), None);
    assert_eq!(timestamp_seconds(9, 7, 10.0), None);
}

#[test]
fn compute_is_reported_in_gflops_from_the_gpu_time() {
    // A million threads × 2560 flops per millisecond: 2560 GFLOPS.
    let s = run_fake(Fake::new(0.001), 0.2);
    assert_eq!(s.status().as_deref(), Some("Test complete"));
    let figures = s.results("GPU");
    assert_eq!(figures.len(), 1);
    assert_eq!((figures[0].name, figures[0].unit), ("Compute", GFLOPS));
    assert!((figures[0].value - 2560.0).abs() < 1e-6, "{}", figures[0].value);
    assert_eq!(figures[0].text(), "2560 GFLOPS");
}

#[test]
fn a_cancelled_compute_run_reports_nothing() {
    let (started, wait_started) = channel();
    let fake = Fake { started: Some(started), ..Fake::new(1e-9) };
    let mut engine = Engine::default();
    let mut fake = fake;
    engine.start(vec![Unit::new("GPU", move |p| compute(p, &mut fake, 60.0))]);
    wait_started.recv().unwrap();
    engine.cancel();
    let s = wait_idle(&engine);
    assert_eq!(s.status().as_deref(), Some("Cancelled"));
    assert!(s.results("GPU").is_empty());
}

#[test]
fn failed_compute_work_fails_the_test_with_its_message() {
    let fake = Fake { fail_at: Some((3, COMPUTE_FAILED)), ..Fake::new(0.001) };
    let s = run_fake(fake, 1.0);
    assert_eq!(s.status().as_deref(), Some(format!("GPU test failed: {}", crate::i18n::t(COMPUTE_FAILED)).as_str()));
    assert!(s.results("GPU").is_empty());
}

#[test]
fn a_card_that_cannot_be_opened_fails_the_test_with_its_message() {
    let mut engine = Engine::default();
    engine.start(vec![unit_with(Some(card("Card", 1)), |_, _| Err(SHADERS_NOT_COMPILED.into()))]);
    let s = wait_idle(&engine);
    assert_eq!(s.status().as_deref(), Some(format!("GPU test failed: {}", crate::i18n::t(SHADERS_NOT_COMPILED)).as_str()));

    let mut engine = Engine::default();
    engine.start(vec![unit_with(None, |_, _| unreachable!("no card to open"))]);
    let s = wait_idle(&engine);
    assert_eq!(s.status().as_deref(), Some(format!("GPU test failed: {}", crate::i18n::t(NO_GPU)).as_str()));
}

#[test]
fn the_gpu_unit_opens_the_given_card_and_measures_compute() {
    let (opened, wait_opened) = channel();
    let mut engine = Engine::default();
    engine.start(vec![unit_with_seconds(Some(card("NVIDIA GeForce RTX 4080", 9)), 0.1, move |a, _| {
        opened.send(a.clone()).unwrap();
        Ok(Box::new(Fake::new(0.001)))
    })]);
    let s = wait_idle(&engine);
    assert_eq!(wait_opened.recv().unwrap(), card("NVIDIA GeForce RTX 4080", 9));
    assert_eq!(s.status().as_deref(), Some("Test complete"));
    assert_eq!(s.results("GPU")[0].name, "Compute");
}

fn run_unit(fake: Fake, seconds: f64) -> Engine {
    let mut engine = Engine::default();
    engine.start(vec![unit_with_seconds(Some(card("Card", 1)), seconds, move |_, _| Ok(Box::new(fake)))]);
    engine
}

#[test]
fn the_gpu_test_reports_compute_then_graphics_in_gpixels() {
    // A million pixels per 0.1 ms: 10 Gpixels/sec.
    let engine = run_unit(Fake::new(0.001), 0.1);
    let s = wait_idle(&engine);
    assert_eq!(s.status().as_deref(), Some("Test complete"));
    let figures = s.results("GPU");
    let names: Vec<_> = figures.iter().map(|f| (f.name, f.unit)).collect();
    assert_eq!(names, [("Compute", GFLOPS), ("Graphics", GPIXELS)]);
    assert!((figures[1].value - 10.0).abs() < 1e-6, "{}", figures[1].value);
    assert_eq!(figures[1].text(), "10.00 Gpixels/sec");
}

#[test]
fn the_graphics_phase_follows_compute() {
    let (drawing, wait_drawing) = channel();
    let (resume, wait_resume) = channel();
    let fake = Fake { drawing: Some(drawing), resume: Some(wait_resume), ..Fake::new(0.001) };
    let engine = run_unit(fake, 0.1);
    wait_drawing.recv().unwrap();
    let s = engine.state();
    assert_eq!(s.phase, Some(TESTING_GRAPHICS));
    assert!(s.progress >= 0.5, "compute is the first half: {}", s.progress);
    assert_eq!(s.partial.iter().map(|f| f.name).collect::<Vec<_>>(), ["Compute"]);
    resume.send(()).unwrap();
    assert_eq!(wait_idle(&engine).status().as_deref(), Some("Test complete"));
}

#[test]
fn a_run_cancelled_while_drawing_reports_nothing() {
    let (drawing, wait_drawing) = channel();
    let (resume, wait_resume) = channel();
    let fake = Fake { drawing: Some(drawing), resume: Some(wait_resume), per_draw: 1e-9, ..Fake::new(0.001) };
    let engine = run_unit(fake, 0.1);
    wait_drawing.recv().unwrap();
    engine.cancel();
    resume.send(()).unwrap();
    let s = wait_idle(&engine);
    assert_eq!(s.status().as_deref(), Some("Cancelled"));
    assert!(s.results("GPU").is_empty());
}

#[test]
fn a_run_cancelled_while_computing_never_draws() {
    let (started, wait_started) = channel();
    let (drawn, wait_drawn) = channel();
    let fake = Fake { started: Some(started), drawing: Some(drawn), ..Fake::new(1e-9) };
    let engine = run_unit(fake, 60.0);
    wait_started.recv().unwrap();
    engine.cancel();
    let s = wait_idle(&engine);
    assert_eq!(s.status().as_deref(), Some("Cancelled"));
    assert!(wait_drawn.try_recv().is_err(), "the graphics phase ran");
}

#[test]
fn failed_graphics_work_fails_the_test_with_its_message() {
    let fake = Fake { draw_fail: Some(GRAPHICS_FAILED), ..Fake::new(0.001) };
    let s = wait_idle(&run_unit(fake, 0.1));
    assert_eq!(s.status().as_deref(), Some(format!("GPU test failed: {}", crate::i18n::t(GRAPHICS_FAILED)).as_str()));
    assert!(s.results("GPU").is_empty());
}

#[test]
fn graphics_that_never_times_validly_fails_the_test() {
    let fake = Fake { per_draw: 0.0, ..Fake::new(0.001) };
    let s = wait_idle(&run_unit(fake, 0.1));
    assert_eq!(s.status().as_deref(), Some(format!("GPU test failed: {}", crate::i18n::t(GRAPHICS_FAILED)).as_str()));
}

/// A card whose timing query never answers: like the real device, it
/// waits for it while the run is not cancelled (for 30 s at most).
struct Hung {
    cancel: Cancel,
    started: Sender<()>,
}

impl Hung {
    fn wait(&mut self) -> Result<Option<f64>, String> {
        let _ = self.started.send(());
        let t = Instant::now();
        while !self.cancel.cancelled() && t.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(1));
        }
        Err(COMPUTE_FAILED.into())
    }
}

impl Compute for Hung {
    fn threads(&self) -> u64 {
        1
    }
    fn run(&mut self, _: u32) -> Result<Option<f64>, String> {
        self.wait()
    }
}

impl Graphics for Hung {
    fn pixels(&self) -> u64 {
        1
    }
    fn draw(&mut self, _: u32) -> Result<Option<f64>, String> {
        self.wait()
    }
}

#[test]
fn a_card_waiting_for_the_gpu_sees_the_cancel_at_once() {
    let (started, wait_started) = channel();
    let mut engine = Engine::default();
    engine.start(vec![unit_with_seconds(Some(card("Card", 1)), 60.0, move |_, cancel| Ok(Box::new(Hung { cancel, started })))]);
    wait_started.recv().unwrap();
    let t = Instant::now();
    engine.cancel();
    let s = wait_idle(&engine);
    assert!(t.elapsed() < Duration::from_secs(2), "took {:?}", t.elapsed());
    assert_eq!(s.status().as_deref(), Some("Cancelled"));
}

#[test]
fn the_graphics_shaders_are_a_vertex_and_fragment_pair_with_a_64_step_loop() {
    let source = graphics_shaders();
    assert!(source.contains(&format!("fn {VERTEX_ENTRY}(@builtin(vertex_index) id: u32)")));
    assert!(source.contains(&format!("fn {PIXEL_ENTRY}(")));
    assert!(source.contains("@vertex") && source.contains("@fragment"));
    assert!(source.contains("for (var step = 0u; step < 64u; step++)"));
    assert_eq!(PIXEL_STEPS, 64);
}

/// Lists this PC's cards and runs the GPU test (compute, then graphics)
/// on the chosen one, with GPU timestamps and then with the CPU clock:
/// `BENCH_GPU` (part of its name) picks the card, else the
/// high-performance one is used.
/// `cargo test --release gpu_test_on_this_pc -- --ignored --nocapture`
#[test]
#[ignore = "needs a real GPU"]
fn gpu_test_on_this_pc() {
    let cards = adapters();
    for a in &cards {
        println!("adapter: {} (id {})", a.name, a.id);
    }
    assert!(!cards.is_empty(), "no hardware GPU listed: {}", crate::i18n::t(NO_GPU));
    let wanted = std::env::var("BENCH_GPU").ok();
    let choice = wanted.and_then(|w| cards.iter().find(|a| a.name.contains(&w)).map(|a| a.id));
    let card = chosen(&cards, choice).cloned();
    println!("tested: {}", card.as_ref().unwrap().name);
    let mut engine = Engine::default();
    engine.start(vec![unit(card.clone())]);
    let s = wait_idle(&engine);
    assert_eq!(s.status().as_deref(), Some("Test complete"), "{:?}", s.outcome);
    let figures = s.results("GPU");
    for f in figures {
        println!("{}: {}", f.name, f.text());
    }
    assert_eq!(figures.iter().map(|f| f.name).collect::<Vec<_>>(), ["Compute", "Graphics"]);
    assert!(figures.iter().all(|f| f.value > 0.0));

    // The same test timed with the CPU clock.
    let mut engine = Engine::default();
    let card = card.unwrap();
    engine.start(vec![unit_with(Some(card), |a, cancel| Ok(Box::new(device::Device::open(a, cancel, true)?)))]);
    let s = wait_idle(&engine);
    assert_eq!(s.status().as_deref(), Some("Test complete"), "{:?}", s.outcome);
    for f in s.results("GPU") {
        println!("CPU clock {}: {}", f.name, f.text());
        assert!(f.value > 0.0);
    }
}

#[test]
fn each_thread_counts_two_flops_per_multiply_add_of_its_eight_chains() {
    // 8 chains × 160 steps = 1280 multiply-adds, 2 FLOPs each.
    assert_eq!(FLOPS_PER_THREAD, 2560.0);
    // 8192 groups of 128 threads: 1,048,576 threads, 2,684,354,560 FLOPs.
    assert_eq!(DISPATCH_THREADS, 1_048_576);
    assert_eq!(DISPATCH_THREADS as f64 * FLOPS_PER_THREAD, 2_684_354_560.0);
}

#[test]
fn the_compute_shader_is_built_from_the_counted_shape() {
    let source = compute_shader();
    assert!(source.contains(&format!("fn {COMPUTE_ENTRY}(@builtin(global_invocation_id) thread: vec3<u32>)")));
    assert!(source.contains("@workgroup_size(128, 1, 1)"));
    // Two vec4 chains (four lanes each) with 160 unrolled steps each.
    assert_eq!(source.matches("left = fma(").count(), 160);
    assert_eq!(source.matches("right = fma(").count(), 160);
}

#[test]
fn every_system_says_what_a_missing_gpu_means() {
    assert!(crate::i18n::t(NO_GPU).len() > 20 && crate::i18n::t(NO_CARD).len() > 5);
}
