//! The page's drawing: the status band, the KPI tiles, the tree box and the side panel.

use super::*;

/// The tree's minimum width; narrower, it scrolls sideways in its box.
const TREE_MIN_WIDTH: f32 = 732.0;

/// Width of the status band's right-hand column (its buttons and the
/// clock scale).
const BAND_ACTIONS: f32 = 280.0;

impl PowerFreq {
    /// The status band (Design A): a dot (amber while AMD's add-on or
    /// administrator would unlock sensors), the sentence, the details
    /// under it and why sensors are locked; on the right, the buttons that
    /// unlock them and the clock against the base. Returns the button
    /// clicked.
    pub(super) fn status_band(&self, ui: &mut Ui, now: Option<(&Frame, &Status)>, accent: Color32) -> Option<notice::Offer> {
        let t = theme::of_ui(ui);
        let Some((frame, top)) = now else {
            StatusBand::new(Mark::Busy, tr(WAITING)).actions_width(0.0).show(ui, |_, _| {});
            return None;
        };
        let admin = self.context.as_ref().is_some_and(|c| c.is_admin());
        let mut lines = notice::notice(frame, admin).map(|n| n.lines()).unwrap_or_default();
        // A system that cannot restart elevated offers no restart.
        lines.retain(|(offer, _)| *offer != notice::Offer::Restart || self.availability().is_available(SystemFacility::Elevation));
        let mark = Mark::Dot(if lines.is_empty() { t.green } else { t.amber });
        let sub = top.details.join("  ·  ");
        let mut clicked = None;
        StatusBand::new(mark, &top.band).sub(&sub).actions_width(BAND_ACTIONS).show(ui, |ui, area| match area {
            BandArea::Body if !lines.is_empty() => {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
                ui.painter().rect_filled(r, egui::CornerRadius::ZERO, t.line);
                for (_, text) in &lines {
                    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(t.warm_note_text)).wrap());
                }
            }
            BandArea::Actions => {
                ui.spacing_mut().item_spacing.y = 6.0;
                for (offer, _) in &lines {
                    let button = match offer {
                        notice::Offer::GetAddon => primary_button(ui, tr("powerFreq.band.getAmdAddon"), true),
                        notice::Offer::Restart => admin_button(ui, tr("powerFreq.band.restartAsAdmin"), false, true),
                    };
                    if button.clicked() {
                        clicked = Some(*offer);
                    }
                }
                ui.vertical(|ui| self.clock_scale(ui, frame, BAND_ACTIONS, accent));
            }
            _ => {}
        });
        clicked
    }

    /// Core Average on a 0 to 6 GHz track (wider if it ran faster), with a
    /// tick at the base clock.
    fn clock_scale(&self, ui: &mut Ui, frame: &Frame, width: f32, accent: Color32) {
        let value = |id: &str| frame.reading(id).and_then(|r| r.value);
        let Some(avg) = value(CORE_AVERAGE) else { return };
        let base = value(BASE_HZ);
        let seen = self.stats.min_max(CORE_AVERAGE).map_or(avg, |(_, hi)| hi);
        let top = (seen.max(avg) / 1e9).ceil().max(6.0) * 1e9;
        let sub = theme::of_ui(ui).label;
        let small = |t: String| RichText::new(t).size(11.5).color(sub);
        ui.set_max_width(width);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            ui.label(small(tr("powerFreq.tiles.coreAverage").into()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(small(tf("powerFreq.band.maxSeen", &[("clock", &Unit::Hz.format(seen))]))));
        });
        meter_with_tick(ui, width, (avg / top) as f32, base.map(|b| (b / top) as f32), accent);
        ui.horizontal(|ui| {
            ui.label(small("0 GHz".into()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(small(Unit::Hz.format(top)));
                if let Some(b) = base {
                    ui.add_space((width / 2.0 - 110.0).max(4.0));
                    ui.label(small(tf("powerFreq.band.tick", &[("clock", &Unit::Hz.format(b))])));
                }
            });
        });
    }

    /// "Record with Flight Recorder" (off with the reason when Flight
    /// Recorder is off or locked), or "Recording…" with Stop while it
    /// records; pressed, it asks the app through the add-on host.
    pub(super) fn record_row(&mut self, ui: &mut Ui, page: &mut PageContext) {
        let sub = page.sub_text();
        self.recording = page.recording; // what the host says Flight Recorder can do now
        ui.horizontal(|ui| {
            let pressed = match record_action(self.recording) {
                RecordAction::Record(reason) => {
                    let button = outline_button(ui, tr(RECORD_WITH_FLIGHT_RECORDER), reason.is_none());
                    let pressed = button.on_disabled_hover_text(reason.unwrap_or_default()).clicked();
                    if let Some(why) = reason {
                        ui.label(RichText::new(why).size(12.0).color(sub));
                    }
                    pressed
                }
                RecordAction::Recording => {
                    ui.label(RichText::new(tr(RECORDING_NOW)).strong());
                    outline_button(ui, tr("powerFreq.record.stop"), true).on_hover_text(tr("powerFreq.record.stopHint")).clicked()
                }
            };
            if pressed {
                page.actions.extend(self.record_request());
            }
        });
    }

    /// Does what a status band button offers: AMD's add-on page, or a
    /// restart as administrator.
    pub(super) fn take_offer(&mut self, ui: &mut Ui, offer: notice::Offer, page: &mut PageContext) {
        let result = match offer {
            notice::Offer::GetAddon => self.get_amd_addon(),
            notice::Offer::Restart => {
                let r = self.restart_as_administrator();
                if r.is_ok() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
                r
            }
        };
        if let Err(e) = result {
            page.actions.push(Action::Say(e));
        }
    }

    /// The four KPI tiles in a row (two rows of two when narrow).
    pub(super) fn tiles(&self, ui: &mut Ui, frame: &Frame, top: &Status, width: f32) {
        let notes = tile_notes(frame, &self.stats);
        let cols = if width >= 640.0 { 4 } else { 2 };
        let gap = 10.0;
        let tile_w = (width - gap * (cols - 1) as f32) / cols as f32;
        let tiles: Vec<_> = top.tiles.iter().zip(&top.missing).zip(&notes).collect();
        for chunk in tiles.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (((label, value), missing), note) in chunk {
                    kpi_tile(ui, tile_w, label, value, note.as_deref().filter(|_| !**missing), **missing);
                }
            });
        }
    }

    /// Find, Expand all / Collapse all, then the tree in its box.
    pub(super) fn tree_box(&mut self, ui: &mut Ui, rows: Option<&[Row]>, frame: Option<&Frame>, width: f32, user: &theme::Theme) {
        let t = theme::of_ui(ui);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.horizontal(|ui| {
            search_field(ui, &mut self.view.find, tr("powerFreq.tree.find"), (width - 260.0).clamp(160.0, 320.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if outline_button(ui, tr("powerFreq.tree.resetStatistics"), frame.is_some()).on_hover_text(tr("powerFreq.tree.resetStatisticsHint")).clicked() {
                    self.reset_statistics();
                }
                if frame.is_some() {
                    ui.label(RichText::new(tf("powerFreq.tree.statistics", &[("since", &self.stats.since_text())])).size(12.0).color(t.label));
                }
                if outline_button(ui, tr("powerFreq.tree.collapseAll"), true).clicked() {
                    if let Some(f) = frame {
                        self.view.collapse_all(f);
                    }
                }
                if outline_button(ui, tr("powerFreq.tree.expandAll"), true).clicked() {
                    self.view.expand_all();
                }
            });
        });
        let mut picked = None;
        egui::Frame::new().stroke(egui::Stroke::new(1.0, t.line)).corner_radius(egui::CornerRadius::same(6)).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
            let inner = width - 10.0;
            ui.set_width(inner);
            if inner >= TREE_MIN_WIDTH {
                picked = self.tree_rows(ui, rows, inner, user);
            } else {
                egui::ScrollArea::horizontal().id_salt("power_tree").show(ui, |ui| picked = self.tree_rows(ui, rows, TREE_MIN_WIDTH, user));
            }
        });
        match picked {
            Some(Pick::Toggle(key)) => self.view.toggle(&key),
            Some(Pick::Select(id)) => self.select(&id),
            None => {}
        }
    }

    /// The header and rows of the tree, `width` wide, in `user`'s graph
    /// colours; what was clicked.
    pub(super) fn tree_rows(&self, ui: &mut Ui, rows: Option<&[Row]>, width: f32, user: &theme::Theme) -> Option<Pick> {
        ui.spacing_mut().item_spacing.y = 0.0;
        tree_header(ui, width, [tr("powerFreq.tree.sensor"), tr("powerFreq.tree.value"), tr("powerFreq.tree.min"), tr("powerFreq.tree.avg"), tr("powerFreq.tree.max")]);
        let t = theme::of_ui(ui);
        let Some(rows) = rows else {
            ui.add_space(24.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.add(egui::Spinner::new().size(14.0));
                ui.label(RichText::new(tr(WAITING)).color(t.label));
            });
            ui.add_space(24.0);
            return None;
        };
        let mut picked = None;
        let mut dot_color = hue(Hue::Grey, user);
        let alerted = self.alerted_ids();
        let stale = stale_suffix();
        for r in rows {
            let stale_free = r.value.strip_suffix(stale.as_str()).filter(|_| r.stale).unwrap_or(&r.value);
            let mut row = TreeRow {
                depth: r.depth,
                lead: RowLead::Dot(dot_color),
                name: &r.sensor,
                strong: false,
                grey: r.unavailable,
                note: "",
                value: stale_free,
                missing: r.unavailable,
                stale: r.stale,
                min: &r.min,
                avg: &r.avg,
                max: &r.max,
                selected: !r.id.is_empty() && r.id == self.selected(),
            };
            let open = r.expanded.unwrap_or(false);
            if let Some(g) = r.group {
                let (icon, h) = group_look(g);
                dot_color = hue(h, user);
                row.lead = RowLead::Caret { open, icon: Some(icon) };
            } else if let Some(kind) = r.kind {
                row.strong = !r.empty;
                row.lead = if r.empty { RowLead::Icon(device_glyph(kind)) } else { RowLead::Caret { open, icon: Some(device_glyph(kind)) } };
                if !r.empty {
                    (row.note, row.value) = (&r.value, "");
                }
            }
            let alert = r.expanded.is_none() && alerted.contains(&r.id);
            if alert {
                (row.note, row.lead) = (tr("powerFreq.tree.alert"), RowLead::Dot(t.red));
            }
            let response = tree_row(ui, &row, width);
            if alert {
                ui.painter().rect_filled(response.rect, 0.0, t.red.gamma_multiply(0.12));
            }
            if response.clicked() {
                picked = match (&r.expanded, r.empty) {
                    (Some(_), false) => Some(Pick::Toggle(r.key.clone())),
                    (None, _) => Some(Pick::Select(r.id.clone())),
                    _ => None,
                };
            }
        }
        let finding = self.view.find.trim();
        if !finding.is_empty() && rows.iter().all(|r| r.expanded.is_some()) {
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(RichText::new(tf("powerFreq.tree.noMatch", &[("query", &finding)])).color(t.label));
            });
            ui.add_space(12.0);
        }
        picked
    }
}

/// A click in the tree.
pub(super) enum Pick {
    Toggle(String),
    Select(String),
}

impl PowerFreq {
    /// "Manual SMART Probe" on a disk: the warning and question first,
    /// unless the user already agreed (saved in Settings).
    fn smart_probe_action(&mut self, ui: &mut Ui, page: &mut PageContext) {
        let t = theme::of_ui(ui);
        let mut probe = false;
        egui::Frame::new()
            .stroke(egui::Stroke::new(1.0, t.line))
            .corner_radius(egui::CornerRadius::same(6))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.label(RichText::new(tr("powerFreq.probe.title")).font(egui::FontId::new(13.0, theme::semibold())).color(t.text));
                if self.probe_asking {
                    ui.label(RichText::new(tr(SMART_PROBE_WARNING)).size(12.5).color(t.label));
                    ui.label(RichText::new(tr(SMART_PROBE_QUESTION)).size(12.5).color(t.text));
                    ui.horizontal(|ui| {
                        probe = outline_button(ui, tr("powerFreq.probe.probe"), true).clicked();
                        if probe || outline_button(ui, tr("powerFreq.probe.cancel"), true).clicked() {
                            self.probe_asking = false;
                        }
                    });
                } else if outline_button(ui, tr("powerFreq.probe.title"), true).clicked() {
                    probe = self.prefs.smart_probe;
                    self.probe_asking = !probe;
                }
            });
        if probe {
            // Probed in place where the system asks for the password itself;
            // elsewhere a copy restarts elevated.
            let elevated = words::SMART_PROBE_IN_PLACE || self.context.as_ref().is_some_and(|c| c.is_admin());
            match self.manual_smart_probe() {
                Ok(()) if !elevated => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                Ok(()) => {}
                Err(e) => page.actions.push(Action::Say(e)),
            }
        }
    }

    /// The side panel (Design A): selected sensor, Sources on this PC,
    /// EcoQoS note.
    pub(super) fn side_panel(&mut self, ui: &mut Ui, frame: Option<&Frame>, page: &mut PageContext) {
        let t = theme::of_ui(ui);
        let value_ink = page.settings.theme().graphs.value;
        egui::Frame::new().fill(t.panel).stroke(egui::Stroke::new(1.0, t.line)).corner_radius(egui::CornerRadius::same(6)).inner_margin(egui::Margin::same(20)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 12.0;
            let Some(frame) = frame else {
                ui.label(RichText::new(tr(WAITING)).color(t.label));
                return;
            };
            match panel::Detail::of(frame, &self.stats, self.view.fahrenheit, self.selected()) {
                None => {
                    ui.add(egui::Label::new(RichText::new(crate::i18n::t(crate::widgets::parts::EMPTY_DETAIL)).color(t.label)).wrap());
                }
                Some(d) => {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        ui.add(egui::Label::new(RichText::new(&d.name).font(display_font(ui, 15.0)).color(t.text)).wrap());
                        ui.label(RichText::new(format!("{} › {}", d.device, d.group)).size(12.0).color(t.label));
                    });
                    if d.unavailable {
                        ui.add(egui::Label::new(RichText::new(&d.value).size(15.0).italics().color(t.faint)).wrap());
                    } else {
                        ui.label(RichText::new(&d.value).font(display_font(ui, 26.0)).color(value_ink));
                    }
                    let pairs = |ui: &mut Ui, id: &str, items: &[(&str, &str)]| {
                        egui::Grid::new(id).num_columns(2).spacing(vec2(12.0, 6.0)).show(ui, |ui| {
                            for (k, v) in items {
                                ui.label(RichText::new(*k).size(13.0).color(t.label));
                                ui.add(egui::Label::new(RichText::new(*v).size(13.0).color(t.text)).wrap());
                                ui.end_row();
                            }
                        });
                    };
                    if let Some(s) = &d.stats {
                        pairs(ui, "power_min_max", &[(tr("powerFreq.tree.min"), &s.min), (tr("powerFreq.tree.avg"), &s.avg), (tr("powerFreq.tree.max"), &s.max)]);
                        ui.label(RichText::new(tf("powerFreq.tree.statistics", &[("since", &s.since)])).size(11.5).color(t.faint));
                    }
                    let scale = |v: f64| if d.base_hz.is_some() { (v / 1e9) as f32 } else { v as f32 };
                    let graph = self.drawing.as_ref().filter(|_| !d.unavailable).map(|s| s.history_graph(&d.id, crate::widgets::HISTORY)).unwrap_or_default();
                    let history: Vec<f32> = graph.into_iter().map(scale).collect();
                    let base = d.base_hz.map(scale);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        sparkline(ui, vec2(ui.available_width(), 70.0), &history, base, value_ink);
                        let shown = self.drawing.as_ref().map(|s| s.history_caption(&d.id)).unwrap_or_else(|| tr("powerFreq.panel.lastMinute").into());
                        let caption = d.graph_caption(&shown);
                        ui.label(RichText::new(caption).size(11.5).color(t.faint));
                    });
                    pairs(ui, "power_source", &[(tr("powerFreq.panel.readFrom"), d.source)]);
                }
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                if frame.reading(self.selected()).is_some() && ui.link(RichText::new(tr("powerFreq.panel.copyReading")).size(12.5)).clicked() {
                    page.actions.extend(self.copy_reading(frame));
                }
                let id = self.selected().to_string();
                if self.pins_offered() && frame.reading(&id).is_some() && ui.link(RichText::new(tr(self.pin_label(&id))).size(12.5)).clicked() {
                    self.toggle_pin(&id);
                }
                if self.availability().is_available(SystemFacility::PowerOptionsPanel) && ui.link(RichText::new(tr(words::POWER_OPTIONS_LABEL)).size(12.5)).clicked() {
                    page.actions.push(Action::OpenPowerOptions);
                }
            });
            let on_disk = frame.reading(self.selected()).is_some_and(|r| r.device.kind == DeviceKind::Disk);
            if on_disk {
                self.smart_probe_action(ui, page);
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 7.0;
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
                ui.painter().rect_filled(r, egui::CornerRadius::ZERO, t.line);
                ui.label(RichText::new(tr("powerFreq.panel.sources")).font(egui::FontId::new(13.0, theme::semibold())).color(t.text));
                for (name, status) in panel::sources(frame) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let working = status == tr(panel::WORKING);
                        dot(ui, if working { t.green } else { t.faint });
                        ui.label(RichText::new(name).size(13.0).color(t.text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(&status).size(11.5).color(t.faint)).truncate()).on_hover_text(&status);
                        });
                    });
                }
            });
            // Efficiency mode is a Windows facility: no pointer to it elsewhere.
            if self.availability().is_available(SystemFacility::ProcessEfficiency) {
                neutral_note(ui, tr(panel::ECOQOS_NOTE));
            }
        });
    }
}
