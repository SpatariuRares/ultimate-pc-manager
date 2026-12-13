//! Installs: one package, an AUR build, a series through the install
//! queue with its journal, and the logs and sites they open.

use super::*;

/// Whether installing `id` from `catalog` needs administrator rights, as
/// its catalog among `sources` declares.
pub(super) fn catalog_needs_admin(sources: catalog::Sources, catalog: &str, id: &str) -> Option<bool> {
    sources.of(catalog).and_then(|s| s.needs_admin(id))
}

/// Installs `package` with `source`, its log in `log` (inside the folder
/// `logs`, made first), then checks that it shows as installed when the
/// exit code says it was. `on_line` gets each line of winget's output. An
/// install is never cut short.
pub(super) fn install_package(context: &AddonContext, source: &dyn PackageSource, package: &Found, pin: &Pin, log: &Path, logs: &Path, accept: bool, on_line: &mut dyn FnMut(&str)) -> Outcome {
    // An install is never cut short: nothing sets this.
    let never = AtomicBool::new(false);
    let target = Target { catalog: &package.catalog, id: &package.id, log, accept_agreements: accept, pin };
    let ran = match std::fs::create_dir_all(logs) {
        Err(e) => Ran::NotStarted(log_folder_failed(logs, &e)),
        Ok(()) => source.install(context, &target, &never, on_line),
    };
    match ran {
        Ran::NotStarted(why) => Outcome::NotStarted(why),
        Ran::Stopped => Outcome::NotStarted(tr("packageManager.errors.stopped").into()),
        Ran::Exited(code) => {
            let installed = source.classify(code).is_success();
            let found = if installed { source.is_installed(context, &package.catalog, &package.id, accept, &never) } else { None };
            Outcome::Exited { code, found }
        }
    }
}

/// Marks `package` installed among the search results once `outcome` shows
/// it installed.
pub(super) fn mark_installed(st: &mut State, package: &Found, outcome: &Outcome) {
    if let (Outcome::Exited { found: Some(true), .. }, Search::Found { packages, .. }) = (outcome, &mut st.search) {
        packages.iter_mut().filter(|p| p.catalog == package.catalog && p.id == package.id).for_each(|p| p.installed = true);
    }
}

/// Ends a series' batch in `st`: it is done in the same moment its job
/// gives the busy text back, so whatever the page offers once it shows
/// the series done ("Retry the failed ones") can start.
pub(super) fn end_batch(run: &Run<State>, st: &mut State) {
    if let Some(b) = st.batch.as_mut() {
        b.done = true;
    }
    run.release(st);
}

/// Ends the batch when its job panics: the package running failed, the
/// packages not reached are not started, and the series is done (so the
/// app can close and the failed packages be retried).
pub(super) struct EndBatch<'a>(pub(super) &'a Run<State>);

impl Drop for EndBatch<'_> {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            return;
        }
        let why = tr("packageManager.errors.unexpected");
        let mut st = self.0.follow();
        if let Some(b) = st.batch.as_mut() {
            for item in &mut b.items {
                // Only one of the two applies (running, or not reached).
                item.set(Status::Failed(why.into()));
                item.set(Status::NotStarted(why.into()));
            }
        }
        end_batch(self.0, &mut st);
    }
}

impl PackageManager {
    /// Installs `package` in the background through the app's install
    /// queue. Nothing when the add-on is off, its catalog is unknown or an
    /// install already runs. Turning the add-on off lets the install finish.
    pub fn install(&mut self, package: Found) {
        let (Some(context), Some(series)) = (self.context.clone(), self.series.clone()) else { return };
        let Some(source) = self.sources().of(&package.catalog) else { return };
        let (logs, accept) = (self.logs.clone(), self.prefs.accept_agreements);
        let busy = tf("packageManager.busy.installing", &[("name", &package.name)]);
        self.prefs.agreements_noted = true;
        series.start(Some(busy), true, move |run| {
            let request = Request { addon: ID, name: crate::addons::shown_name(ID), work: Work::Install, items: vec![(package.catalog.clone(), package.id.clone())] };
            let Some(turn) = run.queue(context.install_queue(), request) else { return };
            let log = log_path(&logs, "install", &package.catalog, &package.id);
            run.follow().install = Some(Install { package: package.clone(), lines: Vec::new(), log: log.clone(), outcome: None });
            let outcome = install_package(&context, source, &package, &Pin::default(), &log, &logs, accept, &mut |line| {
                if let Some(i) = run.follow().install.as_mut() {
                    i.lines.push(line.to_string());
                }
            });
            drop(turn);
            let mut st = run.follow();
            mark_installed(&mut st, &package, &outcome);
            if let Some(i) = st.install.as_mut() {
                i.outcome = Some(outcome);
            }
        });
    }

    /// Builds the AUR package `package` once the user confirmed, for it
    /// alone, that they read the PKGBUILD `review` names: through the
    /// install queue like an install, the confirmation held only by this
    /// action ([`aur::confirmed`]). An install or update (single or in a
    /// series) never confirms one.
    pub fn build_aur(&mut self, package: Found, review: aur::Review) {
        if package.catalog != aur::CATALOG || package.id != review.name {
            return;
        }
        let (Some(context), Some(series)) = (self.context.clone(), self.series.clone()) else { return };
        let (logs, accept) = (self.logs.clone(), self.prefs.accept_agreements);
        let busy = tf("packageManager.busy.building", &[("name", &package.name)]);
        series.start(Some(busy), true, move |run| {
            let request = Request { addon: ID, name: crate::addons::shown_name(ID), work: Work::Install, items: vec![(package.catalog.clone(), package.id.clone())] };
            let Some(turn) = run.queue(context.install_queue(), request) else { return };
            let log = log_path(&logs, "install", &package.catalog, &package.id);
            run.follow().install = Some(Install { package: package.clone(), lines: Vec::new(), log: log.clone(), outcome: None });
            let outcome = aur::confirmed(&review, || {
                install_package(&context, &aur::Aur, &package, &Pin::default(), &log, &logs, accept, &mut |line| {
                    if let Some(i) = run.follow().install.as_mut() {
                        i.lines.push(line.to_string());
                    }
                })
            });
            drop(turn);
            let mut st = run.follow();
            mark_installed(&mut st, &package, &outcome);
            if let Some(i) = st.install.as_mut() {
                i.outcome = Some(outcome);
            }
        });
    }

    /// Installs `packages` one after another in the background, through the
    /// app's install queue (one request for the whole series): those whose
    /// catalog declares that they need administrator rights first, then the
    /// order given. A package already installed is skipped; an outcome never
    /// stops the packages after it. "Stop after this one" and turning the
    /// add-on off let the current package finish and start no other.
    pub fn install_all(&mut self, packages: Vec<Found>) {
        let items = self.new_items(Kind::Install, packages);
        self.run_series(Kind::Install, items);
    }

    /// The items of a new series of `kind` over `packages`: an install
    /// whose catalog declares that it needs administrator rights runs first.
    pub(in crate::addons) fn new_items(&self, kind: Kind, packages: Vec<Found>) -> Vec<Item> {
        let (needs_admin, sources) = (self.needs_admin, self.sources());
        packages.into_iter().map(|p| Item { admin: kind == Kind::Install && needs_admin(sources, &p.catalog, &p.id) == Some(true), ..Item::new(p, false) }).collect()
    }

    /// Runs the pending `items` in series as `kind` (see
    /// [`Self::install_all`]); the others (a bundle's manual entries) are
    /// only listed. The series is journalled, so one cut short can be
    /// continued at the next start as the same kind of work.
    pub(in crate::addons) fn run_series(&mut self, kind: Kind, items: Vec<Item>) {
        let (Some(context), Some(series)) = (self.context.clone(), self.series.clone()) else { return };
        if items.is_empty() {
            return;
        }
        let items = batch::order(batch::without_repeated_aur(items));
        let pending: Vec<usize> = (0..items.len()).filter(|&i| items[i].status == Status::Pending).collect();
        if pending.is_empty() {
            lock_state(&self.state).batch = Some(Batch { items, kind, done: true, ..Batch::default() });
            return;
        }
        let (logs, accept, journals) = (self.logs.clone(), self.prefs.accept_agreements, self.journals.clone());
        self.prefs.agreements_noted = true;
        let busy = match pending.len() {
            1 => tf("packageManager.busy.doingOne", &[("doing", &kind.doing()), ("name", &items[pending[0]].package.name)]),
            n => tn("packageManager.busy.doingMany", n as u64, &[("doing", &kind.doing())]),
        };
        // The batch exists from the moment the series is accepted (under
        // the lock `close_reason` reads), so closing the app right after
        // the start still asks first.
        let batch = Batch { items: items.clone(), kind, ..Batch::default() };
        let sources = self.sources();
        series.start_with(Some(busy), true, move |st| st.batch = Some(batch), move |run| {
            let _end = EndBatch(run);
            let journal = std::cell::RefCell::new(journal::Journal::begin(&journals, &logs, &items, kind));
            // Sets the status of package `i` (with its exit code once it
            // ran) and rewrites the journal.
            let set_with = |i: usize, status: Status, code: Option<i32>| {
                let item = run.follow().batch.as_mut().and_then(|b| b.items[i].set(status).then(|| b.items[i].clone()));
                if let Some(item) = item {
                    journal.borrow_mut().record(i, &item, code);
                }
            };
            let set = |i: usize, status: Status| set_with(i, status, None);
            let request = Request { addon: ID, name: crate::addons::shown_name(ID), work: kind.work(), items: pending.iter().map(|&i| (items[i].package.catalog.clone(), items[i].package.id.clone())).collect() };
            let turn = run.queue(context.install_queue(), request);
            if turn.is_some() {
                let total = items.len();
                run.each(&pending, |&i, _| tf("packageManager.busy.doingNth", &[("doing", &kind.doing()), ("name", &items[i].package.name), ("index", &(i + 1)), ("total", &total)]), |&i| {
                    let package = &items[i].package;
                    set(i, Status::Running);
                    let mut code = None;
                    let status = match sources.of(&package.catalog) {
                        _ if kind == Kind::Install && package.installed => Status::Skipped(tr("packageManager.errors.alreadyInstalled").into()),
                        None => Status::NotStarted(tf("packageManager.errors.catalogUnavailable", &[("catalog", &package.catalog)])),
                        Some(source) => {
                            let log = log_path(&logs, kind.log_word(), &package.catalog, &package.id);
                            if let Some(b) = run.follow().batch.as_mut() {
                                b.lines.clear();
                                b.items[i].log = Some(log.clone());
                            }
                            let mut on_line = |line: &str| {
                                if let Some(b) = run.follow().batch.as_mut() {
                                    b.lines.push(line.to_string());
                                }
                            };
                            let (outcome, status) = match kind {
                                Kind::Install => {
                                    let outcome = install_package(&context, source, package, &items[i].pin, &log, &logs, accept, &mut on_line);
                                    mark_installed(&mut run.follow(), package, &outcome);
                                    let status = outcome.status(source);
                                    (outcome, status)
                                }
                                Kind::Update => {
                                    let outcome = installed::update_package(&context, source, package, &log, &logs, accept, &mut on_line);
                                    let status = installed::update_status(source, &outcome, &package.version);
                                    (outcome, status)
                                }
                            };
                            if let Outcome::Exited { code: c, .. } = outcome {
                                code = Some(c);
                            }
                            status
                        }
                    };
                    set_with(i, status, code);
                });
            }
            drop(turn);
            let why = if run.stopped() { tr("packageManager.errors.turnedOff") } else { tr("packageManager.errors.seriesStopped") };
            // A package left unstarted means the series was cut short.
            let ended = run.follow().batch.as_mut().map(|b| (b.items.iter_mut().fold(false, |cut, item| item.set(Status::NotStarted(why.into())) || cut), b.items.clone()));
            if let Some((cut, items)) = ended {
                let mut journal = journal.borrow_mut();
                journal.record_all(&items);
                if !cut {
                    journal.finish();
                }
            }
            // Done only once the journal is written.
            end_batch(run, &mut run.follow());
        });
    }

    /// Ends the running series after its current package.
    pub(super) fn stop_after_current(&mut self) {
        let Some(series) = &self.series else { return };
        let mut st = lock_state(&self.state);
        if let Some(b) = st.batch.as_mut().filter(|b| !b.done) {
            b.stopping = true;
            series.stop_after_current();
        }
    }

    /// Runs again, as the same kind of work, the packages of the last
    /// series that failed or were never started.
    pub(super) fn retry_failed(&mut self) {
        let Some(b) = self.state().batch.filter(|b| b.done) else { return };
        let items = self.new_items(b.kind, batch::failed(&b.items));
        self.run_series(b.kind, items);
    }

    /// Opens the folder of the install logs (made when missing).
    pub(super) fn open_logs(&mut self) {
        let Some(context) = self.context.clone() else { return };
        let error = std::fs::create_dir_all(&self.logs).err().map(|e| tf("packageManager.errors.logFolderTitle", &[("folder", &self.logs.display()), ("error", &e)]));
        let error = error.or_else(|| context.open(&self.logs.to_string_lossy()).err());
        lock_state(&self.state).repair_error = error;
    }

    /// Opens the log of the series' package at `index`.
    pub(super) fn open_item_log(&mut self, index: usize) {
        let Some(context) = self.context.clone() else { return };
        let Some(log) = self.state().batch.and_then(|b| b.items.get(index).and_then(|i| i.log.clone())) else { return };
        let error = context.open(&log.to_string_lossy()).err();
        lock_state(&self.state).repair_error = error;
    }

    /// Opens the site of a package of the series to install by hand.
    pub(super) fn open_item_site(&mut self, index: usize) {
        let Some(context) = self.context.clone() else { return };
        let Some(url) = self.state().batch.and_then(|b| match b.items.get(index).map(|i| i.status.clone()) {
            Some(Status::Manual(url)) => Some(url),
            _ => None,
        }) else {
            return;
        };
        let error = context.open(&url).err();
        lock_state(&self.state).repair_error = error;
    }

    /// Opens the last install's log.
    pub(super) fn open_log(&mut self) {
        let Some(context) = self.context.clone() else { return };
        let Some(log) = self.state().install.map(|i| i.log) else { return };
        let error = context.open(&log.to_string_lossy()).err();
        lock_state(&self.state).repair_error = error;
    }
}
