//! The background work besides installs: checking the sources, the first
//! catalog update, the repairs, and the install queue held by another
//! add-on.

use super::*;

impl PackageManager {
    /// Starts the work the page needs next: the winget check when it was
    /// never made, the first catalog update once winget is ready.
    pub(super) fn advance(&mut self) {
        let st = self.state();
        match st.check {
            Check::NotChecked => self.begin_check(),
            Check::Known(r) if r.is_ready() && st.catalogs == Catalogs::NotUpdated => self.begin_catalog_update(),
            _ => {}
        }
    }

    /// Checks every source again in the background: the first (winget,
    /// Homebrew, Flatpak), then the others beside it.
    pub(super) fn begin_check(&mut self) {
        let sources = self.sources();
        self.spawn(Check::Checking, move |context, stop, job| {
            let Some(r) = sources.primary().availability(context, stop) else { return };
            let mut others = Vec::new();
            for source in &sources.all()[1..] {
                let Some(other) = source.availability(context, stop) else { return };
                others.push(other);
            }
            job.publish(|s| {
                s.check = Check::Known(r);
                s.others = others;
            });
        });
    }

    /// Runs `work` on a thread with the add-on's context, after setting
    /// the check to `check`. Does nothing while the add-on is off.
    pub(super) fn spawn(&mut self, check: Check, work: impl FnOnce(&AddonContext, &AtomicBool, &Job<State>) + Send + 'static) {
        let Some(context) = self.context.clone() else { return };
        {
            let mut s = lock_state(&self.state);
            s.check = check;
            s.repair_error = None;
        }
        let (job, stop) = (Job::new(&self.state, &self.generation), self.stop.clone());
        std::thread::spawn(move || work(&context, &stop, &job));
    }

    /// Lets winget update its catalogs (slow the first time).
    pub(super) fn begin_catalog_update(&mut self) {
        let Some(context) = self.context.clone() else { return };
        lock_state(&self.state).catalogs = Catalogs::Updating;
        let (job, stop, sources) = (Job::new(&self.state, &self.generation), self.stop.clone(), self.sources());
        std::thread::spawn(move || {
            let outcome = match sources.primary().refresh_catalogs(&context, &stop) {
                None => return,
                Some(Ok(())) => Catalogs::Updated,
                Some(Err(why)) => Catalogs::Failed(why),
            };
            // The catalogs removed or disabled on this PC: their bundle
            // entries cannot be installed.
            let mut inactive = Vec::new();
            for source in sources.all() {
                let Some(found) = source.inactive_catalogs(&context, &stop) else { return };
                inactive.extend(found);
            }
            job.publish(|s| {
                s.catalogs = outcome;
                s.inactive_catalogs = inactive;
                bundle::untick_problems(s);
            });
        });
    }

    /// Runs the repair the current readiness offers (nothing when winget
    /// is ready or not checked yet).
    /// "Set up …" of the other source `index` in the band (Snap, Flatpak
    /// when it is not the first): opens the page that says how to set it
    /// up. Nothing for a ready source or one with no setup.
    pub fn set_up_other(&mut self, index: usize) {
        let Some(context) = self.context.clone() else { return };
        let repair = self.state().others.get(index).and_then(Readiness::repair);
        if let Some((Repair::Open(link), _)) = repair {
            let error = context.open(link).err();
            lock_state(&self.state).repair_error = error;
        }
    }

    pub fn repair(&mut self) {
        let Check::Known(r) = self.state().check else { return };
        let Some(context) = self.context.clone() else { return };
        let sources = self.sources();
        match r.repair() {
            None => {}
            Some((Repair::Open(link), _)) => {
                let error = context.open(link).err();
                lock_state(&self.state).repair_error = error;
            }
            Some((Repair::Register, _)) => self.spawn(Check::Repairing, move |context, stop, job| {
                let error = match sources.primary().register(context, stop) {
                    None => return,
                    Some(Ok(())) => None,
                    Some(Err(why)) => Some(why),
                };
                if let Some(r) = sources.primary().availability(context, stop) {
                    job.publish(|s| {
                        s.check = Check::Known(r);
                        s.repair_error = error.map(|e| e.trim().to_string());
                    });
                }
            }),
        }
    }

    /// The app's install queue while another add-on holds it: who, doing
    /// what, and how many items wait (its own requests included).
    pub(super) fn draw_queue(&mut self, ui: &mut Ui) {
        let Some(context) = &self.context else { return };
        let queue = context.install_queue();
        let Some(holder) = queue.holder().filter(|h| h.addon != ID) else { return };
        let text = match queue.waiting() {
            0 => tf("packageManager.queue.holder", &[("doing", &holder.doing())]),
            n => tn("packageManager.queue.holderWaiting", n as u64, &[("doing", &holder.doing())]),
        };
        let amber = crate::theme::of_ui(ui).amber;
        crate::widgets::note(ui, crate::widgets::Tone::Neutral, |ui| {
            ui.horizontal_wrapped(|ui| {
                crate::widgets::dot(ui, amber);
                ui.label(RichText::new(text).size(13.0));
            });
        });
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
}
