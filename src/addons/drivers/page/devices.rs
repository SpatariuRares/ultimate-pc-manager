//! The device list and the side panel of the selected device.

use super::*;

impl DriversPage {
    /// The device list: only the rows in view are built, the rest of the
    /// scroll area is reserved from the heights worked out with the rows.
    pub(super) fn device_list(&mut self, ui: &mut Ui, actions: &mut Vec<Action>, view: &Derived, idle: bool) {
        let th = theme::of_ui(ui);
        let updates = view.updates.as_deref();

        let w = ui.available_width();
        let fixed = [140.0, 110.0, 130.0];
        let gap = 12.0;
        let flex = (w - fixed.iter().sum::<f32>() - gap * 4.0 - 20.0).max(200.0);
        let cols = [flex * 0.66, flex * 0.34, fixed[0], fixed[1], fixed[2]];
        let xs: Vec<f32> = cols.iter().scan(10.0, |x, c| {
            let start = *x;
            *x += c + gap;
            Some(start)
        }).collect();

        // Header
        let (hr, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
        let offered = self.drv.offers();
        // The last column compares with the update search where there is one.
        let last = if offered.search_updates { WORDS.update_column } else { "drivers.columns.class" };
        for (i, h) in ["drivers.columns.driver", "drivers.columns.maker", "drivers.columns.version", "drivers.columns.date", last].iter().enumerate() {
            ui.painter().text(Pos2::new(hr.left() + xs[i], hr.center().y), Align2::LEFT_CENTER, tr(h), text(12.0), th.label);
        }
        ui.painter().rect_filled(Rect::from_min_size(Pos2::new(hr.left(), hr.bottom() - 1.0), vec2(w, 1.0)), CornerRadius::ZERO, th.line);

        let mut clicked: Option<String> = None;
        let mut device_pick: Option<DeviceConfirm> = None;
        let gap_y = ui.spacing().item_spacing.y;
        let items = &view.items;
        let top = |i: usize| view.tops[i] + i as f32 * gap_y;
        let total = items.last().map_or(0.0, |last| top(items.len() - 1) + last.height());
        egui::ScrollArea::vertical().id_salt(("drv-device-list", self.drv_ui.scope == Scope::Hardware)).auto_shrink([false, false]).show_viewport(ui, |ui, viewport| {
            let origin = ui.cursor().min;
            ui.allocate_rect(Rect::from_min_size(origin, vec2(w, total)), Sense::hover());
            if self.drv_ui.scroll_to_selected {
                let at = items.iter().position(|it| matches!(it, Item::Device(r) if self.drv_ui.selected_device.as_deref() == Some(view.devices[r.dev].instance_id.as_str())));
                if let Some(i) = at {
                    ui.scroll_to_rect(Rect::from_min_size(origin + vec2(0.0, top(i)), vec2(w, items[i].height())), Some(Align::Center));
                    self.drv_ui.scroll_to_selected = false;
                }
            }
            // The first index where `keeps_going` stops holding (items are in order).
            let boundary = |keeps_going: &dyn Fn(usize) -> bool| {
                let (mut lo, mut hi) = (0, items.len());
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    if keeps_going(mid) {
                        lo = mid + 1;
                    } else {
                        hi = mid;
                    }
                }
                lo
            };
            let first = boundary(&|i| top(i) + items[i].height() < viewport.min.y);
            let last = boundary(&|i| top(i) <= viewport.max.y);
            for (i, item) in items.iter().enumerate().take(last).skip(first) {
                let r = Rect::from_min_size(origin + vec2(0.0, top(i)), vec2(w, item.height()));
                let row = match item {
                    Item::Kind { name, count } => {
                        let t = ui.painter().text(Pos2::new(r.left() + 10.0, r.bottom() - 6.0), Align2::LEFT_BOTTOM, tr(name), FontId::proportional(13.5), th.text);
                        ui.painter().text(Pos2::new(t.right() + 8.0, r.bottom() - 6.0), Align2::LEFT_BOTTOM, count.to_string(), text(12.0), th.faint);
                        continue;
                    }
                    Item::Device(row) => row,
                };
                let d = &view.devices[row.dev];
                let upd = view.update_of(row);
                let resp = ui.interact(r, ui.id().with(("drv-device", d.instance_id.as_str())), Sense::click());
                let selected = self.drv_ui.selected_device.as_deref() == Some(d.instance_id.as_str());
                let p = ui.painter();
                parts::row_fill(p, r, selected, resp.hovered());
                let sub = row.sub.map(|s| match s {
                    Sub::OlderOffer => (tf(WORDS.updates.older_offer, &[("version", &upd.map(|u| u.version.as_str()).unwrap_or_default())]), th.faint),
                    Sub::CheckMaker => (tn("drivers.list.checkMaker", row.check.unwrap_or_default() as u64, &[]), th.amber),
                    Sub::Folded => (tn("drivers.list.folded", row.count as u64, &[]), th.faint),
                    Sub::NotConnected => (tr("drivers.list.notConnected").to_string(), th.faint),
                    Sub::Problem => (problems::shown_row_text(d), th.red),
                });
                let y1 = if sub.is_some() { r.top() + 12.0 } else { r.center().y };
                let cell = |i: usize, s: &str, col: Color32| {
                    let s = fit(p, s, &text(13.0), cols[i]);
                    p.text(Pos2::new(r.left() + xs[i], y1), Align2::LEFT_CENTER, s, text(13.0), col);
                };
                cell(0, &d.name, if selected { th.on_selected } else { th.text });
                cell(1, &d.provider, th.soft);
                cell(2, &d.version, th.soft);
                let (date, date_col) = if let Some(shipped) = shipped_with_system(d, WORDS) {
                    (shipped.to_string(), th.faint)
                } else if row.check.is_some() {
                    (d.date.clone(), th.amber)
                } else {
                    (d.date.clone(), th.soft)
                };
                cell(3, &date, date_col);
                match (updates, upd) {
                    _ if !offered.search_updates => cell(4, &d.class, th.soft),
                    (None, _) => {}
                    (Some(_), Some(u)) if u.worth_installing() => cell(4, &tf("drivers.list.new", &[("version", &u.version)]), th.amber),
                    (Some(_), _) => cell(4, tr("drivers.list.upToDate"), th.green),
                }
                if let Some((s, col)) = &sub {
                    let s = fit(p, s, &text(11.5), cols[0] + cols[1]);
                    // A faint explaining line turns light blue on the selection.
                    let col = if *col == th.faint { parts::sub_colour(&th, selected) } else { *col };
                    p.text(Pos2::new(r.left() + xs[0], r.top() + 29.0), Align2::LEFT_CENTER, s, text(11.5), col);
                }
                if resp.clicked() {
                    clicked = Some(d.instance_id.clone());
                }
                let details = device_details(d, upd, device_signature(d, &view.signatures));
                let inf = d.inf_path();
                let name = d.name.clone();
                let device_actions = [drivers::DeviceAction::Rollback, drivers::DeviceAction::toggle_for(d), drivers::DeviceAction::Restart];
                resp.context_menu(|ui| {
                    if offered.reads_store && ui.button(tr("drivers.actions.openFolder")).clicked() {
                        actions.push(Action::OpenLocation(inf.clone()));
                        ui.close();
                    }
                    if ui.button(tr("drivers.actions.copyDetails")).clicked() {
                        actions.push(Action::Copy(details.clone()));
                        ui.close();
                    }
                    if ui.button(tr("drivers.actions.searchOnline")).clicked() {
                        actions.push(Action::SearchOnline(format!("{name} driver")));
                        ui.close();
                    }
                    if !offered.device_actions {
                        return;
                    }
                    ui.separator();
                    ui.label(RichText::new(tr("drivers.actions.device")).size(11.5).color(th.faint));
                    for action in device_actions {
                        if crate::widgets::admin_menu_item(ui, action.label(), idle).clicked() {
                            device_pick = Some(DeviceConfirm::new(action, d));
                            ui.close();
                        }
                    }
                });
            }
        });
        if let Some(id) = clicked {
            self.drv_ui.selected_device = Some(id);
        }
        if device_pick.is_some() {
            self.drv_ui.confirm_device = device_pick;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn device_side(&mut self, ui: &mut Ui, actions: &mut Vec<Action>, devices: &[DeviceDriver], updates: Option<&[DriverUpdate]>, signatures: &SignatureBook, idle: bool) {
        let offered = self.drv.offers();
        let chosen = self.drv_ui.selected_device.clone().and_then(|id| devices.iter().find(|d| d.instance_id == id));
        if chosen.is_none() {
            empty_panel(ui, tr(if offered.search_updates { WORDS.updates.select_hint } else { DEVICE_EMPTY_NO_SEARCH }));
            return;
        }
        parts::SidePanel::new("drv-side").show(ui, chosen, |ui, d| {
            let th = theme::of_ui(ui);
            let upd = updates.and_then(|u| u.iter().find(|x| x.device.as_deref() == Some(d.instance_id.as_str())));
            let copies = devices.iter().filter(|o| o.name == d.name && o.version == d.version && o.provider == d.provider && (o.present || !d.present)).count();
            ui.label(RichText::new(&d.name).font(display(15.0)).color(th.text));
            let signature = device_signature(d, signatures);
            let state = if d.present { tf("drivers.panel.connected", &[("status", &d.status().to_lowercase())]) } else { tr("drivers.panel.notConnected").into() };
            ui.label(RichText::new(format!("{}, {state}", tr(kind_of(&d.class)))).size(12.0).color(th.label));
            ui.add_space(6.0);
            egui::Grid::new("drv-side-grid").striped(false).num_columns(2).spacing([14.0, 5.0]).show(ui, |ui| {
                let mut row = |k: &str, v: String| {
                    ui.label(RichText::new(k).color(th.label));
                    ui.add(egui::Label::new(v).wrap());
                    ui.end_row();
                };
                row(tr("drivers.details.maker"), or_dash(&d.provider));
                row(tr("drivers.details.version"), or_dash(&d.version));
                for (k, v) in signature_rows(signature) {
                    row(k, v);
                }
                row(tr("drivers.details.released"), shipped_with_system(d, WORDS).map_or_else(|| long_date(&d.date), String::from));
                row(tr("drivers.details.package"), or_dash(&d.inf));
                if let Some((k, v)) = driver_row(d, WORDS) {
                    row(k, v);
                }
                if copies > 1 {
                    row(tr("drivers.details.entries"), tn("drivers.details.identicalEntries", copies as u64, &[]));
                }
            });
            if problems::is_problem(d) {
                ui.add_space(8.0);
                self.problem_section(ui, d, upd, offered, idle);
            }
            ui.add_space(8.0);
            separator(ui);
            ui.add_space(8.0);
            match (updates, upd) {
                _ if !offered.search_updates => {}
                (None, _) => {
                    ui.label(RichText::new(tr(WORDS.updates.not_compared)).color(th.label));
                }
                (Some(_), Some(u)) if u.worth_installing() => {
                    ui.label(RichText::new(tr(WORDS.updates.newer_available)).strong().color(th.amber));
                    ui.add_space(4.0);
                    compare(ui, d, u);
                    ui.add_space(6.0);
                    if offered.install_updates {
                        if parts::admin_button(ui, tr("drivers.panel.installUpdate"), true, idle).clicked() {
                            self.drv_ui.confirm_job = Some(drivers::Redo::Updates(vec![u.id.clone()]));
                        }
                        ui.label(RichText::new(tf("drivers.panel.someNeedRestart", &[("who", &tr(WORDS.admin_prompt))])).size(11.5).color(th.label));
                    }
                }
                (Some(_), Some(u)) => {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                        tick(ui.painter(), r.center());
                        ui.label(RichText::new(tr("drivers.list.upToDate")).strong().color(th.green));
                    });
                    ui.label(RichText::new(tf(WORDS.updates.older_than_this, &[("version", &u.version)])).size(12.0).color(th.label));
                    if offered.install_updates && parts::admin_button(ui, &tf("drivers.panel.installAnyway", &[("version", &u.version)]), false, idle).clicked() {
                        self.drv_ui.confirm_older = Some(u.clone());
                    }
                }
                (Some(_), None) => {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                        tick(ui.painter(), r.center());
                        ui.label(RichText::new(tr(WORDS.updates.nothing_newer)).strong().color(th.green));
                    });
                }
            }
            if !offered.search_updates {
                // Without an update search there is nothing to compare the maker's site with.
            } else if let Some((maker, url)) = maker_downloads(d) {
                ui.add_space(4.0);
                ui.label(RichText::new(tf(WORDS.updates.maker_first, &[("maker", &maker)])).size(12.0).color(th.label));
                if ui.link(tf("drivers.panel.makerDownloads", &[("maker", &maker)])).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
            } else if check_the_maker(d, today(), self.old_years).is_some() {
                ui.add_space(4.0);
                ui.label(RichText::new(tf(WORDS.updates.maker_may, &[("date", &long_date(&d.date))])).size(12.0).color(th.label));
                if ui.link(tr("drivers.panel.searchNewer")).clicked() {
                    actions.push(Action::SearchOnline(format!("{} {} driver", d.provider, d.name)));
                }
            }
            if offered.device_actions {
                ui.add_space(8.0);
                separator(ui);
                ui.add_space(8.0);
                ui.label(RichText::new(tr("drivers.actions.device")).strong().color(th.soft));
                ui.add_space(4.0);
                ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                    for action in [drivers::DeviceAction::Rollback, drivers::DeviceAction::toggle_for(d), drivers::DeviceAction::Restart] {
                        if parts::admin_button(ui, action.label(), false, idle).clicked() {
                            self.drv_ui.confirm_device = Some(DeviceConfirm::new(action, d));
                        }
                    }
                });
                if let Some(kind) = drivers::protected_kind(&d.class) {
                    ui.label(RichText::new(tf("drivers.panel.protected", &[("kind", &tr(kind))])).size(11.5).color(th.amber));
                }
            }
            ui.add_space(10.0);
            ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                if offered.reads_store && parts::outline_button(ui, tr("drivers.actions.openFolder"), true).clicked() {
                    actions.push(Action::OpenLocation(d.inf_path()));
                }
                if offered.device_manager && parts::outline_button(ui, tr("drivers.actions.openDeviceManager"), true).clicked() {
                    self.open_device_manager();
                }
                if parts::outline_button(ui, tr("drivers.actions.copyDetails"), true).clicked() {
                    actions.push(Action::Copy(device_details(d, upd, signature)));
                }
            });
        });
    }

    /// The side panel's problem section: the code in plain words and what to
    /// try, linked to the page's own action when it has one.
    pub(super) fn problem_section(&mut self, ui: &mut Ui, d: &DeviceDriver, upd: Option<&DriverUpdate>, offered: Offered, idle: bool) {
        let th = theme::of_ui(ui);
        let p = problems::explain(d.problem);
        ui.label(RichText::new(tf("drivers.problems.code", &[("code", &p.code), ("explanation", &tr(p.explanation))])).strong().color(th.red));
        let Some(fix) = p.fix else { return };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new(tr("drivers.problems.try")).size(12.0).color(th.label));
            // The action the suggestion links to, when this page has it for this device.
            let device_action = match fix {
                problems::Fix::Restart => Some(drivers::DeviceAction::Restart),
                problems::Fix::Enable => Some(drivers::DeviceAction::toggle_for(d)).filter(|a| *a == drivers::DeviceAction::Enable),
                problems::Fix::Driver => None,
            }
            .filter(|_| offered.device_actions);
            let update = if fix == problems::Fix::Driver && offered.install_updates { upd.filter(|u| u.worth_installing()) } else { None };
            if device_action.is_some() || update.is_some() {
                if ui.add_enabled(idle, egui::Link::new(RichText::new(tr(fix.text())).size(12.0))).clicked() {
                    if let Some(action) = device_action {
                        self.drv_ui.confirm_device = Some(DeviceConfirm::new(action, d));
                    } else if let Some(u) = update {
                        self.drv_ui.confirm_job = Some(drivers::Redo::Updates(vec![u.id.clone()]));
                    }
                }
            } else {
                ui.label(RichText::new(tr(fix.text())).size(12.0).color(th.soft));
            }
        });
    }
}

/// Identical entries (same name, version and maker) become one row.
/// Takes indexes into `devices` and gives back (index, how many) per row.
pub(super) fn fold(devices: &[DeviceDriver], idx: Vec<usize>) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for i in idx {
        let d = &devices[i];
        let same = |o: &DeviceDriver| o.name == d.name && o.version == d.version && o.provider == d.provider;
        match out.iter_mut().find(|f| same(&devices[f.0])) {
            Some(f) => {
                f.1 += 1;
                // Prefer showing an entry that is plugged in.
                if !devices[f.0].present && d.present {
                    f.0 = i;
                }
            }
            None => out.push((i, 1)),
        }
    }
    out
}

/// Installed and offered side by side, the part of the version that
/// changes highlighted.
pub(super) fn compare(ui: &mut Ui, d: &DeviceDriver, u: &DriverUpdate) {
    let th = theme::of_ui(ui);
    egui::Grid::new("drv-compare").striped(false).num_columns(3).spacing([12.0, 6.0]).show(ui, |ui| {
        ui.label("");
        ui.label(RichText::new(tr("drivers.compare.installed")).size(12.0).color(th.label));
        ui.label(RichText::new(tr(WORDS.updates.offered_column)).size(12.0).color(th.amber));
        ui.end_row();
        ui.label(RichText::new(tr("drivers.details.version")).color(th.label));
        let version = |ui: &mut Ui, v: &str, other: &str, col: Color32| {
            let (head, tail) = split_version(v, other);
            let mut job = egui::text::LayoutJob::default();
            job.append(&head, 0.0, egui::TextFormat { font_id: display(13.0), color: th.faint, ..Default::default() });
            job.append(&tail, 0.0, egui::TextFormat { font_id: display(13.0), color: col, ..Default::default() });
            ui.label(job);
        };
        version(ui, &d.version, &u.version, th.text);
        version(ui, &u.version, &d.version, th.amber);
        ui.end_row();
        ui.label(RichText::new(tr("drivers.details.released")).color(th.label));
        ui.label(long_date(&d.date));
        ui.label(long_date(&u.date));
        ui.end_row();
        ui.label(RichText::new(tr("drivers.compare.download")).color(th.label));
        ui.label(RichText::new(tr("drivers.compare.onThisPc")).color(th.faint));
        ui.label(fmt_size(u.size as u64));
        ui.end_row();
    });
}

pub(super) fn or_dash(s: &str) -> String {
    if s.is_empty() { "\u{2014}".into() } else { s.to_string() }
}


/// What the signature check found for a device's driver: its INF.
pub(super) fn device_signature<'a>(d: &DeviceDriver, signatures: &'a SignatureBook) -> Option<&'a Signature> {
    if d.inf.is_empty() {
        return None;
    }
    signatures.of(&d.inf_path())
}

/// The Signature row (what the check found) and, when there is one, the
/// Signer row (who signed), as both detail panels show them.
pub(super) fn signature_rows(signature: Option<&Signature>) -> Vec<(&'static str, String)> {
    let mut rows = vec![(tr("drivers.columns.signature"), signature_text(signature))];
    if let Some(signer) = signature.and_then(Signature::signer) {
        rows.push((tr("drivers.columns.signer"), signer.to_string()));
    }
    rows
}

pub(super) fn device_details(d: &DeviceDriver, u: Option<&DriverUpdate>, signature: Option<&Signature>) -> String {
    let fields = [
        (tr("drivers.copy.device"), d.name.clone()),
        (tr("drivers.copy.class"), d.class.clone()),
        (tr("drivers.copy.manufacturer"), d.manufacturer.clone()),
        (tr("drivers.columns.provider"), d.provider.clone()),
        (tr("drivers.columns.version"), d.version.clone()),
        (tr("drivers.columns.date"), d.date.clone()),
        ("INF", d.inf.clone()),
        (tr("drivers.copy.service"), d.service.clone()),
        (tr("drivers.copy.status"), d.status()),
        (tr("drivers.copy.instanceId"), d.instance_id.clone()),
        (tr("drivers.copy.hardwareIds"), d.hardware_ids.join("; ")),
    ];
    let mut s: String = fields.iter().map(|(k, v)| format!("{k}: {v}\n")).collect();
    for (k, v) in signature_rows(signature) {
        s.push_str(&format!("{k}: {v}\n"));
    }
    if let Some(u) = u {
        let what = tr(if u.worth_installing() { "drivers.copy.newer" } else { "drivers.copy.notNewer" });
        s.push_str(&format!("{}\n", tf(WORDS.updates.details_line, &[("title", &u.title), ("version", &u.version), ("comparison", &what)])));
    }
    s
}
