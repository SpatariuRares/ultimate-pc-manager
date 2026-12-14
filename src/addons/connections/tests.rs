//! Tests for `crate::addons::connections`.

use super::*;
use crate::addons::{until, AddonHost, Entry};
use crate::platform::PageContext;
use crate::sampler::Snapshot;
use crate::settings::Settings;
use inventory::{assemble, Proto, TableError, TcpState};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Runs one windowless egui frame with a page context and `settings`.
fn frame_with(settings: &Settings, mut f: impl FnMut(&mut egui::Ui, &mut PageContext)) {
    let sample = Snapshot::default();
    let ctx = egui::Context::default();
    // The band and the panel use the semibold face.
    crate::theme::install_fonts(&ctx);
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| f(ui, &mut PageContext::new(settings, &sample)));
    });
}

fn frame(f: impl FnMut(&mut egui::Ui, &mut PageContext)) {
    frame_with(&Settings::default(), f);
}

/// Settings with the update speed `speed` (an index of SPEEDS).
fn at_speed(speed: usize) -> Settings {
    let mut s = Settings::default();
    s.speed = speed;
    s
}

fn row(proto: Proto, local: &str, remote: Option<&str>, state: Option<TcpState>) -> Row {
    Row { proto, local: local.parse().unwrap(), remote: remote.map(|r| r.parse().unwrap()), state, pid: 4 }
}

fn sample_rows() -> Vec<Row> {
    vec![
        row(Proto::Tcp, "0.0.0.0:135", None, Some(TcpState::Listening)),
        row(Proto::Tcp, "[::]:445", None, Some(TcpState::Listening)),
        row(Proto::Tcp, "127.0.0.1:80", None, Some(TcpState::Listening)),
        row(Proto::Tcp, "192.168.1.5:50000", Some("140.82.112.3:443"), Some(TcpState::Established)),
        row(Proto::Udp, "0.0.0.0:5353", None, None),
    ]
}

fn full(rows: Vec<Row>) -> Inventory {
    assemble([Ok(rows), Ok(vec![]), Ok(vec![]), Ok(vec![])])
}

/// A host holding only Connections with `settings`, reading `rows`;
/// inventory reads are counted.
fn host_with(rows: Vec<Row>, settings: serde_json::Value) -> (AddonHost, Arc<AtomicUsize>) {
    let reads = Arc::new(AtomicUsize::new(0));
    let counter = reads.clone();
    let conns = Connections::with_reader(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        full(rows.clone())
    });
    let section = json!({ "connections": { "enabled": true, "settings": settings } });
    let (host, _) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(conns))], &section);
    (host, reads)
}

fn host() -> (AddonHost, Arc<AtomicUsize>) {
    host_with(vec![row(Proto::Tcp, "127.0.0.1:80", None, Some(TcpState::Listening))], serde_json::Value::Null)
}

fn open_page_with(host: &mut AddonHost, settings: &Settings) {
    frame_with(settings, |ui, page| {
        host.ui("connections", ui, page);
    });
}

fn open_page(host: &mut AddonHost) {
    open_page_with(host, &Settings::default());
}

fn reads_reach(reads: &AtomicUsize, n: usize) {
    until(&format!("{n} reads"), || reads.load(Ordering::SeqCst) >= n);
}

fn pause() {
    std::thread::sleep(std::time::Duration::from_millis(30));
}

#[test]
fn clicking_a_header_sorts_by_it_and_clicking_it_again_reverses_it() {
    let mut p = Prefs::default();
    p.sort_on(SortColumn::Local);
    assert_eq!((p.sort_by, p.sort_descending), (SortColumn::Local, false));
    p.sort_on(SortColumn::Local);
    assert_eq!((p.sort_by, p.sort_descending), (SortColumn::Local, true));
    p.sort_on(SortColumn::State);
    assert_eq!((p.sort_by, p.sort_descending), (SortColumn::State, false));
}

#[test]
fn the_sort_chosen_on_the_page_is_remembered_in_the_settings() {
    let mut conns = Connections::with_reader(|| full(vec![]));
    conns.prefs.sort_on(SortColumn::Remote);
    conns.prefs.sort_on(SortColumn::Remote);
    let saved = conns.settings();
    assert_eq!((saved["sortBy"].as_str(), saved["sortDescending"].as_bool()), (Some("remote"), Some(true)));
    let mut again = Connections::with_reader(|| full(vec![]));
    again.load_settings(&saved);
    assert_eq!((again.prefs().sort_by, again.prefs().sort_descending), (SortColumn::Remote, true));
}

#[test]
fn readings_feed_observed_and_stopping_forgets_it() {
    let mut conns = Connections::with_reader(|| full(sample_rows()));
    let listener = &sample_rows()[0];
    until("observed", || {
        conns.current(1000);
        conns.observed.age(listener, std::time::Instant::now()).is_some()
    });
    conns.stop();
    assert_eq!(conns.observed.age(listener, std::time::Instant::now()), None);
}

#[test]
fn leaving_the_page_keeps_observed_and_only_turning_it_off_forgets_it() {
    let mut conns = Connections::with_reader(|| full(sample_rows()));
    let listener = &sample_rows()[0];
    until("observed", || {
        conns.current(1000);
        conns.observed.age(listener, std::time::Instant::now()).is_some()
    });
    let before = conns.observed.age(listener, std::time::Instant::now()).unwrap();
    conns.page_hidden();
    std::thread::sleep(std::time::Duration::from_millis(50));
    let kept = conns.observed.age(listener, std::time::Instant::now());
    assert!(kept.is_some_and(|age| age > before), "the first sight survives leaving the page: {kept:?}");
    // Back on the page, a new reading keeps counting from the first sight.
    conns.page_shown = true;
    until("a new reading", || {
        let seen = conns.current(1000).is_some();
        seen && conns.observed.age(listener, std::time::Instant::now()).is_some_and(|age| age > before)
    });
    conns.stop();
    assert_eq!(conns.observed.age(listener, std::time::Instant::now()), None, "turned off, it forgets");
}

#[test]
fn its_description_says_what_the_page_finds() {
    assert_eq!(Connections::default().description(), "Find out what ports your computer is exposing to the Internet");
}

#[test]
fn one_id_names_the_add_on_and_its_page() {
    let conns = Connections::with_reader(|| full(vec![]));
    assert_eq!(conns.id(), ID);
    assert_eq!(ID, "connections");
}

#[test]
fn starting_reads_no_connections_until_the_page_opens() {
    let (mut host, reads) = host();
    pause();
    assert_eq!(reads.load(Ordering::SeqCst), 0);
    open_page(&mut host);
    reads_reach(&reads, 1);
}

#[test]
fn the_inventory_is_read_off_the_drawing_thread() {
    let here = std::thread::current().id();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s = seen.clone();
    let conns = Connections::with_reader(move || {
        s.lock().unwrap().push(std::thread::current().id());
        full(vec![])
    });
    let (mut host, _) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(conns))], &json!({}));
    open_page(&mut host);
    until("a read", || !seen.lock().unwrap().is_empty());
    assert!(seen.lock().unwrap().iter().all(|t| *t != here));
}

#[test]
fn the_page_reads_again_at_the_update_speed() {
    let (mut host, reads) = host();
    open_page_with(&mut host, &at_speed(0)); // 4 a second
    reads_reach(&reads, 3);
}

#[test]
fn paused_the_list_stays_until_refresh() {
    let (mut host, reads) = host();
    let paused = at_speed(4);
    assert_eq!(paused.interval_ms(), 0);
    open_page_with(&mut host, &paused);
    reads_reach(&reads, 1);
    pause();
    open_page_with(&mut host, &paused);
    pause();
    assert_eq!(reads.load(Ordering::SeqCst), 1, "paused: no new reading");
    assert!(host.refresh("connections"));
    reads_reach(&reads, 2);
}

#[test]
fn turned_off_it_reads_no_connections() {
    let (mut host, reads) = host();
    host.set_enabled("connections", false);
    open_page(&mut host);
    host.refresh("connections");
    open_page(&mut host);
    pause();
    assert_eq!(reads.load(Ordering::SeqCst), 0);
}

#[test]
fn turning_it_off_stops_the_worker() {
    let (mut host, reads) = host();
    open_page_with(&mut host, &at_speed(0));
    reads_reach(&reads, 1);
    host.set_enabled("connections", false);
    let after = reads.load(Ordering::SeqCst);
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert_eq!(reads.load(Ordering::SeqCst), after, "stop joined the worker");
}

#[test]
fn turned_on_again_it_reads_fresh_connections_at_once() {
    let (mut host, reads) = host();
    open_page(&mut host);
    reads_reach(&reads, 1);
    host.set_enabled("connections", false);
    host.set_enabled("connections", true);
    open_page(&mut host);
    reads_reach(&reads, 2);
}

#[test]
fn refresh_reads_the_connections_again() {
    let (mut host, reads) = host();
    open_page(&mut host);
    reads_reach(&reads, 1);
    assert!(host.refresh("connections"));
    reads_reach(&reads, 2);
}

#[test]
fn page_opens_by_its_id_and_the_network_connections_alias() {
    use crate::addons::Landing;
    let (host, _) = host();
    assert_eq!(host.landing(Some("connections"), "summary", "summary"), Landing::Page("connections"));
    assert_eq!(host.landing(Some("network-connections"), "summary", "summary"), Landing::Page("connections"));
}

#[test]
fn settings_add_ons_shows_it_needs_no_admin_network_or_programs() {
    let (host, _) = host();
    let d = crate::addons::overview::Overview::of(&host, Some("connections")).detail.unwrap();
    assert_eq!(d.requirements, ["Needs nothing extra"]);
    assert_eq!(d.note, None);
}

#[test]
fn nothing_chosen_saves_nothing_and_gives_the_defaults() {
    let (host, _) = host();
    assert_eq!(host.settings("connections"), Some(serde_json::Value::Null));
    let prefs = Prefs::default();
    assert_eq!(prefs.scope, Scope::All);
    assert!(prefs.group_by_exposure, "grouped by exposure by default");
    assert_eq!((prefs.sort_by, prefs.sort_descending), (SortColumn::Application, false));
    assert!(prefs.show_system_traffic);
    assert!(!prefs.summary_tile, "the Summary tile is off by default");
}

#[test]
fn settings_survive_turning_it_off_and_on_again() {
    let (mut host, _) = host();
    let chosen = json!({
        "scope": "public",
        "groupByExposure": false,
        "sortBy": "local",
        "sortDescending": true,
        "showSystemTraffic": false,
        "summaryTile": true,
        "fromANewerVersion": 1
    });
    assert!(host.set_settings("connections", chosen.clone()));
    host.set_enabled("connections", false);
    assert_eq!(host.settings("connections"), Some(chosen.clone()), "kept while off");
    host.set_enabled("connections", true);
    assert_eq!(host.settings("connections"), Some(chosen), "and once on again, unknown fields included");
}

#[test]
fn settings_it_cannot_read_give_its_defaults() {
    let mut addon = Connections::with_reader(|| full(vec![]));
    addon.load_settings(&json!({ "scope": "nowhere", "groupByExposure": "maybe" }));
    assert_eq!(addon.prefs(), &Prefs::default());
}

#[test]
fn local_ipc_is_offered_where_the_local_sockets_are_read() {
    let offered = Scope::offered();
    assert_eq!(offered[..5], Scope::ALL);
    assert_eq!(offered.contains(&Scope::LocalIpc), cfg!(target_os = "linux"));
    assert_eq!(Scope::LocalIpc.label(), "Local IPC");
    // A page opened on Local IPC where it is not offered opens on All.
    let mut addon = Connections::with_reader(|| full(vec![]));
    addon.load_settings(&json!({ "scope": "localIpc" }));
    let expected = if cfg!(target_os = "linux") { Scope::LocalIpc } else { Scope::All };
    assert_eq!(addon.prefs().scope, expected);
}

#[test]
fn grouping_by_exposure_can_be_turned_off() {
    let mut addon = Connections::with_reader(|| full(vec![]));
    addon.load_settings(&json!({ "groupByExposure": false }));
    assert!(!addon.prefs().group_by_exposure);
    assert_eq!(addon.settings(), json!({ "groupByExposure": false }));
}

fn show_summary(host: &mut AddonHost) {
    frame(|ui, page| host.summary_tiles(ui, page));
    host.end_frame();
}

#[test]
fn public_listeners_are_tcp_listeners_on_all_interfaces() {
    assert_eq!(public_listeners(&sample_rows()), 2, "the UDP wildcard and the loopback listener do not count");
}

#[test]
fn with_the_tile_off_summary_shows_nothing_and_reads_nothing() {
    let (mut host, reads) = host_with(sample_rows(), serde_json::Value::Null);
    show_summary(&mut host);
    show_summary(&mut host);
    pause();
    assert_eq!(reads.load(Ordering::SeqCst), 0);
}

#[test]
fn the_summary_tile_counts_public_listeners_and_connections() {
    let (mut host, reads) = host_with(sample_rows(), json!({ "summaryTile": true }));
    assert_eq!(reads.load(Ordering::SeqCst), 0, "nothing read before Summary shows the tile");
    frame(|ui, page| host.summary_tiles(ui, page));
    reads_reach(&reads, 1);
    assert_eq!(summary_lines_of(None), ["Collecting connection inventory."]);
    assert_eq!(summary_lines_of(Some(&full(sample_rows()))), ["2 public listeners", "5 connections"]);
    let one = full(vec![row(Proto::Tcp, "0.0.0.0:135", None, Some(TcpState::Listening))]);
    assert_eq!(summary_lines_of(Some(&one)), ["1 public listener", "1 connection"]);
    let none = assemble([Err(TableError), Err(TableError), Err(TableError), Err(TableError)]);
    assert_eq!(summary_lines_of(Some(&none)), ["Connection inventory is currently unavailable."]);
}

#[test]
fn turned_off_it_shows_no_tile_and_reads_nothing() {
    let (mut host, reads) = host_with(sample_rows(), json!({ "summaryTile": true }));
    host.set_enabled("connections", false);
    show_summary(&mut host);
    open_page(&mut host);
    pause();
    assert_eq!(reads.load(Ordering::SeqCst), 0);
}

#[test]
fn hiding_summary_and_the_page_drops_the_inventory_read_for_them() {
    let (mut host, reads) = host_with(sample_rows(), json!({ "summaryTile": true }));
    show_summary(&mut host);
    reads_reach(&reads, 1);
    host.end_frame(); // Summary is no longer drawn
    show_summary(&mut host);
    reads_reach(&reads, 2); // a hidden tile keeps no stale inventory
    open_page(&mut host);
    assert_eq!(reads.load(Ordering::SeqCst), 2, "the page opened at once shows the inventory just read");
    host.end_frame();
    host.end_frame(); // neither the page nor the tile is drawn
    open_page(&mut host);
    reads_reach(&reads, 3); // nor does a closed page
}

/// The sample rows (PID 4) and one listener of PID 9000.
fn rows_of_two_processes() -> Vec<Row> {
    let mut rows = sample_rows();
    rows.push(Row { pid: 9000, ..row(Proto::Tcp, "0.0.0.0:8080", None, Some(TcpState::Listening)) });
    rows
}

#[test]
fn its_processes_column_counts_the_connections_of_each_process() {
    let (mut host, reads) = host_with(rows_of_two_processes(), serde_json::Value::Null);
    let column = crate::addons::ProcessColumn { title: "Connections", menu_item: "Go to connections" };
    assert_eq!(host.process_columns(), [("connections", column)]);
    pause();
    assert_eq!(reads.load(Ordering::SeqCst), 0, "nothing read before the column shows");
    let settings = Settings::default();
    let mut figures = None;
    until("a reading", || {
        figures = host.process_figures("connections", &settings);
        figures.is_some()
    });
    assert_eq!(figures, Some(std::collections::HashMap::from([(4, 5), (9000, 1)])));
}

#[test]
fn a_hidden_processes_column_drops_the_inventory_read_for_it() {
    let (mut host, reads) = host_with(rows_of_two_processes(), serde_json::Value::Null);
    // Paused: the worker reads when it starts, then only on Refresh.
    let paused = at_speed(4);
    host.process_figures("connections", &paused);
    reads_reach(&reads, 1);
    host.end_frame();
    host.process_figures("connections", &paused);
    host.end_frame();
    pause();
    assert_eq!(reads.load(Ordering::SeqCst), 1, "a column still shown keeps its reading");
    host.end_frame(); // the column is no longer drawn
    host.process_figures("connections", &paused);
    reads_reach(&reads, 2); // a hidden column keeps no stale inventory
}

#[test]
fn go_to_connections_opens_the_page_on_that_process_only() {
    let (mut host, _) = host_with(rows_of_two_processes(), json!({ "scope": "udp" }));
    assert!(host.reveal_process("connections", 9000));
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let (settings, sample) = (Settings::default(), Snapshot::default());
    let mut texts = Vec::new();
    until("the process's rows", || {
        let out = crate::test_ui::run(&ctx, (1600.0, 900.0), vec![], |ui| {
            host.ui("connections", ui, &mut PageContext::new(&settings, &sample));
        });
        texts = crate::test_ui::texts(&out);
        texts.iter().any(|t| t.contains("8080"))
    });
    assert!(!texts.iter().any(|t| t.contains(":135") || t == "PID 4"), "only PID 9000's rows: {texts:?}");
    assert!(texts.iter().any(|t| t == "PID 9000"), "Find names the process");
    host.set_enabled("connections", false);
    assert!(!host.reveal_process("connections", 9000), "nothing while it is off");
}

#[test]
fn with_italian_active_the_page_its_settings_and_its_column_speak_italian() {
    let (mut host, _) = host_with(sample_rows(), json!({}));
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let (settings, sample) = (Settings::default(), Snapshot::default());
    crate::i18n::apply_choice("it");
    let mut page = Vec::new();
    until("the first reading", || {
        let out = crate::test_ui::run(&ctx, (1600.0, 900.0), vec![], |ui| {
            host.ui("connections", ui, &mut PageContext::new(&settings, &sample));
        });
        page = crate::test_ui::texts(&out);
        page.iter().any(|t| t.contains(":135"))
    });
    let mut conns = Connections::with_reader(|| full(vec![]));
    let out = crate::test_ui::run(&ctx, (900.0, 900.0), vec![], |ui| conns.settings_section(ui, &mut PageContext::new(&settings, &sample)));
    let section = crate::test_ui::texts(&out);
    let column = conns.process_column();
    crate::i18n::apply_choice("");
    for word in ["Applicazione", "Esposizione", "Ogni interfaccia", "Mostra le pubbliche", "Stabilita", "Connessioni globali"] {
        assert!(page.iter().any(|t| t.trim() == word), "{word} on the page: {page:?}");
    }
    for word in ["Apri sull'ambito", "Raggruppa le righe per esposizione", "Ordina per", "Tutte", "Mostra un riquadro in Riepilogo"] {
        assert!(section.iter().any(|t| t.trim() == word), "{word} in Settings: {section:?}");
    }
    assert_eq!((column.title, column.menu_item), ("Connessioni", "Vai alle connessioni"));
}

/// The page's texts for one frame of `conns`.
#[cfg(target_os = "linux")]
fn page_texts(conns: &mut Connections) -> Vec<String> {
    let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    let (settings, sample) = (Settings::default(), Snapshot::default());
    // The panels take their size on the first frame.
    let mut out = None;
    for _ in 0..2 {
        out = Some(crate::test_ui::run(&ctx, (1600.0, 900.0), vec![], |ui| conns.ui(ui, &mut PageContext::new(&settings, &sample))));
    }
    crate::test_ui::texts(&out.expect("two frames"))
}

#[cfg(target_os = "linux")]
#[test]
fn other_users_owners_are_read_once_permission_is_granted_and_a_dismissed_prompt_changes_nothing() {
    use crate::platform::{AddonContext, Launch, When};
    use inventory::UNKNOWN_PID;
    // Another user's listener (socket 900): no owner until granted.
    let mut conns = Connections::reading(|granted| {
        let pid = granted.get(&900).copied().unwrap_or(UNKNOWN_PID);
        Inventory { unowned: usize::from(pid == UNKNOWN_PID), ..full(vec![Row { pid, ..row(Proto::Tcp, "0.0.0.0:22", None, Some(TcpState::Listening)) }]) }
    });
    let dir = std::env::temp_dir().join(format!("upcm-conn-grant-{}", std::process::id()));
    for f in ["usr/bin/pkexec", "usr/bin/find"] {
        std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
        std::fs::write(dir.join(f), "").unwrap();
    }
    let (ctx, runner) = AddonContext::recording();
    conns.start(&ctx.with_programs(crate::fs_root::FsRoot::at(&dir)));
    let pids = |conns: &mut Connections| conns.current(0).map(|inv| inv.rows.iter().map(|r| r.pid).collect::<Vec<_>>());
    until("the first reading", || pids(&mut conns).is_some());
    let texts = page_texts(&mut conns);
    assert!(texts.iter().any(|t| t.trim() == tr(OFFER_BUTTON)), "the page offers to grant permission: {texts:?}");
    assert!(texts.iter().any(|t| t.contains("1 connection belongs to another user")), "{texts:?}");

    // Dismissed: the tables stay as they were and the page says why.
    runner.prepare(When::Nth(0), 126, "");
    conns.grant_permission();
    let mut texts = Vec::new();
    until("the refusal", || {
        texts = page_texts(&mut conns);
        texts.iter().any(|t| t.contains("Owners were not read: the password prompt was closed. The tables are unchanged."))
    });
    assert_eq!(pids(&mut conns), Some(vec![UNKNOWN_PID]));

    // Granted: the elevated read runs and fills in the owner.
    runner.prepare(When::Nth(1), 0, "/proc/700/fd socket:[900]\n");
    conns.grant_permission();
    until("the owner", || pids(&mut conns) == Some(vec![700]));
    let runs: Vec<(String, String)> = runner
        .launches()
        .into_iter()
        .map(|l| match l {
            Launch::Run { program, args, untranslated: true, .. } => (program, args[0].clone()),
            other => panic!("only untranslated runs: {other:?}"),
        })
        .collect();
    assert_eq!(runs, vec![("/usr/bin/pkexec".to_string(), "/usr/bin/find".to_string()); 2]);
    assert!(!page_texts(&mut conns).iter().any(|t| t.trim() == tr(OFFER_BUTTON)), "every owner is read: no offer");
    conns.stop();
    let _ = std::fs::remove_dir_all(&dir);
}
#[cfg(target_os = "linux")]
#[test]
fn owners_read_after_the_page_stopped_are_dropped() {
    use crate::platform::{AddonContext, When};
    use inventory::UNKNOWN_PID;
    let mut conns = Connections::reading(|granted| {
        let pid = granted.get(&900).copied().unwrap_or(UNKNOWN_PID);
        full(vec![Row { pid, ..row(Proto::Tcp, "0.0.0.0:22", None, Some(TcpState::Listening)) }])
    });
    let dir = std::env::temp_dir().join(format!("upcm-conn-late-grant-{}", std::process::id()));
    for f in ["usr/bin/pkexec", "usr/bin/find"] {
        std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
        std::fs::write(dir.join(f), "").unwrap();
    }
    let (ctx, runner) = AddonContext::recording();
    conns.start(&ctx.with_programs(crate::fs_root::FsRoot::at(&dir)));
    let pids = |conns: &mut Connections| conns.current(0).map(|inv| inv.rows.iter().map(|r| r.pid).collect::<Vec<_>>());
    until("the first reading", || pids(&mut conns).is_some());

    // The prompt is open when the page stops; the user grants it after.
    runner.hold();
    runner.prepare(When::Nth(0), 0, "/proc/700/fd socket:[900]\n");
    conns.grant_permission();
    runner.wait_for(1);
    conns.stop();
    runner.release();
    until("the late answer", || *lock_state(&conns.grant) != Grant::Asking);

    // Opened again: the late owners are not used, nor said to be granted.
    assert_eq!(*lock_state(&conns.grant), Grant::Idle);
    until("a fresh reading", || pids(&mut conns).is_some());
    assert_eq!(pids(&mut conns), Some(vec![UNKNOWN_PID]));
    conns.stop();
    let _ = std::fs::remove_dir_all(&dir);
}
