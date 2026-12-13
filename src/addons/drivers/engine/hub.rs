//! The hub's lifecycle and its reads: the lists, the driver store, the
//! signatures and the update search, and how their results reach the state.

use super::*;

impl Stamp {
    pub(super) fn of(path: &str) -> Stamp {
        let meta = std::fs::metadata(path).ok();
        Stamp { path: path.trim().to_lowercase(), size: meta.as_ref().map_or(0, |m| m.len()), modified: meta.and_then(|m| m.modified().ok()) }
    }
}

/// The driver files whose signature the page shows: each kernel driver's
/// image and each device's INF, once each.
pub(super) fn signed_files(st: &State) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let kernel = st.kernel.iter().map(|d| d.path.clone());
    let devices = st.devices.iter().filter(|d| !d.inf.is_empty()).map(|d| d.inf_path());
    kernel.chain(devices).filter(|p| !p.trim().is_empty() && seen.insert(p.trim().to_lowercase())).collect()
}

impl Hub {
    pub fn new(ctx: AddonContext, adapter: Arc<dyn DriversAdapter>) -> Self {
        let st = Arc::new(Mutex::new(State::default()));
        let series = Series::new(&st, &Generation::default(), |s: &mut State| &mut s.busy);
        Hub { st, ctx, adapter, series, halt: Default::default(), signing: Default::default() }
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What the adapter offers: the page shows exactly these actions,
    /// tabs, settings and columns.
    pub fn offers(&self) -> super::super::action::Offered {
        self.adapter.offers()
    }

    /// The state to publish into, unless the hub was stopped (checked under
    /// the lock, so nothing lands after `stop`).
    pub(super) fn live(&self) -> Option<MutexGuard<'_, State>> {
        let st = self.lock();
        (!self.series.stopped()).then_some(st)
    }

    /// The state a driver install reports into: also after [`Hub::stop`],
    /// so the page that stays open while the add-on waits to turn off can
    /// follow the install to its end.
    pub(super) fn follow(&self) -> MutexGuard<'_, State> {
        self.lock()
    }

    /// The state an operation publishes into: [`Hub::follow`] for one that
    /// is not cut short, [`Hub::live`] otherwise.
    pub(super) fn outcome(&self, uninterruptible: bool) -> Option<MutexGuard<'_, State>> {
        if uninterruptible {
            Some(self.follow())
        } else {
            self.live()
        }
    }

    /// The add-on was turned off: every later result of what can be
    /// stopped is dropped and no new work starts. With nothing else running
    /// the state is forgotten; a running driver install goes on (see
    /// [`Hub::running`]) and keeps reporting into the state.
    pub fn stop(&self) {
        self.series.stop(|st| {
            st.listing = false;
            st.store_reading = false;
        });
        self.halt.store(true, Ordering::SeqCst);
    }

    /// A driver install (updates or a driver package) is running.
    pub fn running(&self) -> bool {
        self.series.running()
    }

    /// Runs `job` in a thread unless the hub was stopped or another job
    /// holds the busy text (see [`Series::start`]). An uninterruptible job
    /// counts in [`Hub::running`] until it ends. This is the one place the
    /// one-job-at-a-time rule is kept: a job refused because another one
    /// runs says [`BUSY_TEXT`] (see [`Hub::start_job`]).
    pub(super) fn spawn(&self, busy: Option<String>, uninterruptible: bool, job: impl FnOnce(&Hub, &Run<State>) + Send + 'static) -> bool {
        self.start_job(busy, uninterruptible, true, job)
    }

    /// [`Hub::spawn`]; `announce` tells whether a refusal for a busy hub
    /// says [`BUSY_TEXT`]: a job the user did not ask for stays silent.
    pub(super) fn start_job(&self, busy: Option<String>, uninterruptible: bool, announce: bool, job: impl FnOnce(&Hub, &Run<State>) + Send + 'static) -> bool {
        let hub = self.clone();
        let claims = busy.is_some();
        let started = self.series.start_with(
            busy,
            uninterruptible,
            // A refusal told while the last job ran is old by now.
            |st| st.busy_refused = false,
            move |run| job(&hub, run),
        );
        if !started && announce && claims {
            if let Some(mut st) = self.live() {
                if st.busy.is_some() {
                    st.busy_refused = true;
                }
            }
        }
        started
    }

    /// Re-reads devices and kernel drivers.
    pub fn refresh(&self) {
        {
            let Some(mut st) = self.live() else { return };
            if st.listing || st.store_reading {
                return;
            }
            // A system without an adapter says so through its adapter: each
            // read answers why, and no list reads as empty.
            st.listing = true;
            st.store_reading = true;
        }
        self.spawn(None, false, |hub, _| hub.refresh_now());
    }

    pub(super) fn refresh_now(&self) {
        if self.live().is_none() {
            return;
        }
        let devices = self.adapter.devices();
        let kernel = self.adapter.kernel();
        // Read-only and with normal rights; skipped once the hub was stopped.
        if self.live().is_none() {
            return;
        }
        let security = self.adapter.security();
        if self.live().is_none() {
            return;
        }
        let filters = self.adapter.filters();
        let Some(mut st) = self.live() else { return };
        publish_listing(&mut st, devices, kernel);
        st.security = Some(security);
        st.filters = Some(Arc::new(filters));
        st.listed_at = crate::platform::clock_now();
        drop(st);
        // The signature check runs on its own thread.
        self.check_signatures();
        // The driver store comes last: its tool takes a moment, and the
        // other tabs need not wait for it. Read-only and with normal rights.
        if self.live().is_none() {
            return;
        }
        let store = self.adapter.store();
        let Some(mut st) = self.live() else { return };
        publish_store(&mut st, store);
    }

    /// Checks the signatures of the listed driver files on a background
    /// thread, after the list is shown. Each file is checked with normal
    /// rights, at most once while its path, size and modification time stay
    /// the same. Nothing starts once the hub was stopped, and a running pass
    /// ends before its next file.
    pub(super) fn check_signatures(&self) {
        if self.series.stopped() || self.signing.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let hub = self.clone();
        if std::thread::Builder::new().name("driver-signatures".into()).spawn(move || hub.signature_pass()).is_err() {
            self.signing.running.store(false, Ordering::SeqCst);
        }
    }

    /// The files of the current list not checked yet, with their stamps.
    pub(super) fn unchecked(&self) -> Option<Vec<(String, Stamp)>> {
        let files = signed_files(&*self.live()?);
        let cache = self.signing.cache.lock().unwrap_or_else(|e| e.into_inner());
        Some(files.into_iter().map(|f| { let stamp = Stamp::of(&f); (f, stamp) }).filter(|(_, stamp)| !cache.contains_key(stamp)).collect())
    }

    pub(super) fn signature_pass(&self) {
        let mut tried = std::collections::HashSet::new();
        loop {
            let todo: Vec<(String, Stamp)> = self.unchecked().unwrap_or_default().into_iter().filter(|(f, _)| !tried.contains(f)).collect();
            if todo.is_empty() {
                self.signing.running.store(false, Ordering::SeqCst);
                // A list may have landed while the last look was being made.
                let more = self.unchecked().is_some_and(|t| t.iter().any(|(f, _)| !tried.contains(f)));
                if more && !self.signing.running.swap(true, Ordering::SeqCst) {
                    continue;
                }
                return;
            }
            for batch in todo.chunks(SIGNATURE_BATCH) {
                let mut found = Vec::new();
                for (file, stamp) in batch {
                    if self.series.stopped() {
                        self.signing.running.store(false, Ordering::SeqCst);
                        return;
                    }
                    tried.insert(file.clone());
                    let signature = self.adapter.signature(file);
                    if !matches!(signature, Signature::CouldNotCheck(_)) {
                        self.signing.cache.lock().unwrap_or_else(|e| e.into_inner()).insert(stamp.clone(), signature.clone());
                    }
                    found.push((file.clone(), signature));
                }
                let Some(mut st) = self.live() else {
                    self.signing.running.store(false, Ordering::SeqCst);
                    return;
                };
                let mut book = (*st.signatures).clone();
                for (file, signature) in found {
                    book.insert(&file, signature);
                }
                st.signatures = Arc::new(book);
            }
        }
    }

    /// Asks the adapter to search for driver updates (it can take a minute).
    /// The user pressed Check: its outcome can be shown on Summary.
    pub fn check_updates(&self) {
        self.check(true);
    }

    /// The search the update check on opening the page asks for:
    /// its outcome stays on the page.
    pub fn check_updates_on_open(&self) {
        self.check(false);
    }

    pub(super) fn check(&self, by_hand: bool) {
        // A search the page starts by itself never tells the user it was refused.
        self.start_job(Some(tr(words().searching).into()), false, by_hand, move |hub, run| {
            // Turning the add-on off sets `halt`, which ends the search at once.
            let found = match hub.adapter.search_updates(&hub.halt) {
                Search::Found(list) => Some(Ok(list)),
                Search::Failed(e) => Some(Err(e)),
                Search::Unsupported => None,
            };
            let Some(mut st) = hub.live() else { return };
            run.release(&mut st);
            if let Some(found) = found {
                publish_check(&mut st, found, by_hand, &crate::platform::clock_now());
            }
        });
    }
}

/// Puts the outcome of a read of devices and driver services into `st`: a
/// failed read leaves its list empty and keeps the reason, so the page can
/// tell an error from the system reporting nothing.
pub(super) fn publish_listing(st: &mut State, devices: Result<Vec<DeviceDriver>, String>, kernel: Result<Vec<KernelDriver>, String>) {
    /// A read's rows and why it failed: no rows on failure.
    fn split<T>(read: Result<Vec<T>, String>) -> (Vec<T>, Option<String>) {
        read.map_or_else(|e| (Vec::new(), Some(e)), |list| (list, None))
    }
    let (devices, devices_error) = split(devices);
    let (kernel, kernel_error) = split(kernel);
    (st.devices, st.devices_error) = (devices.into(), devices_error);
    (st.kernel, st.kernel_error) = (kernel.into(), kernel_error);
    st.listing = false;
    let State { devices, updates, .. } = st;
    if let Some(u) = updates {
        let mut list = u.to_vec();
        match_updates(devices, &mut list);
        *u = list.into();
    }
}

/// Puts a driver store read into `st`: no rows on failure.
pub(super) fn publish_store(st: &mut State, read: Result<Vec<StorePackage>, String>) {
    match read {
        Ok(list) => (st.store, st.store_error) = (list.into(), None),
        Err(e) => (st.store, st.store_error) = (Vec::new().into(), Some(e)),
    }
    st.store_reading = false;
}

/// Puts the outcome of an update search that ended at `at` into
/// `st`. Only a search the user asked for `by_hand` is kept for Summary.
pub(super) fn publish_check(st: &mut State, found: Result<Vec<DriverUpdate>, String>, by_hand: bool, at: &str) {
    match found {
        Ok(mut list) => {
            match_updates(&st.devices, &mut list);
            // The page's status band tells the outcome; clear any older
            // message so it does not repeat or contradict it.
            st.message = None;
            st.checked_at = at.to_string();
            if by_hand {
                let newer = list.iter().filter(|u| u.worth_installing()).count();
                st.hand_check = Some(HandCheck { newer, at: at.to_string() });
            }
            st.updates = Some(list.into());
        }
        Err(e) => st.message = Some((format!("{}: {e}", tr(words().search_failed)), true)),
    }
}
