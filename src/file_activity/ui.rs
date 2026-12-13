//! The File activity window itself: how it opens, takes in what the
//! trace's worker sends and draws its two lists and footer.

use super::*;

impl FileActivity {
    /// The window of `pid`. With `admin` the trace starts on a worker
    /// thread; without, the window says administrator rights are needed.
    pub fn open(pid: u32, procs: &[ProcRow], admin: bool) -> Self {
        if !admin {
            return Self::idle(pid, procs, Status::NeedsAdmin);
        }
        let mut w = Self::idle(pid, procs, Status::Starting);
        let (trace, feed, dropped) = Trace::start(pid);
        w.trace = Some(trace);
        w.feed = Some(feed);
        w.dropped = dropped;
        w
    }

    fn idle(pid: u32, procs: &[ProcRow], status: Status) -> Self {
        let name = procs.iter().find(|p| p.pid == pid).map_or_else(|| pid.to_string(), |p| format!("{} ({})", p.name, p.pid));
        FileActivity { pid, name, status, activity: Activity::default(), filter: String::new(), view: View::default(), trace: None, feed: None, dropped: Arc::default() }
    }

    /// A window fed by the test instead of a trace.
    #[cfg(test)]
    pub fn with_feed(pid: u32, procs: &[ProcRow]) -> (Self, Feed) {
        let (feed, rx, dropped) = Feed::new(FEED_CAP);
        let mut w = Self::idle(pid, procs, Status::Starting);
        w.feed = Some(rx);
        w.dropped = dropped;
        (w, feed)
    }

    /// Whether a trace session is held for this window.
    #[cfg(test)]
    pub fn tracing(&self) -> bool {
        self.trace.is_some()
    }

    /// Ends the trace (if any) and says it stopped.
    fn stopped(&mut self, status: Status) {
        self.trace = None;
        self.feed = None;
        self.status = status;
    }

    /// Takes in what the worker sent since the last frame.
    fn poll(&mut self) {
        self.activity.set_dropped(self.dropped.load(Ordering::Relaxed));
        for _ in 0..PER_FRAME {
            let Some(rx) = &self.feed else { return };
            match rx.try_recv() {
                Ok(TraceMsg::Started { since_ms }) => self.status = Status::Tracing { since_ms },
                Ok(TraceMsg::Event(e)) => self.activity.add(e),
                Ok(TraceMsg::Lost(n)) => self.activity.set_lost(n),
                Ok(TraceMsg::Stopped) => self.stopped(Status::Stopped),
                Ok(TraceMsg::Failed(code)) => self.stopped(Status::Failed(code)),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    let status = if matches!(self.status, Status::Starting | Status::Tracing { .. }) { Status::Stopped } else { self.status.clone() };
                    self.stopped(status);
                }
            }
        }
    }

    /// Draws the window; false once the user closed it. Its content width
    /// opens at `width` and a resize is written back to it (saved with the
    /// Processes table's settings). The trace stops when the process is
    /// gone from `procs`.
    pub fn show(&mut self, ctx: &egui::Context, procs: &[ProcRow], availability: Availability, width: &mut f32, actions: &mut Vec<Action>) -> bool {
        self.poll();
        let live = matches!(self.status, Status::Starting | Status::Tracing { .. });
        if live && !procs.is_empty() && !procs.iter().any(|p| p.pid == self.pid) {
            self.stopped(Status::Stopped);
        }
        if self.feed.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        let mut open = true;
        let mut drawn = None;
        egui::Window::new(format!("{} \u{b7} {}", tr(TITLE), self.name))
            .id(window_id(self.pid))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(*width)
            .default_height(700.0)
            .show(ctx, |ui| {
                drawn = Some(ui.max_rect().width());
                self.body(ui, availability, actions);
            });
        if let Some(w) = drawn {
            if (w - *width).abs() > 0.5 {
                *width = w;
            }
        }
        open
    }

    /// The window's content.
    fn body(&mut self, ui: &mut Ui, availability: Availability, actions: &mut Vec<Action>) {
        let t = theme::of_ui(ui);
        self.view.refresh(&self.activity, &self.filter);
        let shown = self.view.recent.len();
        let mut clear = false;
        ui.horizontal(|ui| {
            soft(ui, &t, &status_text(&self.status));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if outline_button(ui, tr("processes.fileActivity.copy"), shown > 0).clicked() {
                    ui.ctx().copy_text(self.activity.copy_text(&self.filter));
                    actions.push(Action::Say(tn("processes.fileActivity.copied", shown as u64, &[])));
                }
                clear = outline_button(ui, tr("processes.fileActivity.clear"), !self.activity.is_empty()).clicked();
            });
        });
        if self.status == Status::NeedsAdmin && availability.is_available(SystemFacility::Elevation) && admin_button(ui, tr(RESTART), false, true).clicked() {
            actions.push(Action::RestartAsAdministrator);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("processes.fileActivity.recent")).font(t.fonts.panel_heading.clone()).color(t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text(tr("processes.fileActivity.filter")).desired_width(220.0));
            });
        });
        let avail = ui.available_width();
        let recent_cols = [96.0, 76.0, 72.0, (avail - 96.0 - 76.0 - 72.0 - 3.0 * GAP).max(80.0)];
        cells(ui, &t, &recent_cols, &RECENT_TITLES.map(tr), &[Align::Min, Align::Min, Align::Max, Align::Min], true);
        if shown == 0 {
            soft(ui, &t, tr(if self.activity.has_recent() { NONE_MATCH } else { NONE_YET }));
        } else {
            let row_h = t.fonts.row.size + 6.0;
            egui::ScrollArea::vertical().id_salt("file-activity-recent").max_height(240.0).stick_to_bottom(true).auto_shrink([false, true]).show_rows(ui, row_h, shown, |ui, range| {
                for e in self.view.recent[range].iter().map(|&i| self.activity.recent_at(i)) {
                    let texts = [time_text(e.ms), e.op.label().to_string(), bytes_text(e), e.path.clone().unwrap_or_default()];
                    cells(ui, &t, &recent_cols, &texts.each_ref().map(String::as_str), &[Align::Min, Align::Min, Align::Max, Align::Min], false);
                }
            });
        }
        ui.add_space(10.0);
        ui.label(RichText::new(tr("processes.fileActivity.totals")).font(t.fonts.panel_heading.clone()).color(t.text));
        let total_cols = [(avail - 4.0 * 80.0 - 4.0 * GAP).max(120.0), 80.0, 80.0, 80.0, 80.0];
        let right = [Align::Min, Align::Max, Align::Max, Align::Max, Align::Max];
        cells(ui, &t, &total_cols, &TOTALS_TITLES.map(tr), &right, true);
        let row_h = t.fonts.row.size + 6.0;
        egui::ScrollArea::vertical().id_salt("file-activity-totals").max_height(200.0).auto_shrink([false, true]).show_rows(ui, row_h, self.view.totals.len(), |ui, range| {
            for f in self.view.totals[range].iter().map(|&i| self.activity.total_at(i)) {
                let f_ = Format::active();
                let texts = [f.path.clone(), f_.bytes(f.read), f_.bytes(f.written), f_.number(f.operations as f64, 0), clock_text(f.last_ms)];
                cells(ui, &t, &total_cols, &texts.each_ref().map(String::as_str), &right, false);
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            for (i, text) in self.activity.footer().iter().enumerate() {
                if i > 0 {
                    soft(ui, &t, "\u{b7}");
                }
                soft(ui, &t, text);
            }
        });
        soft(ui, &t, tr(NOTE));
        if clear {
            self.activity.clear();
        }
    }
}

/// Room between two cells of a row.
const GAP: f32 = 10.0;

/// One row of a list: each text in its column's width, cut to it, on the
/// left or the right; titles in the label colour.
fn cells(ui: &mut Ui, t: &Theme, widths: &[f32], texts: &[&str], aligns: &[Align], titles: bool) {
    let (font, color) = if titles { (t.fonts.label.clone(), t.label) } else { (t.fonts.row.clone(), t.text) };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        for ((w, text), align) in widths.iter().zip(texts).zip(aligns) {
            let layout = if *align == Align::Max { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center) };
            ui.allocate_ui_with_layout(vec2(*w, font.size + 4.0), layout, |ui| {
                ui.set_min_width(*w);
                ui.add(egui::Label::new(RichText::new(*text).font(font.clone()).color(color)).truncate());
            });
        }
    });
}

/// A line of quiet text.
fn soft(ui: &mut Ui, t: &Theme, text: &str) {
    ui.label(RichText::new(text).font(t.fonts.row.clone()).color(t.soft));
}
