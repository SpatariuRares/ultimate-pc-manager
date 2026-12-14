//! Users: the accounts running processes, with their processes, and on
//! systems with a login manager who is logged in and in which session.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use egui::{vec2, RichText, Sense, Ui};

use crate::core_page::{CorePage, PageCtx};
use crate::platform::Action;
use crate::sampler::ProcRow;
use crate::theme::{self, Theme};
use crate::user_sessions::{self, Session};
use crate::widgets::parts::{self, Mark, SidePanel, StatusBand};
use crate::i18n::{t as tr, tf, tn};
use crate::locale_format::Format;
use crate::widgets::fmt_mb;

/// How long the login sessions read stays good before the page reads again.
const SESSIONS_EVERY: Duration = Duration::from_secs(5);

/// Users keeps its chosen and open accounts in egui's memory; its own state
/// is the login sessions last read and when.
pub struct UsersPage {
    reader: fn() -> Vec<Session>,
    sessions: Vec<Session>,
    read_at: Option<Instant>,
}

impl Default for UsersPage {
    fn default() -> Self {
        Self::with_reader(user_sessions::current)
    }
}

impl UsersPage {
    /// A page that asks `reader` who is logged in (the system's login
    /// manager in the app, a fixture in tests).
    pub fn with_reader(reader: fn() -> Vec<Session>) -> Self {
        Self { reader, sessions: Vec::new(), read_at: None }
    }

    /// The sessions, read again when the last read is older than
    /// [`SESSIONS_EVERY`].
    fn sessions(&mut self) -> &[Session] {
        if self.read_at.is_none_or(|at| at.elapsed() >= SESSIONS_EVERY) {
            self.sessions = (self.reader)();
            self.read_at = Some(Instant::now());
        }
        &self.sessions
    }
}

impl CorePage for UsersPage {
    fn title(&self) -> Option<&'static str> {
        Some(tr("users.title"))
    }

    fn draw(&mut self, ui: &mut Ui, ctx: &PageCtx, _actions: &mut Vec<Action>) {
        let t = ctx.settings.theme();
        let accounts = accounts_with_sessions(&ctx.snapshot.procs, self.sessions());
        // A frame when the sessions are due again, not at the next sample.
        if let Some(at) = self.read_at {
            ui.ctx().request_repaint_after(SESSIONS_EVERY.saturating_sub(at.elapsed()));
        }
        let n: usize = accounts.iter().map(|a| a.procs.len()).sum();
        let cpu: f32 = accounts.iter().map(|a| a.cpu).sum();
        let mem: u64 = accounts.iter().map(|a| a.mem).sum();
        let f = Format::active();
        let sub = tf("users.band.sub", &[("processes", &tn("users.processes", n as u64, &[])), ("cpu", &f.percent(cpu as f64, 1)), ("memory", &f.bytes(mem))]);
        StatusBand::new(Mark::None, &users_headline(&accounts)).sub(&sub).show(ui, |_, _| {});
        ui.add_space(14.0);

        // The chosen account (its details beside the list) and the expanded
        // ones are kept in egui's memory.
        let chosen_id = egui::Id::new("users-chosen");
        let before: Option<String> = ui.data_mut(|d| d.get_persisted(chosen_id)).flatten();
        let chosen = parts::list_with_panel(
            ui,
            |ui, list_w| {
                let mut chosen = before;
                user_head(ui, &t, list_w);
                egui::ScrollArea::vertical().id_salt("users-list").auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for a in &accounts {
                        let open_id = egui::Id::new(("users-open", &a.name));
                        let mut open: bool = ui.data_mut(|d| d.get_persisted(open_id)).unwrap_or(false);
                        let on = chosen.as_deref() == Some(a.name.as_str());
                        if account_row(ui, &t, list_w - 12.0, a, on, open).clicked() {
                            open = !open || !on;
                            chosen = Some(a.name.clone());
                            ui.data_mut(|d| d.insert_persisted(open_id, open));
                        }
                        if open {
                            for p in a.procs.iter().take(200) {
                                member_row(ui, &t, list_w - 12.0, p);
                            }
                        }
                    }
                });
                chosen
            },
            |ui, chosen| {
                let item = chosen.as_ref().and_then(|c| accounts.iter().find(|a| &a.name == c));
                SidePanel::new("user-detail").show(ui, item, |ui, a| account_detail(ui, &t, a));
            },
        );
        ui.data_mut(|d| d.insert_persisted(chosen_id, chosen));
    }
}

/// An account running processes, with its processes by memory.
#[derive(Debug)]
pub(crate) struct Account {
    pub name: String,
    pub cpu: f32,
    pub mem: u64,
    pub procs: Vec<ProcRow>,
    /// The login sessions the account has; none without a login manager.
    pub sessions: Vec<Session>,
}

/// The accounts that run processes, by name; processes without a user
/// are "System".
///
/// Each account also has the login sessions given; an account that is
/// logged in but runs nothing we list still gets its row.
pub(crate) fn accounts_with_sessions(procs: &[ProcRow], sessions: &[Session]) -> Vec<Account> {
    let mut by: BTreeMap<String, Account> = BTreeMap::new();
    for p in procs {
        let name = if p.user.is_empty() { tr("users.system").to_string() } else { p.user.clone() };
        let a = by.entry(name.clone()).or_insert_with(|| Account { name, cpu: 0.0, mem: 0, procs: Vec::new(), sessions: Vec::new() });
        a.cpu += p.cpu;
        a.mem += p.mem;
        a.procs.push(p.clone());
    }
    for s in sessions {
        let name = s.user.clone();
        by.entry(name.clone()).or_insert_with(|| Account { name, cpu: 0.0, mem: 0, procs: Vec::new(), sessions: Vec::new() }).sessions.push(s.clone());
    }
    let mut all: Vec<Account> = by.into_values().collect();
    for a in &mut all {
        a.procs.sort_by_key(|p| std::cmp::Reverse(p.mem));
    }
    all
}

/// The Users band's headline.
pub(crate) fn users_headline(accounts: &[Account]) -> String {
    let running: Vec<&Account> = accounts.iter().filter(|a| !a.procs.is_empty()).collect();
    match (accounts, running.as_slice()) {
        ([], _) => tr("users.headline.none").to_string(),
        (_, []) => tn("users.headline.loggedIn", accounts.len() as u64, &[]),
        (_, [one]) => tf("users.headline.onlyOne", &[("name", &one.name)]),
        (_, many) => tn("users.headline.running", many.len() as u64, &[]),
    }
}

/// x of each Users column from the right edge: CPU, Memory, Processes.
const USER_COLUMNS: [f32; 3] = [200.0, 110.0, 12.0];

fn user_head(ui: &mut Ui, t: &Theme, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width - 12.0, 24.0), Sense::hover());
    let p = ui.painter();
    let y = rect.center().y;
    // The list is A to Z by account: "User" is the sorted column, in
    // semibold ink-text with its mark, as `parts::sort_heading` draws it.
    let user = p.text(egui::pos2(rect.left() + 12.0, y), egui::Align2::LEFT_CENTER, tr("users.columns.user"), egui::FontId::new(12.0, theme::semibold()), t.text);
    parts::sort_mark(p, egui::pos2(user.right() + 9.0, y), false);
    for (label, x) in [tr("users.columns.cpu"), tr("users.columns.memory"), tr("users.columns.processes")].iter().zip(USER_COLUMNS) {
        p.text(egui::pos2(rect.right() - x, y), egui::Align2::RIGHT_CENTER, *label, t.fonts.label.clone(), t.label);
    }
    p.hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1.0, t.line));
    ui.add_space(4.0);
}

/// An account's row: chevron, name and how many processes, its figures.
fn account_row(ui: &mut Ui, t: &Theme, width: f32, a: &Account, selected: bool, open: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 42.0), Sense::click());
    let p = ui.painter();
    parts::row_fill(p, rect, selected, resp.hovered());
    let ink = if selected { t.on_selected } else { t.text };
    let sub = parts::sub_colour(t, selected);
    let y = rect.center().y;
    // The chevron: down while the account's processes show, right otherwise.
    let c = egui::pos2(rect.left() + 17.0, y);
    crate::widgets::disclosure(p, c, open);
    p.text(egui::pos2(rect.left() + 30.0, rect.top() + 13.0), egui::Align2::LEFT_CENTER, &a.name, t.fonts.panel_heading.clone(), ink);
    let procs = (!a.procs.is_empty()).then(|| tn("users.processes", a.procs.len() as u64, &[]));
    let sessions = (!a.sessions.is_empty()).then(|| tn("users.sessions", a.sessions.len() as u64, &[]));
    let line = [procs, sessions].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ");
    p.text(egui::pos2(rect.left() + 30.0, rect.top() + 30.0), egui::Align2::LEFT_CENTER, &line, t.fonts.label.clone(), sub);
    // An account that runs nothing we list has no figures to show.
    if !a.procs.is_empty() {
        let part = |c| if selected { ink } else { c };
        let f = Format::active();
        let figures = [(f.percent(a.cpu as f64, 1), part(t.cpu_ink)), (f.bytes(a.mem), part(t.memory_ink)), (f.number(a.procs.len() as f64, 0), ink)];
        for ((f, c), x) in figures.iter().zip(USER_COLUMNS) {
            p.text(egui::pos2(rect.right() - x, y), egui::Align2::RIGHT_CENTER, f, t.fonts.row.clone(), *c);
        }
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, &a.name));
    resp
}

/// One process under an open account: name and PID, CPU and memory.
fn member_row(ui: &mut Ui, t: &Theme, width: f32, proc: &ProcRow) {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    let p = ui.painter();
    parts::row_fill(p, rect, false, resp.hovered());
    let y = rect.center().y;
    let name = p.text(egui::pos2(rect.left() + 40.0, y), egui::Align2::LEFT_CENTER, &proc.name, t.fonts.row.clone(), t.text);
    p.text(egui::pos2(name.right() + 8.0, y), egui::Align2::LEFT_CENTER, tf("users.pid", &[("pid", &proc.pid)]), t.fonts.label.clone(), t.faint);
    let figures = [(Format::active().percent(proc.cpu as f64, 1), t.cpu_ink), (fmt_mb(proc.mem), t.memory_ink)];
    for ((f, c), x) in figures.iter().zip(USER_COLUMNS) {
        p.text(egui::pos2(rect.right() - x, y), egui::Align2::RIGHT_CENTER, f, t.fonts.row.clone(), *c);
    }
}

/// The chosen account beside the Users list: its name and its figures.
fn account_detail(ui: &mut Ui, t: &Theme, a: &Account) {
    crate::list_pages::panel_title(ui, &a.name);
    ui.add_space(4.0);
    if !a.procs.is_empty() {
        ui.columns(3, |cols| {
        let f = Format::active();
        let figures = [
            (tr("users.columns.cpu"), f.percent(a.cpu as f64, 1), t.cpu_ink),
            (tr("users.columns.memory"), f.bytes(a.mem), t.memory_ink),
            (tr("users.columns.processes"), Format::active().number(a.procs.len() as f64, 0), t.text),
        ];
        for (ui, (label, value, ink)) in cols.iter_mut().zip(figures) {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new(label).font(t.fonts.label.clone()).color(t.label));
            ui.label(RichText::new(value).font(t.fonts.figure_small.clone()).color(ink));
        }
        });
    }
    if !a.sessions.is_empty() {
        ui.add_space(12.0);
        ui.label(RichText::new(tr("users.loggedIn")).font(t.fonts.label.clone()).color(t.label));
        for s in &a.sessions {
            ui.label(RichText::new(s.describe()).font(t.fonts.row.clone()).color(t.text));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_page::testing::draw;
    use crate::sampler::Snapshot;
    use crate::settings::Settings;

    fn snapshot(rows: &[(&str, &str, f32, u64)]) -> Snapshot {
        let procs = rows
            .iter()
            .enumerate()
            .map(|(i, (name, user, cpu, mem))| ProcRow { pid: i as u32 + 1, name: (*name).into(), user: (*user).into(), cpu: *cpu, mem: *mem, ..Default::default() })
            .collect();
        Snapshot { procs, ..Default::default() }
    }

    #[test]
    fn it_lists_the_accounts_of_a_snapshot_without_the_app() {
        let snap = snapshot(&[("chrome.exe", "spata", 5.0, 2_000_000_000), ("Code.exe", "spata", 3.2, 1_000_000_000), ("svchost.exe", "", 1.0, 50_000_000)]);
        let drawn = draw(&mut UsersPage::with_reader(Vec::new), &Settings::default(), &snap);
        let has = |t: &str| drawn.texts.iter().any(|s| s == t);
        assert!(has("2 accounts are running processes"), "{:?}", drawn.texts);
        assert!(has("3 processes \u{b7} CPU 9.2% \u{b7} 2.8 GB memory"), "{:?}", drawn.texts);
        assert!(has("spata") && has("System"), "{:?}", drawn.texts);
        assert!(has("2 processes") && has("1 process"), "{:?}", drawn.texts);
    }

    #[test]
    fn it_draws_its_words_in_italian() {
        let snap = snapshot(&[("chrome.exe", "spata", 5.0, 2_000_000_000), ("Code.exe", "spata", 3.2, 1_000_000_000), ("svchost.exe", "", 1.0, 50_000_000)]);
        crate::i18n::apply_choice("it");
        let drawn = draw(&mut UsersPage::with_reader(fixture_sessions), &Settings::default(), &snap);
        let title = UsersPage::default().title();
        crate::i18n::apply_choice("");
        let has = |t: &str| drawn.texts.iter().any(|s| s == t);
        assert_eq!(title, Some("Utenti"));
        for wanted in ["2 account stanno eseguendo processi", "3 processi \u{b7} CPU 9,2% \u{b7} memoria 2,8 GB", "Sistema", "Utente", "Memoria", "Processi", "2 processi \u{b7} 2 sessioni", "1 processo"] {
            assert!(has(wanted), "{wanted} is drawn in Italian: {:?}", drawn.texts);
        }
        assert!(!has("System") && !has("User") && !has("Memory"), "{:?}", drawn.texts);
    }

    #[test]
    fn a_session_is_described_in_italian() {
        let s = Session { id: "2".into(), user: "spata".into(), active: true, state: "active".into(), tty: "tty2".into(), seat: "seat0".into(), remote_host: String::new(), since: None };
        crate::i18n::apply_choice("it");
        let described = s.describe();
        crate::i18n::apply_choice("");
        assert_eq!(described, "Sessione 2 \u{b7} su seat0 \u{b7} tty2 \u{b7} attiva");
        assert_eq!(s.describe(), "Session 2 \u{b7} on seat0 \u{b7} tty2 \u{b7} active");
    }

    #[test]
    fn it_says_so_when_no_session_is_reported() {
        let drawn = draw(&mut UsersPage::with_reader(Vec::new), &Settings::default(), &snapshot(&[]));
        assert!(drawn.texts.iter().any(|t| t == "No user sessions were reported"), "{:?}", drawn.texts);
    }

    #[test]
    fn it_names_the_only_account_running_processes() {
        let drawn = draw(&mut UsersPage::with_reader(Vec::new), &Settings::default(), &snapshot(&[("a.exe", "spata", 1.0, 1)]));
        assert!(drawn.texts.iter().any(|t| t == "Only spata is running processes"), "{:?}", drawn.texts);
    }

    #[test]
    fn it_asks_nothing_of_the_app() {
        assert!(draw(&mut UsersPage::with_reader(Vec::new), &Settings::default(), &snapshot(&[("a.exe", "spata", 1.0, 1)])).actions.is_empty());
    }

    fn fixture_sessions() -> Vec<Session> {
        user_sessions::read(&crate::fs_root::fixture("desktop"))
    }

    #[test]
    fn logged_in_sessions_are_shown_per_user() {
        let snap = snapshot(&[("firefox", "spata", 5.0, 2_000_000_000), ("sshd", "root", 0.1, 1_000_000)]);
        let drawn = draw(&mut UsersPage::with_reader(fixture_sessions), &Settings::default(), &snap);
        let has = |t: &str| drawn.texts.iter().any(|s| s == t);
        assert!(has("1 process \u{b7} 2 sessions"), "{:?}", drawn.texts);
        assert!(has("1 process") && has("spata") && has("root"), "{:?}", drawn.texts);
    }

    #[test]
    fn accounts_carry_their_sessions_and_a_logged_in_account_without_processes_keeps_its_row() {
        let procs = [proc(1, "sshd", "root", 0.1, 1)];
        let accounts = accounts_with_sessions(&procs, &fixture_sessions());
        let names: Vec<&str> = accounts.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["root", "spata"]);
        assert!(accounts[0].sessions.is_empty());
        assert_eq!(accounts[1].sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["2", "7"]);
        assert!(accounts[1].procs.is_empty());
        assert_eq!(users_headline(&accounts), "Only root is running processes");
        assert_eq!(users_headline(&accounts[1..]), "1 account is logged in");
    }

    #[test]
    fn a_system_without_a_login_manager_keeps_the_process_owner_grouping() {
        let snap = snapshot(&[("chrome", "spata", 5.0, 2_000_000_000), ("init", "", 1.0, 50_000_000)]);
        let none = user_sessions::read(&crate::fs_root::fixture("arm-board"));
        assert!(none.is_empty());
        let drawn = draw(&mut UsersPage::with_reader(Vec::new), &Settings::default(), &snap);
        let has = |t: &str| drawn.texts.iter().any(|s| s == t);
        assert!(has("2 accounts are running processes") && has("spata") && has("System"), "{:?}", drawn.texts);
        assert!(!drawn.texts.iter().any(|t| t.contains("session")), "{:?}", drawn.texts);
    }

    #[test]
    fn the_sessions_are_read_once_per_interval_not_once_per_frame() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static READS: AtomicUsize = AtomicUsize::new(0);
        let mut page = UsersPage::with_reader(|| {
            READS.fetch_add(1, Ordering::SeqCst);
            Vec::new()
        });
        let snap = snapshot(&[("a", "spata", 1.0, 1)]);
        draw(&mut page, &Settings::default(), &snap);
        draw(&mut page, &Settings::default(), &snap);
        assert_eq!(READS.load(Ordering::SeqCst), 1);
    }

    fn proc(pid: u32, name: &str, user: &str, cpu: f32, mem: u64) -> ProcRow {
        ProcRow { pid, name: name.into(), user: user.into(), cpu, mem, ..Default::default() }
    }

    fn accounts(procs: &[ProcRow]) -> Vec<Account> {
        accounts_with_sessions(procs, &[])
    }

    fn sample() -> Vec<ProcRow> {
        vec![
            proc(0, "System Idle Process", "", 90.0, 0),
            proc(4, "System", "", 0.4, 0),
            proc(35308, "chrome.exe", "spata", 0.2, 6_000_000_000),
            proc(16244, "Code.exe", "spata", 8.0, 4_300_000_000),
            proc(8944, "explorer.exe", "spata", 0.0, 470_000_000),
        ]
    }

    #[test]
    fn the_page_asks_for_a_frame_when_the_sessions_are_due_again_whatever_the_update_speed() {
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let settings = Settings::default();
        let snap = Snapshot::default();
        let lent = crate::core_page::testing::Lent::default();
        let page_ctx = lent.ctx(&settings, &snap);
        let mut page = UsersPage::with_reader(Vec::new);
        crate::test_ui::run(&ctx, (1400.0, 900.0), vec![], |ui| page.draw(ui, &page_ctx, &mut Vec::new()));
        let out = crate::test_ui::run(&ctx, (1400.0, 900.0), vec![], |ui| page.draw(ui, &page_ctx, &mut Vec::new()));
        let wait = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        assert!(wait <= SESSIONS_EVERY, "a frame reads the sessions again when due: {wait:?}");
    }

    /// The colours every text `s` was drawn in, in a frame of the Users
    /// page in `mode` with the account `chosen`.
    fn colours_in(mode: crate::theme::Mode, chosen: Option<&str>, s: &str) -> Vec<egui::Color32> {
        let ctx = crate::test_ui::context(mode);
        ctx.data_mut(|d| d.insert_persisted(egui::Id::new("users-chosen"), chosen.map(str::to_string)));
        let mut settings = Settings::default();
        settings.dark = mode == crate::theme::Mode::Dark;
        let snap = Snapshot { procs: sample(), ..Default::default() };
        let lent = crate::core_page::testing::Lent::default();
        let page_ctx = lent.ctx(&settings, &snap);
        let mut page = UsersPage::with_reader(Vec::new);
        let out = crate::test_ui::run(&ctx, (1400.0, 900.0), vec![], |ui| page.draw(ui, &page_ctx, &mut Vec::new()));
        crate::test_ui::flat_shapes(&out)
            .iter()
            .filter_map(|shape| match shape {
                egui::Shape::Text(g) if g.galley.text() == s => g.galley.job.sections.first().map(|sec| sec.format.color),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn cpu_and_memory_figures_wear_their_part_ink_in_both_modes() {
        for mode in [crate::theme::Mode::Dark, crate::theme::Mode::Light] {
            let t = crate::theme::Theme::of(mode);
            assert_eq!(colours_in(mode, None, "8.2%"), [t.cpu_ink], "{mode:?}: the row");
            assert_eq!(colours_in(mode, None, "10.0 GB"), [t.memory_ink], "{mode:?}: the row");
            // Chosen, the row's words are the selection's; the panel's figures keep the part ink.
            assert_eq!(colours_in(mode, Some("spata"), "8.2%"), [t.on_selected, t.cpu_ink], "{mode:?}: row and panel");
            assert_eq!(colours_in(mode, Some("spata"), "10.0 GB"), [t.on_selected, t.memory_ink], "{mode:?}: row and panel");
        }
    }

    #[test]
    fn an_account_without_processes_shows_no_zero_figures() {
        let snap = snapshot(&[("sshd", "root", 0.1, 1)]);
        let drawn = draw(&mut UsersPage::with_reader(fixture_sessions), &Settings::default(), &snap);
        assert!(drawn.texts.iter().any(|t| t == "spata"), "{:?}", drawn.texts);
        for zero in ["0.0%", "0 B", "0"] {
            assert!(!drawn.texts.iter().any(|t| t == zero), "{zero} drawn: {:?}", drawn.texts);
        }
    }

    #[test]
    fn users_are_the_accounts_running_processes() {
        let accounts = accounts(&sample());
        let names: Vec<&str> = accounts.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["System", "spata"]);
        let spata = &accounts[1];
        assert_eq!(spata.procs.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["chrome.exe", "Code.exe", "explorer.exe"], "by memory");
        assert!((spata.cpu - 8.2).abs() < 1e-4);
        assert_eq!(spata.mem, 10_770_000_000);
        assert_eq!(users_headline(&accounts), "2 accounts are running processes");
        assert_eq!(users_headline(&accounts[1..]), "Only spata is running processes");
        assert_eq!(users_headline(&[]), "No user sessions were reported");
    }
}
