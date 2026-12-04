//! Jobs: how an add-on runs work in the background and publishes its
//! results. The add-on's life counter ([`Generation`]), the error of a
//! program ended because its add-on was turned off ([`STOPPED`]), the lock
//! of a page state shared with background work ([`lock_state`]), a
//! background job's handle to that state ([`Job`]) and how waiting for a
//! started program ended ([`Waited`]).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// An add-on's life counter. Its `stop()` bumps it; background work
/// started under an older value is stale: it stops early and must not
/// publish its results (compare under the same lock that guards them).
#[derive(Clone, Default)]
pub struct Generation(Arc<AtomicU64>);

impl Generation {
    /// The value now; work started under it compares against it later.
    pub fn current(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }

    /// Makes every work started so far stale.
    pub fn bump(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// The error of a program ended because its add-on was turned off.
#[cfg(any(windows, test))]
pub const STOPPED: &str = "Stopped.";

/// Locks a page state shared with background work. A thread that panicked
/// while holding it leaves the state usable (the poison is cleared).
pub fn lock_state<S>(state: &Mutex<S>) -> MutexGuard<'_, S> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

/// A background job's handle to the page state `S` it fills. It was born
/// under one [`Generation`]; once that moves on (the user stopped it or
/// the add-on was turned off) the job is cancelled and publishes nothing.
pub struct Job<S> {
    pub(super) state: Arc<Mutex<S>>,
    pub(super) generation: Generation,
    born: u64,
}

impl<S> Clone for Job<S> {
    fn clone(&self) -> Self {
        Job { state: self.state.clone(), generation: self.generation.clone(), born: self.born }
    }
}

impl<S> Job<S> {
    /// A job born now, under the generation's current value.
    pub fn new(state: &Arc<Mutex<S>>, generation: &Generation) -> Self {
        Job { state: state.clone(), generation: generation.clone(), born: generation.current() }
    }

    /// The generation moved on since this job started: stop working.
    pub fn cancelled(&self) -> bool {
        self.generation.current() != self.born
    }

    /// Changes the page state, unless the job was cancelled meanwhile
    /// (checked under the state's lock, so nothing lands after a cancel
    /// made under that lock).
    pub fn publish(&self, f: impl FnOnce(&mut S)) {
        let mut s = lock_state(&self.state);
        if !self.cancelled() {
            f(&mut s);
        }
    }
}

/// How waiting for a started program ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Waited {
    /// It ended, with the exit code of the program started (`None` when
    /// Windows gave no process to read it from).
    Finished(Option<i32>),
    Stopped,
    TimedOut,
}
