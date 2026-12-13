use super::*;
use crate::addons::Addon;
use crate::platform::AddonContext;
use engine::wait_idle;
use std::sync::mpsc::channel;

/// The (name, unit) of each figure `test` left.
fn shown(state: &engine::EngineState, test: Test) -> Vec<(&'static str, Measure)> {
    state.results(test.name()).iter().map(|f| (f.name, f.unit)).collect()
}

#[test]
fn each_test_takes_its_colour_from_the_theme_graph_palette() {
    for mode in [crate::theme::Mode::Dark, crate::theme::Mode::Light] {
        let t = crate::theme::Theme::of(mode);
        let g = t.graphs;
        let colours: Vec<_> = [Test::Cpu, Test::Gpu, Test::Disk, Test::Internet, Test::Memory].map(|test| test_color(&t, test)).to_vec();
        assert_eq!(colours, [g.cpu, g.gpu, g.disk, g.network, g.memory], "{mode:?}");
    }
}

#[test]
fn each_test_view_has_its_title_and_test_name() {
    let views: Vec<_> = [View::Cpu, View::Disk, View::Memory].iter().map(|v| (v.title(), v.test().map(Test::name))).collect();
    assert_eq!(
        views,
        [("CPU Benchmark", Some("CPU")), ("Disk Benchmark", Some("Disk")), ("Memory Benchmark", Some("Memory"))]
    );
}

/// A fake CPU run that measures 1234 Mops/sec, or fails with "boom".
pub(super) fn fake_cpu(fail: bool) -> Unit {
    Unit::new("CPU", move |p| {
        p.figure("Single core", 1234.0, MOPS);
        if fail {
            Err("boom".into())
        } else {
            Ok(())
        }
    })
}

#[test]
fn the_rail_tells_each_test_state() {
    let mut b = Benchmarks::default();
    let now = crate::platform::local_secs();
    let status = |b: &mut Benchmarks, v: View| {
        wait_idle(&b.engine);
        b.settle();
        b.rail_status(v, &b.engine.state(), now)
    };
    assert_eq!(status(&mut b, View::Cpu), "Not run yet");
    assert_eq!(status(&mut b, View::Gpu), "Not run yet");
    assert_eq!(status(&mut b, View::Internet), "Not run yet");
    assert_eq!(status(&mut b, View::Score), "Not run yet");

    assert!(b.launch(Test::Cpu, fake_cpu(false)));
    let done = status(&mut b, View::Cpu);
    assert!(done.starts_with("1234 Mops/sec \u{b7} today at "), "{done}");
    assert_eq!(status(&mut b, View::Memory), "Not run yet", "other tests are untouched");

    assert!(b.launch(Test::Cpu, fake_cpu(true)));
    assert_eq!(status(&mut b, View::Cpu), "Failed \u{b7} last result kept");
    assert_eq!(b.engine.state().status().as_deref(), Some("CPU test failed: boom"));
}

#[test]
fn the_rail_shows_a_running_test_progress() {
    let mut b = Benchmarks::default();
    let (started, wait_started) = channel();
    b.launch(
        Test::Disk,
        Unit::new("Disk", move |p| {
            p.progress(0.4);
            started.send(()).unwrap();
            while !p.cancelled() {
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(())
        }),
    );
    wait_started.recv().unwrap();
    assert_eq!(b.rail_status(View::Disk, &b.engine.state(), 0), "Running \u{b7} 40%");
    b.cancel();
    wait_idle(&b.engine);
    b.settle();
    assert_eq!(b.rail_status(View::Disk, &b.engine.state(), 0), "Cancelled");
}

#[test]
fn tab_from_the_rail_reaches_start() {
    let (settings, sample) = (crate::settings::Settings::default(), crate::sampler::Snapshot::default());
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut b = Benchmarks::default();
    let tab = egui::Event::Key { key: egui::Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    let mut on_rail = false;
    for i in 0..20 {
        let events = if i == 0 { vec![] } else { vec![tab.clone()] };
        let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| b.ui(ui, &mut PageContext::new(&settings, &sample)));
        });
        let focused = ctx.memory(|m| m.focused());
        on_rail |= focused.is_some_and(|f| b.drawn.rail.contains(&f));
        if on_rail && focused.is_some() && focused == b.drawn.start {
            return;
        }
    }
    panic!("Tab went through the rail (reached it: {on_rail}) but never reached Start");
}

#[test]
fn the_internet_view_offers_its_test_but_never_starts_it_alone() {
    assert_eq!(View::Internet.test(), Some(Test::Internet));
    assert_eq!(Test::Internet.name(), "Internet");
    assert_eq!(Test::Internet.figures(), [("Download", engine::MBITS), ("Upload", engine::MBITS)]);
    let mut b = Benchmarks { selected: View::Internet, ..Default::default() };
    let (settings, sample) = (crate::settings::Settings::default(), crate::sampler::Snapshot::default());
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    for _ in 0..3 {
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| b.ui(ui, &mut PageContext::new(&settings, &sample)));
        });
    }
    assert!(b.drawn.start.is_some(), "Start is offered");
    assert!(!b.engine.busy(), "showing the view connects to nothing");
    assert!(b.requirements().network, "the add-on page says it needs the network");
}

#[test]
fn views_without_a_test_cannot_start() {
    let mut b = Benchmarks { selected: View::Score, ..Default::default() };
    let (settings, sample) = (crate::settings::Settings::default(), crate::sampler::Snapshot::default());
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| b.ui(ui, &mut PageContext::new(&settings, &sample)));
    });
    assert_eq!(b.drawn.start, None, "no enabled Start on a view that is not available");
    assert!(!b.engine.busy());
}

pub(super) fn cards() -> Vec<gpu::Adapter> {
    vec![
        gpu::Adapter { name: "AMD Radeon(TM) Graphics".into(), id: 7 },
        gpu::Adapter { name: "NVIDIA GeForce RTX 4080".into(), id: 9 },
    ]
}

/// Starts the GPU test on the chosen card, as `unit` builds it from it.
fn launch_gpu(b: &mut Benchmarks, unit: impl FnOnce(Option<gpu::Adapter>) -> Unit) -> bool {
    let card = b.gpu_card();
    b.launch(Test::Gpu, unit(card))
}

#[test]
fn the_gpu_test_runs_on_the_chosen_card_and_the_view_names_it() {
    let mut b = Benchmarks { adapters: Some(cards()), ..Default::default() };
    assert_eq!(b.hardware_line(View::Gpu, 0).as_deref(), Some("AMD Radeon(TM) Graphics \u{b7} Not run yet"), "the first listed card by default");
    b.gpu_choice = Some(9);
    assert_eq!(b.hardware_line(View::Gpu, 0).as_deref(), Some("NVIDIA GeForce RTX 4080 \u{b7} Not run yet"));

    let (opened, wait_opened) = channel();
    assert!(launch_gpu(&mut b, move |card| {
        opened.send(card).unwrap();
        Unit::new("GPU", |p| {
            p.figure("Compute", 43293.0, gpu::GFLOPS);
            Ok(())
        })
    }));
    assert_eq!(wait_opened.recv().unwrap().map(|c| c.name), Some("NVIDIA GeForce RTX 4080".to_string()));
    wait_idle(&b.engine);
    b.settle();
    // Choosing another card after the run still names the tested one.
    b.gpu_choice = Some(7);
    let now = crate::platform::local_secs();
    let line = b.hardware_line(View::Gpu, now).unwrap();
    assert!(line.starts_with("Tested on NVIDIA GeForce RTX 4080 \u{b7} last run today at "), "{line}");
    assert!(b.rail_status(View::Gpu, &b.engine.state(), now).starts_with("43293 GFLOPS \u{b7} today at "));
}

#[test]
fn without_a_card_the_gpu_test_fails_with_its_message() {
    let mut b = Benchmarks { adapters: Some(vec![]), ..Default::default() };
    assert_eq!(b.hardware_line(View::Gpu, 0).as_deref(), Some(format!("{} \u{b7} Not run yet", tr(NO_CARD)).as_str()));
    assert!(b.run(Test::Gpu));
    let s = wait_idle(&b.engine);
    assert_eq!(s.status().as_deref(), Some(format!("GPU test failed: {}", tr(gpu::NO_GPU)).as_str()));
}

#[test]
fn the_cpu_test_reports_single_core_in_mops_and_multi_core_in_gops() {
    let mut engine = Engine::default();
    engine.start(vec![Unit::new("CPU", |p| cpu(p, 0.05))]);
    let s = wait_idle(&engine);
    assert_eq!(s.status().as_deref(), Some("Test complete"));
    assert_eq!(shown(&s, Test::Cpu), [("Single core", MOPS), ("Multi core", GOPS)]);
    assert_eq!(shown(&s, Test::Cpu), Test::Cpu.figures());
    assert!(s.results("CPU").iter().all(|f| f.value > 0.0));
}

/// Runs `test` as the app runs it and prints its figures.
fn print_real_run(test: Test) {
    let mut engine = Engine::default();
    engine.start(vec![test.unit()]);
    let t = Instant::now();
    while engine.busy() && t.elapsed() < Duration::from_secs(120) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let s = engine.state();
    assert_eq!(s.status().as_deref(), Some("Test complete"), "{:?}", s.outcome);
    let figures = s.results(test.name());
    for f in figures {
        println!("{}: {} ({})", f.name, f.text(), f.value);
    }
    assert_eq!(figures.iter().map(|f| (f.name, f.unit)).collect::<Vec<_>>(), test.figures());
}

/// The real CPU test on this PC (2 s on one core, 2 s on all):
/// `cargo test --release cpu_test_on_this_pc -- --ignored --nocapture`
#[test]
#[ignore = "real CPU work; numbers only mean something in a release build"]
fn cpu_test_on_this_pc() {
    print_real_run(Test::Cpu);
}

/// The real disk test on this PC, in the temp folder (256 MB, deleted):
/// `cargo test --release disk_test_on_this_pc -- --ignored --nocapture`
#[test]
#[ignore = "writes and reads a 256 MB file in the temp folder"]
fn disk_test_on_this_pc() {
    print_real_run(Test::Disk);
}

#[test]
fn the_memory_test_reports_copy_speed_in_gbs() {
    let mut engine = Engine::default();
    engine.start(vec![Unit::new("Memory", |p| memory(p, 1024 * 1024, 8))]);
    let s = wait_idle(&engine);
    assert_eq!(shown(&s, Test::Memory), [("Copy speed", GBS)]);
    assert!(s.results("Memory")[0].value > 0.0);
}

#[test]
fn the_chosen_test_folder_is_remembered_and_survives_turning_off() {
    let mut b = Benchmarks::default();
    assert_eq!(b.settings(), serde_json::Value::Null, "nothing saved while nothing was chosen");
    assert_eq!(b.test_folder().ok(), disk::default_folder(), "this system's default folder");
    b.load_settings(&serde_json::json!({ "diskBenchmarkFolder": "D:\\Bench", "other": 1 }));
    assert_eq!(b.test_folder().ok(), Some(std::path::PathBuf::from("D:\\Bench")));
    b.stop();
    assert_eq!(b.settings(), serde_json::json!({ "diskBenchmarkFolder": "D:\\Bench", "other": 1 }));
}

#[test]
fn without_a_temp_folder_the_disk_test_fails_with_its_message() {
    let mut engine = Engine::default();
    engine.start(vec![disk_unit(Err(disk::NO_DEFAULT_FOLDER))]);
    let s = wait_idle(&engine);
    assert_eq!(s.status().as_deref(), Some(format!("Disk test failed: {}", tr(disk::NO_DEFAULT_FOLDER)).as_str()));
}

#[test]
fn other_start_buttons_are_disabled_while_a_test_runs() {
    let mut b = Benchmarks::default();
    assert!(b.can_start());
    let (started, wait_started) = channel();
    b.engine.start(vec![Unit::new("CPU", move |probe| {
        started.send(()).unwrap();
        while !probe.cancelled() {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    })]);
    wait_started.recv().unwrap();
    assert!(!b.can_start());
    assert!(!b.run(Test::Memory), "a second test does not start");
    b.cancel();
    let s = wait_idle(&b.engine);
    assert_eq!(s.status().as_deref(), Some("Cancelled"));
    assert!(b.can_start());
}

#[test]
fn a_debug_build_warns_that_benchmarks_are_not_valid() {
    let expected = if cfg!(debug_assertions) { Some("You are running a debug build, benchmarks are not valid") } else { None };
    assert_eq!(debug_build_warning(), expected);
    if expected.is_some() {
        let texts = crate::test_ui::drawn_lines(|ui, page| Benchmarks::default().ui(ui, page));
        let banner = "You are running a debug build, benchmarks are not valid. Runs are not saved.";
        assert!(texts.iter().any(|t| t == banner), "{texts:?}");
    }
}

#[test]
fn turning_benchmarks_off_during_a_run_cancels_it_and_leaves_no_thread() {
    let (ctx, runner) = AddonContext::recording();
    let mut b = Benchmarks::default();
    b.start(&ctx);
    let (started, wait_started) = channel();
    let (finished, wait_finished) = channel();
    b.engine.start(vec![Unit::new("CPU", move |probe| {
        started.send(()).unwrap();
        let t = Instant::now();
        while !probe.cancelled() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(1));
        }
        probe.figure("Single core", 123.0, MOPS);
        finished.send(probe.cancelled()).unwrap();
        Ok(())
    })]);
    wait_started.recv().unwrap();
    assert!(b.engine.has_thread());

    b.stop();
    assert!(wait_finished.try_recv().unwrap(), "the run was cancelled and had ended when stop returned");
    assert!(!b.engine.has_thread());
    b.start(&ctx);
    let s = b.engine.state();
    assert_eq!(s.running, None);
    assert!(s.results("CPU").is_empty(), "results of the stopped run are dropped");
    assert_eq!(s.outcome, None);
    assert!(runner.launches().is_empty());
}

/// Benchmarks keeping its history in `dir`, started.
pub(super) fn with_history(dir: &history::tests::TempDir) -> Benchmarks {
    let (ctx, _) = AddonContext::recording();
    let mut b = Benchmarks { history_file: Some(dir.file()), ..Default::default() };
    b.start(&ctx);
    // Tests run in a debug build: save runs as a release build would.
    b.debug_build = false;
    b
}

/// Runs `unit` as `test` to its end and notes it.
pub(super) fn run_to_end(b: &mut Benchmarks, test: Test, unit: Unit) {
    assert!(b.launch(test, unit));
    wait_idle(&b.engine);
    b.settle();
}

#[test]
fn the_gpu_test_and_the_addon_say_they_test_compute_and_graphics() {
    assert_eq!(Test::Gpu.about(), "Runs a compute shader, then draws with a pixel shader, on the chosen video card: about 4 seconds.");
    assert_eq!(Benchmarks::default().description(), "Quick CPU, GPU, memory, disk and Internet speed tests.");
}

#[test]
fn a_debug_build_shows_its_runs_but_never_saves_them() {
    let dir = history::tests::TempDir::new("debug-build");
    let mut b = with_history(&dir);
    b.debug_build = true;
    run_to_end(&mut b, Test::Cpu, fake_cpu(false));
    assert!(b.history.runs("CPU").is_empty(), "no skewed numbers in the history");
    assert_eq!(b.overall_score(), None, "nor in the score");
    let status = b.rail_status(View::Cpu, &b.engine.state(), crate::platform::local_secs());
    assert!(status.starts_with("1234 Mops/sec \u{b7} today at "), "{status}");
}

#[test]
fn refresh_reads_the_history_again() {
    let dir = history::tests::TempDir::new("refresh");
    let mut other = with_history(&dir);
    let mut b = with_history(&dir);
    run_to_end(&mut other, Test::Cpu, fake_cpu(false));
    assert!(b.history.runs("CPU").is_empty());
    b.refresh();
    assert_eq!(b.history.runs("CPU").len(), 1);
}

#[test]
fn after_a_restart_the_gpu_view_names_the_card_the_last_saved_run_tested() {
    let dir = history::tests::TempDir::new("gpu-restart");
    let mut b = with_history(&dir);
    b.adapters = Some(cards());
    b.gpu_choice = Some(9);
    assert!(launch_gpu(&mut b, |_| Unit::new("GPU", |p| {
        p.figure("Compute", 43293.0, gpu::GFLOPS);
        Ok(())
    })));
    wait_idle(&b.engine);
    b.settle();
    drop(b);

    let mut next = with_history(&dir);
    next.adapters = Some(cards());
    let line = next.hardware_line(View::Gpu, crate::platform::local_secs()).unwrap();
    assert!(line.starts_with("Tested on NVIDIA GeForce RTX 4080 \u{b7} last run today at "), "{line}");
}

#[test]
fn the_history_panel_stays_on_screen_in_a_normal_window() {
    let mut b = Benchmarks { selected: View::Disk, ..Default::default() };
    let texts = crate::test_ui::drawn_lines_in(egui::vec2(1100.0, 700.0), |ui, page| b.ui(ui, page));
    assert!(texts.iter().any(|t| t == "Disk history"), "history panel not drawn in {texts:?}");
}

#[test]
fn the_history_panel_says_what_to_do_if_a_test_fails() {
    let mut b = Benchmarks { selected: View::Disk, ..Default::default() };
    let texts = crate::test_ui::drawn_lines(|ui, _| b.history_panel(ui));
    for wanted in ["If a test fails, the status band says why in red and the previous results stay.",
        "Choose a test folder you can write to, on a drive with 256 MB free.",
    ] {
        assert!(texts.iter().any(|t| t == wanted), "{wanted:?} not drawn in {texts:?}");
    }
}

#[test]
fn completed_runs_are_saved_and_survive_turning_the_addon_off() {
    let dir = history::tests::TempDir::new("addon-off");
    let mut b = with_history(&dir);
    run_to_end(&mut b, Test::Cpu, fake_cpu(false));
    run_to_end(&mut b, Test::Cpu, fake_cpu(true));

    let runs = b.history.runs("CPU");
    assert_eq!(runs.len(), 1, "only completed runs are saved");
    let run = runs[0];
    assert_eq!(run.figures, [history::SavedFigure { name: "Single core".into(), value: 1234.0, unit: "Mops/sec".into() }]);
    assert_eq!(run.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(run.platform, format!("{} {}", std::env::consts::OS, std::env::consts::ARCH));
    assert!(crate::platform::iso_secs(&run.date).is_some(), "ISO date: {}", run.date);
    assert!(!run.hardware.is_empty());

    b.stop();
    let (ctx, _) = AddonContext::recording();
    b.start(&ctx);
    assert_eq!(b.history.runs("CPU").len(), 1, "read back when the add-on starts again");
    let status = b.rail_status(View::Cpu, &b.engine.state(), crate::platform::local_secs());
    assert!(status.starts_with("1234 Mops/sec \u{b7} today at "), "{status}");
}

#[test]
fn a_memory_run_saved_before_any_frame_names_the_ram() {
    let mut b = Benchmarks::default();
    run_to_end(&mut b, Test::Memory, Unit::new("Memory", |p| {
        p.figure("Copy speed", 20.0, GBS);
        Ok(())
    }));
    let hardware = &b.history.runs("Memory")[0].hardware;
    assert!(hardware.ends_with(" RAM") && hardware != "0 B RAM", "{hardware}");
}

#[test]
fn clear_history_asks_first_and_clears_only_the_selected_test() {
    let dir = history::tests::TempDir::new("addon-clear");
    let mut b = with_history(&dir);
    b.ask_clear();
    assert_eq!(b.clear_question(), None, "nothing to ask while the test has no runs");
    run_to_end(&mut b, Test::Cpu, fake_cpu(false));
    run_to_end(&mut b, Test::Memory, Unit::new("Memory", |p| {
        p.figure("Copy speed", 20.0, GBS);
        Ok(())
    }));

    b.ask_clear();
    assert_eq!(b.clear_question().as_deref(), Some("Clear CPU benchmark history?"));
    b.answer_clear(false);
    assert_eq!(b.history.runs("CPU").len(), 1, "Cancel keeps it");

    b.ask_clear();
    b.answer_clear(true);
    assert!(b.history.runs("CPU").is_empty());
    assert_eq!(b.history.runs("Memory").len(), 1, "other tests keep theirs");
    assert_eq!(b.clear_question(), None);
}

#[test]
fn the_history_panel_has_the_test_columns_and_an_empty_text() {
    assert_eq!(history_title(Test::Cpu), "CPU history");
    assert_eq!(history_columns(Test::Cpu), ["Run", "Single core (Mops/sec)", "Multi core (Gop/sec)", "Score", "Version"]);
    assert_eq!(history_columns(Test::Disk), ["Run", "Write speed (MB/sec)", "Read speed (MB/sec)", "Score", "Version"]);
    assert_eq!(history_columns(Test::Internet), ["Run", "Download (Mbit/s)", "Upload (Mbit/s)", "Version"], "no score");
    assert_eq!(tr(history::EMPTY), "Benchmark runs will appear here as they complete.");
}

#[test]
fn older_gpu_results_are_removed_once_and_the_line_is_kept_for_the_page() {
    let dir = history::tests::TempDir::new("addon-gpu-purge");
    std::fs::create_dir_all(&dir.0).unwrap();
    std::fs::write(
        dir.file(),
        r#"{"runs": [
{"test": "GPU", "date": "2026-11-11T10:00:00", "figures": [], "score": 900.0, "version": "0.3.1", "platform": "windows x86_64", "hardware": "Card"},
{"test": "CPU", "date": "2026-11-10T10:00:00", "figures": [], "score": 100.0, "version": "0.3.1", "platform": "windows x86_64", "hardware": "CPU"}
]}"#,
    )
    .unwrap();
    let b = with_history(&dir);
    assert_eq!(b.history_notice.as_deref(), Some("Older GPU results were removed: the GPU test changed"));
    assert!(b.history.runs("GPU").is_empty());
    assert_eq!(b.history.runs("CPU").len(), 1);
    let again = with_history(&dir);
    assert_eq!(again.history_notice, None, "the next start shows no line");
    assert_eq!(again.history.runs("CPU").len(), 1);
}

#[test]
fn an_unreadable_history_warns_without_blocking_the_page() {
    let dir = history::tests::TempDir::new("addon-corrupt");
    std::fs::create_dir_all(&dir.0).unwrap();
    std::fs::write(dir.file(), "garbage").unwrap();
    let mut b = with_history(&dir);
    assert!(b.history_warning.as_deref().is_some_and(|w| w.contains("set aside")), "{:?}", b.history_warning);
    assert!(b.can_start());
    run_to_end(&mut b, Test::Cpu, fake_cpu(false));
    assert_eq!(b.history.runs("CPU").len(), 1, "the new history keeps runs");
}
