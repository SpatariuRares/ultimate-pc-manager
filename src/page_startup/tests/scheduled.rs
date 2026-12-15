//! Tests of the Startup page's Scheduled tab.

use super::*;

fn timer(name: &str, last_run: &str, next_run: &str, enabled: Option<bool>) -> ScheduledRow {
    let starts = name.replace(".timer", ".service");
    let id = format!("timers|{name}");
    ScheduledRow { id, name: name.into(), starts, last_run: last_run.into(), next_run: next_run.into(), enabled, can_change: true, can_run: true, ..Default::default() }
}

#[test]
fn a_chosen_timer_offers_turn_off_or_on_and_run_now_naming_it_by_its_id() {
    let env = Env::new();
    env.system.script_scheduled(two_timers());
    let mut page = StartupPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    let none = texts(&ui, &mut page, &env.ctx());
    assert!(!has(&none, "Run now") && !has(&none, "Turn off"), "nothing chosen, no action: {none:?}");
    click(&ui, &mut page, &env.ctx(), "backup.timer");
    let shown = texts(&ui, &mut page, &env.ctx());
    assert_eq!(shown.iter().filter(|w| *w == "Turn off").count(), 2, "in the header and in the panel: {shown:?}");
    assert_eq!(shown.iter().filter(|w| *w == "Run now").count(), 2, "in the header and in the panel: {shown:?}");
    assert_eq!(click(&ui, &mut page, &env.ctx(), "Turn off"), vec![Action::ScheduledEnable("timers|backup.timer".into(), false)]);
    assert_eq!(click(&ui, &mut page, &env.ctx(), "Run now"), vec![Action::RunScheduled("timers|backup.timer".into())]);
    click(&ui, &mut page, &env.ctx(), "mail-sync.timer");
    assert_eq!(click(&ui, &mut page, &env.ctx(), "Turn on"), vec![Action::ScheduledEnable("timers|mail-sync.timer".into(), true)]);
}

#[test]
fn a_task_its_source_cannot_change_or_run_offers_neither() {
    let env = Env::new();
    let fixed = ScheduledRow { can_change: false, can_run: false, ..timer("backup.timer", "", "", Some(true)) };
    env.system.script_scheduled(vec![fixed]);
    let mut page = StartupPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    click(&ui, &mut page, &env.ctx(), "backup.timer");
    let shown = texts(&ui, &mut page, &env.ctx());
    assert!(!["Turn off", "Turn on", "Run now"].iter().any(|w| has(&shown, w)), "{shown:?}");
}

/// A Task Scheduler task: a system one when under `\Microsoft\`.
fn task(path: &str, file: &str) -> ScheduledRow {
    let system = path.starts_with(r"\Microsoft\");
    ScheduledRow { id: format!("task-scheduler|{path}"), name: path.into(), starts: file.into(), program_file: file.into(), system, enabled: Some(true), can_change: true, can_run: true, ..Default::default() }
}

const DEFRAG: &str = r"\Microsoft\Windows\Defrag\ScheduledDefrag";

#[test]
fn system_tasks_are_hidden_until_the_switch_shows_them() {
    let env = Env::new();
    env.system.script_scheduled(vec![task(r"\Updater", r"C:\u.exe"), task(DEFRAG, r"C:\Windows\system32\defrag.exe")]);
    let mut page = StartupPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    let shown = texts(&ui, &mut page, &env.ctx());
    assert!(has(&shown, r"\Updater") && !has(&shown, DEFRAG), "hidden by default: {shown:?}");
    click(&ui, &mut page, &env.ctx(), tr(SHOW_SYSTEM));
    let shown = texts(&ui, &mut page, &env.ctx());
    assert!(has(&shown, r"\Updater") && has(&shown, DEFRAG), "shown with the switch on: {shown:?}");
    click(&ui, &mut page, &env.ctx(), tr(SHOW_SYSTEM));
    assert!(!has(&texts(&ui, &mut page, &env.ctx()), DEFRAG), "hidden again");
}

#[test]
fn the_tasks_the_account_cannot_read_are_counted_as_not_shown_on_the_tab() {
    let env = Env::new();
    env.system.script_scheduled(vec![task(r"\Updater", "")]);
    env.system.script_scheduled_not_shown(3);
    let mut page = StartupPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    assert!(has(&texts(&ui, &mut page, &env.ctx()), "3 tasks are not shown: this account cannot read them"));
    env.system.script_scheduled_not_shown(1);
    click(&ui, &mut page, &env.ctx(), "Refresh");
    assert!(has(&texts(&ui, &mut page, &env.ctx()), "1 task is not shown: this account cannot read it"));
    env.system.script_scheduled_not_shown(0);
    click(&ui, &mut page, &env.ctx(), "Refresh");
    assert!(!texts(&ui, &mut page, &env.ctx()).iter().any(|w| w.contains("not shown")));
}

#[test]
fn a_chosen_task_shows_its_trigger_last_result_and_the_publisher_of_its_program() {
    let mut env = Env::new();
    let file = r"C:\Windows\system32\defrag.exe";
    env.know_signatures(&[file]);
    let row = ScheduledRow { trigger: "Weekly".into(), last_result: "Success (0x0)".into(), ..task(r"\Defrag", file) };
    env.system.script_scheduled(vec![row]);
    let mut page = StartupPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    click(&ui, &mut page, &env.ctx(), r"\Defrag");
    let shown = texts(&ui, &mut page, &env.ctx());
    for w in ["Trigger", "Weekly", "Last result", "Success (0x0)", "Publisher", "Microsoft Windows"] {
        assert!(has(&shown, w), "{w} in {shown:?}");
    }
}

#[test]
fn the_headline_counts_only_the_tasks_that_have_an_on_or_off_state() {
    let cron = ScheduledRow { id: "cron|crontab".into(), name: "crontab".into(), ..Default::default() };
    let rows = [timer("a.timer", "", "", Some(true)), timer("b.timer", "", "", Some(false)), timer("c.timer", "", "", None), cron.clone()];
    assert_eq!(scheduled_headline(&rows), "1 of 2 tasks is on", "a task with no state is neither on nor off");
    assert_eq!(scheduled_headline(&[cron.clone(), cron]), "2 tasks are listed");
    assert_eq!(scheduled_headline(&[timer("c.timer", "", "", None)]), "1 task is listed");
    assert_eq!(scheduled_headline(&[]), "No scheduled tasks were found");
}

fn two_timers() -> Vec<ScheduledRow> {
    vec![timer("backup.timer", "2026-12-13 00:00", "2026-12-14 00:00", Some(true)), timer("mail-sync.timer", "", "2026-12-14 08:00", Some(false))]
}

/// Where `word` first shows in `shown`.
fn place(shown: &[String], word: &str) -> usize {
    shown.iter().position(|w| w.trim() == word).unwrap_or_else(|| panic!("{word} in {shown:?}"))
}

#[test]
fn startup_apps_shows_the_current_list_first_and_the_scheduled_tab_second() {
    let env = Env::new();
    env.system.script_startup(vec![entry("a", "Steam", true)]);
    let shown = texts(&ui_ctx(), &mut StartupPage::default(), &env.ctx());
    assert!(place(&shown, "Apps") < place(&shown, "Scheduled"), "{shown:?}");
    assert!(has(&shown, "Steam"), "the current list is the first tab, shown first: {shown:?}");
    assert_eq!(env.system.scheduled_reads(), 0, "the Scheduled tab is read when it is opened");
}

#[test]
fn a_scheduled_row_shows_its_name_the_unit_it_starts_and_its_last_and_next_run() {
    let env = Env::new();
    env.system.script_scheduled(two_timers());
    let mut page = StartupPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    let shown = texts(&ui, &mut page, &env.ctx());
    for w in ["Name", tr(crate::scheduled_tasks::PROGRAM_LABEL), "Last run", "Next run", "backup.timer", "backup.service", "2026-12-13 00:00", "2026-12-14 00:00", "mail-sync.timer", "2026-12-14 08:00"] {
        assert!(has(&shown, w), "{w} in {shown:?}");
    }
    assert!(!["n/a", "-", "Never"].iter().any(|w| has(&shown, w)), "a missing time stays empty: {shown:?}");
    assert_eq!(env.system.scheduled_reads(), 1);
}

#[test]
fn every_scheduled_heading_is_in_view_at_the_default_window_size() {
    let env = Env::new();
    env.system.script_scheduled(two_timers());
    let mut page = StartupPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    // The page's share of the default window (1335 points wide) beside the side menu.
    let size = (1120.0, 800.0);
    // The first frame at this size lays the table out, the second is read.
    crate::test_ui::run(&ui, size, vec![], |ui| page.draw(ui, &env.ctx(), &mut Vec::new()));
    let out = crate::test_ui::run(&ui, size, vec![], |ui| page.draw(ui, &env.ctx(), &mut Vec::new()));
    // A text is in view when its clip rectangle holds all of it.
    let mut in_view = Vec::new();
    fn walk(shape: &egui::Shape, clip: egui::Rect, in_view: &mut Vec<String>) {
        match shape {
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, in_view)),
            egui::Shape::Text(t) if clip.expand(0.5).contains_rect(t.visual_bounding_rect()) => in_view.push(t.galley.text().trim().to_string()),
            _ => {}
        }
    }
    out.shapes.iter().for_each(|c| walk(&c.shape, c.clip_rect, &mut in_view));
    for heading in SCHEDULED_HEADINGS.map(tr) {
        assert!(in_view.iter().any(|w| w == heading), "{heading} in view: {in_view:?}");
    }
}

#[test]
fn the_scheduled_band_names_where_the_list_comes_from_and_how_many_timers_are_on() {
    let env = Env::new();
    env.system.script_scheduled(two_timers());
    let mut page = StartupPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    let shown = texts(&ui, &mut page, &env.ctx());
    assert!(has(&shown, "1 of 2 tasks is on"), "{shown:?}");
    let note = crate::scheduled_tasks::sources_note();
    assert!(shown.iter().any(|w| w.contains(note)), "{note} in {shown:?}");
    env.system.script_scheduled(vec![]);
    click(&ui, &mut page, &env.ctx(), "Refresh");
    let shown = texts(&ui, &mut page, &env.ctx());
    assert!(has(&shown, "No scheduled tasks were found"), "{shown:?}");
}

#[test]
fn a_failing_timer_source_is_named_on_the_scheduled_tab() {
    let env = Env::new();
    env.system.script_scheduled(two_timers());
    env.system.script_scheduled_notices(vec!["systemd user timers: boom".into()]);
    let mut page = StartupPage::default();
    let ui = ui_ctx();
    let apps = texts(&ui, &mut page, &env.ctx());
    assert!(!apps.iter().any(|w| w.starts_with("Could not read")), "the Apps tab has its own notices: {apps:?}");
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    let shown = texts(&ui, &mut page, &env.ctx());
    assert!(has(&shown, "Could not read systemd user timers: boom"), "{shown:?}");
    assert!(has(&shown, "backup.timer"), "the others still list: {shown:?}");
}

#[test]
fn refresh_on_the_scheduled_tab_rereads_the_tab() {
    let env = Env::new();
    env.system.script_scheduled(two_timers());
    let mut page = StartupPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    let startup_reads = env.system.startup_reads();
    click(&ui, &mut page, &env.ctx(), "Refresh");
    assert_eq!(env.system.scheduled_reads(), 2, "the opening and the click");
    page.refresh(&env.ctx());
    assert_eq!(env.system.scheduled_reads(), 3, "a refresh asked of the page rereads the tab shown");
    assert_eq!(env.system.startup_reads(), startup_reads, "the Apps tab is not reread");
}

#[test]
fn switching_tabs_keeps_each_tabs_selection() {
    let env = Env::new();
    env.system.script_startup(vec![entry("a", "Steam", true), entry("b", "Discord", false)]);
    env.system.script_scheduled(two_timers());
    let mut page = StartupPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "Discord");
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    let scheduled = texts(&ui, &mut page, &env.ctx());
    assert!(has(&scheduled, crate::i18n::t(EMPTY_DETAIL)), "nothing chosen yet on this tab: {scheduled:?}");
    click(&ui, &mut page, &env.ctx(), "mail-sync.timer");
    click(&ui, &mut page, &env.ctx(), "Apps");
    let apps = texts(&ui, &mut page, &env.ctx());
    assert_eq!(apps.iter().filter(|w| *w == "Enable").count(), 2, "Discord is still chosen: {apps:?}");
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    let back = texts(&ui, &mut page, &env.ctx());
    assert_eq!(back.iter().filter(|w| *w == "mail-sync.timer").count(), 2, "in the list and in the panel: {back:?}");
    assert!(!has(&back, "Enable"), "no Apps action on the Scheduled tab: {back:?}");
}

#[test]
fn a_cron_job_shows_its_schedule_and_command_and_its_panel_says_it_can_only_be_viewed_here() {
    let env = Env::new();
    let why = "Cron jobs can only be viewed here: the app never changes a crontab.";
    let job = ScheduledRow { name: "crontab".into(), starts: "backup-notes --quiet".into(), trigger: "0 9 * * *".into(), view_only: why.into(), ..Default::default() };
    env.system.script_scheduled(vec![job]);
    let mut page = StartupPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    click(&ui, &mut page, &env.ctx(), "crontab");
    let shown = texts(&ui, &mut page, &env.ctx());
    for w in ["Trigger", "0 9 * * *", "backup-notes --quiet", why] {
        assert!(has(&shown, w), "{w} in {shown:?}");
    }
    assert!(!["Run now", "Turn off", "Turn on", "Enable", "Disable"].iter().any(|w| has(&shown, w)), "no switch and no Run now: {shown:?}");
}

#[test]
fn an_unavailable_scheduled_tab_shows_the_unavailable_state_and_reads_nothing() {
    let mut env = Env::new();
    env.availability = crate::availability::Availability::everything_without(&[SystemFacility::ScheduledTasks]);
    env.system.script_scheduled(two_timers());
    let mut page = StartupPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    click(&ui, &mut page, &env.ctx(), "Refresh");
    page.refresh(&env.ctx());
    let shown = texts(&ui, &mut page, &env.ctx());
    assert!(has(&shown, "Not available on this system."), "{shown:?}");
    assert!(!has(&shown, "backup.timer") && !shown.iter().any(|w| w.contains("tasks are on") || w.contains("tasks is on") || w.contains("were found")), "not an empty or a real list: {shown:?}");
    assert_eq!(env.system.scheduled_reads(), 0, "nothing is read");
}

/// One frame of `page` with accessible names on and `events`: the names
/// spoken and the name of the widget with the keyboard focus.
fn spoken_frame(ui: &egui::Context, page: &mut StartupPage, env: &Env, events: Vec<egui::Event>) -> (Vec<String>, Option<String>) {
    ui.enable_accesskit();
    let out = crate::test_ui::run(ui, crate::list_pages::testing::SIZE, events, |u| page.draw(u, &env.ctx(), &mut Vec::new()));
    let update = out.platform_output.accesskit_update.expect("accesskit is on");
    let names = update.nodes.iter().filter_map(|(_, n)| n.label().map(str::to_string)).collect();
    let focus = update.nodes.iter().find(|(id, _)| *id == update.focus).and_then(|(_, n)| n.label().map(str::to_string));
    (names, focus)
}

fn key(key: egui::Key) -> Vec<egui::Event> {
    vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]
}

#[test]
fn the_scheduled_tabs_rows_switch_and_actions_are_named_for_screen_readers() {
    let env = Env::new();
    env.system.script_scheduled(vec![timer("backup.timer", "", "", Some(true)), task(DEFRAG, ""), ScheduledRow { id: "cron|crontab".into(), name: "crontab".into(), ..Default::default() }]);
    let mut page = StartupPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    click(&ui, &mut page, &env.ctx(), tr(SHOW_SYSTEM));
    click(&ui, &mut page, &env.ctx(), "backup.timer");
    let (names, _) = spoken_frame(&ui, &mut page, &env, vec![]);
    for name in ["Apps", "Scheduled", "backup.timer, On", "crontab, —", "Show system tasks", "Turn off", "Run now"] {
        assert!(names.iter().any(|n| n == name), "{name} in {names:?}");
    }
}

#[test]
fn the_keyboard_reaches_a_scheduled_row_and_picks_it_then_its_actions() {
    let env = Env::new();
    env.system.script_scheduled(two_timers());
    let mut page = StartupPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    let mut reached = Vec::new();
    // Tab moves the focus from widget to widget until the second row.
    for _ in 0..20 {
        let (_, focus) = spoken_frame(&ui, &mut page, &env, key(egui::Key::Tab));
        reached.extend(focus.clone());
        if focus.as_deref() == Some("mail-sync.timer, Off") {
            break;
        }
    }
    assert!(reached.iter().any(|n| n == "Scheduled"), "the tabs are reached: {reached:?}");
    assert_eq!(reached.last().map(String::as_str), Some("mail-sync.timer, Off"), "{reached:?}");
    spoken_frame(&ui, &mut page, &env, key(egui::Key::Space));
    let shown = texts(&ui, &mut page, &env.ctx());
    assert!(has(&shown, "Turn on") && has(&shown, "Run now"), "Space picks the focused row: {shown:?}");
    let mut actions_reached = Vec::new();
    for _ in 0..20 {
        let (_, focus) = spoken_frame(&ui, &mut page, &env, key(egui::Key::Tab));
        actions_reached.extend(focus);
    }
    assert!(actions_reached.iter().any(|n| n == "Turn on") && actions_reached.iter().any(|n| n == "Run now"), "{actions_reached:?}");
}

#[test]
fn the_startup_tab_flag_opens_the_scheduled_tab_and_refuses_another_name() {
    let env = Env::new();
    env.system.script_scheduled(two_timers());
    let mut page = StartupPage::default();
    assert!(!page.open_tab("timers"), "an unknown tab");
    assert!(page.open_tab("Scheduled"));
    assert!(has(&texts(&ui_ctx(), &mut page, &env.ctx()), "backup.timer"), "the Scheduled tab is shown");
}

#[test]
fn a_scheduled_row_shows_its_state_with_a_dash_for_a_task_without_one() {
    let env = Env::new();
    let cron = ScheduledRow { id: "cron|crontab".into(), name: "crontab".into(), ..Default::default() };
    env.system.script_scheduled(vec![timer("backup.timer", "", "", Some(true)), timer("mail-sync.timer", "", "", Some(false)), cron]);
    let mut page = StartupPage::default();
    let ui = ui_ctx();
    click(&ui, &mut page, &env.ctx(), "Scheduled");
    let shown = texts(&ui, &mut page, &env.ctx());
    for w in ["Status", "On", "Off", "—"] {
        assert!(has(&shown, w), "{w} in {shown:?}");
    }
    assert!(has(&shown, "1 of 2 tasks is on"), "the cron job is not counted: {shown:?}");
}
