//! The page's bundle: made from the installed packages, opened from a
//! file, edited, saved, exported and installed.

use super::*;

impl PackageManager {
    /// Lists the installed packages of every source in the background into
    /// a new bundle, every entry ticked (a failing source is named, see below).
    pub(in crate::addons::package_manager) fn create_bundle(&mut self) {
        let Some(context) = self.context.clone() else { return };
        if matches!(self.state().bundle, Some(BundleView::Listing)) {
            return;
        }
        lock_state(&self.state).bundle = Some(BundleView::Listing);
        let (job, stop, accept, sources) = (Job::new(&self.state, &self.generation), self.stop.clone(), self.prefs.accept_agreements, self.sources());
        std::thread::spawn(move || {
            // A source that fails does not stop the others: the draft holds
            // their apps and names it. Only when no source found anything
            // and some failed is no bundle made; with one source its error
            // reads as before.
            let (mut installed, mut failed, mut answered) = (Vec::new(), Vec::new(), false);
            for source in sources.all() {
                match source.list_installed(&context, accept, &stop) {
                    None => return,
                    Some(Ok(found)) => {
                        // A source absent from this PC answers with nothing.
                        answered |= !found.is_empty();
                        installed.extend(found);
                    }
                    Some(Err(e)) => failed.push((source.name(), e)),
                }
            }
            if !answered && !failed.is_empty() {
                let why = match &failed[..] {
                    [(_, e)] => e.clone(),
                    _ => failed.iter().map(|(name, e)| format!("{name}: {e}")).collect::<Vec<_>>().join("\n"),
                };
                return job.publish(|s| s.bundle = Some(BundleView::Failed(why)));
            }
            let note = (!failed.is_empty()).then(|| failed.iter().map(|(name, e)| tf("packageManager.bundle.sourceLeftOut", &[("source", &name), ("error", &e)])).collect::<Vec<_>>().join("\n"));
            super::super::catalog::one_row_per_aur_package(&mut installed, |p| (p.catalog.as_str(), p.id.as_str()));
            let rows = from_installed(&installed).into_iter().map(|entry| Row { entry, ticked: true }).collect();
            job.publish(|s| s.bundle = Some(BundleView::Draft { rows, note }));
        });
    }

    /// Adds a manual entry (ticked) to the bundle being made, or says why
    /// it cannot.
    pub(in crate::addons::package_manager) fn add_manual_entry(&mut self, name: &str, url: &str) {
        if let Some(BundleView::Draft { rows, note }) = &mut lock_state(&self.state).bundle {
            match manual(name, url) {
                Ok(entry) => {
                    rows.push(Row { entry, ticked: true });
                    *note = None;
                }
                Err(why) => *note = Some(tf("packageManager.bundle.notAdded", &[("why", &why)])),
            }
        }
    }

    /// Ticks or unticks an entry (one its catalog cannot install stays
    /// unticked).
    pub(in crate::addons::package_manager) fn tick_bundle_entry(&mut self, index: usize, on: bool) {
        let mut st = lock_state(&self.state);
        let State { bundle, inactive_catalogs, sources, .. } = &mut *st;
        if let Some(BundleView::Draft { rows, .. } | BundleView::Opened { rows, .. }) = bundle {
            if let Some(row) = rows.get_mut(index) {
                row.ticked = on && row.entry.problem(*sources, inactive_catalogs).is_none();
            }
        }
    }

    /// Fixes the version of a package entry (empty: the latest), or says why
    /// it cannot.
    pub(in crate::addons::package_manager) fn set_bundle_version(&mut self, index: usize, version: &str) {
        let version = version.trim();
        let checked = if version.is_empty() { Ok(None) } else { check_token("version", version).map(|()| Some(version.to_string())) };
        let mut st = lock_state(&self.state);
        let Some(view) = &mut st.bundle else { return };
        match checked {
            Ok(v) => {
                if let Some(Entry::Package { pin, .. }) = rows_of(view).and_then(|rows| rows.get_mut(index)).map(|r| &mut r.entry) {
                    pin.version = v;
                }
            }
            Err(why) => say(view, tf("packageManager.bundle.versionNotChanged", &[("why", &why)])),
        }
    }

    /// Fixes the scope of a package entry (None: winget's default).
    pub(in crate::addons::package_manager) fn set_bundle_scope(&mut self, index: usize, scope: Option<Scope>) {
        if let Some(Entry::Package { pin, .. }) = lock_state(&self.state).bundle.as_mut().and_then(rows_of).and_then(|rows| rows.get_mut(index)).map(|r| &mut r.entry) {
            pin.scope = scope;
        }
    }

    /// Saves the ticked entries of the bundle being made to `path`.
    pub(in crate::addons::package_manager) fn save_bundle(&mut self, path: &Path) {
        let mut st = lock_state(&self.state);
        let Some(BundleView::Draft { rows, note }) = &mut st.bundle else { return };
        let entries = rows.iter().filter(|r| r.ticked).map(|r| r.entry.clone()).collect();
        let bundle = Bundle { schema_version: SCHEMA_VERSION, created: now(), entries, rest: Rest::new() };
        *note = Some(match std::fs::write(path, write(&bundle)) {
            Ok(()) => tf("packageManager.bundle.saved", &[("path", &path.display())]),
            Err(e) => tf("packageManager.bundle.notSaved", &[("path", &path.display()), ("error", &e)]),
        });
    }

    /// Opens the bundle in `path`, or a `winget export` file as one: every
    /// entry its catalog can install is ticked; skipped entries are said.
    pub(in crate::addons::package_manager) fn open_bundle(&mut self, path: &Path) {
        let opened = std::fs::read(path).map_err(|e| tf("packageManager.bundle.notRead", &[("path", &path.display()), ("error", &e)])).and_then(|b| {
            let text = String::from_utf8_lossy(&b);
            // A file saved by an editor may start with a byte order mark.
            let text = text.trim_start_matches('\u{feff}');
            if winget_file::is_winget_export(text) {
                winget_file::import(text)
            } else {
                read(text)
            }
        });
        let view = match opened {
            Err(why) => BundleView::Failed(why),
            Ok(opened) => {
                let mut notes = Vec::new();
                if opened.newer {
                    notes.push(tr("packageManager.bundle.newer").to_string());
                }
                notes.extend(opened.skipped);
                let (inactive, sources) = (self.state().inactive_catalogs, self.sources());
                let rows = opened.bundle.entries.into_iter().map(|entry| Row { ticked: entry.problem(sources, &inactive).is_none(), entry }).collect();
                BundleView::Opened { path: path.to_path_buf(), rows, notes }
            }
        };
        lock_state(&self.state).bundle = Some(view);
    }

    /// Installs the ticked entries of the opened bundle in series; manual
    /// entries are listed in the summary with their link.
    pub(in crate::addons::package_manager) fn install_bundle(&mut self) {
        let Some(BundleView::Opened { rows, .. }) = self.state().bundle else { return };
        let (needs_admin, sources, inactive) = (self.needs_admin, self.sources(), self.state().inactive_catalogs);
        let items: Vec<Item> = rows
            .into_iter()
            .filter(|r| r.ticked)
            .map(|r| {
                let name = r.entry.name().to_string();
                // Another system's entry installs through its equivalent,
                // at its latest version and default scope.
                let entry = match r.entry.equivalent(sources, &inactive) {
                    Some((catalog, id)) => Entry::Package { catalog: catalog.into(), id: id.into(), pin: Pin::default(), name: None, rest: Rest::new() },
                    None => r.entry,
                };
                match entry {
                    Entry::Package { catalog, id, pin, .. } => {
                        // A machine-wide install needs administrator rights.
                        let admin = pin.scope == Some(Scope::Machine) || needs_admin(sources, &catalog, &id) == Some(true);
                        let version = pin.version.clone().unwrap_or_default();
                        Item { pin, ..Item::new(Found { name, id, version, catalog, installed: false, remote: String::new() }, admin) }
                    }
                    Entry::Manual { url, .. } => Item { status: Status::Manual(url), ..Item::new(Found { name, ..Found::default() }, false) },
                }
            })
            .collect();
        self.run_series(super::super::batch::Kind::Install, items);
    }

    /// The Bundles scope: "Create a bundle" and "Open a bundle…" until one
    /// shows, then the bundle being made (ticks, version, scope, manual
    /// entries, Save) or the one opened (ticks, Install selected).
    pub(in crate::addons::package_manager) fn draw_bundle(&mut self, ui: &mut Ui, st: &State) {
        let pal = crate::theme::of_ui(ui);
        let mut asked = Vec::new();
        let start = |me: &mut Self, ui: &mut Ui, asked: &mut Vec<Command>| {
            ui.horizontal_wrapped(|ui| {
                let size = egui::vec2(0.0, 30.0);
                if ui.add_enabled(st.bundle != Some(BundleView::Listing), egui::Button::new(RichText::new(tr("packageManager.bundle.create")).size(13.0)).min_size(size)).clicked() {
                    asked.push(Command::CreateBundle);
                }
                if ui.add(egui::Button::new(RichText::new(tr("packageManager.bundle.open")).size(13.0)).min_size(size)).clicked() {
                    let folder = me.bundle_folder();
                    asked.extend(me.context.as_ref().and_then(|c| on_picked(c.pick_open_file(&[BUNDLE_FILE, JSON_FILE], Some(&folder)), |path| Command::OpenBundle(path.into()))));
                }
            });
        };
        match &st.bundle {
            None => {
                start(self, ui, &mut asked);
                note_text(ui, Tone::Neutral, tr("packageManager.bundle.about"));
            }
            Some(BundleView::Listing) => {
                start(self, ui, &mut asked);
                busy_line(ui, tr("packageManager.bundle.reading"));
            }
            Some(BundleView::Failed(why)) => {
                start(self, ui, &mut asked);
                note_text(ui, Tone::Bad, why);
            }
            Some(BundleView::Draft { rows, note: said }) => {
                let ticked = rows.iter().filter(|r| r.ticked).count();
                self.bundle_title(ui, &pal, tr("packageManager.bundle.newTitle"), rows.len(), ticked, &mut asked, |me, ui, asked| {
                    if crate::widgets::parts::primary_button(ui, tr("packageManager.bundle.save"), ticked > 0).clicked() {
                        let default = me.bundle_folder().join(format!("bundle.{}", BUNDLE_FILE.extension));
                        asked.extend(me.context.as_ref().and_then(|c| on_picked(c.pick_save_as(&BUNDLE_FILE, &default.to_string_lossy()), |path| Command::SaveBundle(path.into()))));
                    }
                });
                if let Some(said) = said {
                    note_text(ui, Tone::Neutral, said);
                }
                draw_rows(ui, &pal, rows, st.sources, &st.inactive_catalogs, &mut asked);
                egui::Frame::new().fill(pal.panel).stroke(egui::Stroke::new(1.0, pal.line)).corner_radius(egui::CornerRadius::same(5)).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(tr("packageManager.bundle.manualNote")).size(12.0).color(pal.label));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr("packageManager.columns.name")).size(12.0).color(pal.label));
                        ui.add(egui::TextEdit::singleline(&mut self.manual_entry.0).hint_text(tr("packageManager.columns.name")).desired_width(200.0));
                        ui.label(RichText::new(tr("packageManager.bundle.link")).size(12.0).color(pal.label));
                        ui.add(egui::TextEdit::singleline(&mut self.manual_entry.1).hint_text("https://\u{2026}").desired_width(260.0));
                        if row_button(ui, tr("packageManager.bundle.add"), true).clicked() {
                            let (name, url) = std::mem::take(&mut self.manual_entry);
                            asked.push(Command::AddManualEntry { name, url });
                        }
                    });
                });
            }
            Some(BundleView::Opened { path, rows, notes }) => {
                let ticked = rows.iter().filter(|r| r.ticked).count();
                let idle = st.busy.is_none();
                self.bundle_title(ui, &pal, tr("packageManager.bundle.openedTitle"), rows.len(), ticked, &mut asked, |_, ui, asked| {
                    if crate::widgets::parts::primary_button(ui, &tf("packageManager.installSelected", &[("count", &ticked)]), idle && ticked > 0).clicked() {
                        asked.push(Command::InstallBundle);
                    }
                });
                note(ui, Tone::Neutral, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr("packageManager.bundle.opened")).size(13.0));
                        ui.label(RichText::new(path.display().to_string()).monospace().size(12.0));
                    });
                    for said in notes {
                        ui.add(egui::Label::new(RichText::new(said).size(12.5).color(pal.label)).wrap());
                    }
                });
                draw_rows(ui, &pal, rows, st.sources, &st.inactive_catalogs, &mut asked);
            }
        }
        self.ask(ui, asked);
    }

    /// The title line of a bundle: its words and count, then its main
    /// action (`main`), "Export for winget…" and "Close".
    #[allow(clippy::too_many_arguments)]
    fn bundle_title(&mut self, ui: &mut Ui, pal: &Theme, title: &str, entries: usize, ticked: usize, asked: &mut Vec<Command>, main: impl FnOnce(&mut Self, &mut Ui, &mut Vec<Command>)) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(title).size(14.0).strong().color(pal.text));
            ui.label(RichText::new(tn("packageManager.bundle.entries", entries as u64, &[])).size(13.0).color(pal.label));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(egui::Button::new(RichText::new(tr("packageManager.bundle.close")).size(12.5)).fill(egui::Color32::TRANSPARENT).min_size(egui::vec2(0.0, 26.0))).clicked() {
                    asked.push(Command::CloseBundle);
                }
                self.export_button(ui, ticked, asked);
                main(self, ui, asked);
            });
        });
    }

    /// "Export for winget…": the ticked entries as a `winget export` file,
    /// which `winget import` installs without the app.
    fn export_button(&self, ui: &mut Ui, ticked: usize, asked: &mut Vec<Command>) {
        if ui.add_enabled(ticked > 0, egui::Button::new(RichText::new(tr("packageManager.bundle.export")).size(12.5)).min_size(egui::vec2(0.0, 26.0))).clicked() {
            let default = self.bundle_folder().join(format!("winget-packages.{}", JSON_FILE.extension));
            asked.extend(self.context.as_ref().and_then(|c| on_picked(c.pick_save_as(&JSON_FILE, &default.to_string_lossy()), |path| Command::ExportWinget(path.into()))));
        }
    }
}

// The rows of a bundle being made or opened.
pub(in crate::addons::package_manager) fn rows_of(view: &mut BundleView) -> Option<&mut Vec<Row>> {
    match view {
        BundleView::Draft { rows, .. } | BundleView::Opened { rows, .. } => Some(rows),
        _ => None,
    }
}

/// Unticks the entries of the bundle shown that cannot be installed (the
/// catalogs active on this PC became known after it was opened).
pub(in crate::addons::package_manager) fn untick_problems(st: &mut State) {
    let State { bundle, inactive_catalogs, sources, .. } = st;
    if let Some(rows) = bundle.as_mut().and_then(rows_of) {
        for row in rows.iter_mut().filter(|r| r.entry.problem(*sources, inactive_catalogs).is_some()) {
            row.ticked = false;
        }
    }
}

/// Shows `text` under the bundle being made or opened.
pub(in crate::addons::package_manager) fn say(view: &mut BundleView, text: String) {
    match view {
        BundleView::Draft { note, .. } => *note = Some(text),
        BundleView::Opened { notes, .. } => notes.push(text),
        _ => {}
    }
}

/// A scope as the bundle's scope choice shows it (None: the default).
fn scope_label(scope: Option<Scope>) -> &'static str {
    match scope {
        None => tr("packageManager.bundle.defaultScope"),
        Some(Scope::User) => tr("packageManager.bundle.scopeUser"),
        Some(Scope::Machine) => tr("packageManager.bundle.scopeMachine"),
    }
}

/// The entries of a bundle, a row each: the tick, the name (and why its
/// catalog cannot install it, or the equivalent it installs as), then the
/// catalog, id, version and scope, or the link of a manual entry.
fn draw_rows(ui: &mut Ui, pal: &Theme, rows: &[Row], sources: Sources, inactive: &[String], asked: &mut Vec<Command>) {
    table_line(ui, &BUNDLE_COLS, 26.0, true, false, |i, ui| {
        if let Some(heading) = ["", tr("packageManager.columns.name"), tr("packageManager.columns.catalog"), tr("packageManager.bundle.idOrLink"), tr("packageManager.columns.version"), tr("packageManager.bundle.scope")].get(i) {
            ui.label(RichText::new(*heading).size(12.0).color(pal.label));
        }
    });
    for (i, row) in rows.iter().enumerate() {
        let problem = row.entry.problem(sources, inactive);
        let matched = row.entry.equivalent(sources, inactive).map(|(catalog, id)| tf("packageManager.bundle.installsAs", &[("catalog", &catalog), ("id", &id)]));
        let height = if problem.is_some() || matched.is_some() { 42.0 } else { 34.0 };
        table_line(ui, &BUNDLE_COLS, height, false, false, |col, ui| match (col, &row.entry) {
            (0, _) => {
                let mut tick = row.ticked;
                if ui.add_enabled(problem.is_none(), egui::Checkbox::without_text(&mut tick)).changed() {
                    asked.push(Command::TickBundleEntry(i, tick));
                }
            }
            (1, entry) => {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    cell_text(ui, entry.name(), pal.text, false);
                    if let Some(p) = &problem {
                        cell_text(ui, p, pal.amber, false);
                    } else if let Some(m) = &matched {
                        cell_text(ui, m, pal.label, false);
                    }
                });
            }
            (2, Entry::Package { catalog, .. }) => cell_text(ui, catalog, pal.label, false),
            (2, Entry::Manual { .. }) => cell_text(ui, tr("packageManager.bundle.manual"), pal.label, false),
            (3, Entry::Package { id, .. }) => cell_text(ui, id, pal.label, true),
            (3, Entry::Manual { url, .. }) => cell_text(ui, url, pal.link, false),
            (4, Entry::Package { pin, .. }) => {
                // Empty: the latest version; a refused one is said in a note.
                let mut version = pin.version.clone().unwrap_or_default();
                let width = ui.available_width();
                if ui.add(egui::TextEdit::singleline(&mut version).hint_text(tr("packageManager.bundle.latest")).desired_width(width)).changed() {
                    asked.push(Command::SetBundleVersion(i, version));
                }
            }
            (4, Entry::Manual { .. }) => cell_text(ui, tr("packageManager.bundle.byHand"), pal.label, false),
            (5, Entry::Package { pin, .. }) => {
                let shown = scope_label(pin.scope);
                let width = ui.available_width();
                egui::ComboBox::from_id_salt(("package-manager-bundle-scope", i)).width(width).selected_text(shown).show_ui(ui, |ui| {
                    for (scope, text) in [None, Some(Scope::User), Some(Scope::Machine)].map(|s| (s, scope_label(s))) {
                        if ui.selectable_label(pin.scope == scope, text).clicked() && pin.scope != scope {
                            asked.push(Command::SetBundleScope(i, scope));
                        }
                    }
                });
            }
            _ => {}
        });
    }
}
