//! The add-on's hooks: what the app calls on [`DiskSpace`] (settings,
//! page, menu, status bar, summary tile, samples, start and stop), and
//! what it reads of the drives.

use super::*;

/// Its page, its header menu and its Summary tile read the drives, and a
/// pending `--scan` waits for them (see [`DiskSpace::run_pending`]).
impl DiskReader for DiskSpace {
    fn reads_disks_in_background(&self) -> bool {
        self.pending.is_some()
    }

    fn shows_disks_on_summary(&self) -> bool {
        self.shows_summary_tile()
    }
}

impl Addon for DiskSpace {
    fn id(&self) -> &'static str {
        "disk-space"
    }
    fn aliases(&self) -> &'static [&'static str] {
        // The page's alternative id.
        &["diskspace"]
    }
    fn description(&self) -> &'static str {
        crate::i18n::t("diskSpace.description")
    }
    /// No administrator (protected folders are counted as unreadable), no
    /// internet, no other program; it warns that it reads the whole disk.
    fn requirements(&self) -> Requirements {
        Requirements { note: Some(crate::i18n::t(READS_EVERYTHING)), ..Requirements::default() }
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: Declared::LOW, network: Declared::NONE, disk: Declared::new(Intensity::High, "diskSpace.use.disk"), when: "diskSpace.use.when" }
    }

    /// Lists the scan history (small summaries only); never scans.
    fn start(&mut self, context: &AddonContext) {
        self.context = Some(context.clone());
        self.list_history();
    }

    fn ui(&mut self, ui: &mut Ui, page: &mut PageContext) {
        self.draw_page(ui, page);
        page.actions.append(&mut self.said);
    }

    fn offers(&mut self, asked: Asked) -> Option<Capability<'_>> {
        match asked {
            Asked::DiskReader => Some(Capability::DiskReader(self)),
            _ => None,
        }
    }

    /// Its settings ([`Prefs`]), with the other fields it was given
    /// (`Null` while nothing was chosen nor saved).
    fn settings(&self) -> serde_json::Value {
        let prefs = Prefs {
            target: self.target.as_ref().map(Target::setting).unwrap_or_default(),
            group: self.group,
            view: self.drawing,
            suppress_stop_confirm: self.suppress_stop_confirm,
            list_length: self.list_len,
            keep_scans: self.keep_scans,
            summary_tile: self.summary_tile,
            history_folder: self.history_folder.clone(),
            rest: read_settings::<Prefs>(&self.saved).rest,
        };
        match write_settings(&prefs) {
            serde_json::Value::Null if !self.saved.is_object() => self.saved.clone(),
            v => v,
        }
    }

    fn load_settings(&mut self, settings: &serde_json::Value) {
        let prefs = read_settings::<Prefs>(settings);
        self.target = Target::parse(&prefs.target);
        self.group = prefs.group;
        self.drawing = prefs.view;
        self.suppress_stop_confirm = prefs.suppress_stop_confirm;
        self.list_len = prefs.list_length.map(|n| n.clamp(MIN_LIST, MAX_LIST));
        self.keep_scans = prefs.keep_scans.map(|n| n.max(1));
        self.summary_tile = prefs.summary_tile;
        self.history_folder = prefs.history_folder.filter(|d| !d.is_empty());
        self.saved = settings.clone();
    }

    /// `--scan` / `--scan=<target>`: measure without a click, as soon as
    /// the drives are known.
    fn command_line(&mut self, args: &[String]) -> bool {
        self.pending = target::scan_request(args);
        false
    }

    fn page_hidden(&mut self) {
        self.page_shown = false;
    }

    fn menu_title(&self) -> Option<&'static str> {
        Some(self.name())
    }

    /// Start, Pause/Resume, Stop, target, group, view, Clear History…
    fn header_menu(&mut self, ui: &mut Ui, page: &mut PageContext) {
        let disks = &page.sample.disks;
        if let Some(c) = self.menu_items(ui, disks) {
            self.command(c, disks);
        }
    }

    /// A long scan that ended while the page was hidden says so in the
    /// status bar (draws nothing).
    fn status_bar(&mut self, _ui: &mut Ui, page: &mut PageContext) {
        if let Some(line) = self.notice() {
            page.actions.push(Action::Say(line));
        }
    }

    /// Each drive's free space and the last scan, when turned on.
    fn summary(&mut self, ui: &mut Ui, page: &mut PageContext) {
        if !self.shows_summary_tile() {
            return;
        }
        let sub = page.sub_text();
        let today = crate::platform::local_secs().div_euclid(86_400);
        let history = self.history();
        ui.add_space(10.0);
        ui.label(RichText::new(self.name()).strong());
        for line in tile(&page.sample.disks, history.entries.first(), today) {
            ui.label(RichText::new(line).color(sub));
        }
    }

    /// The Stop confirmation, the lists' length, how many scans History
    /// keeps and the Summary tile.
    fn settings_section(&mut self, ui: &mut Ui, page: &mut PageContext) {
        use crate::widgets::parts::{group_heading, setting_folder, setting_number, setting_switch, sub_setting_number, FolderAct};
        let _ = page;
        group_heading(ui, tr("diskSpace.settings.scans"));
        let mut ask = !self.suppress_stop_confirm;
        if setting_switch(ui, tr("diskSpace.settings.askStop"), None, &mut ask) {
            self.ask_before_stopping(ask);
        }
        let mut n = self.list_length();
        if setting_number(ui, tr("diskSpace.settings.listLength"), None, &mut n, MIN_LIST..=MAX_LIST, tr("diskSpace.settings.items")) {
            self.list_len = Some(n);
        }
        group_heading(ui, tr("diskSpace.settings.history"));
        let mut limited = self.keep_scans.is_some();
        if setting_switch(ui, tr("diskSpace.settings.keepLatest"), Some(tr("diskSpace.settings.keepLatestHint")), &mut limited) {
            self.keep_scans = limited.then_some(KEEP_SCANS);
        }
        let mut keep = self.keep_scans.unwrap_or(KEEP_SCANS);
        let changed = ui.add_enabled_ui(limited, |ui| sub_setting_number(ui, tr("diskSpace.settings.keep"), None, &mut keep, 1..=1000, tr("diskSpace.settings.scansUnit"))).inner;
        if changed && limited {
            self.keep_scans = Some(keep);
        }
        let shown = self.history_folder.clone().unwrap_or_else(history::default_folder);
        match setting_folder(ui, tr("diskSpace.settings.folder"), None, &shown, Some((tr("diskSpace.settings.reset"), self.history_folder.is_some())), true) {
            FolderAct::Choose => {
                if let Some(dir) = self.context.as_ref().and_then(|c| crate::platform::chosen(c.pick_folder(tr("diskSpace.settings.pickTitle"), tr("diskSpace.menu.pickButton")), &mut page.actions)) {
                    self.set_history_folder(Some(dir));
                }
            }
            FolderAct::Reset => self.set_history_folder(None),
            FolderAct::None => {}
        }
        group_heading(ui, tr("diskSpace.settings.summary"));
        setting_switch(ui, tr("diskSpace.settings.tile"), Some(tr("diskSpace.settings.tileHint")), &mut self.summary_tile);
    }

    fn on_sample(&mut self, sample: &Snapshot) {
        self.run_pending(&sample.disks);
    }

    /// Stops the running scan and forgets every result.
    fn stop(&mut self) {
        self.pending = None;
        let mut s = lock_state(&self.state);
        self.generation.bump();
        *s = ScanState::default();
        self.confirm = None;
        self.clear_asked = false;
        self.shown_for = None;
    }
}
