//! What the host passes to the add-ons that are on: pages and their menus,
//! capabilities, sensors, Summary tiles, Settings sections and samples.

use super::*;

impl AddonHost {
    /// Whether `id` is a core page (always on).
    pub fn is_core(&self, id: &str) -> bool {
        self.slot(id).is_some_and(|s| matches!(s.entry, Entry::Core(_)))
    }

    /// Every entry with its state, in registry order.
    pub fn entries(&self) -> impl Iterator<Item = (&Entry, bool)> {
        self.slots.iter().map(|s| (&s.entry, s.enabled))
    }

    /// The add-ons with whether they are on, in registry order (one that is
    /// stopping counts as off).
    pub fn addons(&self) -> impl Iterator<Item = (&dyn Addon, bool)> {
        self.slots.iter().filter_map(|s| match &s.entry {
            Entry::Addon(a) => Some((a.as_ref(), s.enabled && !s.stopping)),
            Entry::Core(_) => None,
        })
    }

    /// The id of the page named by `s`: its id, or the shown name older
    /// versions saved.
    pub(super) fn find(&self, s: &str) -> Option<&'static str> {
        self.slots.iter().map(|s| &s.entry).find(|e| e.id().eq_ignore_ascii_case(s) || e.name().eq_ignore_ascii_case(s) || e.english_name().eq_ignore_ascii_case(s) || e.aliases().iter().any(|a| a.eq_ignore_ascii_case(s))).map(|e| e.id())
    }

    /// A saved page (start page, last page, or the page open now) as a page
    /// that can be shown: unknown pages and add-ons that are off give Summary.
    pub fn resolve_page(&self, saved: &str) -> &'static str {
        self.find(saved).filter(|id| self.is_enabled(id)).unwrap_or(SUMMARY)
    }

    /// Where the app opens. `request` is the `--page` argument; without it
    /// the start page opens, or the last page when the start page is
    /// [`LAST_USED`]. Pages are ids, or shown names saved by older versions.
    pub fn landing(&self, request: Option<&str>, start_page: &str, last_page: &str) -> Landing {
        match request {
            Some(ADDONS_PAGE) => Landing::AddonSettings(None),
            Some(r) => match self.find(r) {
                Some(id) if !self.is_enabled(id) => Landing::AddonSettings(Some(id)),
                _ => Landing::Page(self.resolve_page(r)),
            },
            None if start_page == LAST_USED => Landing::Page(self.resolve_page(last_page)),
            None => Landing::Page(self.resolve_page(start_page)),
        }
    }

    /// Refreshes an add-on that is on. Returns false (and does nothing) for
    /// add-ons that are off, core pages and unknown ids.
    pub fn refresh(&mut self, id: &str) -> bool {
        match self.enabled_addon(id) {
            Some(addon) => {
                addon.refresh();
                self.read_held_sensors();
                true
            }
            None => false,
        }
    }

    /// "Refresh": every sensor is read at once through every interest the
    /// surfaces drawn now hold (pages, Summary tiles, the core Summary).
    pub fn read_held_sensors(&self) {
        self.context.leases().read_now();
    }

    /// Draws the page of an add-on that is on. Returns false (and draws
    /// nothing) for add-ons that are off, core pages and unknown ids.
    /// A stopping add-on's page is drawn too, so the user can follow the
    /// operation it waits for.
    pub fn ui(&mut self, id: &str, ui: &mut egui::Ui, page: &mut PageContext) -> bool {
        let Some(i) = self.slots.iter().position(|s| s.enabled && matches!(&s.entry, Entry::Addon(a) if a.id() == id)) else {
            return false;
        };
        let (before, rest) = self.slots.split_at_mut(i);
        let Some((slot, after)) = rest.split_first_mut() else {
            return false;
        };
        let Entry::Addon(addon) = &mut slot.entry else {
            return false;
        };
        // The page is told what the add-on that records sensors can do now.
        let interval_ms = page.settings.interval_ms();
        let recording = match provider(before.iter_mut().chain(after.iter_mut()), Asked::SensorRecorder) {
            Some(Provider { capability: Capability::SensorRecorder(recorder), .. }) => recorder.sensor_recording(interval_ms),
            _ => Recording::Off,
        };
        // The other add-ons, shared by the lookups below (each borrows them
        // only while it is asked).
        let slots = std::cell::RefCell::new((before, after));
        // It may ask the other add-ons that are on who owns a path.
        let others = std::cell::RefCell::new(|path: &std::path::Path| {
            let mut slots = slots.borrow_mut();
            let (before, after) = &mut *slots;
            let owner = providers(before.iter_mut().chain(after.iter_mut()), Asked::PathOwner).find_map(|p| match p.capability {
                Capability::PathOwner(owner) => owner.owner_of(path).map(|label| crate::platform::Owner { addon: p.id, page: p.name, label }),
                _ => None,
            });
            owner
        });
        // And the add-ons that are on for their report sections; the ones
        // that are off are listed as not available.
        let reports = std::cell::RefCell::new(|| {
            let mut slots = slots.borrow_mut();
            let (before, after) = &mut *slots;
            report_parts(before.iter_mut().chain(after.iter_mut()))
        });
        let id = addon.id();
        let mut inner = PageContext { settings: page.settings, sample: page.sample, actions: std::mem::take(&mut page.actions), owners: Some(&others), reports: Some(&reports), lease: None, recording };
        // A stopping add-on is off: its page reads no sensors.
        inner.lease = (!slot.stopping).then(|| self.context.leases().lease(leases::Surface::Page(id)));
        addon.ui(ui, &mut inner);
        page.actions = inner.actions;
        self.shown.mark(id);
        true
    }

    /// Draws the header menu of the add-on `id` (see [`Addon::menu_title`]).
    /// False (and nothing drawn) when it is off, has none, is core or unknown.
    pub fn header_menu(&mut self, id: &str, ui: &mut egui::Ui, page: &mut PageContext) -> bool {
        self.page_menu(id, false, ui, page)
    }

    /// Draws the menu of the add-on `id` in the app's menu bar, when it
    /// asks for it there (see [`Addon::menu_in_menu_bar`]). False (and
    /// nothing drawn) when it is off, has none there, is core or unknown.
    pub fn menu_bar_menu(&mut self, id: &str, ui: &mut egui::Ui, page: &mut PageContext) -> bool {
        self.page_menu(id, true, ui, page)
    }

    /// Draws the menu of the add-on `id` if it belongs `in_menu_bar` (or
    /// in the header).
    pub(super) fn page_menu(&mut self, id: &str, in_menu_bar: bool, ui: &mut egui::Ui, page: &mut PageContext) -> bool {
        let Some(addon) = self.enabled_addon(id) else { return false };
        let Some(title) = addon.menu_title() else { return false };
        if addon.menu_in_menu_bar() != in_menu_bar {
            return false;
        }
        ui.menu_button(title, |ui| addon.header_menu(ui, page));
        true
    }

    /// The subtitle of the add-on `id` (see [`Addon::subtitle`]); None
    /// when it is off, has none, is core or unknown.
    pub fn subtitle(&mut self, id: &str) -> Option<&'static str> {
        self.enabled_addon(id)?.subtitle()
    }

    /// Draws the header status of the add-on `id` (see
    /// [`Addon::header_status`]). False (and nothing drawn) when it is
    /// off, is core or unknown.
    pub fn header_status(&mut self, id: &str, ui: &mut egui::Ui, page: &mut PageContext) -> bool {
        let Some(addon) = self.enabled_addon(id) else { return false };
        addon.header_status(ui, page);
        true
    }

    /// Shows the row of the add-on `id` that owns `path` (see
    /// [`PathOwner::reveal`]). False (and nothing done) when it is off or
    /// does not offer owning paths.
    pub fn reveal(&mut self, id: &str, path: &std::path::Path) -> bool {
        match providers(&mut self.slots, Asked::PathOwner).find(|p| p.id == id) {
            Some(Provider { capability: Capability::PathOwner(owner), .. }) => {
                owner.reveal(path);
                true
            }
            _ => false,
        }
    }

    /// The Processes column offered by the add-on that is on, by add-on id
    /// (see [`ProcessColumnProvider`]); empty when none offers it.
    pub fn process_columns(&mut self) -> Vec<(&'static str, ProcessColumn)> {
        match provider(&mut self.slots, Asked::ProcessColumn) {
            Some(Provider { id, capability: Capability::ProcessColumn(column), .. }) => vec![(id, column.process_column())],
            _ => Vec::new(),
        }
    }

    /// The figures of the add-on `id`'s Processes column, which is drawn in
    /// this frame (see [`ProcessColumnProvider::process_figures`]). None when
    /// it is off, offers no column or has no reading yet.
    pub fn process_figures(&mut self, id: &str, settings: &crate::settings::Settings) -> Option<HashMap<u32, usize>> {
        let Some(Provider { id: provider_id, capability: Capability::ProcessColumn(column), .. }) = provider(&mut self.slots, Asked::ProcessColumn) else { return None };
        if provider_id != id {
            return None;
        }
        let figures = column.process_figures(settings);
        self.columns.mark(provider_id);
        figures
    }

    /// Opens the page of the add-on `id` on the process `pid` (see
    /// [`ProcessColumnProvider::reveal_process`]). False (and nothing done)
    /// when it is off or offers no column.
    pub fn reveal_process(&mut self, id: &str, pid: u32) -> bool {
        match provider(&mut self.slots, Asked::ProcessColumn) {
            Some(Provider { id: provider_id, capability: Capability::ProcessColumn(column), .. }) if provider_id == id => {
                column.reveal_process(pid);
                true
            }
            _ => false,
        }
    }

    /// [`crate::platform::Action::RecordSensors`]: starts (`on`) or stops
    /// the sensor recording of the add-on that records sensors, through its
    /// own Record and Stop. Refused with [`RECORDING_OFF`] while it is off.
    pub fn record_sensors(&mut self, on: bool, page: &mut PageContext) -> Result<(), &'static str> {
        match provider(&mut self.slots, Asked::SensorRecorder) {
            Some(Provider { capability: Capability::SensorRecorder(recorder), .. }) => recorder.set_sensor_recording(on, page),
            _ => Err(crate::i18n::t(RECORDING_OFF)),
        }
    }


    /// Where the add-ons that are on read the mounted drives (see
    /// [`DiskReader`]).
    pub fn disk_reads(&mut self) -> DiskReads {
        let mut reads = DiskReads::default();
        for p in providers(&mut self.slots, Asked::DiskReader) {
            if let Capability::DiskReader(reader) = p.capability {
                reads.background |= reader.reads_disks_in_background();
                reads.summary |= reader.shows_disks_on_summary();
                reads.pages.push(p.id);
            }
        }
        reads
    }

    /// The sensors for a core surface (the Summary page), asked in this
    /// frame: the host keeps them while the surface asks and drops them at
    /// the end of the first frame it does not.
    pub fn core_sensors(&self, surface: leases::Surface) -> leases::Sensors {
        self.context.leases().ask(surface)
    }

    /// Ends a frame: add-ons whose page was drawn in the last frame but not
    /// in this one are told ([`Addon::page_hidden`]). The app calls it once
    /// per frame, after drawing. Returns the core surfaces (the Summary page)
    /// that asked for sensors in the last frame but not in this one.
    pub fn end_frame(&mut self) -> Vec<leases::Surface> {
        let hidden = self.shown.end_frame();
        let tiles_hidden = self.tiles.end_frame();
        let columns_hidden = self.columns.end_frame();
        // The sensors only a hidden page read stop with this frame.
        let dropped = self.context.leases().end_frame();
        for slot in &mut self.slots {
            if let Entry::Addon(a) = &mut slot.entry {
                if hidden.contains(&a.id()) {
                    a.page_hidden();
                }
                if tiles_hidden.contains(&a.id()) {
                    a.summary_hidden();
                }
                if columns_hidden.contains(&a.id()) {
                    if let Some(Capability::ProcessColumn(column)) = ask_directly(a.as_mut(), Asked::ProcessColumn) {
                        column.process_column_hidden();
                    }
                }
            }
        }
        dropped.into_iter().filter(|s| matches!(s, leases::Surface::Summary)).collect()
    }

    /// Draws the Summary tiles of the add-ons that are on.
    pub fn summary_tiles(&mut self, ui: &mut egui::Ui, page: &mut PageContext) {
        let mut drawn = Vec::new();
        let leases = self.context.leases().clone();
        let own = page.lease.take();
        for addon in self.enabled_addons() {
            // The tile reads sensors through its own lease, kept while it is drawn.
            page.lease = Some(leases.lease(leases::Surface::Tile(addon.id())));
            addon.summary(ui, page);
            drawn.push(addon.id());
        }
        page.lease = own;
        for id in drawn {
            self.tiles.mark(id);
        }
    }

    /// Draws the Settings sections of the add-ons that are on (the tests'
    /// way to reach every add-on's hook at once).
    #[cfg(test)]
    pub fn settings_sections(&mut self, ui: &mut egui::Ui, page: &mut PageContext) {
        for addon in self.enabled_addons() {
            addon.settings_section(ui, page);
        }
    }

    /// The add-ons that are on, as Settings lists them: id, name and
    /// description, in registry order.
    pub fn settings_addons(&mut self) -> Vec<(&'static str, &'static str, &'static str)> {
        self.enabled_addons().map(|a| (a.id(), a.name(), a.description())).collect()
    }

    /// Draws the Settings section of add-on `id` when it is on; returns
    /// whether it was drawn.
    pub fn settings_section(&mut self, id: &str, ui: &mut egui::Ui, page: &mut PageContext) -> bool {
        match self.enabled_addons().find(|a| a.id() == id) {
            Some(addon) => {
                addon.settings_section(ui, page);
                true
            }
            None => false,
        }
    }

    /// Draws the status-bar areas of the add-ons that are on; returns the
    /// ids drawn, in registry order.
    pub fn status_bar_areas(&mut self, ui: &mut egui::Ui, page: &mut PageContext) -> Vec<&'static str> {
        self.enabled_addons()
            .map(|addon| {
                addon.status_bar(ui, page);
                addon.id()
            })
            .collect()
    }

    /// Hands a new performance sample to every add-on that is on; returns
    /// the ids it reached, in registry order.
    pub fn on_sample(&mut self, sample: &Snapshot) -> Vec<&'static str> {
        self.enabled_addons()
            .map(|addon| {
                addon.on_sample(sample);
                addon.id()
            })
            .collect()
    }

    /// Hands the command line to every add-on that is on. An add-on that
    /// is off ignores its flags.
    pub fn command_line(&mut self, args: &[String]) -> CommandLine {
        let mut out = CommandLine::default();
        for addon in self.enabled_addons() {
            if addon.command_line(args) && out.page.is_none() {
                out.page = Some(addon.id());
            }
            out.errors.extend(addon.command_line_error());
            out.reached.push(addon.id());
        }
        out
    }

    /// Whether an add-on that is on reads every process sample now (see
    /// [`ProcessSampleReader`]).
    pub fn reads_process_samples(&mut self) -> bool {
        providers(&mut self.slots, Asked::ProcessSampleReader).any(|p| matches!(p.capability, Capability::ProcessSampleReader(reader) if reader.reads_process_samples()))
    }

    /// The add-ons that are on and not stopping, in registry order.
    pub(super) fn enabled_addons(&mut self) -> impl Iterator<Item = &mut Box<dyn Addon>> {
        self.slots.iter_mut().filter(|s| s.enabled && !s.stopping).filter_map(|s| match &mut s.entry {
            Entry::Addon(a) => Some(a),
            Entry::Core(_) => None,
        })
    }

    /// The add-on `id` if it is on.
    pub(super) fn enabled_addon(&mut self, id: &str) -> Option<&mut Box<dyn Addon>> {
        self.enabled_addons().find(|a| a.id() == id)
    }

    /// The slot of the page `id`.
    pub(super) fn slot(&self, id: &str) -> Option<&Slot> {
        self.slots.iter().find(|s| s.entry.id() == id)
    }
}
