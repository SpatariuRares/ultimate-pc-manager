//! App history: the CPU time and disk traffic each program used since the
//! app opened. The totals live in [`AppHistory`]; the page counts them on
//! every sample and shows them.

use egui::{Align, Layout, Ui};
use egui_extras::{Column, TableBuilder};

use crate::addons::Core;
use crate::app_history::{AppHistory, ProgramUsage};
use crate::core_page::{page_title, CorePage, PageCtx, SampleSlot};
use crate::list_pages::{summary_band, GAP};
use crate::platform::Action;
use crate::i18n::{t as tr, tn};
use crate::locale_format::Format;
use crate::widgets::parts::{self, cell_text, column_heading, design_table, sort_heading, CellInk, Mark, TABLE_HEADER_HEIGHT, TABLE_ROW_HEIGHT};

/// What Delete usage history asks before it wipes the totals.
fn delete_question() -> &'static str {
    tr("history.question")
}

#[derive(Default)]
pub struct AppHistoryPage {
    /// The totals, shared with whoever else reads them (see [`AppHistory`]).
    history: AppHistory,
    /// Delete usage history was clicked and waits for its answer.
    asking_delete: bool,
}

impl AppHistoryPage {
    /// The totals this page counts and shows; clones share them.
    // Read by the MCP endpoint inside the running app (#358, #360).
    #[allow(dead_code)]
    pub fn history(&self) -> AppHistory {
        self.history.clone()
    }
}

impl CorePage for AppHistoryPage {
    fn sample_slot(&self) -> SampleSlot {
        SampleSlot::AppHistory
    }

    /// Adds what every process used since the previous sample (see
    /// [`AppHistory::record`]).
    fn on_sample(&mut self, ctx: &PageCtx) {
        self.history.record(ctx.snapshot);
    }

    fn draw(&mut self, ui: &mut Ui, _ctx: &PageCtx, _actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            page_title(ui, Core::AppHistory.id(), tr("history.title"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if parts::header_button(ui, tr("history.delete"), true).clicked() {
                    self.asking_delete = true;
                }
            });
        });
        if self.asking_delete {
            let (mut delete, mut cancel) = (false, false);
            egui::Modal::new(egui::Id::new("delete-usage-history")).show(ui.ctx(), |ui| {
                ui.set_max_width(420.0);
                ui.label(delete_question());
                ui.add_space(10.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    delete = parts::destructive_button(ui, tr("history.confirm"), true).clicked();
                    cancel = parts::outline_button(ui, tr("history.cancel"), true).clicked();
                });
            });
            if delete {
                self.history.clear();
            }
            if delete || cancel {
                self.asking_delete = false;
            }
        }
        ui.add_space(GAP);
        let mins = self.history.since().elapsed().as_secs() / 60;
        summary_band(ui, Mark::None, &history_headline(mins), tr("history.note"));
        let rows = listed(self.history.usage());
        design_table(ui, |ui| {
            TableBuilder::new(ui)
                .resizable(true)
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::initial(300.0).clip(true))
                .column(Column::initial(140.0))
                .column(Column::remainder())
                .header(TABLE_HEADER_HEIGHT, |mut h| {
                    // Always by CPU time, most first: that column carries the mark.
                    h.col(|ui| column_heading(ui, tr("history.columns.name")));
                    h.col(|ui| {
                        sort_heading(ui, tr("history.columns.cpuTime"), Some(true));
                    });
                    h.col(|ui| column_heading(ui, tr("history.columns.disk")));
                })
                .body(|body| {
                    body.rows(TABLE_ROW_HEIGHT, rows.len(), |mut row| {
                        let r = &rows[row.index()];
                        row.col(|ui| {
                            cell_text(ui, &r.name, CellInk::Main, false);
                        });
                        row.col(|ui| {
                            cell_text(ui, &cpu_time(r.cpu_seconds), CellInk::Main, false);
                        });
                        row.col(|ui| {
                            cell_text(ui, &disk_traffic(r.disk_bytes), CellInk::Main, false);
                        });
                    });
                });
        });
    }
}

/// The programs the page lists: those that used some CPU time or disk.
/// The MCP `app_history` tool lists the same ones.
pub(crate) fn listed(mut rows: Vec<ProgramUsage>) -> Vec<ProgramUsage> {
    rows.retain(|r| r.cpu_seconds >= 0.01 || r.disk_bytes > 0.0);
    rows
}

/// A program's CPU time as h:mm:ss; under a second is "< 0:00:01", not a
/// zero, and none at all (a row kept for its disk traffic) is left blank.
pub(crate) fn cpu_time(seconds: f64) -> String {
    match seconds {
        s if s < 0.01 => String::new(),
        s if s < 1.0 => "< 0:00:01".to_string(),
        s => {
            let s = s as u64;
            format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
        }
    }
}

/// A program's disk traffic; none is left blank rather than "0 B".
pub(crate) fn disk_traffic(bytes: f64) -> String {
    if bytes > 0.0 { Format::active().bytes(bytes as u64) } else { String::new() }
}

/// "Resource usage since 12 minutes ago"; "since just now" in the first
/// minute.
pub(crate) fn history_headline(minutes: u64) -> String {
    if minutes == 0 {
        return tr("history.sinceNow").to_string();
    }
    tn("history.since", minutes, &[])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list_pages::testing::{click, has, texts, Env};
    use crate::sampler::{ProcRow, Snapshot};
    use crate::theme;

    const MIB: f64 = 1024.0 * 1024.0;

    fn busy(name: &str) -> Snapshot {
        let p = ProcRow { name: name.into(), cpu: 100.0, disk_read: 80.0 * MIB, disk_write: 20.0 * MIB, ..Default::default() };
        Snapshot { procs: vec![p], cpu_per_core: vec![0.0; 2], ..Default::default() }
    }

    /// Delivers `snapshot` to the page as a new sample.
    fn sample(page: &mut AppHistoryPage, env: &mut Env, snapshot: Snapshot) {
        env.snapshot = snapshot;
        page.on_sample(&env.ctx());
    }

    fn ui_ctx() -> egui::Context {
        crate::test_ui::context(theme::Mode::Dark)
    }

    #[test]
    fn app_history_takes_its_samples_with_the_app_history_totals() {
        assert_eq!(AppHistoryPage::default().sample_slot(), SampleSlot::AppHistory);
    }

    #[test]
    fn an_empty_app_history_says_since_when_and_lists_nothing() {
        let env = Env::new();
        let shown = texts(&ui_ctx(), &mut AppHistoryPage::default(), &env.ctx());
        for w in ["App history", "Resource usage since just now", "Counted only while this app is open.", "Name", "CPU time", "Disk read + write", "Delete usage history"] {
            assert!(has(&shown, w), "{w} in {shown:?}");
        }
    }

    #[test]
    fn the_first_sample_counts_nothing_and_the_next_counts_the_time_since_it() {
        let mut env = Env::new();
        let mut page = AppHistoryPage::default();
        let ui = ui_ctx();
        sample(&mut page, &mut env, busy("busy.exe"));
        assert!(!has(&texts(&ui, &mut page, &env.ctx()), "busy.exe"), "no time has passed yet");
        std::thread::sleep(std::time::Duration::from_millis(60));
        sample(&mut page, &mut env, busy("busy.exe"));
        let shown = texts(&ui, &mut page, &env.ctx());
        assert!(has(&shown, "busy.exe"), "{shown:?}");
        assert!(has(&shown, "< 0:00:01"), "two cores at 100% for a moment, not a zero: {shown:?}");
        assert!(shown.iter().any(|t| t.trim().ends_with("MB")), "the disk traffic of that moment (MB): {shown:?}");
    }

    #[test]
    fn totals_add_up_across_samples_and_rank_by_cpu_time() {
        let mut env = Env::new();
        let mut page = AppHistoryPage::default();
        let ui = ui_ctx();
        let two = |a: f32, b: f32| {
            let row = |name: &str, cpu| ProcRow { name: name.into(), cpu, ..Default::default() };
            Snapshot { procs: vec![row("light.exe", a), row("heavy.exe", b)], cpu_per_core: vec![0.0], ..Default::default() }
        };
        sample(&mut page, &mut env, two(1.0, 90.0));
        std::thread::sleep(std::time::Duration::from_millis(40));
        sample(&mut page, &mut env, two(1.0, 90.0));
        std::thread::sleep(std::time::Duration::from_millis(40));
        sample(&mut page, &mut env, two(1.0, 90.0));
        let shown = texts(&ui, &mut page, &env.ctx());
        let at = |name: &str| shown.iter().position(|t| t == name);
        assert!(at("heavy.exe").is_some(), "{shown:?}");
        assert!(at("light.exe").is_none(), "1% for 80 ms is under 0.01 s of CPU: {shown:?}");
    }

    #[test]
    fn delete_usage_history_clears_the_totals() {
        let mut env = Env::new();
        let mut page = AppHistoryPage::default();
        let ui = ui_ctx();
        sample(&mut page, &mut env, busy("busy.exe"));
        std::thread::sleep(std::time::Duration::from_millis(60));
        sample(&mut page, &mut env, busy("busy.exe"));
        assert!(has(&texts(&ui, &mut page, &env.ctx()), "busy.exe"));
        let shared = page.history();
        let since_before = shared.since();
        click(&ui, &mut page, &env.ctx(), "Delete usage history");
        let asked = texts(&ui, &mut page, &env.ctx());
        assert!(has(&asked, "busy.exe"), "nothing is deleted before the answer: {asked:?}");
        assert!(has(&asked, delete_question()), "{asked:?}");
        click(&ui, &mut page, &env.ctx(), "Cancel");
        let kept = texts(&ui, &mut page, &env.ctx());
        assert!(has(&kept, "busy.exe") && !has(&kept, delete_question()), "Cancel keeps the totals: {kept:?}");
        click(&ui, &mut page, &env.ctx(), "Delete usage history");
        click(&ui, &mut page, &env.ctx(), "Delete");
        let shown = texts(&ui, &mut page, &env.ctx());
        assert!(!has(&shown, "busy.exe") && !has(&shown, delete_question()), "{shown:?}");
        assert!(has(&shown, "Resource usage since just now"));
        assert!(shared.usage().is_empty(), "whoever else reads the totals sees them deleted too");
        assert!(shared.since() > since_before, "and counted from the delete on");
    }

    #[test]
    fn a_row_kept_for_its_disk_traffic_shows_no_zero_cpu_time_and_no_traffic_shows_no_zero_bytes() {
        assert_eq!(cpu_time(0.0), "");
        assert_eq!(cpu_time(0.4), "< 0:00:01");
        assert_eq!(cpu_time(3725.0), "1:02:05");
        assert_eq!(disk_traffic(0.0), "");
        assert_eq!(disk_traffic(2048.0), "2 KB");
    }

    #[test]
    fn the_history_band_says_since_when() {
        assert_eq!(history_headline(0), "Resource usage since just now");
        assert_eq!(history_headline(1), "Resource usage since 1 minute ago");
        assert_eq!(history_headline(12), "Resource usage since 12 minutes ago");
    }

    #[test]
    fn with_italian_active_app_history_speaks_italian() {
        let env = Env::new();
        crate::i18n::apply_choice("it");
        let shown = texts(&ui_ctx(), &mut AppHistoryPage::default(), &env.ctx());
        let headline = (history_headline(1), history_headline(12));
        crate::i18n::apply_choice("");
        for w in ["Cronologia app", "Utilizzo delle risorse da adesso", "Contato solo mentre l'app è aperta.", "Nome", "Tempo CPU", "Lettura + scrittura disco", "Elimina cronologia utilizzo"] {
            assert!(has(&shown, w), "{w} in {shown:?}");
        }
        assert_eq!(headline.0, "Utilizzo delle risorse da 1 minuto fa");
        assert_eq!(headline.1, "Utilizzo delle risorse da 12 minuti fa");
    }

    #[test]
    fn with_italian_active_the_disk_traffic_writes_a_decimal_comma() {
        crate::i18n::apply_choice("it");
        let traffic = disk_traffic(3.5 * MIB);
        crate::i18n::apply_choice("");
        assert_eq!(traffic, "3,5 MB");
        assert_eq!(disk_traffic(3.5 * MIB), "3.5 MB");
    }
}
