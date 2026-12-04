//! Handle naming for the Windows process code: each handle's name is
//! asked off the caller's thread with a limit per handle, on helper threads
//! counted in one process-wide pool with caps, so a query that never answers
//! (a named pipe's) cannot hold up the rest. Pure std: also built for tests,
//! so every system runs its tests.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// What asking for one handle's name gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Named {
    Name(String),
    /// The handle has no name.
    Nameless,
    /// The ask did not answer in time (a named pipe can block it forever).
    Stuck,
}

/// After this many stuck asks in one [`name_each`] the rest are not asked:
/// each one leaves a thread blocked until Windows answers it.
const MAX_STUCK: usize = 8;
/// At most this many name helper threads live at once in the whole
/// process, stuck ones included, however many reads run or ran.
const MAX_HELPERS: usize = 16;

/// A count of live name helper threads with a cap: a helper takes a slot
/// before it starts and gives it back when its thread ends, so threads
/// left blocked by stuck asks cannot pile up across calls.
pub struct Helpers {
    live: AtomicUsize,
    cap: usize,
}

impl Helpers {
    pub const fn new(cap: usize) -> Self {
        Helpers { live: AtomicUsize::new(0), cap }
    }

    /// How many helper threads are alive now.
    #[cfg(test)]
    pub fn live(&self) -> usize {
        self.live.load(Ordering::SeqCst)
    }

    /// Takes a slot; false when all are taken.
    fn reserve(&self) -> bool {
        self.live.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| (n < self.cap).then_some(n + 1)).is_ok()
    }
}

/// A taken slot of [`Helpers`], given back when dropped (when its helper
/// thread ends, or at once when the thread could not start).
struct Slot(&'static Helpers);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.live.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The process-wide helper slots behind [`name_each`].
static HELPERS: Helpers = Helpers::new(MAX_HELPERS);

/// How [`name_each`] asks an item's name.
pub type NameQuery<T> = std::sync::Arc<dyn Fn(&T) -> Option<String> + Send + Sync>;

/// Asks `query` for each item's name on a helper thread, waiting at most
/// `each` per item, and gives the answers in the items' order. An item
/// whose ask does not answer in time is `Stuck`; its thread is left to
/// finish on its own (it drops the item then) and a new one asks the rest,
/// while the process has fewer than `MAX_HELPERS` helpers alive. So a
/// handle that blocks the name query cannot block the caller.
pub fn name_each<T: Send + 'static>(items: Vec<T>, query: NameQuery<T>, each: Duration) -> Vec<Named> {
    name_each_in(&HELPERS, items, query, each)
}

/// [`name_each`] with its helper threads counted in `helpers`.
fn name_each_in<T: Send + 'static>(helpers: &'static Helpers, items: Vec<T>, query: NameQuery<T>, each: Duration) -> Vec<Named> {
    use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
    let spawn = |query: NameQuery<T>| -> Option<(Sender<T>, std::sync::mpsc::Receiver<Option<String>>)> {
        if !helpers.reserve() {
            return None;
        }
        let slot = Slot(helpers);
        let (jobs, job_rx) = channel::<T>();
        let (answers, rx) = channel();
        std::thread::Builder::new()
            .name("handle-names".into())
            .spawn(move || {
                let _slot = slot;
                for item in job_rx {
                    if answers.send(query(&item)).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some((jobs, rx))
    };
    let mut out = Vec::with_capacity(items.len());
    let mut stuck = 0;
    let mut helper = spawn(query.clone());
    for item in items {
        let Some((jobs, answers)) = helper.as_ref() else {
            out.push(Named::Stuck);
            continue;
        };
        if jobs.send(item).is_err() {
            out.push(Named::Stuck);
            continue;
        }
        match answers.recv_timeout(each) {
            Ok(Some(name)) if !name.is_empty() => out.push(Named::Name(name)),
            Ok(_) => out.push(Named::Nameless),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                out.push(Named::Stuck);
                stuck += 1;
                // The helper is blocked: leave it, ask the rest on a new one.
                helper = if stuck < MAX_STUCK { spawn(query.clone()) } else { None };
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_query_that_never_answers_cannot_hold_up_the_rest() {
        // Item 1 blocks forever, as a named pipe's name query can.
        let query: NameQuery<u32> = std::sync::Arc::new(|i: &u32| match i {
            1 => loop {
                std::thread::park();
            },
            3 => None,
            i => Some(format!("name {i}")),
        });
        let start = std::time::Instant::now();
        // A time limit well above what a loaded PC needs to answer the quick ones.
        let names = name_each(vec![0, 1, 2, 3], query, Duration::from_millis(1500));
        assert!(start.elapsed() < Duration::from_secs(20), "took {:?}", start.elapsed());
        assert_eq!(names, [Named::Name("name 0".into()), Named::Stuck, Named::Name("name 2".into()), Named::Nameless]);
    }

    #[test]
    fn stuck_name_queries_keep_the_live_helpers_under_one_cap_across_calls() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, RwLock};
        static TEST_HELPERS: Helpers = Helpers::new(6);
        let gate = Arc::new(RwLock::new(()));
        let shut = gate.write().unwrap();
        let blocked = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let query: NameQuery<u32> = {
            let (gate, blocked, peak) = (gate.clone(), blocked.clone(), peak.clone());
            Arc::new(move |_: &u32| {
                peak.fetch_max(blocked.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                drop(gate.read());
                blocked.fetch_sub(1, Ordering::SeqCst);
                None
            })
        };
        for _ in 0..5 {
            let names = name_each_in(&TEST_HELPERS, (0..20).collect(), query.clone(), Duration::from_millis(1));
            assert!(names.iter().all(|n| *n == Named::Stuck), "{names:?}");
            assert!(TEST_HELPERS.live() <= 6, "{} helpers alive", TEST_HELPERS.live());
        }
        assert!(peak.load(Ordering::SeqCst) <= 6, "{} asks blocked at once", peak.load(Ordering::SeqCst));
        drop(shut);
        let start = std::time::Instant::now();
        while TEST_HELPERS.live() > 0 && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(TEST_HELPERS.live(), 0, "every released helper ended");
    }
}
