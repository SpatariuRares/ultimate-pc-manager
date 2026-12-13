//! The hub's work: listing, measuring, signing, checking for updates,
//! updating, uninstalling, changing and repairing apps.

use super::*;

impl Hub {
    pub fn new(ctx: AddonContext) -> Self {
        let st = Arc::new(Mutex::new(State::default()));
        let series = Series::new(&st, &Generation::default(), |s: &mut State| &mut s.busy);
        Hub {
            st,
            uninstaller: Uninstaller::new(ctx.clone()),
            ctx,
            pass: Default::default(),
            sizes: Default::default(),
            series,
            measure_folder: Arc::new(folder_size),
            list_registry: Arc::new(|| system::list_registry().into()),
            signer_of: Arc::new(|path| crate::signature::verify(path).map(|s| s.signer)),
        }
    }

    /// The hub with folders measured by `measure` (a test's slow fake).
    #[cfg(test)]
    pub fn with_measure(self, measure: impl Fn(&std::path::Path, &[String]) -> u64 + Send + Sync + 'static) -> Self {
        Hub { measure_folder: Arc::new(measure), ..self }
    }

    /// The hub with bundles signed as `signer` says (a test's fake).
    #[cfg(test)]
    pub fn with_signer(self, signer: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Self {
        Hub { signer_of: Arc::new(signer), ..self }
    }

    /// The hub with the registry read as `list` (a test's fake apps).
    #[cfg(test)]
    pub fn with_registry<L: Into<Listing>>(self, list: impl Fn() -> L + Send + Sync + 'static) -> Self {
        Hub { list_registry: Arc::new(move || list().into()), ..self }
    }

    /// Reads the list's rows, keeping what could not be read for the page.
    pub(super) fn read_listing(&self) -> Vec<App> {
        let Listing { apps, unread, no_source } = (self.list_registry)();
        if let Some(mut st) = self.live() {
            st.unread = unread;
            st.no_source = no_source;
        }
        apps
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The state to publish into, unless the hub was stopped (checked under
    /// the lock, so nothing lands after `stop`).
    pub(super) fn live(&self) -> Option<MutexGuard<'_, State>> {
        let st = self.lock();
        (!self.stopped()).then_some(st)
    }

    /// The state an update, uninstall or setup reports into: also after
    /// [`Hub::stop`], so the page that stays open while the add-on waits to
    /// turn off can follow the operation to its end.
    pub(super) fn follow(&self) -> MutexGuard<'_, State> {
        self.lock()
    }

    /// The add-on was turned off: stop working.
    pub(super) fn stopped(&self) -> bool {
        self.series.stopped()
    }

    /// Stops what can be stopped (reading the list, measuring, asking
    /// winget, the next app of a batch). With nothing else running the
    /// state is forgotten; a running update, uninstall or setup goes on and
    /// keeps reporting its progress and outcome (see [`Hub::follow`]).
    pub fn stop(&self) {
        self.pass.fetch_add(1, Ordering::Relaxed);
        self.series.stop(|st| {
            st.listing = false;
            st.measuring = None;
        });
    }

    /// An update, uninstall or setup is running.
    pub fn running(&self) -> bool {
        self.series.running()
    }

    /// Runs `job` in a thread unless another job runs (see
    /// [`Series::start`]). An uninterruptible job counts in
    /// [`Hub::running`] until it ends.
    pub(super) fn spawn(&self, busy: String, uninterruptible: bool, job: impl FnOnce(&Hub, &Run<State>) + Send + 'static) -> bool {
        let hub = self.clone();
        self.series.start(Some(busy), uninterruptible, move |run| job(&hub, run))
    }

    /// Re-reads the list after an operation (unless stopped meanwhile).
    pub(super) fn relist(&self) {
        if self.stopped() {
            return;
        }
        let mut apps = self.read_listing();
        let (msix, links) = system::list_msix_and_links(&self.ctx);
        apps.extend(msix);
        sort_apps(&mut apps);
        apply_usage(&mut apps, &system::user_assist(), &links);
        system::last_opened(&self.ctx, &mut apps);
        self.publish_checked(&mut apps);
    }

    /// Another add-on's install-queue job changed the installed software:
    /// re-reads the list, if it was read already (else the page reads it
    /// when it opens).
    pub fn packages_changed(&self) {
        if self.lock().listed_at.is_empty() {
            return;
        }
        self.refresh();
    }

    /// Stops waiting for an uninstaller (it keeps running).
    pub fn stop_waiting(&self) {
        self.uninstaller.stop_waiting();
    }

    /// Re-reads the list (registry at once, then Store apps, last use and
    /// folder sizes).
    pub fn refresh(&self) {
        {
            let Some(mut st) = self.live() else { return };
            if st.listing {
                return;
            }
            // A system without the listing says so; it never reads as "no apps".
            // The `true` of a message marks an error.
            if let Some(why) = self.ctx.availability().unavailable_text(SystemFacility::UninstallRegistry) {
                st.apps.clear();
                st.listed_at = crate::platform::clock_now();
                st.message = Some((why, true));
                return;
            }
            st.listing = true;
        }
        let hub = self.clone();
        std::thread::spawn(move || hub.refresh_now());
    }

    pub(super) fn refresh_now(&self) {
        let generation = self.pass.fetch_add(1, Ordering::Relaxed) + 1;
        let mut apps = self.read_listing();
        self.publish(&mut apps, false);
        if self.stopped() {
            return;
        }
        let (msix, links) = system::list_msix_and_links(&self.ctx);
        apps.extend(msix);
        sort_apps(&mut apps);
        let usage = system::user_assist();
        apply_usage(&mut apps, &usage, &links);
        system::last_opened(&self.ctx, &mut apps);
        self.publish_checked(&mut apps);
        self.sign(generation);
        self.measure(generation);
    }

    /// Gives each macOS app the publisher its code signature names, one at
    /// a time once the list is shown (a check reads the app's executable).
    /// Windows reads the publisher with the list.
    pub(super) fn sign(&self, generation: u64) {
        let todo: Vec<(String, String)> = self.lock().apps.iter().filter(|a| a.is_mac_app() && a.publisher.is_empty() && a.location.ends_with(".app")).map(|a| (a.key.clone(), a.location.clone())).collect();
        for (key, location) in todo {
            if self.pass.load(Ordering::Relaxed) != generation {
                return;
            }
            let Some(signer) = (self.signer_of)(&location) else { continue };
            let Some(mut st) = self.live() else { return };
            if let Some(a) = st.apps.iter_mut().find(|a| a.key == key) {
                a.publisher = signer;
            }
        }
    }

    /// Asks the list's sources for newer versions, then puts the list in
    /// the state as read.
    pub(super) fn publish_checked(&self, apps: &mut [App]) {
        let checked = system::updates(&self.ctx, apps);
        if let Some(mut st) = self.live() {
            st.sources_checked = checked.any;
            st.unchecked = checked.unchecked;
        }
        self.publish(apps, true);
    }

    /// Puts a fresh list in the state, keeping what is known about each app.
    pub(super) fn publish(&self, apps: &mut [App], done: bool) {
        {
            let sizes = self.sizes.lock().unwrap_or_else(|e| e.into_inner());
            for a in apps.iter_mut() {
                if let Some(dir) = a.folder() {
                    a.size_measured = sizes.get(&dir.to_lowercase()).copied();
                }
            }
        }
        let Some(mut st) = self.live() else { return };
        let old: HashMap<String, (Option<i64>, &str)> = st.apps.iter().map(|a| (a.key.clone(), (a.last_used, a.publisher.as_str()))).collect();
        for a in apps.iter_mut() {
            let Some((last_used, publisher)) = old.get(&a.key) else { continue };
            if a.last_used.is_none() {
                a.last_used = *last_used;
            }
            // A macOS app's signer was checked after an earlier list.
            if a.publisher.is_empty() && a.is_mac_app() {
                a.publisher = publisher.to_string();
            }
        }
        if let Some(rows) = &st.winget {
            match_winget(apps, rows);
        }
        st.apps = apps.to_vec();
        if done {
            st.listing = false;
            st.listed_at = crate::platform::clock_now();
        }
    }

    /// Measures app folders not measured yet, one at a time.
    pub(super) fn measure(&self, generation: u64) {
        let (todo, all): (Vec<String>, Vec<String>) = {
            let st = self.lock();
            let sizes = self.sizes.lock().unwrap_or_else(|e| e.into_inner());
            let all: Vec<String> = st.apps.iter().filter_map(|a| a.folder()).collect();
            let mut v: Vec<String> = all.iter().filter(|d| !sizes.contains_key(&d.to_lowercase())).cloned().collect();
            v.sort_by_key(|d| d.to_lowercase());
            v.dedup_by_key(|d| d.to_lowercase());
            (v, all)
        };
        let total = todo.len();
        for (i, dir) in todo.into_iter().enumerate() {
            if self.pass.load(Ordering::Relaxed) != generation {
                return;
            }
            match self.live() {
                Some(mut st) => st.measuring = Some((i, total)),
                None => return,
            }
            let bytes = (self.measure_folder)(std::path::Path::new(&dir), &nested_folders(&dir, &all));
            let key = dir.to_lowercase();
            self.sizes.lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone(), bytes);
            let Some(mut st) = self.live() else { return };
            for a in st.apps.iter_mut() {
                if a.folder().is_some_and(|d| d.to_lowercase() == key) {
                    a.size_measured = Some(bytes);
                }
            }
        }
        if self.pass.load(Ordering::Relaxed) == generation {
            if let Some(mut st) = self.live() {
                st.measuring = None;
            }
        }
    }

    /// Asks winget which apps have a newer version (a few seconds).
    /// The user pressed Check: its outcome can be shown on Summary.
    pub fn check_updates(&self) {
        self.check(true);
    }

    /// The check "Check for updates when the page opens" asks for: its
    /// outcome stays on the page.
    pub fn check_updates_on_open(&self) {
        self.check(false);
    }

    pub(super) fn check(&self, by_hand: bool) {
        self.spawn(tr("installedApps.busy.checking").into(), false, move |hub, _| hub.check_now(by_hand));
    }

    pub(super) fn check_now(&self, by_hand: bool) {
        let result = crate::platform::winget::run(&self.ctx, &["list", "--accept-source-agreements", "--disable-interactivity"]);
        let Some(mut st) = self.live() else { return };
        match result {
            Ok((_, text)) => {
                let rows = parse_winget_table(&text);
                if rows.is_empty() {
                    st.message = Some((tr("installedApps.message.wingetNoList").into(), true));
                    st.output = text;
                    return;
                }
                let State { apps, .. } = &mut *st;
                match_winget(apps, &rows);
                st.winget = Some(rows);
                st.checked_at = crate::platform::clock_now();
                st.checked_by_hand |= by_hand;
                st.message = None;
            }
            Err(e) => st.message = Some((e, true)),
        }
    }

    /// Updates the given apps with winget, one after another.
    pub fn update(&self, keys: Vec<String>) {
        let targets: Vec<App> = {
            let st = self.lock();
            keys.iter().filter_map(|k| st.apps.iter().find(|a| &a.key == k && a.has_update()).cloned()).collect()
        };
        if targets.is_empty() {
            return;
        }
        if targets.iter().any(|a| a.source.catalog().is_some()) {
            self.update_packages(targets);
            return;
        }
        let n = targets.len();
        self.spawn(tn("installedApps.busy.updating", n as u64, &[]), true, move |hub, run| {
            let label = |a: &App, i: usize| {
                if n == 1 {
                    tf("installedApps.busy.updatingOne", &[("name", &a.name), ("version", &a.available)])
                } else {
                    tf("installedApps.busy.updatingOf", &[("name", &a.name), ("index", &(i + 1)), ("count", &n)])
                }
            };
            let items = targets.iter().map(|a| ("winget".to_string(), a.winget_id.clone())).collect();
            let Some(turn) = run.queue(hub.ctx.install_queue(), queue_request(Work::Update, items)) else { return };
            // Turned off: no further app of the batch starts.
            let outcomes = run.each(&targets, label, |a| {
                let mut args = vec!["upgrade", "--id", a.winget_id.as_str(), "--exact", "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"];
                if !a.winget_source.is_empty() {
                    args.push("--source");
                    args.push(a.winget_source.as_str());
                }
                crate::platform::winget::run(&hub.ctx, &args)
            });
            drop(turn);
            let mut ok = Vec::new();
            let mut failed = Vec::new();
            let mut log = String::new();
            for (a, outcome) in targets.iter().zip(outcomes) {
                match outcome {
                    Some(Ok((0, text))) => {
                        ok.push(a.name.clone());
                        log.push_str(&format!("== {}\n{}\n", a.name, last_lines(&text, 12)));
                    }
                    Some(Ok((code, text))) => {
                        failed.push(format!("{} ({})", a.name, describe(code)));
                        log.push_str(&format!("== {}\n{}\n", a.name, last_lines(&text, 12)));
                    }
                    Some(Err(e)) => failed.push(format!("{} ({e})", a.name)),
                    None => {}
                }
            }
            {
                let mut st = hub.follow();
                st.output = log;
                st.message = Some(update_summary(&ok, &failed));
            }
            if hub.stopped() {
                return;
            }
            hub.relist();
            let message = hub.lock().message.clone();
            hub.check_now(false);
            if let Some(mut st) = hub.live() {
                st.message = message;
            }
        });
    }

    /// Updates Linux rows with their sources' own commands, the rows of one
    /// source and scope in one command, through the install queue; "Stop
    /// waiting" ends the running command.
    pub(super) fn update_packages(&self, targets: Vec<App>) {
        let n = targets.len();
        self.uninstaller.wait_again();
        self.spawn(tn("installedApps.busy.updatingPackages", n as u64, &[]), true, move |hub, run| {
            let label = |b: &Vec<App>, _: usize| tf("installedApps.busy.updatingWith", &[("names", &batch_name(b)), ("source", &package_source(b).unwrap_or_default())]);
            let items = targets.iter().map(App::queue_item).collect();
            let Some(turn) = run.queue(hub.ctx.install_queue(), queue_request(Work::Update, items)) else { return };
            let batches = batches(&targets);
            let outcomes = run.each(&batches, label, |b| hub.uninstaller.update(&batch_name(b), &batch_target(b), follow_batch(hub, b)));
            drop(turn);
            let mut ok = Vec::new();
            let mut failed = Vec::new();
            for (b, outcome) in batches.iter().zip(outcomes) {
                match outcome {
                    Some(Ok(())) => ok.extend(b.iter().map(|a| a.name.clone())),
                    Some(Err(e)) => failed.push(e),
                    None => {}
                }
            }
            {
                let mut st = hub.follow();
                st.waiting = false;
                st.as_root = false;
                st.message = Some(if failed.is_empty() {
                    update_summary(&ok, &[])
                } else if ok.is_empty() {
                    (failed.join(" "), true)
                } else {
                    (format!("{} {}", update_summary(&ok, &[]).0, failed.join(" ")), true)
                });
            }
            hub.relist();
        });
    }

    /// Uninstalls the given apps one after another with their own
    /// uninstallers (Store apps: removed for this account).
    pub fn uninstall(&self, keys: Vec<String>) {
        let targets: Vec<App> = {
            let st = self.lock();
            keys.iter().filter_map(|k| st.apps.iter().find(|a| &a.key == k).cloned()).collect()
        };
        if targets.is_empty() {
            return;
        }
        let n = targets.len();
        self.uninstaller.wait_again();
        self.spawn(tn("installedApps.busy.uninstalling", n as u64, &[]), true, move |hub, run| {
            let label = |b: &Vec<App>, i: usize| {
                let a = &b[0];
                if let Some(source) = package_source(b) {
                    tf("installedApps.busy.uninstallingWith", &[("names", &batch_name(b)), ("source", &source)])
                } else if n == 1 {
                    tf("installedApps.busy.waitingUninstaller", &[("name", &a.name)])
                } else {
                    tf("installedApps.busy.uninstallingOf", &[("name", &a.name), ("index", &(i + 1)), ("count", &n)])
                }
            };
            let items = targets.iter().map(App::queue_item).collect();
            let Some(turn) = run.queue(hub.ctx.install_queue(), queue_request(Work::Uninstall, items)) else { return };
            // Rows of one source and scope go in one command.
            let batches = batches(&targets);
            // Turned off: no further app of the batch starts.
            let outcomes = run.each(&batches, label, |b| uninstall_batch(hub, b));
            drop(turn);
            let mut gone = Vec::new();
            let mut notes = Vec::new();
            for (b, outcome) in batches.iter().zip(outcomes) {
                match outcome {
                    Some(Ok(())) => gone.extend(b.iter().map(|a| a.name.clone())),
                    Some(Err(e)) => notes.push(e),
                    None => {}
                }
            }
            {
                let mut st = hub.follow();
                st.waiting = false;
                st.as_root = false;
                st.message = Some(uninstall_summary(n, &gone, &notes));
            }
            hub.relist();
        });
    }

    /// Starts the app's "Change" (modify) setup, or its repair, through
    /// the app's install queue, waits for it, then re-reads the list.
    pub fn modify(&self, key: String, repair: bool) {
        let Some(a) = self.lock().apps.iter().find(|a| a.key == key).cloned() else { return };
        let waiting = if repair { tf("installedApps.busy.waitingRepair", &[("name", &a.name)]) } else { tf("installedApps.busy.waitingSetup", &[("name", &a.name)]) };
        self.uninstaller.wait_again();
        self.spawn(waiting, true, move |hub, run| {
            let work = if repair { Work::Repair } else { Work::Change };
            let Some(turn) = run.queue(hub.ctx.install_queue(), queue_request(work, vec![a.queue_item()])) else { return };
            let cmd = if repair {
                format!("MsiExec.exe /fa{}", a.msi_code)
            } else if !a.modify.trim().is_empty() {
                a.modify.clone()
            } else {
                format!("MsiExec.exe /I{}", a.msi_code)
            };
            hub.follow().waiting = true;
            let result = hub.uninstaller.start_and_wait(&cmd).map_err(|e| e.replace("%1", &a.name));
            drop(turn);
            {
                let mut st = hub.follow();
                st.waiting = false;
                st.message = Some(match (result, repair) {
                    (Ok(Waited::Finished(_)), false) => (tf("installedApps.message.setupClosed", &[("name", &a.name)]), false),
                    (Ok(Waited::Finished(_)), true) => (tf("installedApps.message.repairClosed", &[("name", &a.name)]), false),
                    (Ok(Waited::Stopped), false) => (tf("installedApps.message.setupStopped", &[("name", &a.name)]), false),
                    (Ok(Waited::Stopped), true) => (tf("installedApps.message.repairStopped", &[("name", &a.name)]), false),
                    (Ok(Waited::TimedOut), false) => (tf("installedApps.message.setupTimedOut", &[("name", &a.name)]), true),
                    (Ok(Waited::TimedOut), true) => (tf("installedApps.message.repairTimedOut", &[("name", &a.name)]), true),
                    (Err(e), _) => (e, true),
                });
            }
            hub.relist();
        });
    }
}
