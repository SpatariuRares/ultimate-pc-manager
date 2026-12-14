//! What an [`Interest`] does: the frames, histories and statistics it
//! reads, the speed and Refresh it asks for, and the groups it stops when
//! dropped.

use super::*;

impl Interest {
    /// The latest frame; `None` until every provider of this interest's
    /// groups answered once ("Waiting for all sensors to report...").
    pub fn latest(&self) -> Option<Arc<Frame>> {
        let mut st = self.shared.lock();
        self.frame(&mut st, |st, now| st.settled(self.scope, now))
    }

    /// The latest frame once every provider of this interest's groups has
    /// read after the Refresh `ticket` asked for (or cannot: it has a
    /// problem or is stuck); `None` until then.
    pub fn latest_after(&self, ticket: &Ticket) -> Option<Arc<Frame>> {
        let mut st = self.shared.lock();
        self.frame(&mut st, |st, now| {
            st.slots.iter().filter(|s| s.running && self.scope.contains(&s.group)).all(|s| s.problem.is_some() || s.stuck(now) || (s.report.is_some() && s.report_kick >= ticket.0[s.group.index()]))
        })
    }

    fn frame(&self, st: &mut State, ready: impl Fn(&State, Instant) -> bool) -> Option<Arc<Frame>> {
        if st.frame.is_none() || newly_stuck(st) {
            publish(st, false);
        }
        if !ready(st, Instant::now()) {
            return None;
        }
        if st.frame.is_none() {
            publish(st, true);
        }
        st.frame.clone()
    }

    /// The values of a metric over the history window, oldest first.
    #[cfg_attr(not(test), allow(dead_code))] // contract tests
    pub fn history(&self, id: &str) -> Vec<f64> {
        self.shared.lock().history.values(id)
    }

    /// The values of a metric spread by time over `slots` graph points
    /// covering the window (see [`History::graph`]).
    pub fn history_graph(&self, id: &str, slots: usize) -> Vec<f64> {
        self.shared.lock().history.graph(id, slots)
    }

    /// The time the graph of a metric shows ("Last minute",
    /// "Last 40 seconds" while it fills).
    pub fn history_caption(&self, id: &str) -> String {
        self.shared.lock().history.caption(id)
    }

    /// The time every metric's history covers, shared by every interest
    /// ([`DEFAULT_WINDOW`] until set).
    pub fn set_history_window(&self, window: Duration) {
        self.shared.lock().history.set_window(window);
    }

    /// The statistics of this run (shared by every interest): Min / Avg /
    /// Max of every read published since the epoch. A snapshot, cheap to
    /// take at every draw.
    pub fn stats(&self) -> Arc<Stats> {
        self.shared.lock().stats.clone()
    }

    /// "Reset statistics": a new epoch, now, for every interest.
    pub fn reset_stats(&self) {
        Arc::make_mut(&mut self.shared.lock().stats).reset(crate::platform::local_secs());
    }

    /// How often the hardware is read (an add-on's or a page's interval);
    /// 0 = Paused (no reads but on Refresh). It is the interval of the
    /// [`ProviderGroup::Hardware`] group when this interest asks for it (the
    /// last one to set it wins). The counters have no interval: the Sampler
    /// reads them once per tick, at the app's update speed
    /// ([`Interest::read_now`]), whatever any add-on asks.
    pub fn set_interval_ms(&self, ms: u64) {
        let mut st = self.shared.lock();
        let mut changed = false;
        for g in self.scope.iter().filter(|g| **g == ProviderGroup::Hardware) {
            let gs = &mut st.groups[g.index()];
            changed |= gs.interval_ms != ms;
            gs.interval_ms = ms;
        }
        if changed {
            self.shared.wake.notify_all();
        }
    }

    /// Reads every provider of this interest's groups once more, now
    /// (Refresh). The ticket says when to look for the result with
    /// [`Interest::latest_after`].
    pub fn read_now(&self) -> Ticket {
        let mut ticket = Ticket::default();
        {
            let mut st = self.shared.lock();
            for g in self.scope {
                let gs = &mut st.groups[g.index()];
                gs.kick += 1;
                ticket.0[g.index()] = gs.kick;
            }
        }
        self.shared.wake.notify_all();
        ticket
    }
}

impl Drop for Interest {
    fn drop(&mut self) {
        let mut st = self.shared.lock();
        for &group in self.scope {
            stop_group(&self.shared, &mut st, group);
        }
    }
}
