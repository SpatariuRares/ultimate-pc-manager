//! The score: saved with each run, the Score view and the Summary tile (#29).

use super::tests::{run_to_end, with_history};
use crate::test_ui::drawn_lines;
use super::*;
use crate::addons::AddonHost;
use serde_json::json;

/// A run of `test` measuring `figures`.
fn fake(test: Test, figures: &'static [(&'static str, f64, Measure)]) -> Unit {
    Unit::new(test.name(), move |p| {
        for &(name, value, unit) in figures {
            p.figure(name, value, unit);
        }
        Ok(())
    })
}

/// Twice the reference machine's CPU (score 200).
fn cpu_200() -> Unit {
    fake(Test::Cpu, &[(SINGLE_CORE, 152.8 * 2.0, MOPS), (MULTI_CORE, 1.868 * 2.0, GOPS)])
}

/// Half the reference machine's disk (score 50).
fn disk_50() -> Unit {
    fake(Test::Disk, &[(WRITE_SPEED, 3863.0 / 2.0, MBS), (READ_SPEED, 5161.0 / 2.0, MBS)])
}

#[test]
fn a_completed_run_is_saved_with_its_score() {
    let dir = history::tests::TempDir::new("score-saved");
    let mut b = with_history(&dir);
    run_to_end(&mut b, Test::Cpu, cpu_200());
    run_to_end(&mut b, Test::Memory, fake(Test::Memory, &[(COPY_SPEED, 20.0, GBS)]));
    let score = b.history.runs("CPU")[0].score;
    assert!(score.is_some_and(|s| (s - 200.0).abs() < 1e-9), "{score:?}");
    assert_eq!(b.history.runs("Memory")[0].score, None, "Memory has no score");
}

#[test]
fn the_overall_score_is_the_geometric_mean_of_the_last_scored_runs_without_internet() {
    let dir = history::tests::TempDir::new("score-overall");
    let mut b = with_history(&dir);
    assert_eq!(b.overall_score(), None);
    run_to_end(&mut b, Test::Disk, disk_50());
    run_to_end(&mut b, Test::Cpu, fake(Test::Cpu, &[(SINGLE_CORE, 152.8, MOPS), (MULTI_CORE, 1.868, GOPS)]));
    run_to_end(&mut b, Test::Cpu, cpu_200());
    run_to_end(&mut b, Test::Internet, fake(Test::Internet, &[(internet::DOWNLOAD, 900.0, MBITS), (internet::UPLOAD, 90.0, MBITS)]));
    let (overall, date) = b.overall_score().unwrap();
    assert!((overall - 100.0).abs() < 1e-9, "sqrt(200 x 50), the last CPU run only: {overall}");
    assert_eq!(date, b.history.runs("CPU")[0].date, "the date of the newest scored run");
    assert_eq!(b.history.runs("Internet")[0].score, None);
}

#[test]
fn the_score_view_shows_the_overall_and_each_test_with_the_reference_and_the_note() {
    let dir = history::tests::TempDir::new("score-view");
    let mut b = with_history(&dir);
    b.selected = View::Score;
    let now = crate::platform::local_secs();
    assert_eq!(b.rail_status(View::Score, &b.engine.state(), now), "Not run yet");
    run_to_end(&mut b, Test::Cpu, cpu_200());
    run_to_end(&mut b, Test::Disk, disk_50());
    assert_eq!(b.rail_status(View::Score, &b.engine.state(), now), "100");
    assert_eq!(View::Score.label(), "Ultimate score");

    let texts = drawn_lines(|ui, page| b.ui(ui, page));
    for wanted in [
        "Ultimate score",
        "100",
        "CPU",
        "200",
        "Disk",
        "50",
        "GPU",
        "Not run yet",
    ] {
        assert!(texts.iter().any(|t| t == wanted), "{wanted:?} not drawn in {texts:?}");
    }
    let note = "100 is the reference machine: an AMD Ryzen 5 7600X with an NVIDIA GeForce RTX 4080 and a Samsung 980 PRO. \
        Score comparisons are valid only per version. Internet and Memory have no score.";
    assert!(texts.iter().any(|t| t == note), "one paragraph: {texts:?}");
}

#[test]
fn the_summary_tile_gives_the_last_overall_score_and_its_date() {
    let dir = history::tests::TempDir::new("score-tile");
    let mut b = with_history(&dir);
    assert_eq!(b.summary_lines(), None, "the tile is off by default");
    b.load_settings(&json!({ "summaryTile": true }));
    assert_eq!(b.summary_lines(), Some(vec!["No score yet".to_string()]));
    run_to_end(&mut b, Test::Cpu, cpu_200());
    run_to_end(&mut b, Test::Disk, disk_50());
    let date = b.history.runs("Disk")[0].date.clone();
    let shown = format!("Last run {}", date[..16].replace('T', " "));
    assert_eq!(b.summary_lines(), Some(vec!["Ultimate score 100".to_string(), shown]));
}

#[test]
fn the_summary_tile_is_gone_with_the_addon_off() {
    let section = json!({ "benchmarks": { "enabled": true, "settings": { "summaryTile": true } } });
    let (mut host, _) = AddonHost::for_tests(&section);
    let on = drawn_lines(|ui, page| host.summary_tiles(ui, page));
    assert!(on.iter().any(|t| t == "Benchmarks") && on.iter().any(|t| t == "No score yet"), "{on:?}");
    assert!(host.set_enabled("benchmarks", false));
    let off = drawn_lines(|ui, page| host.summary_tiles(ui, page));
    assert!(!off.iter().any(|t| t == "Benchmarks" || t == "No score yet"), "{off:?}");
}
