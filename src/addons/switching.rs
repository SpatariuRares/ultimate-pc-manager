//! Turning add-ons on and off, and closing the app: the questions about
//! unsaved work and the add-ons that are stopping.

use super::*;

impl AddonHost {
    /// Every page id, in registry order.
    #[cfg(test)]
    pub fn ids(&self) -> Vec<&'static str> {
        self.slots.iter().map(|s| s.entry.id()).collect()
    }

    /// The pages to show: the core and the add-ons that are on, in order.
    pub fn visible(&self) -> Vec<&'static str> {
        self.slots.iter().filter(|s| s.enabled).map(|s| s.entry.id()).collect()
    }

    /// Whether the page can be shown. Core pages are always on; unknown ids
    /// are off; an add-on that is stopping is still on until it is off.
    pub fn is_enabled(&self, id: &str) -> bool {
        self.slot(id).is_some_and(|s| s.enabled)
    }

    /// Turns an add-on on or off, calling its start/stop. Returns false for
    /// core pages and unknown ids, which cannot change, and for turning on
    /// an add-on still waiting to turn off (see [`AddonHost::is_stopping`]).
    ///
    /// Turning off stops at once what can be stopped. If the add-on then
    /// still runs an uninterruptible operation it is stopping: it stays in
    /// the menu with its page open to follow that operation (and is saved
    /// as on) until [`AddonHost::settle`] sees the operation end.
    ///
    /// An add-on holding unsaved work ([`UnsavedWork`]) is not
    /// turned off yet: the host asks first ([`AddonHost::off_question`])
    /// and turns it off on the answer ([`AddonHost::answer_off`]).
    pub fn set_enabled(&mut self, id: &str, on: bool) -> bool {
        let Some(slot) = self.slots.iter_mut().find(|s| s.entry.id() == id) else {
            return false;
        };
        let Entry::Addon(addon) = &mut slot.entry else {
            return false;
        };
        let id = addon.id();
        if slot.stopping {
            return !on;
        }
        if self.asking == Some(id) {
            self.asking = None;
        }
        if slot.enabled != on {
            if on {
                addon.start(&self.context);
                slot.enabled = true;
            } else if unsaved_work_of(slot).is_some() {
                self.asking = Some(id);
            } else {
                Self::turn_off(slot, &self.context);
            }
        }
        true
    }

    /// Stops the add-on of `slot`: off at once, or stopping while an
    /// uninterruptible operation runs.
    pub(super) fn turn_off(slot: &mut Slot, context: &AddonContext) {
        if let Entry::Addon(addon) = &mut slot.entry {
            addon.stop();
            // What its pages read from the sensors ends with it.
            context.leases().release(addon.id());
            // Its jobs still waiting for the install queue never run.
            context.install_queue().withdraw(addon.id());
            slot.stopping = addon.uninterruptible();
            slot.enabled = slot.stopping;
        }
    }

    /// The question to ask before turning off an add-on that holds unsaved
    /// work, while it waits for the answer (None once that work is gone).
    pub fn off_question(&mut self) -> Option<OffQuestion> {
        let id = self.asking?;
        let slot = self.slots.iter_mut().find(|s| s.entry.id() == id)?;
        let question = unsaved_work_of(slot)?;
        Some(OffQuestion { id, name: slot.entry.name(), question })
    }

    /// Answers the [`OffQuestion`]: Save saves the work and turns the
    /// add-on off (it stays on when the work was not saved), Discard turns
    /// it off, Cancel leaves it on. Returns true when its state changed,
    /// so the caller saves the section.
    pub fn answer_off(&mut self, answer: OffAnswer) -> bool {
        let Some(id) = self.asking.take() else { return false };
        let Some(slot) = self.slots.iter_mut().find(|s| s.entry.id() == id) else { return false };
        let off = match answer {
            OffAnswer::Save => save_work_of(slot),
            OffAnswer::Discard => true,
            OffAnswer::Cancel => false,
        };
        if off {
            Self::turn_off(slot, &self.context);
        }
        off
    }

    /// The first add-on that is on and holds unsaved work, with its question.
    pub(super) fn first_unsaved(&mut self) -> Option<OffQuestion> {
        providers_until_off(self.slots.iter_mut(), Asked::UnsavedWork).find_map(|p| match p.capability {
            Capability::UnsavedWork(work) => Some(OffQuestion { id: p.id, name: p.name, question: work.unsaved_work()? }),
            _ => None,
        })
    }

    /// The app is asked to close (window X, File › Exit, Alt+F4). True
    /// when it may close now; false when an add-on holds unsaved work:
    /// the app stays open and asks first ([`AddonHost::close_save_question`]).
    /// Replaces a pending [`AddonHost::off_question`].
    pub fn request_close(&mut self) -> bool {
        self.asking = None;
        self.closing = self.first_unsaved().is_some();
        !self.closing
    }

    /// Whether an add-on that is on holds unsaved work: closing the app
    /// would ask first.
    pub fn holds_unsaved_work(&mut self) -> bool {
        self.first_unsaved().is_some()
    }

    /// The save question to ask before closing the app: the same as turning off
    /// ([`OffQuestion`]), for the next add-on whose work would be lost.
    pub fn close_save_question(&mut self) -> Option<OffQuestion> {
        if self.closing {
            self.first_unsaved()
        } else {
            None
        }
    }

    /// Answers the [`AddonHost::close_save_question`]. Save saves the work
    /// (stays open when it was not saved), Discard stops the add-on so
    /// its work and threads are gone, Cancel stays open. The add-ons stay
    /// on (saved as they are). True when the app may close now; false
    /// while it stays open or another add-on still has to be asked.
    pub fn answer_close(&mut self, answer: OffAnswer) -> bool {
        let Some(q) = self.close_save_question() else { return false };
        let Some(slot) = self.slots.iter_mut().find(|s| s.entry.id() == q.id) else { return false };
        let done = match answer {
            OffAnswer::Save => save_work_of(slot),
            OffAnswer::Discard => {
                if let Entry::Addon(addon) = &mut slot.entry {
                    addon.stop();
                    self.context.leases().release(addon.id());
                    self.context.install_queue().withdraw(addon.id());
                }
                true
            }
            OffAnswer::Cancel => false,
        };
        self.closing = done && self.first_unsaved().is_some();
        done && !self.closing
    }

    /// The threads of its own the add-on `id` runs now (0 for core pages
    /// and unknown ids).
    #[cfg(test)]
    pub fn threads(&self, id: &str) -> usize {
        match self.slot(id).map(|s| &s.entry) {
            Some(Entry::Addon(addon)) => addon.threads(),
            _ => 0,
        }
    }

    /// The add-on was turned off during an uninterruptible operation and
    /// turns off for good when it ends ("turns off when done").
    pub fn is_stopping(&self, id: &str) -> bool {
        self.slot(id).is_some_and(|s| s.stopping)
    }

    /// Completes the stops whose uninterruptible operation has ended and
    /// returns their ids: those add-ons are now off (out of the menu, their
    /// page closed) and the caller saves the section. The app calls it
    /// every frame.
    pub fn settle(&mut self) -> Vec<&'static str> {
        if self.asking.is_some() && self.off_question().is_none() {
            // The work it asked about is gone: the question is dropped.
            self.asking = None;
        }
        let mut done = Vec::new();
        for slot in self.slots.iter_mut().filter(|s| s.stopping) {
            if let Entry::Addon(addon) = &slot.entry {
                if !addon.uninterruptible() {
                    slot.stopping = false;
                    slot.enabled = false;
                    done.push(addon.id());
                }
            }
        }
        done
    }

    /// What the add-ons that are on ask before the app closes (see
    /// [`CloseWait`]); empty: it closes without asking.
    pub fn close_questions(&mut self) -> Vec<String> {
        providers_until_off(self.slots.iter_mut(), Asked::CloseWait)
            .filter_map(|p| match p.capability {
                Capability::CloseWait(wait) => wait.close_reason(),
                _ => None,
            })
            .collect()
    }

    /// The app is closing: stops every add-on that is on, as turning it off
    /// does (an uninterruptible operation finishes its current step; see
    /// [`AddonHost::can_close`]), but keeps each one saved as on.
    pub fn close(&mut self) {
        for slot in self.slots.iter_mut().filter(|s| s.enabled && !s.stopping) {
            if let Entry::Addon(addon) = &mut slot.entry {
                addon.stop();
                self.context.leases().release(addon.id());
                self.context.install_queue().withdraw(addon.id());
            }
        }
    }

    /// No add-on runs an uninterruptible operation: the app may close.
    pub fn can_close(&self) -> bool {
        self.slots.iter().all(|s| match &s.entry {
            Entry::Addon(addon) => !addon.uninterruptible(),
            Entry::Core(_) => true,
        })
    }

    /// Tells the add-ons that are on, once per install-queue job that ended
    /// since the last call, that the installed packages changed (see
    /// [`Addon::packages_changed`]). The app calls it every frame.
    pub fn tell_package_changes(&mut self) {
        for by in self.context.install_queue().take_finished() {
            for slot in self.slots.iter_mut().filter(|s| s.enabled && !s.stopping) {
                if let Entry::Addon(addon) = &mut slot.entry {
                    addon.packages_changed(by);
                }
            }
        }
    }
}
