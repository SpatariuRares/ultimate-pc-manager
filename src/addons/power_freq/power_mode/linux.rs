//! Linux: switching the power profile from Power & Freq's page and from its
//! Summary tile. One switch runs at a time, on its own thread (the window
//! never waits for the service); the profile the service reports after the
//! switch is what is shown, never the one asked for.

use std::sync::{Arc, Mutex};

use crate::platform::ProcessRunner;
use crate::sensors::power_plan::Service;

/// The reading of the active power profile, shown on the Summary tile.
pub const PROFILE: Option<&str> = Some(crate::sensors::power_plan::PROFILE);

/// Where a confirmed answer of the service goes (the power plan reader's
/// last answer, so the row and the tile show it at once).
type Remember = fn(Option<Service>);
/// Where the service's last answer is read (the power plan reader's).
type Current = fn() -> Option<Service>;

/// Runs switches of the power profile, one at a time.
#[derive(Clone)]
pub struct Switcher {
    state: Arc<Mutex<State>>,
    remember: Remember,
    current: Current,
}

#[derive(Default)]
struct State {
    running: bool,
    /// Why the last switch changed nothing; `None` after a confirmed one.
    error: Option<String>,
}

impl Default for Switcher {
    fn default() -> Self {
        Switcher::new(crate::sensors::power_plan::remember, crate::sensors::power_plan::current)
    }
}

impl Switcher {
    /// A switcher that hands each answer of the service to `remember` and
    /// reads its last answer with `current`.
    pub fn new(remember: Remember, current: Current) -> Self {
        Switcher { state: Default::default(), remember, current }
    }

    /// The service's last answer (no program is started).
    pub fn service(&self) -> Option<Service> {
        (self.current)()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts switching `service` to `profile` through `runner`; `false`
    /// (and nothing launched) while another switch runs. A confirmed
    /// switch hands the service's new answer on; a service gone meanwhile
    /// is forgotten (its row is hidden); a refusal leaves the shown profile.
    pub fn switch(&self, runner: Arc<dyn ProcessRunner>, service: &Service, profile: &str) -> bool {
        {
            let mut state = self.state();
            if state.running {
                return false;
            }
            (state.running, state.error) = (true, None);
        }
        let (me, service, profile) = (self.clone(), service.clone(), profile.to_string());
        std::thread::spawn(move || {
            let result = crate::sensors::power_plan::switch_with(&*runner, &service, &profile);
            match &result {
                Ok(confirmed) => (me.remember)(Some(confirmed.clone())),
                Err(e) if e == crate::sensors::power_plan::NO_SERVICE => (me.remember)(None),
                Err(_) => {}
            }
            let mut state = me.state();
            (state.running, state.error) = (false, result.err());
        });
        true
    }

    /// Starts switching the service's last answer to `profile` through
    /// `runner`; `false` (nothing launched) without the service or while
    /// another switch runs.
    pub fn choose(&self, runner: Arc<dyn ProcessRunner>, profile: &str) -> bool {
        self.service().is_some_and(|service| self.switch(runner, &service, profile))
    }

    /// Whether a switch is running.
    pub fn running(&self) -> bool {
        self.state().running
    }

    /// Why the last switch changed nothing.
    pub fn error(&self) -> Option<String> {
        self.state().error.clone()
    }
}

/// "Power mode" and a choice of the profiles the service lists (the
/// active one selected), on the page and on the Summary tile; nothing
/// without the service (ADR 0001). Returns the other profile the user
/// picked, which the caller switches to; while a switch runs, or when
/// `enabled` is false (the add-on is off), the choice is off.
pub fn control(ui: &mut egui::Ui, id: &str, switcher: &Switcher, enabled: bool) -> Option<String> {
    use crate::sensors::power_plan::profile_words;
    let service = switcher.service()?;
    let running = switcher.running();
    let mut chosen = None;
    ui.horizontal(|ui| {
        ui.label(crate::i18n::t("powerFreq.settings.powerMode"));
        ui.add_enabled_ui(!running && enabled, |ui| {
            egui::ComboBox::from_id_salt(("power_mode", id)).selected_text(profile_words(&service.profiles.active)).show_ui(ui, |ui| {
                for name in &service.profiles.offered {
                    if ui.selectable_label(*name == service.profiles.active, profile_words(name)).clicked() && *name != service.profiles.active {
                        chosen = Some(name.clone());
                    }
                }
            });
        });
        if running {
            ui.spinner();
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        } else if let Some(error) = switcher.error() {
            ui.label(egui::RichText::new(error).size(12.0).color(crate::theme::of_ui(ui).red));
        }
    });
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Launch, RecordingRunner, When};
    use crate::sensors::power_plan::linux_tests::{answer, service};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn wait(s: &Switcher) {
        let start = std::time::Instant::now();
        while s.running() {
            assert!(start.elapsed() < std::time::Duration::from_secs(5), "the switch ends");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    static CONFIRMED: Mutex<Vec<Option<String>>> = Mutex::new(Vec::new());

    fn note(s: Option<Service>) {
        CONFIRMED.lock().unwrap().push(s.map(|s| s.profiles.active));
    }

    #[test]
    fn a_switch_runs_off_the_ui_thread_and_a_second_click_meanwhile_does_nothing() {
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 0, "()\n");
        runner.prepare(When::Nth(1), 0, &answer("power-saver"));
        runner.hold();
        let s = Switcher::new(note, || None);
        assert!(s.switch(runner.clone(), &service("balanced"), "power-saver"), "started");
        runner.wait_for(1);
        assert!(s.running());
        assert!(!s.switch(runner.clone(), &service("balanced"), "performance"), "one switch at a time");
        runner.release();
        wait(&s);
        assert_eq!(runner.launches().iter().filter(|l| matches!(l, Launch::Run { .. })).count(), 2, "one set, one read: the second click launched nothing");
        assert_eq!(s.error(), None);
        assert!(CONFIRMED.lock().unwrap().contains(&Some("power-saver".to_string())), "the re-read is what is shown");
    }

    #[test]
    fn a_refusal_is_said_and_nothing_is_remembered() {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn count(_: Option<Service>) {
            CALLS.fetch_add(1, Ordering::SeqCst);
        }
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 1, "Error: GDBus.Error:org.freedesktop.DBus.Error.AccessDenied: Not authorized\n");
        let s = Switcher::new(count, || None);
        assert!(s.switch(runner, &service("balanced"), "performance"));
        wait(&s);
        assert_eq!(s.error().as_deref(), Some("The system did not allow changing the power mode. Nothing was changed."));
        assert_eq!(CALLS.load(Ordering::SeqCst), 0, "the shown profile stays");
    }

    #[test]
    fn a_service_gone_during_a_switch_hides_the_row() {
        static GONE: Mutex<Vec<bool>> = Mutex::new(Vec::new());
        fn gone(s: Option<Service>) {
            GONE.lock().unwrap().push(s.is_none());
        }
        let runner = Arc::new(RecordingRunner::default());
        runner.prepare(When::Nth(0), 1, "Error: GDBus.Error:org.freedesktop.DBus.Error.ServiceUnknown: The name is not activatable\n");
        let s = Switcher::new(gone, || None);
        assert!(s.switch(runner, &service("balanced"), "performance"));
        wait(&s);
        assert_eq!(s.error().as_deref(), Some("This system has no power profile service."));
        assert_eq!(*GONE.lock().unwrap(), vec![true], "forgotten: the row is hidden");
    }
}
