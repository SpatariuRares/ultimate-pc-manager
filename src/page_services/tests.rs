//! Tests for `crate::page_services`.

use super::*;
use crate::list_pages::testing::{click, has, texts, Env};
use crate::widgets::parts::EMPTY_DETAIL;

/// The services band of this system, drawn over `rows` (with a scope
/// or not).
fn band_words(rows: Vec<ServiceRow>) -> Vec<String> {
    let env = Env::new();
    env.system.script_services(rows);
    texts(&ui_ctx(), &mut ServicesPage::default(), &env.ctx())
}

#[cfg(windows)]
#[test]
fn on_windows_the_band_says_the_list_comes_from_the_service_control_manager() {
    let note = "From the Service Control Manager, read when the page opens, on Refresh and after each start, stop or restart.";
    assert!(has(&band_words(vec![running("Spooler")]), note));
    assert!(has(&band_words(Vec::new()), note), "with no service either");
}

#[cfg(target_os = "linux")]
#[test]
fn on_linux_the_band_says_the_list_comes_from_the_service_managers_of_this_system() {
    let note = "From the service managers of this system, read when the page opens and on Refresh.";
    let scoped = ServiceRow { scope: "system".into(), ..running("cron") };
    assert!(has(&band_words(vec![scoped]), note));
    let words = band_words(Vec::new());
    assert!(has(&words, note), "with no service either: {words:?}");
    assert!(!words.iter().any(|w| w.contains("Service Control Manager")), "{words:?}");
}

#[cfg(target_os = "macos")]
#[test]
fn on_macos_the_band_says_the_list_comes_from_launchd() {
    let note = "From launchd, read when the page opens, on Refresh and after each start, stop or restart.";
    let scoped = ServiceRow { scope: "system".into(), ..running("com.apple.cron") };
    assert!(has(&band_words(vec![scoped]), note));
    assert!(has(&band_words(Vec::new()), note), "with no service either");
}

fn service(status: &str) -> ServiceRow {
    ServiceRow { name: "Svc".into(), display: String::new(), pid: 0, status: status.into(), start_type: "Manual".into(), ..Default::default() }
}

fn running(name: &str) -> ServiceRow {
    ServiceRow { name: name.into(), status: "Running".into(), ..service("Running") }
}

fn hosted(name: &str, pid: u32) -> ServiceRow {
    ServiceRow { pid, ..running(name) }
}

fn words(draw: impl FnMut(&mut Ui)) -> Vec<String> {
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    crate::test_ui::texts(&crate::test_ui::run(&ctx, (1300.0, 800.0), vec![], draw))
}

#[test]
fn without_the_service_listing_the_page_says_so_and_reads_nothing() {
    let mut env = Env::new();
    env.availability = Availability::everything_without(&[SystemFacility::ServiceListing]);
    env.system.script_services(vec![running("Spooler")]);
    let shown = texts(&ui_ctx(), &mut ServicesPage::default(), &env.ctx());
    assert!(has(&shown, "Services"), "the page stays: {shown:?}");
    assert!(has(&shown, "Not available on this system."), "{shown:?}");
    assert!(!has(&shown, "Spooler") && !has(&shown, "Start"), "no list and no control: {shown:?}");
    assert_eq!(env.system.service_reads(), 0, "nothing is read");
}

fn ui_ctx() -> egui::Context {
    crate::test_ui::context(theme::Mode::Dark)
}

#[test]
fn a_click_on_a_heading_sorts_the_services_numbers_as_numbers_and_a_second_turns_it_around() {
    let mut env = Env::new();
    env.system.script_services(vec![hosted("Spooler", 900), hosted("sshd", 80), hosted("Audiosrv", 1200)]);
    let mut page = ServicesPage::default();
    let ui = ui_ctx();
    let names = ["Spooler", "sshd", "Audiosrv"];
    let order = |shown: Vec<String>| -> Vec<String> { shown.into_iter().filter(|w| names.contains(&w.as_str())).collect() };
    assert_eq!(order(texts(&ui, &mut page, &env.ctx())), names, "the order as read, before any click");
    for (heading, want, descending) in [
        ("PID", ["sshd", "Spooler", "Audiosrv"], false),
        ("PID", ["Audiosrv", "Spooler", "sshd"], true),
        ("Name", ["Audiosrv", "Spooler", "sshd"], false),
    ] {
        let actions = click(&ui, &mut page, &env.ctx(), heading);
        let [Action::ChangeSettings(change)] = actions.as_slice() else { panic!("one settings change: {actions:?}") };
        change.apply(&mut env.settings);
        assert_eq!(env.settings.services_sort, crate::settings::TableSort { column: heading.into(), descending }, "saved");
        assert_eq!(order(texts(&ui, &mut page, &env.ctx())), want, "{heading}, descending {descending}");
    }
}

#[test]
fn the_services_side_panel_shows_the_chosen_service_and_its_actions() {
    let env = Env::new();
    let wsearch = ServiceRow { name: "WSearch".into(), display: "Windows Search".into(), pid: 14192, status: "Running".into(), start_type: "Automatic".into(), ..Default::default() };
    env.system.script_services(vec![wsearch, service("Stopped")]);
    let mut page = ServicesPage::default();
    let ui = ui_ctx();
    let none = texts(&ui, &mut page, &env.ctx());
    assert!(has(&none, crate::i18n::t(EMPTY_DETAIL)), "{none:?}");
    page.show(Some("WSearch".into()), String::new());
    let chosen = texts(&ui, &mut page, &env.ctx());
    assert!(!has(&chosen, crate::i18n::t(EMPTY_DETAIL)));
    assert_eq!(chosen.iter().filter(|w| *w == "14192").count(), 2, "the PID in the list and in the panel");
    for action in ["Start", "Stop", "Restart"] {
        assert_eq!(chosen.iter().filter(|w| *w == action).count(), 2, "{action} in the header and in the panel");
    }
}

#[test]
fn the_services_panel_holds_the_rows_fields() {
    let s = ServiceRow { name: "WSearch".into(), display: "Windows Search".into(), pid: 14192, status: "Running".into(), start_type: "Automatic".into(), ..Default::default() };
    let shown = words(|ui| {
        service_detail(ui, &s, Availability::everything());
    });
    for w in ["WSearch", "Description", "Windows Search", "PID", "14192", "Status", "Running", "Start type", "Automatic", "Start", "Stop", "Restart"] {
        assert!(has(&shown, w), "{w} in {shown:?}");
    }
}

fn systemd_row(name: &str, scope: &str, pid: u32) -> ServiceRow {
    ServiceRow { name: name.into(), display: "A daemon".into(), pid, status: "Running".into(), start_type: "Enabled".into(), source: "systemd".into(), scope: scope.into(), actions: None, read_only: "" }
}

#[test]
fn in_italian_the_services_page_its_values_and_its_actions_are_italian() {
    crate::i18n::apply_choice("it");
    let env = Env::new();
    let stopped = ServiceRow { status: "Stopped".into(), ..systemd_row("cron.service", "User", 0) };
    env.system.script_services(vec![systemd_row("ssh.service", "System", 812), stopped]);
    env.system.script_service_notices(vec!["OpenRC: boom".into()]);
    let mut page = ServicesPage::default();
    page.show(Some("ssh.service".into()), String::new());
    let shown = texts(&ui_ctx(), &mut page, &env.ctx());
    crate::i18n::apply_choice("");
    for w in [
        "Servizi",
        "Filtra i servizi",
        "2 servizi (1 in esecuzione, 1 arrestato)",
        "Impossibile leggere OpenRC: boom",
        "Nome",
        "Descrizione",
        "Stato",
        "Tipo di avvio",
        "Ambito",
        "Origine",
        "In esecuzione",
        "Arrestato",
        "Sistema",
        "Utente",
        "Attivato",
        "Avvia",
        "Arresta",
        "Riavvia",
        "Disattiva all'avvio",
        "Vai al processo",
    ] {
        assert!(has(&shown, w), "{w} in {shown:?}");
    }
    for english in ["Services", "Start type", "Running", "Stop", "Go to process"] {
        assert!(!has(&shown, english), "{english} left in English: {shown:?}");
    }
}

#[test]
fn the_panels_italian_buttons_stay_inside_the_panel() {
    // The panel's room: its width less its 20 of margin on each side
    // (the test window adds the central panel's 8 on each side).
    let room = crate::widgets::parts::SIDE_PANEL_WIDTH - 40.0;
    crate::i18n::apply_choice("it");
    let s = systemd_row("ssh.service", "System", 812);
    let out = crate::test_ui::run(&ui_ctx(), (room + 16.0, 600.0), vec![], |ui| {
        service_detail(ui, &s, Availability::everything());
    });
    crate::i18n::apply_choice("");
    let words: Vec<_> = crate::test_ui::flat_shapes(&out)
        .into_iter()
        .filter_map(|sh| match sh {
            egui::Shape::Text(g) => Some((g.galley.text().to_string(), g.visual_bounding_rect())),
            _ => None,
        })
        .collect();
    assert!(words.iter().any(|(w, _)| w == "Vai al processo"), "{words:?}");
    for (w, r) in &words {
        assert!(r.right() <= room + 8.5, "{w} overflows the panel: {r:?}");
    }
}

#[test]
fn a_heading_sorts_by_its_column_in_any_language_and_the_choice_is_saved_by_the_column() {
    crate::i18n::apply_choice("it");
    let mut env = Env::new();
    env.system.script_services(vec![hosted("Spooler", 900), hosted("sshd", 80)]);
    let actions = click(&ui_ctx(), &mut ServicesPage::default(), &env.ctx(), "PID");
    crate::i18n::apply_choice("");
    let [Action::ChangeSettings(change)] = actions.as_slice() else { panic!("one settings change: {actions:?}") };
    change.apply(&mut env.settings);
    assert_eq!(env.settings.services_sort.column, "PID", "saved by the column, not its words");
}

#[test]
fn the_side_panel_stays_whole_beside_a_list_with_every_column_in_italian() {
    crate::i18n::apply_choice("it");
    side_panel_fits("Origine");
    crate::i18n::apply_choice("");
}

#[test]
fn the_side_panel_stays_whole_beside_a_list_with_every_column() {
    side_panel_fits("Source");
}

/// The side panel and the list's last heading (`source`, in the active
/// language) both fit at the window's first size.
fn side_panel_fits(source: &str) {
    // The page area of the window at its first size (1335 wide, less
    // the sidebar and the margins).
    let width = 1085.0;
    let env = Env::new();
    env.system.script_services(vec![systemd_row("ssh.service", "System", 812), systemd_row("pipewire.service", "User", 2210)]);
    let mut page = ServicesPage::default();
    let ctx = ui_ctx();
    let page_ctx = env.ctx();
    let out = crate::test_ui::run(&ctx, (width, 800.0), vec![], |ui| page.draw(ui, &page_ctx, &mut Vec::new()));
    let left_of = |s: &str| {
        crate::test_ui::flat_shapes(&out).iter().find_map(|sh| match sh {
            egui::Shape::Text(g) if g.galley.text().trim() == s => Some(g.visual_bounding_rect()),
            _ => None,
        })
    };
    let panel = left_of(crate::i18n::t(EMPTY_DETAIL)).expect("the panel's words");
    assert!(panel.left() <= width - crate::widgets::parts::SIDE_PANEL_WIDTH, "the panel fits in the page: {panel:?}");
    let source = left_of(source).expect("the Source heading");
    // The panel's words sit 20 inside its frame, the frame 16 after the list.
    assert!(source.right() <= panel.left() - 36.0, "every column fits beside the panel: {source:?} {panel:?}");
}

#[test]
fn rows_with_a_scope_show_it_in_the_list_and_the_panel_with_their_source() {
    let env = Env::new();
    env.system.script_services(vec![systemd_row("ssh.service", "System", 812), systemd_row("pipewire.service", "User", 2210)]);
    let mut page = ServicesPage::default();
    page.show(Some("pipewire.service".into()), String::new());
    let shown = texts(&ui_ctx(), &mut page, &env.ctx());
    for w in ["Scope", "System", "User", "Source", "systemd", "2210"] {
        assert!(has(&shown, w), "{w} in {shown:?}");
    }
    let windows_like = texts(&ui_ctx(), &mut ServicesPage::default(), &Env::new().ctx());
    assert!(!has(&windows_like, "Scope"), "a list without scopes keeps the Windows columns: {windows_like:?}");
}

#[test]
fn the_list_names_the_manager_of_every_row_in_a_source_column() {
    let env = Env::new();
    let openrc = ServiceRow { source: "OpenRC".into(), ..systemd_row("sshd", "System", 0) };
    env.system.script_services(vec![systemd_row("ssh.service", "System", 812), openrc]);
    let shown = texts(&ui_ctx(), &mut ServicesPage::default(), &env.ctx());
    for w in ["Source", "systemd", "OpenRC"] {
        assert!(has(&shown, w), "{w} in {shown:?} (nothing is chosen: not the panel's)");
    }
    let windows_like = Env::new();
    windows_like.system.script_services(vec![service("Running")]);
    let shown = texts(&ui_ctx(), &mut ServicesPage::default(), &windows_like.ctx());
    assert!(!has(&shown, "Source"), "the Windows list keeps its columns: {shown:?}");
}

#[test]
fn a_source_that_could_not_be_read_is_told_beside_the_rows_of_the_others() {
    let env = Env::new();
    env.system.script_services(vec![systemd_row("ssh.service", "System", 812)]);
    env.system.script_service_notices(vec!["OpenRC: rc-status failed".into()]);
    let shown = texts(&ui_ctx(), &mut ServicesPage::default(), &env.ctx());
    assert!(has(&shown, "ssh.service"), "{shown:?}");
    assert!(has(&shown, "Could not read OpenRC: rc-status failed"), "{shown:?}");
}

#[test]
fn a_running_service_of_a_manager_links_to_its_process() {
    let s = systemd_row("ssh.service", "System", 812);
    let shown = words(|ui| {
        service_detail(ui, &s, Availability::everything());
    });
    assert!(has(&shown, tr(GO_TO_PROCESS)), "{shown:?}");
    let stopped = ServiceRow { pid: 0, status: "Stopped".into(), ..s };
    assert!(!has(&words(|ui| {
        service_detail(ui, &stopped, Availability::everything());
    }), tr(GO_TO_PROCESS)), "no process, no jump");
    let windows = ServiceRow { name: "WSearch".into(), pid: 14192, ..service("Running") };
    assert!(!has(&words(|ui| {
        service_detail(ui, &windows, Availability::everything());
    }), tr(GO_TO_PROCESS)), "the Windows panel is unchanged");
}

#[test]
fn an_action_the_rows_manager_cannot_do_is_not_offered() {
    let limited = ServiceRow { actions: Some(&["start", "stop", "restart"]), ..systemd_row("cron", "System", 0) };
    let shown = words(|ui| {
        service_detail(ui, &limited, Availability::everything());
    });
    for w in ["Start", "Stop", "Restart"] {
        assert!(has(&shown, w), "{w} in {shown:?}");
    }
    assert!(!has(&shown, "Disable at boot") && !has(&shown, "Enable at boot"), "{shown:?}");
    let none = ServiceRow { actions: Some(&[]), ..systemd_row("cron", "System", 0) };
    let shown = words(|ui| {
        service_detail(ui, &none, Availability::everything());
    });
    for w in ["Start", "Stop", "Restart", "Disable at boot"] {
        assert!(!has(&shown, w), "{w} hidden: {shown:?}");
    }
    // A row that does not say (Windows) keeps every button.
    let windows = words(|ui| {
        service_detail(ui, &service("Running"), Availability::everything());
    });
    assert!(has(&windows, "Start") && has(&windows, "Restart"), "{windows:?}");
    // The header offers what the chosen row's manager can do.
    let env = Env::new();
    env.system.script_services(vec![none]);
    let mut page = ServicesPage::default();
    page.show(Some("cron".into()), String::new());
    let header = texts(&ui_ctx(), &mut page, &env.ctx());
    for w in ["Start", "Stop", "Restart"] {
        assert!(!has(&header, w), "{w} hidden in the header: {header:?}");
    }
}

#[test]
fn control_is_hidden_where_the_system_has_none_and_the_jump_stays() {
    let mut env = Env::new();
    env.availability = Availability::everything_without(&[SystemFacility::ServiceControl]);
    env.system.script_services(vec![systemd_row("ssh.service", "System", 812)]);
    let mut page = ServicesPage::default();
    page.show(Some("ssh.service".into()), String::new());
    let shown = texts(&ui_ctx(), &mut page, &env.ctx());
    for action in ["Start", "Stop", "Restart"] {
        assert!(!has(&shown, action), "{action} hidden: {shown:?}");
    }
    assert!(has(&shown, tr(GO_TO_PROCESS)) && has(&shown, "ssh.service"), "{shown:?}");
}

#[test]
fn a_services_panel_action_acts_on_the_chosen_service() {
    let s = ServiceRow { name: "WSearch".into(), ..service("Running") };
    let ctx = ui_ctx();
    let mut clicked = None;
    let out = crate::test_ui::run(&ctx, (400.0, 400.0), vec![], |ui| {
        service_detail(ui, &s, Availability::everything());
    });
    let stop = crate::test_ui::flat_shapes(&out)
        .iter()
        .find_map(|sh| match sh {
            egui::Shape::Text(g) if g.galley.text() == "Stop" => Some(g.visual_bounding_rect().center()),
            _ => None,
        })
        .unwrap();
    let press = |pressed| egui::Event::PointerButton { pos: stop, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    crate::test_ui::run(&ctx, (400.0, 400.0), vec![egui::Event::PointerMoved(stop), press(true)], |ui| {
        service_detail(ui, &s, Availability::everything());
    });
    crate::test_ui::run(&ctx, (400.0, 400.0), vec![press(false)], |ui| clicked = service_detail(ui, &s, Availability::everything()).or(clicked));
    assert_eq!(clicked, Some("stop"));
}

#[test]
fn the_services_band_counts_running_and_stopped_services() {
    let rows = [service("Running"), service("Stopped"), service("Stopped"), service("Paused")];
    assert_eq!(services_headline(&rows), "4 services (1 running, 2 stopped)");
    assert_eq!(services_headline(&rows[..1]), "1 service (1 running)", "no zero part");
    let failing = [service("Running"), service("Failed"), service("Failed")];
    assert_eq!(services_headline(&failing), "3 services (1 running, 2 failed)");
    assert_eq!(services_headline(&[service("Paused")]), "1 service");
}

#[test]
fn a_status_wears_the_colour_of_what_it_means() {
    assert_eq!(status_ink("Running"), CellInk::Good);
    assert_eq!(status_ink("Failed"), CellInk::Bad);
    for waiting in ["Starting", "Stopping", "Pausing", "Paused"] {
        assert_eq!(status_ink(waiting), CellInk::Warn, "{waiting}");
    }
    for quiet in ["Stopped", "Inactive", "Exited"] {
        assert_eq!(status_ink(quiet), CellInk::Soft, "{quiet}");
    }
}

#[test]
fn the_services_panel_leaves_out_the_fields_the_service_has_not() {
    let s = ServiceRow { name: "cups".into(), status: "Stopped".into(), start_type: "Manual".into(), ..Default::default() };
    let shown = words(|ui| {
        service_detail(ui, &s, Availability::everything());
    });
    assert!(has(&shown, "Status") && has(&shown, "Start type"), "{shown:?}");
    for empty in ["Description", "PID"] {
        assert!(!has(&shown, empty), "{empty} without a value: {shown:?}");
    }
}

#[test]
fn the_first_draw_of_services_reads_the_list_once() {
    let env = Env::new();
    env.system.script_services(vec![running("WSearch"), running("Spooler")]);
    let mut page = ServicesPage::default();
    let ui = ui_ctx();
    let first = texts(&ui, &mut page, &env.ctx());
    let second = texts(&ui, &mut page, &env.ctx());
    assert_eq!(env.system.service_reads(), 1, "drawn twice, read once");
    assert!(has(&first, "WSearch") && has(&second, "Spooler"), "{first:?}");
    assert!(has(&first, "2 services (2 running)"), "{first:?}");
}

#[test]
fn refresh_on_services_rereads_the_list() {
    let env = Env::new();
    env.system.script_services(vec![running("WSearch")]);
    let mut page = ServicesPage::default();
    let ui = ui_ctx();
    texts(&ui, &mut page, &env.ctx());
    env.system.script_services(vec![running("WSearch"), running("Spooler")]);
    click(&ui, &mut page, &env.ctx(), "Refresh");
    assert_eq!(env.system.service_reads(), 2, "the first draw and the click");
    let shown = texts(&ui, &mut page, &env.ctx());
    assert!(has(&shown, "Spooler"), "the reread list is shown: {shown:?}");
}

#[test]
fn a_refresh_asked_of_the_page_rereads_the_list() {
    let env = Env::new();
    let mut page = ServicesPage::default();
    texts(&ui_ctx(), &mut page, &env.ctx());
    page.refresh(&env.ctx());
    assert_eq!(env.system.service_reads(), 2);
}

#[test]
fn a_failed_services_read_shows_the_band_with_its_reason() {
    let env = Env::new();
    env.system.fail_services("Access is denied. (os error 5)");
    let shown = texts(&ui_ctx(), &mut ServicesPage::default(), &env.ctx());
    assert!(has(&shown, "The services could not be read"), "{shown:?}");
    assert!(has(&shown, "Access is denied. (os error 5)"), "{shown:?}");
}

#[test]
fn services_keep_their_own_filter() {
    let env = Env::new();
    env.system.script_services(vec![running("WSearch"), running("Spooler")]);
    let mut page = ServicesPage::default();
    let ui = ui_ctx();
    let unfiltered = texts(&ui, &mut page, &env.ctx());
    assert!(has(&unfiltered, "Filter services"), "{unfiltered:?}");
    assert!(!has(&unfiltered, "Filter by name, user, or PID"));
    page.show(None, "wsearch".into());
    let shown = texts(&ui, &mut page, &env.ctx());
    assert!(has(&shown, "WSearch"), "{shown:?}");
    assert!(!has(&shown, "Spooler"));
    assert!(!shown.iter().any(|t| t.starts_with("Clear the search box")), "the processes message stays on Processes");
}

#[test]
fn the_services_filter_also_matches_the_pid_of_their_host() {
    let env = Env::new();
    env.system.script_services(vec![hosted("WSearch", 300), hosted("Winmgmt", 200), hosted("Schedule", 200)]);
    let mut page = ServicesPage::default();
    page.show(None, "200".into());
    let shown = texts(&ui_ctx(), &mut page, &env.ctx());
    assert!(has(&shown, "Winmgmt") && has(&shown, "Schedule"), "{shown:?}");
    assert!(!has(&shown, "WSearch"), "another host's service");
}

#[test]
fn clicking_a_service_chooses_it_and_it_stays_chosen_while_the_page_is_hidden() {
    let env = Env::new();
    env.system.script_services(vec![running("WSearch"), running("Spooler")]);
    let mut page = ServicesPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "Spooler");
    let chosen = texts(&ui, &mut page, &env.ctx());
    assert!(!has(&chosen, crate::i18n::t(EMPTY_DETAIL)), "its panel is open: {chosen:?}");
    // Another page is shown for a while: this one is not drawn.
    let back = texts(&ui, &mut page, &env.ctx());
    assert!(!has(&back, crate::i18n::t(EMPTY_DETAIL)), "still chosen when shown again: {back:?}");
    assert_eq!(back.iter().filter(|w| *w == "Stop").count(), 2, "the actions of the chosen one");
}

#[test]
fn a_header_action_names_the_chosen_service_and_does_nothing_without_one() {
    let env = Env::new();
    env.system.script_services(vec![running("WSearch")]);
    let mut page = ServicesPage::default();
    let ui = ui_ctx();
    assert!(click(&ui, &mut page, &env.ctx(), "Stop").is_empty(), "nothing is chosen");
    page.show(Some("WSearch".into()), String::new());
    assert_eq!(click(&ui, &mut page, &env.ctx(), "Stop"), vec![Action::Service(ServiceKey::from("WSearch"), "stop")]);
}
#[test]
fn control_names_the_chosen_row_by_name_manager_and_scope() {
    let env = Env::new();
    env.system.script_services(vec![systemd_row("sync.service", "System", 0), systemd_row("sync.service", "User", 0)]);
    let mut page = ServicesPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "User");
    let user = ServiceKey { name: "sync.service".into(), source: "systemd".into(), scope: "User".into() };
    assert_eq!(click(&ui, &mut page, &env.ctx(), "Stop"), vec![Action::Service(user, "stop")]);
}

#[test]
fn a_service_of_a_manager_offers_the_change_of_its_start_type_at_boot() {
    let enabled = systemd_row("ssh.service", "System", 812);
    let shown = words(|ui| {
        service_detail(ui, &enabled, Availability::everything());
    });
    assert!(has(&shown, "Disable at boot") && !has(&shown, "Enable at boot"), "{shown:?}");
    let disabled = ServiceRow { start_type: "Disabled".into(), ..enabled.clone() };
    let shown = words(|ui| {
        service_detail(ui, &disabled, Availability::everything());
    });
    assert!(has(&shown, "Enable at boot") && !has(&shown, "Disable at boot"), "{shown:?}");
    let fixed = ServiceRow { start_type: "Static".into(), ..enabled };
    let shown = words(|ui| {
        service_detail(ui, &fixed, Availability::everything());
    });
    assert!(!has(&shown, "Enable at boot") && !has(&shown, "Disable at boot"), "a unit that cannot change has neither: {shown:?}");
}

#[test]
fn a_launchd_job_offers_turning_it_off_or_on_at_boot_or_at_login() {
    let job = |start: &str, scope: &str| ServiceRow { start_type: start.into(), source: "launchd".into(), ..systemd_row("com.example.helper", scope, 0) };
    for (start, scope, button) in [
        ("At boot", "System", "Disable at boot"),
        ("At login", "User", "Disable at login"),
        ("Disabled at boot", "System", "Enable at boot"),
        ("Disabled at login", "User", "Enable at login"),
    ] {
        let shown = words(|ui| {
            service_detail(ui, &job(start, scope), Availability::everything());
        });
        assert!(has(&shown, button), "{start}: {shown:?}");
    }
    assert_eq!(boot_action(&job("On demand", "User")), None, "a job without a file loads at neither");
}

#[test]
fn a_protected_row_shows_why_it_offers_no_action() {
    let protected = ServiceRow { actions: Some(&[]), read_only: "Protected by System Integrity Protection.", ..systemd_row("com.apple.Siri.agent", "User", 749) };
    let shown = words(|ui| {
        service_detail(ui, &protected, Availability::everything());
    });
    assert!(has(&shown, "Protected by System Integrity Protection."), "{shown:?}");
    assert!(!has(&shown, "Stop") && !has(&shown, "Disable at boot"), "{shown:?}");
}

#[test]
fn the_windows_panel_has_no_boot_buttons() {
    let s = ServiceRow { name: "WSearch".into(), start_type: "Automatic".into(), ..service("Running") };
    let shown = words(|ui| {
        service_detail(ui, &s, Availability::everything());
    });
    assert!(!has(&shown, "Enable at boot") && !has(&shown, "Disable at boot"), "{shown:?}");
    let disabled = ServiceRow { start_type: "Disabled".into(), ..s };
    assert_eq!(boot_action(&disabled), None);
}

#[test]
fn the_boot_button_asks_for_the_service_key() {
    let env = Env::new();
    let mut row = systemd_row("cron.service", "System", 0);
    row.start_type = "Disabled".into();
    env.system.script_services(vec![row.clone()]);
    let mut page = ServicesPage::default();
    page.show(Some("cron.service".into()), String::new());
    assert_eq!(click(&ui_ctx(), &mut page, &env.ctx(), "Enable at boot"), vec![Action::Service(row.key(), "enable")]);
}
