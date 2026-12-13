//! The scan's thread: starting a measure, its clock and time left, and
//! the Pause, Resume and Stop steps.

use super::*;

impl DiskSpace {
    /// Starts measuring the folder `root` unless a scan is running.
    #[cfg(test)]
    pub fn scan(&self, root: impl Into<PathBuf>, expected: Option<u64>) {
        let root = path_text(&root.into());
        self.measure(&Target::Folder(root.clone()), Plan { roots: vec![root], expected });
    }

    /// Starts measuring `target` as `plan` says (one walk per root; All
    /// disks under one virtual root) unless a scan is running.
    pub fn measure(&self, target: &Target, plan: Plan) {
        let tree = match target {
            Target::AllDisks => SpaceTree::virtual_root(target::ALL_DISKS, &plan.roots.iter().map(String::as_str).collect::<Vec<_>>(), self.list_length()),
            _ => SpaceTree::new(plan.roots.first().cloned().unwrap_or_default(), self.list_length()),
        };
        let roots = plan.roots;
        self.scan_tree_with(tree, plan.expected, move |job| {
            for root in &roots {
                scan::walk(Path::new(root), &|| checkpoint(job), &mut |events| deliver(job, events));
            }
        });
    }

    /// Runs `work` in a thread as the scan of `root`, with fresh results;
    /// `work` feeds the tree with [`deliver`]. Test seam.
    #[cfg(test)]
    pub fn scan_with(&self, root: impl Into<PathBuf>, expected: Option<u64>, work: impl FnOnce(&Job) + Send + 'static) {
        self.scan_tree_with(SpaceTree::new(root, self.list_length()), expected, work);
    }

    /// Runs `work` in a thread as the scan that fills `tree`.
    fn scan_tree_with(&self, tree: SpaceTree, expected: Option<u64>, work: impl FnOnce(&Job) + Send + 'static) {
        let (job, serial) = {
            let mut s = lock_state(&self.state);
            if s.running.is_some() {
                return;
            }
            // Every Start takes a new serial: every older job is cancelled
            // (it publishes nothing more) and its thread's last word no
            // longer lands on this scan.
            self.generation.bump();
            let serial = self.generation.current();
            *s = ScanState {
                running: Some(path_text(&tree.path(SpaceTree::ROOT))),
                tree: Some(Arc::new(tree)),
                expected,
                started: Some(self.now()),
                paused_at: None,
                paused_for: Duration::ZERO,
                done: None,
                stopped: None,
                phase: Phase::Idle.after(Step::Start),
                serial: Some(serial),
                dismissed: false,
                unreadable_unknown: false,
                saved: false,
                nav: nav::Nav::default(),
            };
            (Job::new(&self.state, &self.generation), serial)
        };
        let state = self.state.clone();
        let (store, shelf, keep) = (self.store.clone(), self.shelf.clone(), self.keep_scans);
        let alive = Alive::new(&self.threads);
        #[cfg(test)]
        let ending = lock_state(&self.ending).take();
        std::thread::spawn(move || {
            let _alive = alive;
            work(&job);
            let now = crate::platform::local_secs();
            // The scan ends under one lock: a Start comes either before
            // (a new serial, so this thread says nothing more) or after
            // (this scan is no longer running), never in between.
            let mut s = lock_state(&state);
            if s.serial != Some(serial) {
                return;
            }
            // A stopped job publishes nothing, but its scan still learns
            // that the scanner ended (Stopping -> Stopped).
            if !job.cancelled() {
                let secs = s.started.map_or(0, |t| t.elapsed().as_secs());
                s.done = Some(Done::at(now, secs));
                s.running = None;
            }
            s.phase = s.phase.after(Step::Ended);
            // Only a finished scan goes to History.
            let Some(store) = store.filter(|_| s.phase.saveable()) else { return };
            let secs = s.done.as_ref().map_or(0, |d| d.secs) as i64;
            // The snapshot is built off the lock, from the finished tree
            // the page keeps showing (nothing changes it any more), so the
            // window keeps drawing while a large scan is saved.
            let Some(tree) = s.tree.clone() else { return };
            drop(s);
            let snapshot = history::Snapshot::of(&tree, &history::new_id(), now - secs, now, history::LIMIT);
            drop(tree);
            #[cfg(test)]
            if let Some(ending) = ending {
                ending();
            }
            let saved = store.save(&snapshot);
            // Said before History lists it, so the page never shows the
            // entry without the note.
            if saved.is_ok() {
                let mut s = lock_state(&state);
                if s.serial == Some(serial) {
                    s.saved = true;
                }
            }
            // Past the "keepScans" setting the oldest go; History is
            // listed again from the folder so it shows what is left.
            let listed = keep.map(|k| store.prune(k).map(|_| store.list()));
            let mut shelf = lock_state(&shelf);
            match (saved, listed) {
                (Ok(summary), None) => shelf.entries.insert(0, summary),
                (saved, Some(Ok(listed))) => *shelf = history::Shelf { error: saved.err(), ..listed },
                (Err(e), _) | (_, Some(Err(e))) => shelf.error = Some(e),
            }
        });
    }

    /// Holds the next scan's thread in `gate` once that scan is published
    /// as finished, before it is saved to History. Test seam.
    #[cfg(test)]
    pub fn gate_ending(&self, gate: impl FnOnce() + Send + 'static) {
        *lock_state(&self.ending) = Some(Box::new(gate));
    }

    /// Holds the next saved scan opened in `gate`, before its file is
    /// read. Test seam.
    #[cfg(test)]
    pub fn gate_loading(&self, gate: impl FnOnce() + Send + 'static) {
        *lock_state(&self.loading) = Some(Box::new(gate));
    }

    /// The clock the scan's elapsed time is read from.
    pub(super) fn now(&self) -> Instant {
        #[cfg(test)]
        return Instant::now() + *lock_state(&self.skew);
        #[cfg(not(test))]
        Instant::now()
    }

    /// What is left of a running drive or All Disks scan: from the bytes
    /// counted against the space in use, at the pace so far (time spent
    /// paused does not count). None for a folder (no expected size), in
    /// the first seconds, while paused, or once the count passed the space
    /// in use.
    pub(super) fn time_left(&self, s: &ScanState, bytes: u64) -> Option<String> {
        let (expected, started) = (s.expected?, s.started?);
        if s.running.is_none() || s.phase != Phase::Running || bytes == 0 || bytes >= expected {
            return None;
        }
        let elapsed = self.now().saturating_duration_since(started).saturating_sub(s.paused_for).as_secs_f64();
        if elapsed < ESTIMATE_AFTER_SECS as f64 {
            return None;
        }
        let secs = elapsed * (expected - bytes) as f64 / bytes as f64;
        Some(text::left(secs.round() as u64))
    }

    /// Moves the clock the time left is estimated with `by` ahead. Test seam.
    #[cfg(test)]
    pub fn advance_clock(&self, by: Duration) {
        *lock_state(&self.skew) += by;
    }

    /// Moves the scan to the phase after `step`, timing how long it is not
    /// running (pausing or paused).
    pub(super) fn step(&self, step: Step) {
        let mut s = lock_state(&self.state);
        let was_running = s.phase == Phase::Running;
        s.phase = s.phase.after(step);
        let now = self.now();
        match (was_running, s.phase == Phase::Running) {
            (true, false) => s.paused_at = Some(now),
            (false, true) => {
                if let Some(at) = s.paused_at.take() {
                    s.paused_for += now.saturating_duration_since(at);
                }
            }
            _ => {}
        }
    }

    /// Asks the running scan to pause at the next folder.
    pub fn pause_scan(&self) {
        self.step(Step::Pause);
    }

    /// Lets a paused scan go on.
    pub fn resume_scan(&self) {
        self.step(Step::Resume);
    }

    /// Stops the running scan; what it measured stays on screen, but it
    /// is not saved.
    pub fn stop_scan(&self) {
        let mut s = lock_state(&self.state);
        if s.running.is_some() {
            self.generation.bump();
            s.running = None;
            s.phase = s.phase.after(Step::Stop);
            let secs = s.started.map_or(0, |t| self.now().saturating_duration_since(t).as_secs());
            s.stopped = Some(Done::at(crate::platform::local_secs(), secs));
        }
    }
}
