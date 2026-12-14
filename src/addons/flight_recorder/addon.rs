//! Its [`Addon`], [`UnsavedWork`], [`ProcessSampleReader`] and [`SensorRecorder`] implementations.

use super::*;

impl Addon for FlightRecorder {
    fn id(&self) -> &'static str {
        "flight-recorder"
    }
    fn description(&self) -> &'static str {
        crate::i18n::t("flightRecorder.description")
    }
    fn requirements(&self) -> Requirements {
        Requirements { note: Some(crate::i18n::t(DISK_NOTE)), ..Requirements::default() }
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: Declared::LOW, network: Declared::NONE, disk: Declared::new(Intensity::Low, "flightRecorder.use.disk"), when: "flightRecorder.use.when" }
    }

    fn start(&mut self, context: &AddonContext) {
        self.context = Some(context.clone());
    }

    /// Ends the recorder thread (joined), closes the replay and frees
    /// every trace; only its settings stay.
    fn stop(&mut self) {
        let _ = self.finish();
        let (prefs, alive) = (std::mem::take(&mut self.prefs), self.alive.clone());
        *self = FlightRecorder { prefs, alive, ..FlightRecorder::default() };
    }

    fn threads(&self) -> usize {
        Arc::strong_count(&self.alive) - 1
    }

    /// It records sensors for other pages (Power & Freq's "Record with
    /// Flight Recorder") and holds the recording that turning off or closing
    /// would lose.
    fn offers(&mut self, asked: Asked) -> Option<Capability<'_>> {
        match asked {
            Asked::SensorRecorder => Some(Capability::SensorRecorder(self)),
            Asked::UnsavedWork => Some(Capability::UnsavedWork(self)),
            Asked::ProcessSampleReader => Some(Capability::ProcessSampleReader(self)),
            _ => None,
        }
    }

    fn settings(&self) -> serde_json::Value {
        write_settings(&self.prefs)
    }

    fn load_settings(&mut self, settings: &serde_json::Value) {
        self.prefs = read_settings(settings);
    }

    /// The trace folder (Change…, back to Documents) and the Summary tile.
    fn settings_section(&mut self, ui: &mut Ui, page: &mut PageContext) {
        use crate::widgets::parts::{group_heading, setting_folder, setting_switch, FolderAct};
        let _ = page;
        group_heading(ui, tr("flightRecorder.settings.storage"));
        let folder = self.prefs.trace_folder().to_string_lossy().into_owned();
        let custom = !self.prefs.trace_folder.is_empty();
        match setting_folder(ui, tr("flightRecorder.settings.saveIn"), None, &folder, Some((tr("flightRecorder.settings.useDocuments"), custom)), true) {
            FolderAct::Choose => {
                if let Some(dir) = self.context.as_ref().and_then(|c| crate::platform::chosen(c.pick_folder(tr("flightRecorder.settings.chooseFolder"), tr("flightRecorder.settings.choose")), &mut page.actions)) {
                    self.prefs.trace_folder = dir;
                }
            }
            FolderAct::Reset => self.prefs.trace_folder.clear(),
            FolderAct::None => {}
        }
        group_heading(ui, tr("flightRecorder.settings.summary"));
        setting_switch(ui, tr("flightRecorder.settings.tile"), Some(tr("flightRecorder.settings.tileHint")), &mut self.prefs.summary_tile);
    }

    /// While recording: a red dot, the time, the samples and Stop.
    fn summary(&mut self, ui: &mut Ui, page: &mut PageContext) {
        if !self.tile_shown() {
            return;
        }
        let Some(rec) = &self.recorder else { return };
        let line = tile_line(rec.elapsed_ms(), rec.status().samples);
        let t = crate::theme::of_ui(ui);
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            // The record dot; its word in the readable red.
            page::dot_word(ui, t.record, t.red, self.name());
            ui.label(RichText::new(line).monospace().color(t.label));
            if crate::widgets::parts::destructive_button(ui, tr("flightRecorder.record.stop"), true).on_hover_text(tr("flightRecorder.record.stopHover")).clicked() {
                self.stop_recording(&mut page.actions);
            }
        });
        // The time moves on: draw again each second.
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    }

    /// The GPU engines are taken only while the page shows live data or a
    /// recording runs (the rule the page's sensor interest follows too).
    fn on_sample(&mut self, s: &Snapshot) {
        self.history.push(s);
        let engines = if self.live_shown() || self.is_recording() { engines_now(s) } else { None };
        // One frame per sample, for the NPU, the temperatures and the GPU clock alike.
        let frame = self.latest_frame();
        self.history.push_sensors(frame.as_deref());
        let npus = frame.as_deref().map(npu::in_frame);
        if let Some(npus) = &npus {
            self.history.push_npus(npus.clone());
        }
        if let Some(rec) = &self.recorder {
            if let Some(frame) = &frame {
                self.feed.update(frame);
            }
            let topology = self.history.topology();
            let (cores, efficiency_cores) = topology.split(&s.cpu_per_core);
            let (core_clocks_ghz, efficiency_clocks_ghz) = topology.split(&layout::core_clocks_ghz(s));
            let gpu_engines = engines.as_ref().map(|e| e.cells.clone()).unwrap_or_default();
            let thermals = self.feed.values().to_vec();
            let mut extras = self.history.extras();
            // The hottest of every sensor, those read at Record included.
            extras.hottest_c = extras.hottest_c.into_iter().chain(thermals.iter().copied()).reduce(f32::max);
            let figures = figures_of(s, frame.as_deref());
            rec.feed(Reading { at: Instant::now(), cores, efficiency_cores, memory_used_bytes: s.mem_used, npus, thermals, gpu_engines, core_clocks_ghz, efficiency_clocks_ghz, extras, figures });
        }
        if engines.is_some() {
            self.history.push_engines(engines);
        }
    }

    /// Refresh: the sensors are read again now (the host reads for the
    /// page's lease; the recording's own interest here) and the GPU engines
    /// taken again before the page is next drawn (#40).
    fn refresh(&mut self) {
        if let Some(interest) = &self.recording_sensors {
            interest.read_now();
        }
        self.reload_engines = true;
    }

    /// Stops taking the GPU engines; the host ends the page's sensor
    /// interest itself (a recording keeps its own until Stop).
    fn page_hidden(&mut self) {
        self.page_open = false;
        self.page_frame = None;
    }

    fn ui(&mut self, ui: &mut Ui, page: &mut PageContext) {
        self.prepare_page(page.sample);
        // Asking is what keeps the host's lease: only while live.
        self.page_frame = if self.live_shown() {
            page.sensors().and_then(|s| {
                s.set_interval_ms(page.settings.interval_ms());
                s.latest()
            })
        } else {
            None
        };
        self.page(ui, page);
    }
}

/// What other pages see of it and ask of it: see [`recording_state`]. Record
/// (with the sensors) or Stop (which opens the Save dialog), exactly as its
/// own buttons do.
impl UnsavedWork for FlightRecorder {
    fn unsaved_work(&self) -> Option<&'static str> {
        if self.is_recording() {
            Some(tr(OFF_RECORDING))
        } else if self.has_unsaved() {
            Some(tr(OFF_UNSAVED))
        } else {
            None
        }
    }

    /// Save before turning off: stops the recording and opens the Save
    /// dialog; true only when the trace was written.
    fn save_work(&mut self) -> bool {
        let Some(trace) = self.finish().or_else(|| self.unsaved.take()) else {
            return true;
        };
        self.offer_save(trace, &mut Vec::new());
        !self.has_unsaved()
    }
}

/// A recording keeps the disks' throughput of every sample, which the
/// sampler sums from the process list.
impl ProcessSampleReader for FlightRecorder {
    fn reads_process_samples(&self) -> bool {
        self.is_recording()
    }
}

impl SensorRecorder for FlightRecorder {
    fn sensor_recording(&self, interval_ms: u64) -> Recording {
        recording_state(self.is_recording(), self.is_replaying(), self.record_blocked(interval_ms))
    }

    fn set_sensor_recording(&mut self, on: bool, page: &mut PageContext) -> Result<(), &'static str> {
        if on {
            self.record(page.settings.interval_ms(), page.sample)
        } else {
            self.stop_recording(&mut page.actions);
            Ok(())
        }
    }
}
