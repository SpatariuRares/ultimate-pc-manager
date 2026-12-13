//! One frame of the page: the tabs, the security strip and the drivers band.

use super::*;

impl DriversPage {
    /// Draws the page below the app's header (title, Refresh).
    pub fn ui(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let th = theme::of_ui(ui);
        self.opened();
        self.settle_hash(actions);
        let st = self.drv.lock();
        let devices = st.devices.clone();
        let kernel = st.kernel.clone();
        let updates = st.updates.clone();
        let busy = st.busy.clone();
        let message = st.message.clone();
        let refused = st.busy_refused;
        let output = st.output.clone();
        let reboot = st.reboot_required;
        let listing = st.listing;
        let devices_error = st.devices_error.clone();
        let kernel_error = st.kernel_error.clone();
        let checked_at = st.checked_at.clone();
        let listed_at = st.listed_at.clone();
        let security = st.security.clone();
        let store = st.store.clone();
        let store_error = st.store_error.clone();
        let store_reading = st.store_reading;
        let filter_read = st.filters.clone();
        let signatures = st.signatures.clone();
        drop(st);
        let admin = self.context.is_admin();
        let idle = self.job_free();
        let offered = self.drv.offers();
        if !self.drv_ui.scope.shown(offered) {
            self.drv_ui.scope = Scope::Hardware;
        }
        let view = self.derived(&devices, &kernel, &updates, &signatures);

        // ------------------------------------------------ actions (the app's header has the title and Refresh)
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let more = ui.add(egui::Button::new(format!("{}      ", tr("drivers.menu.more"))).min_size(vec2(0.0, 32.0)));
                let c = Pos2::new(more.rect.right() - 16.0, more.rect.center().y);
                parts::chevron_down(ui.painter(), c);
                egui::Popup::menu(&more).show(|ui| {
                    ui.set_min_width(260.0);
                    if offered.install_package && parts::admin_button(ui, tr("drivers.menu.installInf"), false, idle).clicked() {
                        let picked = self.context.pick_open_file(&[drivers::INF_FILE, crate::platform::ANY_FILE], None);
                        if let Some(p) = self.chosen(picked) {
                            self.drv_ui.confirm_job = Some(drivers::Redo::Inf(p));
                        }
                        ui.close();
                    }
                    if offered.scan_hardware && parts::admin_button(ui, tr("drivers.menu.scan"), false, idle).clicked() {
                        self.drv.scan();
                        ui.close();
                    }
                    if ui.add(egui::Button::new(format!("      {}", tr("drivers.menu.exportCsv"))).min_size(vec2(0.0, 32.0))).clicked() {
                        self.export_drivers_csv(&devices, &kernel, updates.as_deref(), &signatures, offered.search_updates);
                        ui.close();
                    }
                });
                ui.add_space(8.0);
                if offered.back_up_packages && parts::admin_button(ui, tr(BACKUP_ALL_LABEL), false, idle).clicked() {
                    self.drv_ui.confirm_backup = Some(BackupAsk { names: None, folder: self.drv_ui.backup_folder.clone() });
                }
            });
        });
        ui.add_space(8.0);

        if offered.search_updates {
            self.drivers_band(ui, offered, &devices, updates.as_deref(), busy.as_deref(), message.as_ref(), refused, reboot, &checked_at, idle, view.problem_count);
        } else {
            // No update search, so no band: the problems and the last job's lines stay.
            let told = if idle { message.as_ref().map(|(m, err)| (m.as_str(), *err)) } else { refused.then_some((tr(BUSY_TEXT), true)) };
            if problem_count_line(ui, view.problem_count, idle) {
                self.show_problems();
            }
            job_lines(ui, told, reboot);
        }
        if !output.is_empty() {
            egui::CollapsingHeader::new(RichText::new(tr("drivers.page.lastOutput")).color(th.label)).id_salt("drv-output").show(ui, |ui| {
                ui.label(RichText::new(&output).monospace().size(11.0));
            });
        }
        ui.add_space(8.0);
        self.security_strip(ui, security.as_ref());
        ui.add_space(12.0);

        // ------------------------------------------------ scope row
        ui.horizontal(|ui| {
            let mut scopes = vec![(Scope::Hardware, tr("drivers.tabs.hardware"), view.hardware_count), (Scope::Builtin, tr(WORDS.builtin_tab), view.builtin_count)];
            // The scope shows only while there is a problem to list (or it is the chosen one).
            if view.problem_count > 0 || self.drv_ui.scope == Scope::Problems {
                scopes.push((Scope::Problems, tr("drivers.tabs.problems"), view.problem_count));
            }
            scopes.extend([
                (Scope::Kernel, tr("drivers.tabs.kernel"), kernel.len()),
                (Scope::Store, tr("drivers.tabs.store"), store.len()),
                (Scope::Filters, tr("drivers.tabs.filters"), filter_read.as_deref().map_or(0, filters_count)),
            ]);
            scopes.retain(|(scope, _, _)| scope.shown(offered));
            if let Some(scope) = parts::ScopeGroup::new(self.drv_ui.scope, &scopes).alert(Scope::Problems).show(ui).clicked {
                self.drv_ui.scope = scope;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if matches!(self.drv_ui.scope, Scope::Hardware | Scope::Builtin) {
                    ui.checkbox(&mut self.drv_ui.show_disconnected, tr("drivers.page.showDisconnected"));
                    ui.add_space(8.0);
                }
                let hint = match self.drv_ui.scope {
                    Scope::Kernel => KERNEL_FILTER_HINT,
                    Scope::Store => STORE_FILTER_HINT,
                    Scope::Filters => FILTER_NAME_HINT,
                    _ => DEVICE_FILTER_HINT,
                };
                crate::widgets::search_field(ui, &mut self.drv_ui.search, tr(hint), 240.0);
            });
        });
        if self.drv_ui.scope == Scope::Kernel {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (s, n) in &view.kernel_counts {
                    ui.selectable_value(&mut self.drv_ui.kernel_filter, *s, format!("{}  {}", s.label(), n));
                }
                ui.add_space(12.0);
                let shown = view.kernel_rows.len();
                ui.label(RichText::new(tn("drivers.kernel.shown", shown as u64, &[])).color(th.label).size(12.0));
                if !listed_at.is_empty() {
                    ui.label(RichText::new(tf("drivers.kernel.updated", &[("time", &listed_at)])).color(th.faint).size(12.0));
                }
            });
        }
        if self.drv_ui.scope == Scope::Filters {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("drivers.tabs.filters")).strong().color(th.soft));
                ui.label(RichText::new(tr(filters::FILTERS_INTRO)).size(12.0).color(th.label));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(tr(filters::FILTERS_READ_ONLY)).size(12.0).color(th.faint));
                });
            });
        }
        ui.add_space(10.0);

        // ------------------------------------------------ list + side panel
        // A click or a keystroke above may have changed the filter.
        let view = self.derived(&devices, &kernel, &updates, &signatures);
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let side_w = 350.0f32.min(area.width() * 0.36);
        let list_rect = Rect::from_min_max(area.min, Pos2::new(area.right() - side_w - 16.0, area.bottom()));
        let side_rect = Rect::from_min_max(Pos2::new(area.right() - side_w, area.top()), area.max);
        let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list_rect));
        let mut side_ui = ui.new_child(egui::UiBuilder::new().max_rect(side_rect));
        match self.drv_ui.scope {
            Scope::Kernel => {
                self.kernel_list(&mut list_ui, actions, &view, admin, listing, kernel_error.as_deref());
                self.kernel_side(&mut side_ui, actions, &kernel, &signatures, admin, idle);
            }
            Scope::Store => {
                let list = self.store_view(&store);
                self.drv_ui.ticked.keep_only(&store);
                self.store_list(&mut list_ui, actions, &list, store_reading, store_error.as_deref(), idle);
                self.store_side(&mut side_ui, actions, &list, idle);
            }
            Scope::Filters => {
                self.filter_list(&mut list_ui, filter_read.as_deref());
                empty_panel(&mut side_ui, tr(filters::FILTERS_SIDE));
            }
            scope => {
                let searching = !self.drv_ui.search.trim().is_empty();
                let note = list_note(listing, devices_error.as_deref(), devices.len(), view.matching, searching);
                if let Some(note) = note {
                    show_note(&mut list_ui, &note, scope);
                } else {
                    self.device_list(&mut list_ui, actions, &view, idle);
                }
                self.device_side(&mut side_ui, actions, &devices, updates.as_deref(), &signatures, idle);
            }
        }

        self.drivers_dialogs(ui);
    }

    /// The read-only "Security" strip under the status band: Memory
    /// integrity and the vulnerable-driver blocklist, and a link to Windows
    /// Security, where they are changed. The page never writes them.
    pub(super) fn security_strip(&mut self, ui: &mut Ui, reading: Option<&drivers::SecurityReading>) {
        let th = theme::of_ui(ui);
        let view = drivers::security_view(reading);
        let words = drivers::security_words();
        let mut open = false;
        crate::widgets::strip(ui, |ui| {
            ui.label(RichText::new(tr("drivers.page.security")).size(12.0).strong().color(th.soft));
            for (name, state) in view.items {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let color = match state {
                        Some(drivers::Setting::On) => th.green,
                        Some(drivers::Setting::Off) => th.amber,
                        _ => th.faint,
                    };
                    crate::widgets::dot(ui, color);
                    ui.label(RichText::new(format!("{name}:")).size(12.0).color(th.soft));
                    if let Some(state) = state {
                        ui.label(RichText::new(tr(state.text())).size(12.0).strong().color(th.soft));
                    }
                });
            }
            if !view.note.is_empty() {
                ui.label(RichText::new(&view.note).size(12.0).color(th.label));
            }
            if let Some((text, _)) = words.link {
                if ui.link(RichText::new(tr(text)).size(12.0)).clicked() {
                    open = true;
                }
            }
            ui.label(RichText::new(tr(words.read_only)).size(12.0).color(th.faint));
        });
        if open {
            self.open_security_settings();
        }
    }

    /// Opens where the band's settings are changed (Windows Security's core
    /// isolation page, or Privacy & Security in System Settings); a failure
    /// is told in the status bar.
    pub fn open_security_settings(&mut self) {
        let Some((_, link)) = drivers::security_words().link else { return };
        if let Err(e) = self.context.open(link) {
            self.say(e);
        }
    }

    /// The status band: the page's answer and its main action.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn drivers_band(
        &mut self,
        ui: &mut Ui,
        offered: Offered,
        devices: &[DeviceDriver],
        updates: Option<&[DriverUpdate]>,
        busy: Option<&str>,
        message: Option<&(String, bool)>,
        refused: bool,
        reboot: bool,
        checked_at: &str,
        idle: bool,
        problem_count: usize,
    ) {
        let th = theme::of_ui(ui);
        let newer: Vec<&DriverUpdate> = updates.map(|u| u.iter().filter(|x| x.worth_installing()).collect()).unwrap_or_default();
        let older: Vec<&DriverUpdate> = updates.map(|u| u.iter().filter(|x| !x.worth_installing() && x.blocked.is_none()).collect()).unwrap_or_default();
        let blocked: Vec<&DriverUpdate> = updates.map(|u| u.iter().filter(|x| x.blocked.is_some()).collect()).unwrap_or_default();
        let device = |u: &DriverUpdate| u.device.as_ref().and_then(|id| devices.iter().find(|d| &d.instance_id == id));
        let mut select: Option<String> = None;
        let mut show_problems = false;

        let n = newer.len();
        let (mark, headline) = if let Some(b) = busy {
            (Mark::Busy, b.to_string())
        } else if updates.is_none() {
            (Mark::None, tr(WORDS.updates.not_checked).to_string())
        } else if newer.is_empty() {
            (Mark::Tick, tr(WORDS.updates.all_up_to_date).to_string())
        } else {
            (Mark::Dot(th.amber), tn(WORDS.ready_headline, n as u64, &[]))
        };
        let mut band = StatusBand::new(mark, &headline).actions_width(270.0);
        if busy.is_some() {
            band = band.sub(tr("drivers.band.keepUsing"));
        } else if updates.is_none() {
            band = band.sub(tr(WORDS.updates.check_explained));
        } else if newer.is_empty() {
            band = band.sub(tr("drivers.band.makerSite"));
        }
        band.show(ui, |ui, area| match area {
            BandArea::Body => {
                show_problems = problem_count_line(ui, problem_count, idle);
                if idle && !newer.is_empty() {
                    for u in newer.iter().take(3) {
                        let dev = device(u);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 14.0;
                            let name = dev.map(|d| d.name.clone()).unwrap_or_else(|| u.model.clone());
                            let r = ui.add(egui::Label::new(RichText::new(name).size(14.0).color(th.soft)).sense(Sense::click()));
                            if let Some(d) = dev {
                                if r.on_hover_text(tr("drivers.band.showDriver")).clicked() {
                                    select = Some(d.instance_id.clone());
                                }
                            }
                            // The installed version: the matched driver's, else the one the search told (firmware).
                            let have = dev.map(|d| d.version.as_str()).or_else(|| Some(u.current_version.as_str()).filter(|v| !v.is_empty()));
                            if let Some(have) = have {
                                ui.label(RichText::new(have).font(display(n_font(n))).color(th.label));
                                let (ar, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
                                crate::widgets::icons::draw_glyph(ui.painter(), ar.center(), 15.0, "arrow-right", crate::widgets::icons::Ink::Theme);
                            }
                            ui.label(RichText::new(if u.version.is_empty() { &u.date } else { &u.version }).font(display(n_font(n))).color(th.amber));
                        });
                        if !u.notes.is_empty() {
                            ui.label(RichText::new(&u.notes).size(12.5).color(th.soft));
                        }
                        match u.after {
                            AfterInstall::Nothing => {}
                            AfterInstall::Restart => {
                                ui.label(RichText::new(tr("drivers.band.needsRestart")).size(12.0).color(th.label));
                            }
                            AfterInstall::Shutdown => {
                                ui.label(RichText::new(tr("drivers.band.needsShutdown")).size(12.0).color(th.label));
                            }
                        }
                    }
                    if n > 3 {
                        ui.label(RichText::new(tf("drivers.band.andMore", &[("count", &(n - 3))])).color(th.label));
                    }
                    // A firmware release can come without a date or size.
                    if n == 1 && !newer[0].date.is_empty() {
                        let u = newer[0];
                        ui.label(
                            RichText::new(tf(WORDS.updates.download_from, &[("provider", &u.provider), ("date", &long_date(&u.date)), ("size", &fmt_size(u.size as u64))]))
                                .size(12.0)
                                .color(th.label),
                        );
                    }
                }
                // While a job runs only the refusal of another one is told; the last outcome comes back when the page is free.
                let told = if idle { message.map(|(m, err)| (m.as_str(), *err)) } else { refused.then_some((tr(BUSY_TEXT), true)) };
                job_lines(ui, told, reboot);
                // Updates that cannot install now (a firmware device's problem): why, never offered.
                if idle {
                    for u in &blocked {
                        let why = u.blocked.as_deref().unwrap_or_default();
                        ui.label(RichText::new(format!("{} {}: {why}", u.model, u.version)).size(12.5).color(th.soft));
                    }
                }
                if !older.is_empty() && idle {
                    ui.add_space(4.0);
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                    ui.painter().rect_filled(r, CornerRadius::ZERO, th.line);
                    for u in &older {
                        let dev = device(u);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let name = dev.map(|d| d.name.clone()).unwrap_or_else(|| u.model.clone());
                            let have = dev
                                .map(|d| tf("drivers.band.olderThanYours", &[("version", &d.version)]))
                                .unwrap_or_else(|| tr("drivers.band.notNewer").into());
                            ui.label(RichText::new(tf(WORDS.updates.also_offers, &[("name", &name), ("version", &u.version), ("comparison", &have)])).size(12.5).color(th.soft));
                            if offered.install_updates && ui.link(RichText::new(tr("drivers.band.installAnyway")).size(12.5)).clicked() {
                                self.drv_ui.confirm_older = Some((*u).clone());
                            }
                        });
                    }
                }
            }
            BandArea::Actions => {
                if updates.is_none() || !idle {
                    if parts::primary_button(ui, tr("drivers.band.check"), idle).clicked() {
                        self.drv.check_updates();
                    }
                    ui.label(RichText::new(tr(WORDS.updates.searches)).size(11.5).color(th.label));
                } else {
                    if offered.install_updates && !newer.is_empty() {
                        let label = tn("drivers.band.install", newer.len() as u64, &[]);
                        if parts::admin_button(ui, &label, true, idle).clicked() {
                            self.drv_ui.confirm_job = Some(drivers::Redo::Updates(newer.iter().map(|u| u.id.clone()).collect()));
                        }
                        ui.label(RichText::new(tr(WORDS.admin_prompt)).size(11.5).color(th.label));
                        ui.add_space(6.0);
                    }
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add_enabled(idle, egui::Button::new(RichText::new(tr("drivers.band.checkAgain")).color(th.link)).min_size(vec2(0.0, 28.0))).clicked() {
                                self.drv.check_updates();
                            }
                            ui.label(RichText::new(tf("drivers.band.checkedAt", &[("time", &short_time(checked_at))])).size(12.0).color(th.label));
                        });
                    });
                }
            }
            BandArea::Below => {}
        });

        if show_problems {
            self.show_problems();
        }
        if let Some(id) = select {
            if let Some(d) = devices.iter().find(|d| d.instance_id == id) {
                self.drv_ui.scope = if d.third_party() { Scope::Hardware } else { Scope::Builtin };
                if !d.present {
                    self.drv_ui.show_disconnected = true;
                }
                self.drv_ui.search.clear();
            }
            self.drv_ui.selected_device = Some(id);
            self.drv_ui.scroll_to_selected = true;
        }
    }

    /// Opens the Problems tab, unfiltered.
    pub(super) fn show_problems(&mut self) {
        self.drv_ui.scope = Scope::Problems;
        self.drv_ui.search.clear();
    }
}
