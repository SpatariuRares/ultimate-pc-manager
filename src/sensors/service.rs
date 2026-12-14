//! The shared sensor service: one worker thread per provider, alive only
//! while someone holds an [`Interest`] in it (refcounted). Each worker reads
//! its provider at the app's update speed (not at all while Paused) and
//! merges what it read into the shared [`Frame`].
//!
//! Lifecycle: the first [`SensorService::interest`] starts a run (one
//! worker per provider); dropping the last [`Interest`] ends it at once
//! without waiting: workers see the run number change and exit after their
//! current read, and nothing of an old run is published (checked under the
//! state lock). The frame, the histories and the statistics are dropped
//! with the run.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::model::{CounterSet, Frame, Reading, SourceStatus};
use super::stats::Stats;
use crate::perfdata::StaticInfo;
pub use super::provider::{Factory, Provider};

/// The time the history of each metric covers unless told otherwise.
pub const DEFAULT_WINDOW: Duration = Duration::from_secs(60);

mod history;
mod interest;

pub use history::History;

/// Which providers an [`Interest`] wakes. The service starts a group's
/// providers with the first interest that asks for the group and stops them
/// with the last, so something that is on for the whole app run (the
/// Sampler) can read the performance counters without keeping the hardware
/// sensors on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderGroup {
    /// Windows performance counters (processor information, disks, energy
    /// meter): what the core pages are built from. Read once when the group
    /// starts and then only when asked ([`Interest::read_now`]): the
    /// Sampler asks at every tick.
    Counters,
    /// Everything that talks to hardware or vendor libraries: read only
    /// while a page, tile, recording or alert looks at it.
    Hardware,
}

impl ProviderGroup {
    const ALL: [ProviderGroup; 2] = [ProviderGroup::Counters, ProviderGroup::Hardware];

    fn index(self) -> usize {
        self as usize
    }
}

/// The groups an interest in everything wakes, and in the counters only.
const EVERYTHING: &[ProviderGroup] = &[ProviderGroup::Counters, ProviderGroup::Hardware];
const COUNTERS_ONLY: &[ProviderGroup] = &[ProviderGroup::Counters];
const HARDWARE_ONLY: &[ProviderGroup] = &[ProviderGroup::Hardware];

/// A Refresh request: what [`Interest::latest_after`] waits for (the
/// Refresh count of each group, at the time of the request).
#[derive(Clone, Debug, Default)]
pub struct Ticket([u64; 2]);

/// One provider's place in a run.
struct Slot {
    group: ProviderGroup,
    /// Its group has an interest: its worker lives.
    running: bool,
    name: &'static str,
    /// Its last readings; `None` until it answered once.
    report: Option<Vec<Reading>>,
    /// Why it reads nothing (unavailable on this PC).
    problem: Option<String>,
    /// A read started then and has not ended yet.
    busy_since: Option<Instant>,
    timeout: Duration,
    /// When the run started (a provider that never answers times out too).
    started: Instant,
    /// For hardware this PC lacks: left out of the frame's sources.
    hidden: bool,
    /// The group's Refresh count when the read in progress began.
    started_kick: u64,
    /// The same, for the read `report` comes from.
    report_kick: u64,
    /// What it counted in that read.
    counted: Vec<CounterSet>,
    /// The machine facts it reports, if it does.
    machine: Option<Arc<StaticInfo>>,
}

impl Slot {
    /// A slot of a group nobody asks for.
    fn idle(group: ProviderGroup) -> Self {
        Slot { group, running: false, name: "", report: None, problem: None, busy_since: None, timeout: super::provider::DEFAULT_TIMEOUT, started: Instant::now(), hidden: false, started_kick: 0, report_kick: 0, counted: Vec::new(), machine: None }
    }

    fn stuck(&self, now: Instant) -> bool {
        let since = self.busy_since.or(self.report.is_none().then_some(self.started));
        self.running && since.is_some_and(|t| now.duration_since(t) > self.timeout)
    }

    /// It has answered once (or never will: it is stuck).
    fn settled(&self, now: Instant) -> bool {
        self.report.is_some() || self.stuck(now)
    }
}

/// What the service keeps for one group of providers.
struct GroupState {
    interest: usize,
    /// Bumped at every start and stop of the group: its workers of another
    /// run exit.
    run: u64,
    interval_ms: u64,
    /// Bumped by "Refresh": the group's workers read once more.
    kick: u64,
}

struct State {
    groups: [GroupState; 2],
    /// One per factory, in order; the ones of a group nobody asks for idle.
    slots: Vec<Slot>,
    frame: Option<Arc<Frame>>,
    /// Per slot: it showed a problem in `frame` (so a newly stuck one is
    /// noticed).
    shown: Vec<bool>,
    /// Never reset, so frames of a later run are newer.
    seq: u64,
    history: History,
    /// Min / Avg / Max of every frame published in this run; readers get
    /// the snapshot (copied on the next publish only while one is held).
    stats: Arc<Stats>,
}

impl State {
    fn wanted(&self, group: ProviderGroup) -> bool {
        self.groups[group.index()].interest > 0
    }

    /// Every running provider of `groups` has answered (or is stuck).
    fn settled(&self, groups: &[ProviderGroup], now: Instant) -> bool {
        self.slots.iter().filter(|s| s.running && groups.contains(&s.group)).all(|s| s.settled(now))
    }
}

struct Shared {
    factories: Vec<(ProviderGroup, Factory)>,
    state: Mutex<State>,
    wake: Condvar,
    threads: [AtomicUsize; 2],
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The shared sensor service (cheap to clone: one service per app, reached
/// through `AddonContext::sensors`).
#[derive(Clone)]
pub struct SensorService(Arc<Shared>);

impl SensorService {
    #[cfg(test)]
    /// A service over these providers, all of the [`ProviderGroup::Hardware`]
    /// group; nothing runs until someone asks.
    pub fn new(factories: Vec<Factory>) -> Self {
        Self::grouped(factories.into_iter().map(|f| (ProviderGroup::Hardware, f)).collect())
    }

    /// A service over providers in groups; nothing runs until someone asks.
    pub fn grouped(factories: Vec<(ProviderGroup, Factory)>) -> Self {
        let group = || GroupState { interest: 0, run: 0, interval_ms: 1000, kick: 0 };
        let slots = factories.iter().map(|(g, _)| Slot::idle(*g)).collect();
        let state = State { groups: [group(), group()], slots, frame: None, shown: Vec::new(), seq: 0, history: History::default(), stats: Arc::default() };
        SensorService(Arc::new(Shared { factories, state: Mutex::new(state), wake: Condvar::new(), threads: [AtomicUsize::new(0), AtomicUsize::new(0)] }))
    }

    /// Asks for every sensor: the groups run while at least one [`Interest`]
    /// in them is alive.
    pub fn interest(&self) -> Interest {
        self.ask(EVERYTHING)
    }

    /// Asks for the sensors of one group only.
    pub fn interest_in(&self, group: ProviderGroup) -> Interest {
        self.ask(match group {
            ProviderGroup::Counters => COUNTERS_ONLY,
            ProviderGroup::Hardware => HARDWARE_ONLY,
        })
    }

    fn ask(&self, scope: &'static [ProviderGroup]) -> Interest {
        let mut st = self.0.lock();
        for &group in scope {
            start_group(&self.0, &mut st, group);
        }
        Interest { shared: self.0.clone(), scope }
    }

    /// Worker threads of one group alive now.
    #[cfg_attr(not(test), allow(dead_code))] // contract tests
    pub fn threads_in(&self, group: ProviderGroup) -> usize {
        self.0.threads[group.index()].load(Ordering::SeqCst)
    }

    /// Worker threads alive now (0 while nobody asks, once old reads end).
    #[cfg_attr(not(test), allow(dead_code))] // contract tests
    pub fn threads(&self) -> usize {
        ProviderGroup::ALL.iter().map(|g| self.threads_in(*g)).sum()
    }
}

/// The first interest in a group starts its workers.
fn start_group(shared: &Arc<Shared>, st: &mut State, group: ProviderGroup) {
    let gs = &mut st.groups[group.index()];
    gs.interest += 1;
    if gs.interest > 1 {
        return;
    }
    gs.run += 1;
    let born = gs.run;
    let now = Instant::now();
    if group == ProviderGroup::Hardware {
        st.stats = Arc::new(Stats::new(crate::platform::local_secs()));
    }
    for i in 0..shared.factories.len() {
        if shared.factories[i].0 != group {
            continue;
        }
        st.slots[i] = Slot { running: true, started: now, ..Slot::idle(group) };
        let shared = shared.clone();
        shared.threads[group.index()].fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            let _alive = Alive(&shared, group);
            work(&shared, born, i);
        });
    }
    if st.frame.is_some() {
        // The frame lists the sources of the running providers.
        publish(st, false);
    }
}

/// The last interest in a group ends its run at once, without waiting for
/// the reads in progress.
fn stop_group(shared: &Shared, st: &mut State, group: ProviderGroup) {
    let gs = &mut st.groups[group.index()];
    gs.interest -= 1;
    if gs.interest > 0 {
        return;
    }
    gs.run += 1;
    for slot in st.slots.iter_mut().filter(|s| s.group == group) {
        *slot = Slot::idle(group);
    }
    let window = st.history.window();
    if group == ProviderGroup::Hardware || !ProviderGroup::ALL.iter().any(|g| st.wanted(*g)) {
        st.history = History::new(window);
        st.stats = Arc::default();
    }
    st.frame = None;
    publish(st, false);
    shared.wake.notify_all();
}

/// Counts a worker thread while it lives.
struct Alive<'a>(&'a Shared, ProviderGroup);

impl Drop for Alive<'_> {
    fn drop(&mut self) {
        self.0.threads[self.1.index()].fetch_sub(1, Ordering::SeqCst);
    }
}

/// A worker: builds its provider, then reads it once at once and then at
/// every interval of its group (or Refresh), until its run ends.
fn work(shared: &Shared, born: u64, i: usize) {
    let group = shared.factories[i].0.index();
    let on_demand = shared.factories[i].0 == ProviderGroup::Counters;
    // A provider that panics (a crashing vendor library) fails alone.
    let built = catch_unwind(AssertUnwindSafe(|| {
        let mut provider = (shared.factories[i].1)();
        let available = provider.availability();
        (provider, available)
    }));
    let Ok((mut provider, available)) = built else {
        fail(shared, born, i);
        return;
    };
    {
        let mut st = shared.lock();
        if st.groups[group].run != born {
            return;
        }
        st.slots[i].name = provider.name();
        st.slots[i].timeout = provider.timeout();
        st.slots[i].hidden = !provider.listed();
        if let Err(why) = available {
            // Hardware this PC lacks (AMD's SDK on an Intel PC): no source
            // line, no rows.
            if !provider.for_this_pc() {
                st.slots[i].hidden = true;
                st.slots[i].report = Some(Vec::new());
                publish(&mut st, false);
                return;
            }
            st.slots[i].report = Some(provider.unavailable_readings(&why, Instant::now()));
            st.slots[i].problem = Some(why);
            publish(&mut st, false);
            return;
        }
    }
    let mut last_kick = shared.lock().groups[group].kick;
    let mut last_read: Option<Instant> = None;
    loop {
        let hardware_wanted;
        {
            let mut st = shared.lock();
            loop {
                if st.groups[group].run != born {
                    return;
                }
                if st.groups[group].kick != last_kick {
                    last_kick = st.groups[group].kick;
                    break;
                }
                let wait = match (last_read, st.groups[group].interval_ms) {
                    (None, _) => break,
                    // The counters keep no clock of their own: the Sampler
                    // asks for each read (see `Interest::set_interval_ms`).
                    (Some(_), _) if on_demand => Duration::from_secs(1),
                    (Some(_), 0) => Duration::from_secs(1),
                    (Some(t), ms) => match Duration::from_millis(ms).checked_sub(t.elapsed()) {
                        Some(left) if !left.is_zero() => left,
                        _ => break,
                    },
                };
                st = shared.wake.wait_timeout(st, wait).unwrap_or_else(|e| e.into_inner()).0;
            }
            st.slots[i].busy_since = Some(Instant::now());
            st.slots[i].started_kick = st.groups[group].kick;
            hardware_wanted = st.wanted(ProviderGroup::Hardware);
        }
        let started = Instant::now();
        let Ok((readings, counted)) = catch_unwind(AssertUnwindSafe(|| {
            provider.hardware_wanted(hardware_wanted);
            let readings = provider.read(started);
            (readings, provider.counted())
        })) else {
            fail(shared, born, i);
            return;
        };
        last_read = Some(started);
        let mut st = shared.lock();
        if st.groups[group].run != born {
            return;
        }
        if st.wanted(ProviderGroup::Hardware) {
            st.history.record(&readings);
        }
        let slot = &mut st.slots[i];
        slot.busy_since = None;
        slot.report = Some(readings);
        slot.counted = counted;
        slot.report_kick = slot.started_kick;
        let facts_known = slot.machine.is_some();
        publish(&mut st, false);
        drop(st);
        if facts_known {
            continue;
        }
        // The machine's facts are asked once the read is out, so a slow one
        // never holds up the first figures: they join the frame when read.
        let Ok(facts) = catch_unwind(AssertUnwindSafe(|| provider.machine())) else {
            fail(shared, born, i);
            return;
        };
        if let Some(facts) = facts {
            let mut st = shared.lock();
            if st.groups[group].run != born {
                return;
            }
            st.slots[i].machine = Some(facts);
            publish(&mut st, false);
        }
    }
}

/// Why a provider that panicked reads nothing more.
pub const FAILED: &str = "stopped with an error";
/// Why a provider stuck past its timeout shows no values.
pub const NOT_RESPONDING: &str = "not responding";

/// A provider panicked: it is dropped (its DLL unloaded) and its sensors
/// stay unavailable until the next run; the others go on.
fn fail(shared: &Shared, born: u64, i: usize) {
    let mut st = shared.lock();
    if st.groups[shared.factories[i].0.index()].run != born {
        return;
    }
    let slot = &mut st.slots[i];
    if slot.name.is_empty() {
        slot.name = "provider";
    }
    slot.busy_since = None;
    slot.problem = Some(FAILED.into());
    slot.report.get_or_insert_with(Vec::new);
    publish(&mut st, false);
}

impl Slot {
    /// Why its readings show no value now (unavailable, failed, stuck).
    fn why(&self, now: Instant) -> Option<String> {
        self.problem.clone().or_else(|| self.stuck(now).then(|| NOT_RESPONDING.to_string()))
    }

    /// Its last readings, greyed with the reason when it has a problem.
    fn readings(&self, now: Instant) -> Vec<Reading> {
        let mut readings = self.report.clone().unwrap_or_default();
        if let Some(why) = self.why(now) {
            for r in &mut readings {
                (r.value, r.words, r.unavailable) = (None, None, Some(why.clone()));
            }
        }
        readings
    }
}

impl Slot {
    /// What it counted, nothing while it shows a problem (a gap, not an old
    /// figure).
    fn counters(&self, now: Instant) -> &[CounterSet] {
        if self.why(now).is_some() { &[] } else { &self.counted }
    }
}

/// The counted sets of the running providers, one per key: the first
/// provider that answered a counter gives it.
fn merge_counters(st: &State, now: Instant) -> Vec<CounterSet> {
    let mut merged: Vec<CounterSet> = Vec::new();
    for set in st.slots.iter().filter(|s| s.running).flat_map(|s| s.counters(now)) {
        match merged.iter_mut().find(|m| m.key == set.key) {
            Some(m) if !m.answered() && set.answered() => *m = set.clone(),
            Some(_) => {}
            None => merged.push(set.clone()),
        }
    }
    merged
}

/// Rebuilds the frame of the running providers once a group of them has
/// answered (or is stuck); `force` builds it even for no provider at all.
fn publish(st: &mut State, force: bool) {
    let now = Instant::now();
    let running = |g: &ProviderGroup| st.wanted(*g) && st.slots.iter().any(|s| s.running && s.group == *g);
    let answered = ProviderGroup::ALL.iter().any(|g| running(g) && st.settled(&[*g], now));
    if st.frame.is_none() && !answered && !force {
        return;
    }
    st.seq += 1;
    let live = || st.slots.iter().filter(|s| s.running);
    let reports: Vec<Vec<Reading>> = live().map(|s| s.readings(now)).collect();
    let sources = live().filter(|s| !s.hidden).map(|s| SourceStatus { name: if s.name.is_empty() { "provider" } else { s.name }, problem: s.why(now) }).collect();
    let mut frame = Frame::build(st.seq, &reports, sources);
    frame.counters = merge_counters(st, now);
    frame.machine = st.slots.iter().filter(|s| s.running).find_map(|s| s.machine.clone());
    let frame = Arc::new(frame);
    st.shown = st.slots.iter().map(|s| s.running && s.why(now).is_some()).collect();
    if st.settled(&ProviderGroup::ALL, now) {
        Arc::make_mut(&mut st.stats).observe(&frame);
    }
    st.frame = Some(frame);
}

/// A provider got stuck since the frame was built (nobody else published
/// meanwhile), so the frame still shows its old values.
fn newly_stuck(st: &State) -> bool {
    let now = Instant::now();
    st.frame.is_some() && st.slots.iter().enumerate().any(|(i, s)| s.stuck(now) && !st.shown.get(i).copied().unwrap_or(false))
}

/// Someone looking at the sensors of some groups. Their providers run while
/// one is alive.
pub struct Interest {
    shared: Arc<Shared>,
    scope: &'static [ProviderGroup],
}

#[cfg(test)]
mod tests;

