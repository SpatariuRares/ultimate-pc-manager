//! The hub's jobs: installs, store removals and backups, device actions,
//! scans, unloads and hashing, each asked of the adapter ([`Hub::act`]).

use super::*;

impl Hub {
    /// Asks the adapter to install the given driver updates.
    #[cfg(test)]
    pub fn install(&self, ids: Vec<String>) {
        self.install_with(ids, false);
    }

    /// Like [`Hub::install`]; `restore_point` asks the adapter for a
    /// restore point first. It waits for its install-queue turn.
    pub fn install_with(&self, ids: Vec<String>, restore_point: bool) {
        if ids.is_empty() {
            return;
        }
        let busy = confirming(&crate::i18n::tn(super::super::system::WORDS.installing, ids.len() as u64, &[]));
        let items = update_queue_items(&ids);
        let job = ActionJob { busy, uninterruptible: true, queue: Some(items), redo: Some(Redo::Updates(ids.clone())) };
        self.act(job, move |adapter| adapter.install_updates(&ids, restore_point), |done: UpdatesInstalled| {
            let UpdatesInstalled { installed, message, error } = done;
            // Only an install that happened changes the lists.
            let refresh = !installed.is_empty();
            let edit = move |st: &mut State| {
                if let Some(u) = &st.updates {
                    let left: Vec<DriverUpdate> = u.iter().filter(|x| !installed.contains(&x.id)).cloned().collect();
                    st.updates = Some(left.into());
                }
            };
            Finish { message: (message, error), reboot: false, output: None, refresh, edit: Some(Box::new(edit)) }
        });
    }

    /// Asks the adapter to add a driver package and install it on matching
    /// devices. A folder installs every package in it.
    #[cfg(test)]
    pub fn install_inf(&self, path: String) {
        self.install_inf_with(path, false);
    }

    /// Like [`Hub::install_inf`]; `restore_point` asks the adapter for a
    /// restore point first. It waits for its install-queue turn and ends
    /// before the add-on turns off.
    pub fn install_inf_with(&self, path: String, restore_point: bool) {
        let busy = confirming(tr("drivers.engine.installingPackage"));
        let job = ActionJob { busy, uninterruptible: true, queue: Some(vec![("inf".to_string(), path.clone())]), redo: Some(Redo::Inf(path.clone())) };
        self.act(job, move |adapter| adapter.install_package(&path, restore_point), told);
    }

    /// Asks the adapter to remove the driver store packages `names`, never
    /// forced; a package in use, one that ships with the system or an
    /// unknown one is refused before asking and told in the outcome.
    /// `restore_point` asks the adapter for a restore point first.
    pub fn remove_packages(&self, names: Vec<String>, restore_point: bool) {
        self.remove_with(names, false, restore_point);
    }

    /// "Remove old packages": the packages the store flags Old that no device
    /// uses (see [`store::old_removable`]).
    pub fn remove_old(&self, restore_point: bool) {
        let names = store::old_removable(&self.lock().store);
        self.remove_with(names, false, restore_point);
    }

    /// "Remove even if in use": one package, forced.
    pub fn remove_forced(&self, name: String, restore_point: bool) {
        self.remove_with(vec![name], true, restore_point);
    }

    pub(super) fn remove_with(&self, names: Vec<String>, force: bool, restore_point: bool) {
        let (plan, sizes) = {
            let Some(st) = self.live() else { return };
            let plan = store::plan_removal(&st.store, &names, force);
            let sizes: HashMap<String, Option<u64>> = st.store.iter().map(|p| (p.published.clone(), p.size)).collect();
            (plan, sizes)
        };
        let force = force && names.len() == 1;
        if plan.run.is_empty() {
            // Nothing to hand to the adapter: the refusals are the outcome.
            if names.is_empty() {
                return;
            }
            let Some(mut st) = self.live() else { return };
            st.message = Some(store::removal_outcome(&plan.refused, &[], |_| None).message);
            return;
        }
        let busy = confirming(&tn("drivers.engine.removing", plan.run.len() as u64, &[]));
        // The change is uninterruptible: it ends before the add-on turns off.
        let job = ActionJob { busy, uninterruptible: true, queue: None, redo: Some(Redo::Remove { names, force }) };
        let store::RemovalPlan { run, refused } = plan;
        self.act(job, move |adapter| adapter.remove_packages(&run, force, restore_point), move |runs: PackageRuns| {
            let outcome = match runs {
                Ok(runs) => store::removal_outcome(&refused, &runs, |n| sizes.get(n).copied().flatten()),
                Err(e) => store::RemovalOutcome { message: (tf("drivers.engine.removalFailed", &[("error", &e)]), true), removed: 0 },
            };
            // Only a removal that happened changes what the store holds.
            Finish { message: outcome.message, reboot: false, output: None, refresh: outcome.removed > 0, edit: None }
        });
    }

    /// Exports the driver store packages `names` (all the third-party ones
    /// when `None`) into `folder`, which the adapter creates. A backup
    /// changes nothing, so it makes no restore point.
    pub fn back_up(&self, names: Option<Vec<String>>, folder: String) {
        let names = {
            let Some(st) = self.live() else { return };
            let third = store::third_party(&st.store);
            match names {
                None => third,
                Some(wanted) => third.into_iter().filter(|n| wanted.contains(n)).collect(),
            }
        };
        if names.is_empty() {
            if let Some(mut st) = self.live() {
                st.message = Some((tr("drivers.engine.nothingToBackUp").into(), true));
            }
            return;
        }
        let busy = confirming(&tn("drivers.engine.backingUp", names.len() as u64, &[]));
        let job = ActionJob { busy, uninterruptible: true, queue: None, redo: None };
        let into = folder.clone();
        self.act(job, move |adapter| adapter.export_packages(&names, &into), move |runs: PackageRuns| {
            let message = match runs {
                Ok(runs) => store::backup_outcome(&folder, &runs),
                Err(e) => (tf("drivers.engine.backupFailed", &[("error", &e)]), true),
            };
            Finish { message, reboot: false, output: None, refresh: false, edit: None }
        });
    }

    /// The engine's path for an action the adapter performs: one job at a
    /// time (a second one is refused with [`BUSY_TEXT`]), the optional
    /// install-queue turn, then the adapter's typed outcome goes into the
    /// state. A refused restore point asks whether to go on (`redo` asks
    /// again without one); a dismissed prompt, an action that could not
    /// start or one this system lacks changes nothing and reads nothing
    /// again; one that ran shows its restore note and restart and what
    /// `finish` makes of its value. `action` runs on the job's thread.
    pub(super) fn act<T: 'static>(&self, job: ActionJob, action: impl FnOnce(&dyn DriversAdapter) -> Outcome<T> + Send + 'static, finish: impl FnOnce(T) -> Finish + Send + 'static) {
        let ActionJob { busy, uninterruptible, queue, redo } = job;
        self.spawn(Some(busy), uninterruptible, move |hub, run| {
            let turn = match queue {
                Some(items) => match run.queue(hub.ctx.install_queue(), queue_request(items)) {
                    Some(turn) => Some(turn),
                    None => return,
                },
                None => None,
            };
            let outcome = action(hub.adapter.as_ref());
            drop(turn);
            let done = match outcome {
                Outcome::Ran(ran) => {
                    let mut done = finish(ran.value);
                    done.message.0 = with_note(ran.restore_note, done.message.0);
                    done.reboot |= ran.restart;
                    done
                }
                Outcome::RestoreRefused(reason) => return hub.restore_refused(run, uninterruptible, reason, redo),
                Outcome::Failed(why) => Finish::unchanged((why, true)),
                Outcome::Cancelled(text) => Finish::unchanged((text, false)),
                Outcome::Unsupported => Finish::unchanged((tr(UNSUPPORTED_TEXT).into(), true)),
            };
            hub.publish(run, uninterruptible, done);
        });
    }

    /// A finished job's outcome goes into the state (also after
    /// [`Hub::stop`] for an uninterruptible one), then the lists are read
    /// again when the change may have happened.
    pub(super) fn publish(&self, run: &Run<State>, uninterruptible: bool, done: Finish) {
        {
            let Some(mut st) = self.outcome(uninterruptible) else { return };
            run.release(&mut st);
            if done.reboot {
                st.reboot_required = true;
            }
            if let Some(output) = done.output {
                st.output = output;
            }
            st.message = Some(done.message);
            if let Some(edit) = done.edit {
                edit(&mut st);
            }
        }
        if done.refresh {
            self.refresh_now();
        }
    }

    /// The restore point was refused, so the change did not run: with a
    /// `redo` the page asks whether to go on without one.
    pub(super) fn restore_refused(&self, run: &Run<State>, uninterruptible: bool, reason: String, redo: Option<Redo>) {
        match redo {
            Some(redo) => self.refuse(run, reason, redo),
            None => {
                if let Some(mut st) = self.outcome(uninterruptible) {
                    run.release(&mut st);
                }
            }
        }
    }

    /// The job stopped before its change: the page asks what to do.
    pub(super) fn refuse(&self, run: &Run<State>, reason: String, redo: Redo) {
        let mut st = self.follow();
        run.release(&mut st);
        st.restore_prompt = Some(RestorePrompt { reason, redo });
    }

    /// "Continue" after a restore point failed: the change runs again
    /// without one. The system asks again, because the first job ended before
    /// it changed anything.
    pub fn continue_without_restore(&self) {
        let prompt = self.follow().restore_prompt.take();
        match prompt.map(|p| p.redo) {
            Some(Redo::Updates(ids)) => self.install_with(ids, false),
            Some(Redo::Inf(path)) => self.install_inf_with(path, false),
            Some(Redo::Remove { names, force }) => self.remove_with(names, force, false),
            Some(Redo::Device(action, id)) => self.device_action_with(action, id, false),
            None => {}
        }
    }

    /// "Cancel" after a restore point failed: nothing was changed.
    pub fn cancel_restore(&self) {
        let mut st = self.follow();
        if st.restore_prompt.take().is_some() {
            st.message = Some((tr("drivers.engine.cancelled").into(), false));
        }
    }

    /// Asks the adapter to disable, enable, restart or roll back the device
    /// with this instance ID. `restore_point` asks for a restore point
    /// first; one job at a time, like every other, and it ends before the
    /// add-on turns off.
    pub fn device_action_with(&self, action: DeviceAction, instance_id: String, restore_point: bool) {
        let busy = match action {
            DeviceAction::Disable => tr("drivers.engine.disabling"),
            DeviceAction::Enable => tr("drivers.engine.enabling"),
            DeviceAction::Restart => tr("drivers.engine.restarting"),
            DeviceAction::Rollback => tr("drivers.engine.rollingBack"),
        };
        let job = ActionJob { busy: confirming(busy), uninterruptible: true, queue: None, redo: Some(Redo::Device(action, instance_id.clone())) };
        self.act(job, move |adapter| adapter.device_action(action, &instance_id, restore_point), told);
    }

    /// Asks the adapter to look for new or removed hardware. Its outcome is
    /// dropped when the add-on is turned off meanwhile.
    pub fn scan(&self) {
        let job = ActionJob { busy: confirming(tr("drivers.engine.scanning")), uninterruptible: false, queue: None, redo: None };
        self.act(job, |adapter| adapter.scan_hardware(), told);
    }

    /// Asks the adapter to unload (stop) a kernel driver service. Its
    /// outcome is dropped when the add-on is turned off meanwhile.
    pub fn unload(&self, service: String) {
        let job = ActionJob { busy: confirming(tr("drivers.engine.unloading")), uninterruptible: false, queue: None, redo: None };
        self.act(job, move |adapter| adapter.unload(&service), told);
    }

    /// Reads the file at `path` in pieces and hashes it with SHA-256 (no
    /// network, no administrator rights). Hashing is a read, not a change:
    /// it runs on its own thread and neither takes the one-job-at-a-time
    /// slot nor waits for it. The outcome lands in [`State::hashed`]; it is
    /// dropped (and the read stops) when the add-on is turned off meanwhile.
    pub fn hash_file(&self, path: String, purpose: HashFor) {
        if self.series.stopped() {
            return;
        }
        let hub = self.clone();
        let _ = std::thread::Builder::new().name("driver-hash".into()).spawn(move || {
            let Some(result) = hub.sha256_of(&path) else { return };
            let Some(mut st) = hub.live() else { return };
            st.hashed = Some(Hashed { purpose, result });
        });
    }

    /// The SHA-256 of the file, streamed; `None` once the hub was stopped.
    pub(super) fn sha256_of(&self, path: &str) -> Option<Result<String, String>> {
        use std::io::Read;
        let cannot = |e: std::io::Error| tf("drivers.engine.cannotRead", &[("path", &path), ("error", &e)]);
        let mut file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(e) => return Some(Err(cannot(e))),
        };
        let mut hash = crate::platform::Sha256::new();
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            if self.series.stopped() {
                return None;
            }
            match file.read(&mut buffer) {
                Ok(0) => return Some(Ok(hash.finish())),
                Ok(n) => hash.update(&buffer[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Some(Err(cannot(e))),
            }
        }
    }

    /// The finished hash, once: the page takes it and acts on it.
    pub fn take_hashed(&self) -> Option<Hashed> {
        self.lock().hashed.take()
    }
}

impl Finish {
    /// An outcome that changed nothing: only its message is shown.
    pub(super) fn unchanged(message: (String, bool)) -> Finish {
        Finish { message, reboot: false, output: None, refresh: false, edit: None }
    }
}

/// What a tool action that ran (a package install, a device action, a scan
/// or an unload) puts into the state: its verdict and its text, and the
/// lists are read again, since the change may have happened even when the
/// tool reports a failure.
pub(super) fn told(told: Told) -> Finish {
    Finish { message: (told.message, told.error), reboot: false, output: Some(told.output), refresh: true, edit: None }
}

/// The restore point's note in front of the change's own message.
pub(super) fn with_note(note: Option<String>, message: String) -> String {
    match note {
        Some(note) => format!("{note} {message}"),
        None => message,
    }
}
