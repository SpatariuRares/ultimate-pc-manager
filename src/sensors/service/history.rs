//! The history of each metric over a fixed time window, and the caption
//! its graph shows.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use super::DEFAULT_WINDOW;
use crate::sensors::model::Reading;

/// Timestamped values per metric over a fixed time window (pure): points
/// older than the window (measured from the newest point) are dropped, so
/// the time covered does not depend on the update speed.
#[derive(Clone, Debug)]
pub struct History {
    window: Duration,
    by_id: HashMap<String, Series>,
}

/// One metric's points, oldest first.
#[derive(Clone, Debug, Default)]
struct Series {
    points: VecDeque<(Instant, f64)>,
    /// A point fell out of the window: the points cover all of it.
    full: bool,
}

impl Series {
    /// Drops the points older than `window` before the newest.
    fn trim(&mut self, window: Duration) {
        let Some(&(newest, _)) = self.points.back() else { return };
        while self.points.front().is_some_and(|&(at, _)| newest.duration_since(at) > window) {
            self.points.pop_front();
            self.full = true;
        }
    }

    fn span(&self) -> Duration {
        match (self.points.front(), self.points.back()) {
            (Some(&(first, _)), Some(&(last, _))) => last.duration_since(first),
            _ => Duration::ZERO,
        }
    }
}

impl Default for History {
    fn default() -> Self {
        History::new(DEFAULT_WINDOW)
    }
}

impl History {
    /// An empty history covering `window`.
    pub fn new(window: Duration) -> Self {
        History { window, by_id: HashMap::new() }
    }

    /// The time it covers.
    pub fn window(&self) -> Duration {
        self.window
    }

    /// Covers `window` from now on (a shorter one drops the older points).
    pub fn set_window(&mut self, window: Duration) {
        if window < self.window {
            for series in self.by_id.values_mut() {
                series.trim(window);
            }
        } else if window > self.window {
            for series in self.by_id.values_mut() {
                series.full = false;
            }
        }
        self.window = window;
    }

    /// Adds the finite values of these readings at their read instant. A
    /// reading not newer than the metric's last point is ignored, so the
    /// readings of a frame shown again are counted once.
    pub fn record<'a>(&mut self, readings: impl IntoIterator<Item = &'a Reading>) {
        for r in readings {
            let Some(v) = r.value.filter(|v| v.is_finite()) else { continue };
            let series = self.by_id.entry(r.id.clone()).or_default();
            if series.points.back().is_some_and(|&(at, _)| r.at <= at) {
                continue;
            }
            series.points.push_back((r.at, v));
            series.trim(self.window);
        }
    }

    /// The values of a metric within the window, oldest first.
    #[cfg_attr(not(test), allow(dead_code))] // contract tests
    pub fn values(&self, id: &str) -> Vec<f64> {
        self.by_id.get(id).map(|s| s.points.iter().map(|&(_, v)| v).collect()).unwrap_or_default()
    }

    /// The values of a metric spread by time over a graph of `slots`
    /// points covering the window (linear between the points read). A
    /// window still filling covers only its share of the slots, ending at
    /// the newest point; nothing is returned with no point.
    pub fn graph(&self, id: &str, slots: usize) -> Vec<f64> {
        let Some(series) = self.by_id.get(id).filter(|s| !s.points.is_empty()) else { return Vec::new() };
        let newest = series.points[series.points.len() - 1];
        if slots < 2 || self.window.is_zero() {
            return vec![newest.1];
        }
        let step = self.window.as_secs_f64() / (slots - 1) as f64;
        let covered = if series.full { self.window } else { series.span().min(self.window) };
        let n = ((covered.as_secs_f64() / step).round() as usize + 1).min(slots);
        let mut out = Vec::with_capacity(n);
        let mut next = 0; // the first point not before the slot's instant
        for k in 0..n {
            let back = Duration::from_secs_f64(step * (n - 1 - k) as f64);
            let t = newest.0.checked_sub(back).unwrap_or(newest.0);
            while next < series.points.len() && series.points[next].0 < t {
                next += 1;
            }
            let before = next.checked_sub(1).map(|i| series.points[i]);
            let v = match (before, series.points.get(next)) {
                (Some((a, va)), Some(&(b, vb))) => {
                    let f = t.duration_since(a).as_secs_f64() / b.duration_since(a).as_secs_f64();
                    va + (vb - va) * f
                }
                (None, Some(&(_, v))) | (Some((_, v)), None) => v,
                (None, None) => newest.1,
            };
            out.push(v);
        }
        out
    }

    /// The time the graph of a metric shows: the window once it is full
    /// (or before anything was read), the real span of the points while
    /// it fills ("Last 40 seconds").
    pub fn caption(&self, id: &str) -> String {
        let filling = self.by_id.get(id).filter(|s| !s.points.is_empty() && !s.full).map(Series::span);
        caption_for(filling.unwrap_or(self.window).min(self.window))
    }
}

/// "Last minute", "Last 2 minutes", "Last 40 seconds", "Last second".
fn caption_for(shown: Duration) -> String {
    let secs = (shown.as_secs_f64().round() as u64).max(1);
    match secs {
        1 => "Last second".into(),
        60 => "Last minute".into(),
        s if s % 60 == 0 => format!("Last {} minutes", s / 60),
        s => format!("Last {s} seconds"),
    }
}
