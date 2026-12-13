//! The saved runs: adding one to the history, the hardware lines and the scores.

use super::*;

impl Benchmarks {
    /// Adds a completed run of `test` to the history.
    pub(super) fn save_run(&mut self, test: Test, figures: &[engine::Figure], at: i64) {
        let run = history::Run {
            test: test.name().to_string(),
            date: crate::platform::iso_text(at),
            figures: figures.iter().map(|f| history::SavedFigure { name: f.name.into(), value: f.value, unit: f.unit.label.into() }).collect(),
            score: score::test_score(test, figures.iter().map(|f| (f.name, f.value))),
            version: env!("CARGO_PKG_VERSION").to_string(),
            platform: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            hardware: crate::i18n::in_english(|| self.hardware(test)),
        };
        if let Err(e) = self.history.add(run) {
            self.history_warning = Some(e);
        }
    }

    /// Reads the history file (and its warning, if it could not be read).
    pub(super) fn read_history(&mut self) {
        let (history, warning) = History::open(self.history_file.clone().or_else(app_history_file));
        self.history = history;
        self.history_notice = self.history.take_notice();
        self.history_warning = warning;
    }

    /// The name of the card the GPU test would run on now.
    pub(super) fn card_name(&mut self) -> String {
        self.gpu_card().map_or_else(|| tr(NO_CARD).to_string(), |c| c.name)
    }

    /// The hardware `test` measures, as shown: the CPU line, the total RAM,
    /// the card the last GPU run started on or the test folder.
    pub(super) fn hardware(&mut self, test: Test) -> String {
        match test {
            Test::Cpu => {
                let (cpu, cores, threads) = self.cpu_line.get_or_insert_with(cpu_line).clone();
                tf("benchmarks.hardware.cpu", &[("cpu", &cpu), ("cores", &cores), ("threads", &threads)])
            }
            Test::Memory => {
                let size = crate::locale_format::Format::active().bytes(*self.mem_total.get_or_insert_with(total_ram));
                tf("benchmarks.hardware.ram", &[("size", &size)])
            }
            Test::Gpu => match self.gpu_tested.clone() {
                Some(name) => name,
                None => self.card_name(),
            },
            Test::Disk => match self.test_folder() {
                Ok(folder) => tf("benchmarks.hardware.testFolder", &[("folder", &folder.display())]),
                Err(e) => tr(e).to_string(),
            },
            Test::Internet => tr("benchmarks.hardware.thisConnection").to_string(),
        }
    }

    /// The last saved run of `test`: its first figure and when it ran.
    pub(super) fn last_saved(&self, test: Test) -> Option<(Option<String>, i64)> {
        let run = *self.history.runs(test.name()).first()?;
        let at = crate::platform::iso_secs(&run.date)?;
        let figure = run.figures.first().map(|f| match test.figures().iter().find(|(n, _)| *n == f.name) {
            Some(&(name, unit)) => engine::Figure { name, value: f.value, unit }.text(),
            None => format!("{} {}", f.value, f.unit),
        });
        Some((figure, at))
    }

    /// The last saved run of `test` that has a score.
    pub(super) fn last_scored(&self, test: Test) -> Option<&history::Run> {
        self.history.runs(test.name()).into_iter().find(|r| r.score.is_some())
    }

    /// The overall score (of the last scored run of each scored test) and
    /// the date of the newest run it counts.
    pub(super) fn overall_score(&self) -> Option<(f64, String)> {
        let runs: Vec<_> = score::SCORED.iter().filter_map(|&t| self.last_scored(t)).collect();
        let overall = score::overall(runs.iter().filter_map(|r| r.score))?;
        let newest = runs.iter().map(|r| &r.date).max()?;
        Some((overall, newest.clone()))
    }

    /// The Summary tile's lines, while it is on: "Ultimate score 123" and
    /// "Last run 2026-11-17 21:30", or "No score yet".
    pub fn summary_lines(&self) -> Option<Vec<String>> {
        if !self.summary_tile {
            return None;
        }
        Some(match self.overall_score() {
            Some((overall, date)) => vec![
                format!("{} {}", tr(score::NAME), score::text(overall)),
                tf("benchmarks.score.lastRun", &[("date", &short_date(&date))]),
            ],
            None => vec![tr(NO_SCORE).to_string()],
        })
    }
}
