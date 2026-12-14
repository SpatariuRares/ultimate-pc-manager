//! "Run All Benchmarks" (#33).

use crate::test_ui::drawn_lines;
use super::tests::with_history;
use super::*;
use std::sync::mpsc::{channel, Sender};

/// Waits for the run to end and notes how each test ended.
fn finish(b: &mut Benchmarks) {
    engine::wait_idle(&b.engine);
    b.settle();
}

/// A fake run of `test` that tells it ran and measures the reference
/// machine's figures (score 100).
fn fake(test: Test, ran: Sender<Test>) -> Unit {
    let figures: &'static [(&'static str, f64, Measure)] = match test {
        Test::Cpu => &[(SINGLE_CORE, 152.8, MOPS), (MULTI_CORE, 1.868, GOPS)],
        Test::Disk => &[(WRITE_SPEED, 3863.0, MBS), (READ_SPEED, 5161.0, MBS)],
        Test::Internet => &[(internet::DOWNLOAD, 900.0, MBITS), (internet::UPLOAD, 90.0, MBITS)],
        _ => &[],
    };
    Unit::new(test.name(), move |p| {
        ran.send(test).unwrap();
        for &(name, value, unit) in figures {
            p.figure(name, value, unit);
        }
        Ok(())
    })
}

#[test]
fn run_all_runs_cpu_gpu_disk_internet_in_order_and_updates_the_score() {
    let dir = history::tests::TempDir::new("run-all");
    let mut b = with_history(&dir);
    let (ran, seen) = channel();
    assert!(b.run_all_with(|_, test| fake(test, ran.clone())));
    finish(&mut b);
    assert_eq!(seen.try_iter().collect::<Vec<_>>(), [Test::Cpu, Test::Gpu, Test::Disk, Test::Internet]);
    for test in [Test::Cpu, Test::Gpu, Test::Disk, Test::Internet] {
        assert_eq!(b.history.runs(test.name()).len(), 1, "{test:?} saved");
    }
    let (overall, _) = b.overall_score().expect("the score is updated at the end");
    assert!((overall - 100.0).abs() < 1e-9, "{overall}");
    assert_eq!(b.engine.state().status().as_deref(), Some("Test complete"));
}

#[test]
fn the_band_tells_the_test_done_and_the_test_running_and_cancel_stops_the_sequence() {
    let dir = history::tests::TempDir::new("run-all-cancel");
    let mut b = with_history(&dir);
    let (ran, seen) = channel();
    let (started, wait_started) = channel();
    b.run_all_with(|_, test| match test {
        Test::Gpu => {
            let (ran, started) = (ran.clone(), started.clone());
            Unit::new(test.name(), move |p| {
                ran.send(test).unwrap();
                p.phase("Testing GPU graphics");
                started.send(()).unwrap();
                let t = Instant::now();
                while !p.cancelled() && t.elapsed() < Duration::from_secs(5) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Ok(())
            })
        }
        _ => fake(test, ran.clone()),
    });
    wait_started.recv().unwrap();
    let line = "Running all benchmarks: CPU done, now testing GPU graphics";
    assert_eq!(b.run_all_line(&b.engine.state()).as_deref(), Some(line));
    let texts = drawn_lines(|ui, page| b.ui(ui, page));
    assert!(texts.iter().any(|t| t == line), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Cancel"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Run All Benchmarks"), "{texts:?}");

    b.cancel();
    finish(&mut b);
    assert_eq!(seen.try_iter().collect::<Vec<_>>(), [Test::Cpu, Test::Gpu], "Disk and Internet never ran");
    assert_eq!(b.engine.state().status().as_deref(), Some("Cancelled"));
    assert_eq!(b.history.runs("CPU").len(), 1, "the CPU run is kept");
    assert!(b.history.runs("GPU").is_empty());
    assert_eq!(b.ended.get("GPU"), Some(&RunEnd::Cancelled));
    assert_eq!(b.ended.get("Disk"), None, "never ran");
    assert_eq!(b.run_all_line(&b.engine.state()), None);
}

#[test]
fn a_failing_test_does_not_stop_run_all_nor_touch_its_previous_results() {
    let dir = history::tests::TempDir::new("run-all-fail");
    let mut b = with_history(&dir);
    let (ran, seen) = channel();
    b.run_all_with(|_, test| fake(test, ran.clone()));
    finish(&mut b);
    let _ = seen.try_iter().count();

    b.run_all_with(|_, test| match test {
        Test::Disk => Unit::new(test.name(), |_| Err("Not enough free space to run the test.".into())),
        _ => fake(test, ran.clone()),
    });
    finish(&mut b);
    assert_eq!(seen.try_iter().collect::<Vec<_>>(), [Test::Cpu, Test::Gpu, Test::Internet]);
    assert_eq!(b.history.runs("CPU").len(), 2);
    assert_eq!(b.history.runs("Internet").len(), 2);
    assert_eq!(b.history.runs("Disk").len(), 1, "the earlier Disk run is kept");
    assert_eq!(b.ended.get("Disk"), Some(&RunEnd::Failed));
    assert_eq!(b.engine.state().status().as_deref(), Some("Disk test failed: Not enough free space to run the test."));
    assert!(b.overall_score().is_some());
}

#[test]
fn the_band_names_a_failed_test_as_failed_not_done() {
    let dir = history::tests::TempDir::new("run-all-band-failed");
    let mut b = with_history(&dir);
    let (ran, _seen) = channel();
    let (started, wait_started) = channel();
    b.run_all_with(|_, test| match test {
        Test::Gpu => Unit::new(test.name(), |_| Err("no card".into())),
        Test::Disk => {
            let started = started.clone();
            Unit::new(test.name(), move |p| {
                started.send(()).unwrap();
                while !p.cancelled() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Ok(())
            })
        }
        _ => fake(test, ran.clone()),
    });
    wait_started.recv().unwrap();
    assert_eq!(b.run_all_line(&b.engine.state()).as_deref(), Some("Running all benchmarks: CPU done, GPU failed, now testing Disk"));
    b.cancel();
    finish(&mut b);
}

#[test]
fn the_rail_marks_the_tests_run_all_has_still_to_run_as_waiting() {
    let dir = history::tests::TempDir::new("run-all-waiting");
    let mut b = with_history(&dir);
    let (ran, _seen) = channel();
    let (started, wait_started) = channel();
    b.run_all_with(|_, test| match test {
        Test::Gpu => {
            let started = started.clone();
            Unit::new(test.name(), move |p| {
                started.send(()).unwrap();
                while !p.cancelled() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Ok(())
            })
        }
        _ => fake(test, ran.clone()),
    });
    wait_started.recv().unwrap();
    let now = crate::platform::local_secs();
    let st = b.engine.state();
    assert_eq!(b.rail_status(View::Disk, &st, now), "Waiting");
    assert_eq!(b.rail_status(View::Internet, &st, now), "Waiting");
    assert_eq!(b.rail_status(View::Memory, &st, now), "Not run yet", "not part of Run All");
    assert!(!b.rail_status(View::Cpu, &st, now).starts_with("Waiting"), "CPU already ran");
    b.cancel();
    finish(&mut b);
    assert_eq!(b.rail_status(View::Disk, &b.engine.state(), now), "Not run yet", "a cancel keeps it from running");
}

#[test]
fn run_all_is_in_the_band_and_in_the_benchmarks_menu_when_idle() {
    let mut b = Benchmarks::default();
    let band = drawn_lines(|ui, page| b.ui(ui, page));
    assert!(band.iter().any(|t| t == "Run All Benchmarks"), "{band:?}");
    let menu = drawn_lines(|ui, page| b.header_menu(ui, page));
    assert!(menu.iter().any(|t| t == "Run All Benchmarks"), "{menu:?}");
}

#[test]
fn the_page_and_its_menu_follow_the_language() {
    let mut b = Benchmarks { selected: View::Disk, ..Default::default() };
    crate::i18n::apply_choice("it");
    let page = crate::test_ui::drawn_lines_in(egui::vec2(1100.0, 700.0), |ui, page| b.ui(ui, page));
    let menu = drawn_lines(|ui, page| b.header_menu(ui, page));
    let (title, start, history) = (b.selected.title(), tr("benchmarks.view.start"), history_title(Test::Disk));
    crate::i18n::apply_choice("");
    for wanted in ["Esegui tutti i benchmark", "Benchmark disco", "Avvia", "Cronologia Disco", "Memoria"] {
        assert!(page.iter().any(|t| t == wanted), "{wanted:?} not drawn in {page:?}");
    }
    assert_eq!((title, start, history.as_str()), ("Benchmark disco", "Avvia", "Cronologia Disco"));
    assert!(menu.iter().any(|t| t == "Esegui tutti i benchmark"), "{menu:?}");
    assert_eq!(history_columns(Test::Disk), ["Run", "Write speed (MB/sec)", "Read speed (MB/sec)", "Score", "Version"], "English again");
}
