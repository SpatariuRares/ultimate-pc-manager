//! Requirements, the Settings section and what turning it off keeps (#34).

use super::tests::{cards, fake_cpu, run_to_end, with_history};
use super::*;
use crate::addons::overview::Overview;
use crate::addons::AddonHost;
use serde_json::json;

#[test]
fn its_requirements_are_the_internet_for_the_internet_test_only_and_free_space_for_the_disk_test() {
    let (host, _) = AddonHost::for_tests(&json!({ "benchmarks": { "enabled": false } }));
    let view = Overview::of(&host, Some("benchmarks"));
    let row = view.rows.iter().find(|r| r.id == "benchmarks").unwrap();
    assert_eq!(row.needs, ["Internet"], "no administrator, no external program");
    let d = view.detail.unwrap();
    assert_eq!(d.requirements, ["Uses the internet"]);
    assert_eq!(
        d.note,
        Some("Uses the internet only for the Internet test, when you start it. The disk test needs free space in its test folder. Never asks for administrator rights.")
    );
}

#[test]
fn the_folder_card_selected_test_and_summary_tile_are_saved_and_come_back_after_turning_it_off_and_on() {
    let (ctx, runner) = AddonContext::recording();
    let mut b = Benchmarks { adapters: Some(cards()), ..Default::default() };
    b.load_settings(&serde_json::Value::Null);
    b.start(&ctx);
    assert_eq!(b.settings(), serde_json::Value::Null, "nothing chosen, nothing saved");
    assert!(!b.summary_tile, "the Summary tile is off by default");

    b.disk_folder = Some("D:\\Bench".into());
    b.choose_card(&cards()[1]);
    b.selected = View::Disk;
    b.summary_tile = true;
    let saved = json!({ "diskBenchmarkFolder": "D:\\Bench", "gpuAdapter": "NVIDIA GeForce RTX 4080", "selectedTest": "disk", "summaryTile": true });
    assert_eq!(b.settings(), saved, "polled by the host while on");

    b.stop();
    assert_eq!(b.settings(), saved, "kept while off");
    b.start(&ctx);
    // Turning it off forgets the card list; give back the same cards so
    // the test does not read this PC's real ones.
    b.adapters = Some(cards());
    assert_eq!(b.settings(), saved, "and once on again");
    assert_eq!(b.selected, View::Disk);
    assert_eq!(b.gpu_card().map(|c| c.name), Some("NVIDIA GeForce RTX 4080".to_string()));
    assert!(runner.launches().is_empty());

    // The next run of the app: the card is found again by its name (its
    // LUID changes on every boot).
    let mut next = Benchmarks { adapters: Some(vec![gpu::Adapter { name: "NVIDIA GeForce RTX 4080".into(), id: 42 }, cards()[0].clone()]), ..Default::default() };
    next.load_settings(&json!({ "gpuAdapter": "NVIDIA GeForce RTX 4080", "selectedTest": "memory", "fromANewerVersion": 1 }));
    assert_eq!(next.gpu_card().map(|c| c.id), Some(42));
    assert_eq!(next.selected, View::Memory);
    assert_eq!(next.settings()["fromANewerVersion"], 1, "fields it does not know are kept");
}

#[test]
fn settings_it_cannot_read_give_its_defaults_without_losing_the_others() {
    let mut b = Benchmarks { adapters: Some(cards()), ..Default::default() };
    b.load_settings(&json!({ "diskBenchmarkFolder": "D:\\Bench", "gpuAdapter": "A card no longer here", "selectedTest": "a-view-of-a-newer-version" }));
    assert_eq!(b.selected, View::Cpu);
    assert_eq!(b.gpu_card().map(|c| c.name), Some("AMD Radeon(TM) Graphics".to_string()), "the first listed card");
    assert_eq!(b.test_folder().ok(), Some(std::path::PathBuf::from("D:\\Bench")));
}

#[test]
fn turned_off_it_keeps_its_settings_and_history_and_runs_nothing() {
    let dir = history::tests::TempDir::new("addon-contract");
    let mut b = with_history(&dir);
    run_to_end(&mut b, Test::Cpu, fake_cpu(false));
    drop(b);

    let settings = json!({ "diskBenchmarkFolder": "D:\\Bench", "gpuAdapter": "NVIDIA GeForce RTX 4080", "selectedTest": "gpu", "summaryTile": true });
    let section = json!({ "benchmarks": { "enabled": true, "settings": settings } });
    let (mut host, runner) = AddonHost::for_tests(&section);
    assert!(host.set_enabled("benchmarks", false));
    assert!(!host.visible().contains(&"benchmarks"), "out of the menu and of --page");
    assert!(!host.sync_settings());
    assert_eq!(host.settings("benchmarks"), Some(settings.clone()), "its values stay while off");
    let mut written = json!({});
    host.write_section(&mut written);
    assert_eq!(written["benchmarks"], json!({ "enabled": false, "settings": settings }));
    assert!(host.set_enabled("benchmarks", true));
    assert_eq!(host.settings("benchmarks"), Some(settings), "back once on again");
    assert!(runner.launches().is_empty(), "no program, no test started by turning it off or on");

    let again = with_history(&dir);
    assert_eq!(again.history.runs("CPU").len(), 1, "the history stays in its file");
    assert!(!again.engine.busy() && !again.engine.has_thread(), "nothing runs until Start");
}
