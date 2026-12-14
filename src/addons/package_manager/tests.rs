//! The Package Manager add-on's tests: readiness, search and install,
//! settings, series, the journal and bundles.

use super::*;
use crate::addons::{until, AddonHost, Entry};
use crate::platform::{Launch, RecordingRunner, When};
use crate::sampler::Snapshot;
use crate::settings::Settings;
use crate::system::System;
use crate::test_ui::{drawn_text, page_text};
use serde_json::json;

/// The sources the tests run on unless they pick another system.
const WINDOWS: catalog::Sources = catalog::Sources::on(System::Windows);

#[test]
fn it_offers_nothing_before_it_is_started_and_keeps_its_contexts_value_once_stopped() {
    use crate::availability::SystemFacility;
    let mut pm = PackageManager::on(System::Windows);
    assert_eq!(pm.availability().unavailable_facilities(), SystemFacility::ALL.to_vec(), "never started: it fails closed");
    let without = Availability::everything_without(&[SystemFacility::Notifications]);
    let (ctx, _) = AddonContext::recording();
    pm.start(&ctx.on(without));
    pm.stop();
    assert_eq!(pm.availability(), without, "a stopping page is drawn with the value it was started with");
}

#[test]
fn the_bundle_folder_is_the_documents_folder_or_a_documents_folder_in_the_temporary_one() {
    assert_eq!(bundle_folder_in(Some(PathBuf::from("docs"))), PathBuf::from("docs"));
    assert_eq!(bundle_folder_in(None), std::env::temp_dir().join("Documents"));
}

/// Runs one windowless egui frame with a page context.
fn frame(mut f: impl FnMut(&mut egui::Ui, &mut PageContext)) {
    let (settings, sample) = (Settings::default(), Snapshot::default());
    let ctx = egui::Context::default();
    // The app\'s faces, as at start-up: pages draw in them.
    crate::theme::install_fonts(&ctx);
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| f(ui, &mut PageContext::new(&settings, &sample)));
    });
}

/// A host holding only Package Manager (on), with a view of its state.
fn host() -> (AddonHost, Arc<RecordingRunner>, Arc<Mutex<State>>) {
    host_on(Availability::everything())
}

/// [`host`] on a system with `availability`.
fn host_on(availability: Availability) -> (AddonHost, Arc<RecordingRunner>, Arc<Mutex<State>>) {
    let pm = PackageManager::on(System::Windows);
    let view = pm.view();
    let (host, runner) = AddonHost::for_tests_having(vec![Entry::Addon(Box::new(pm))], &json!({ ID: { "enabled": true } }), availability);
    (host, runner, view)
}

fn open_page(host: &mut AddonHost) {
    frame(|ui, page| {
        host.ui(ID, ui, page);
    });
}

fn check_of(view: &Mutex<State>) -> Check {
    lock_state(view).check.clone()
}

/// The readiness the page reaches with the replies `prepare` sets up.
fn readiness_with(prepare: impl FnOnce(&RecordingRunner)) -> (Readiness, Vec<Launch>) {
    let (mut host, runner, view) = host();
    prepare(&runner);
    open_page(&mut host);
    until("the check", || matches!(check_of(&view), Check::Known(_)));
    let Check::Known(r) = check_of(&view) else { unreachable!() };
    (r, runner.launches())
}

fn run_args(launch: &Launch) -> (String, Vec<String>) {
    match launch {
        Launch::Run { program, args, .. } => (program.clone(), args.clone()),
        other => panic!("expected a run, got {other:?}"),
    }
}

/// The requirements Settings › Add-ons lists for it on the running system.
fn listed_requirements() -> crate::addons::overview::Detail {
    let (host, _) = AddonHost::for_tests(&json!({ "package-manager": { "enabled": false } }));
    crate::addons::overview::Overview::of(&host, Some("package-manager")).detail.expect("listed in Settings › Add-ons")
}

/// `snap --version` with snapd running.
const SNAP_VERSION: &str = "snap    2.66.1\nsnapd   2.66.1\nseries  16\n";

/// Package Manager on alone (outside a host), its check done with the
/// replies `prepare` sets up.
fn checked(prepare: impl FnOnce(&RecordingRunner)) -> (PackageManager, Arc<RecordingRunner>) {
    let (context, runner) = AddonContext::recording();
    let mut pm = PackageManager::on(System::Windows);
    pm.start(&context);
    prepare(&runner);
    frame(|ui, page| pm.ui(ui, page));
    until("the check", || matches!(pm.state().check, Check::Known(_)));
    (pm, runner)
}

/// A scratch folder for the install logs (outside the worktree).
fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("upcm-pm-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// A host holding only Package Manager (on, its logs in `logs`), with
/// a view of its state and the line its page's actions go through.
fn host_with_logs(logs: &std::path::Path) -> (AddonHost, Arc<RecordingRunner>, Arc<Mutex<State>>, Commands) {
    host_with_logs_on(logs, Availability::everything())
}

/// [`host_with_logs`] on a system with `availability`.
fn host_with_logs_on(logs: &std::path::Path, availability: Availability) -> (AddonHost, Arc<RecordingRunner>, Arc<Mutex<State>>, Commands) {
    host_with_logs_for(logs, System::Windows, availability)
}

/// [`host_with_logs_on`] with the sources of `system`.
fn host_with_logs_for(logs: &std::path::Path, system: System, availability: Availability) -> (AddonHost, Arc<RecordingRunner>, Arc<Mutex<State>>, Commands) {
    let mut pm = PackageManager::on(system);
    pm.logs = logs.to_path_buf();
    pm.journals = logs.join("journal");
    let (view, commands) = (pm.view(), pm.commands());
    let (host, runner) = AddonHost::for_tests_having(vec![Entry::Addon(Box::new(pm))], &json!({ ID: { "enabled": true } }), availability);
    (host, runner, view, commands)
}

/// The user does `command` on the page (applied at its next frame).
fn act(host: &mut AddonHost, commands: &Commands, command: Command) {
    lock_state(commands).push(command);
    open_page(host);
}

/// The arguments of each winget run whose first argument is `verb`.
fn winget_runs(runner: &RecordingRunner, verb: &str) -> Vec<Vec<String>> {
    runner
        .launches()
        .iter()
        .filter_map(|l| match l {
            Launch::Run { program, args, .. } if program == "winget" && args.first().map(String::as_str) == Some(verb) => Some(args.clone()),
            _ => None,
        })
        .collect()
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn found(name: &str, id: &str, version: &str, catalog: &str, installed: bool) -> Found {
    Found { name: name.into(), id: id.into(), version: version.into(), catalog: catalog.into(), installed, remote: String::new() }
}

fn found_of(view: &Mutex<State>) -> Option<Vec<Found>> {
    match &lock_state(view).search {
        Search::Found { packages, .. } => Some(packages.clone()),
        _ => None,
    }
}

fn vlc() -> Found {
    found("VLC media player", "VideoLAN.VLC", "3.0.21", "winget", false)
}

fn outcome_of(view: &Mutex<State>) -> Option<Outcome> {
    lock_state(view).install.as_ref().and_then(|i| i.outcome.clone())
}

/// What the status bar shows of the add-ons that are on.
fn status_bar_text(host: &mut AddonHost) -> String {
    drawn_text(|ui, page| {
        host.status_bar_areas(ui, page);
    })
    .0
}

fn pkg(name: &str) -> Found {
    found(name, &format!("Vendor.{name}"), "1.0", "winget", false)
}

/// Prepares the install of `name` to exit with `code` (its check after
/// gets no reply, so it is not known whether it is listed).
fn exits(runner: &RecordingRunner, name: &str, code: i32) {
    runner.prepare(When::Arg(format!("Vendor.{name}")), code, "");
}

/// The ids winget was asked to install, in order.
fn installed_ids(runner: &RecordingRunner) -> Vec<String> {
    winget_runs(runner, "install").iter().map(|a| a[2].clone()).collect()
}

fn batch_of(view: &Mutex<State>) -> Option<Batch> {
    lock_state(view).batch.clone()
}

fn statuses(view: &Mutex<State>) -> Vec<(String, Status)> {
    batch_of(view).map(|b| b.items.iter().map(|i| (i.package.name.clone(), i.status.clone())).collect()).unwrap_or_default()
}

fn series_done(view: &Mutex<State>) -> bool {
    batch_of(view).is_some_and(|b| b.done)
}

fn named(v: &[(&str, Status)]) -> Vec<(String, Status)> {
    v.iter().map(|(n, s)| (n.to_string(), s.clone())).collect()
}

/// The newest journal written beside the logs in `logs` (tests keep
/// the journals in `logs\journal`).
fn journal(logs: &std::path::Path) -> serde_json::Value {
    let mut files: Vec<_> = std::fs::read_dir(logs.join("journal")).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    serde_json::from_slice(&std::fs::read(files.last().expect("a journal")).unwrap()).unwrap()
}

/// Each journal entry's id and status word.
fn journal_statuses(logs: &std::path::Path) -> Vec<(String, String)> {
    let j = journal(logs);
    j["entries"].as_array().unwrap().iter().map(|e| (e["id"].as_str().unwrap().to_string(), e["status"].as_str().unwrap().to_string())).collect()
}

fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
    v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

/// Readiness, the sources of each system and the repairs.
mod sources;
/// Search, install and the settings.
mod install;
/// Series of installs and their journal.
mod batches;
/// Bundles: made, opened, installed and exported.
mod bundles;
