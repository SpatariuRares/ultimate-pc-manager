//! The kernel module and filter driver lists and the side panel of the
//! selected kernel module.

use super::*;

impl DriversPage {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn kernel_list(&mut self, ui: &mut Ui, actions: &mut Vec<Action>, view: &Derived, admin: bool, listing: bool, error: Option<&str>) {
        let th = theme::of_ui(ui);
        let offered = self.drv.offers();
        let kernel = &view.kernel;
        // Reading, failed or nothing reported: no figures to give.
        if let Some(note) = list_note(listing, error, kernel.len(), kernel.len(), false) {
            show_note(ui, &note, Scope::Kernel);
            return;
        }
        kernel_tiles(ui, view.figures);
        if view.figures.memory.is_none() {
            ui.add_space(4.0);
            ui.label(RichText::new(tr(KERNEL_MEMORY_NOTE)).size(12.0).color(th.faint));
        }
        ui.add_space(10.0);
        let rows = &view.kernel_rows;
        if let Some(note) = list_note(listing, error, kernel.len(), rows.len(), !self.drv_ui.search.trim().is_empty()) {
            show_note(ui, &note, Scope::Kernel);
            return;
        }
        let w = ui.available_width();
        // State is wide enough for "In esecuzione" (Italian "Running").
        let fixed = [100.0, 85.0, 85.0, 130.0, 130.0];
        let gap = 12.0;
        let flex = (w - fixed.iter().sum::<f32>() - gap * 7.0 - 20.0).max(240.0);
        let cols = [flex * 0.45, flex * 0.2, fixed[0], fixed[1], fixed[2], fixed[3], flex * 0.35, fixed[4]];
        let xs: Vec<f32> = cols.iter().scan(10.0, |x, c| {
            let start = *x;
            *x += c + gap;
            Some(start)
        }).collect();
        let (hr, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
        let heads = [
            "drivers.columns.driver",
            "drivers.columns.name",
            "drivers.columns.state",
            "drivers.columns.startType",
            "drivers.columns.type",
            "drivers.columns.version",
            "drivers.columns.vendor",
            "drivers.columns.signature",
        ];
        for (i, h) in heads.iter().enumerate() {
            ui.painter().text(Pos2::new(hr.left() + xs[i], hr.center().y), Align2::LEFT_CENTER, tr(h), text(12.0), th.label);
        }
        ui.painter().rect_filled(Rect::from_min_size(Pos2::new(hr.left(), hr.bottom() - 1.0), vec2(w, 1.0)), CornerRadius::ZERO, th.line);
        let mut clicked = None;
        let (mut open_manager, mut unload) = (false, None);
        let (virustotal, mut hash) = (self.virustotal, None);
        egui::ScrollArea::vertical().id_salt("drv-kernel-list").auto_shrink([false, false]).show_rows(ui, 28.0, rows.len(), |ui, range| {
            for &i in &rows[range] {
                let d = &kernel[i];
                let (r, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
                let p = ui.painter();
                let selected = self.drv_ui.selected_kernel.as_deref() == Some(d.service.as_str());
                parts::row_fill(p, r, selected, resp.hovered());
                let signature = view.signatures.of(&d.path);
                let signature_label = signature_text(signature);
                let vals = [
                    d.display.as_str(),
                    d.service.as_str(),
                    tr(d.state_label()),
                    tr(d.start_type),
                    d.kind.label(),
                    if d.version.is_empty() { "\u{2014}" } else { d.version.as_str() },
                    if d.vendor.is_empty() { "\u{2014}" } else { d.vendor.as_str() },
                    signature_label.as_str(),
                ];
                for (i, v) in vals.iter().enumerate() {
                    let col = match (i, selected) {
                        (0, true) => th.on_selected,
                        (0, false) => th.text,
                        (7, _) => match signature {
                            Some(Signature::Whql { .. }) => th.green,
                            Some(Signature::Unsigned) => th.red,
                            Some(Signature::Signed { .. }) => th.soft,
                            _ => th.faint,
                        },
                        _ => th.soft,
                    };
                    p.text(Pos2::new(r.left() + xs[i], r.center().y), Align2::LEFT_CENTER, fit(p, v, &text(13.0), cols[i]), text(13.0), col);
                }
                if resp.clicked() {
                    clicked = Some(d.service.clone());
                }
                let (path, service, details) = (d.path.clone(), d.service.clone(), kernel_details(d, admin, signature, offered.unload));
                let unloadable = offered.unload && d.unload_note(admin).0;
                resp.context_menu(|ui| {
                    if ui.button(tr("drivers.actions.openFileLocation")).clicked() {
                        actions.push(reveal(&path, |p| p.exists()));
                        ui.close();
                    }
                    if offered.device_manager && ui.button(tr("drivers.actions.openDeviceManagerShort")).clicked() {
                        open_manager = true;
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(tr("drivers.actions.copyDetails")).clicked() {
                        actions.push(Action::Copy(details.clone()));
                        ui.close();
                    }
                    ui.separator();
                    ui.label(RichText::new(tr("drivers.actions.advanced")).size(11.5).color(th.faint));
                    if ui.button(tr("drivers.actions.copyService")).clicked() {
                        actions.push(Action::Copy(service.clone()));
                        ui.close();
                    }
                    if ui.button(tr("drivers.actions.copySha")).clicked() {
                        hash = Some((path.clone(), HashFor::Copy));
                        ui.close();
                    }
                    if virustotal && ui.button(tr("drivers.actions.virusTotal")).clicked() {
                        hash = Some((path.clone(), HashFor::VirusTotal));
                        ui.close();
                    }
                    if unloadable && ui.button(tr("drivers.actions.unload")).clicked() {
                        unload = Some(service.clone());
                        ui.close();
                    }
                });
            }
        });
        if let Some(s) = clicked {
            self.drv_ui.selected_kernel = Some(s);
        }
        if open_manager {
            self.open_device_manager();
        }
        if unload.is_some() {
            self.drv_ui.confirm_unload = unload;
        }
        if let Some((path, purpose)) = hash {
            self.hash_module(&path, purpose, actions);
        }
    }

    /// The Filter drivers tab: name, altitude, instances and frame, or why
    /// there is no list. Read-only: rows have no actions.
    pub(super) fn filter_list(&mut self, ui: &mut Ui, read: Option<&FilterRead>) {
        let th = theme::of_ui(ui);
        let q = self.drv_ui.search.trim().to_lowercase();
        let rows = match read {
            Some(FilterRead::Filters(list)) => filter_rows(list, &q),
            _ => Vec::new(),
        };
        if let Some((title, detail)) = filter_note(read, rows.len(), !q.is_empty()) {
            ui.label(RichText::new(title).color(if matches!(read, Some(FilterRead::Failed(_))) { th.red } else { th.label }));
            if let Some(detail) = detail {
                ui.label(RichText::new(detail).size(12.0).color(th.faint));
            }
            return;
        }
        let w = ui.available_width();
        let fixed = [110.0, 90.0, 70.0];
        let gap = 12.0;
        let name_w = (w - fixed.iter().sum::<f32>() - gap * 3.0 - 20.0).max(160.0);
        let right = [10.0 + name_w + gap + fixed[0], 10.0 + name_w + gap * 2.0 + fixed[0] + fixed[1], 10.0 + name_w + gap * 3.0 + fixed[0] + fixed[1] + fixed[2]];
        let (hr, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
        let p = ui.painter();
        p.text(Pos2::new(hr.left() + 10.0, hr.center().y), Align2::LEFT_CENTER, tr("drivers.columns.filter"), text(12.0), th.label);
        for (x, h) in right.iter().zip(["drivers.columns.altitude", "drivers.columns.instances", "drivers.columns.frame"]) {
            p.text(Pos2::new(hr.left() + x, hr.center().y), Align2::RIGHT_CENTER, tr(h), text(12.0), th.label);
        }
        p.rect_filled(Rect::from_min_size(Pos2::new(hr.left(), hr.bottom() - 1.0), vec2(w, 1.0)), CornerRadius::ZERO, th.line);
        egui::ScrollArea::vertical().id_salt("drv-filter-list").auto_shrink([false, false]).show_rows(ui, 28.0, rows.len(), |ui, range| {
            for f in &rows[range] {
                let (r, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
                let p = ui.painter();
                parts::row_fill(p, r, false, resp.hovered());
                p.text(Pos2::new(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, fit(p, &f.name, &text(13.0), name_w), text(13.0), th.text);
                let nums = [f.altitude.clone(), f.instances.to_string(), f.frame.to_string()];
                for (x, v) in right.iter().zip(nums) {
                    p.text(Pos2::new(r.left() + x, r.center().y), Align2::RIGHT_CENTER, v, text(13.0), th.soft);
                }
            }
        });
    }

    pub(super) fn kernel_side(&mut self, ui: &mut Ui, actions: &mut Vec<Action>, kernel: &[KernelDriver], signatures: &SignatureBook, admin: bool, idle: bool) {
        let chosen = self.drv_ui.selected_kernel.clone().and_then(|s| kernel.iter().find(|d| d.service == s));
        if chosen.is_none() {
            empty_panel(ui, tr(KERNEL_EMPTY));
            return;
        }
        let (virustotal, mut hash) = (self.virustotal, None);
        let path = chosen.map(|d| d.path.clone());
        let offered = self.drv.offers();
        parts::SidePanel::new("drv-side").show(ui, chosen, |ui, d| {
            let th = theme::of_ui(ui);
            let unloadable = offered.unload && d.unload_note(admin).0;
            let signature = signatures.of(&d.path);
            ui.label(RichText::new(&d.display).font(display(15.0)).color(th.text));
            ui.add_space(6.0);
            egui::Grid::new("drv-kernel-side").striped(false).num_columns(2).spacing([14.0, 5.0]).show(ui, |ui| {
                for (k, v) in kernel_detail_rows(d, admin, signature, offered.unload) {
                    ui.label(RichText::new(k).color(th.label));
                    ui.add(egui::Label::new(v).wrap());
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            separator(ui);
            ui.add_space(10.0);
            ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                if parts::outline_button(ui, tr("drivers.actions.openFileLocation"), true).clicked() {
                    actions.push(reveal(&d.path, |p| p.exists()));
                }
                if offered.device_manager && parts::outline_button(ui, tr("drivers.actions.openDeviceManager"), true).clicked() {
                    self.open_device_manager();
                }
                if parts::outline_button(ui, tr("drivers.actions.copyService"), true).clicked() {
                    actions.push(Action::Copy(d.service.clone()));
                }
                if parts::outline_button(ui, tr("drivers.actions.copyDetails"), true).clicked() {
                    actions.push(Action::Copy(kernel_details(d, admin, signature, offered.unload)));
                }
                ui.label(RichText::new(tr("drivers.actions.advanced")).size(11.5).color(th.faint));
                if parts::outline_button(ui, tr("drivers.actions.copySha"), true).clicked() {
                    hash = Some(HashFor::Copy);
                }
                if virustotal && parts::outline_button(ui, tr("drivers.actions.virusTotal"), true).clicked() {
                    hash = Some(HashFor::VirusTotal);
                }
                if unloadable {
                    if parts::admin_button(ui, tr("drivers.actions.unload"), false, idle).clicked() {
                        self.drv_ui.confirm_unload = Some(d.service.clone());
                    }
                }
            });
        });
        if let (Some(purpose), Some(path)) = (hash, path) {
            self.hash_module(&path, purpose, actions);
        }
    }
}

/// The four kernel figures as tiles: value, label and subtitle.
pub(super) fn kernel_tiles(ui: &mut Ui, f: KernelFigures) {
    let th = theme::of_ui(ui);
    let tiles = [
        (tr("drivers.kernel.drivers"), f.drivers.to_string(), tr(WORDS.kernel_drivers_tile)),
        (tr("drivers.kernel.loaded"), f.loaded.to_string(), tr("drivers.kernel.loadedSub")),
        (tr("drivers.kernel.thirdParty"), f.third_party.to_string(), tr(WORDS.kernel_third_party_tile)),
        (tr("drivers.kernel.memory"), kernel_memory_text(f.memory), tr("drivers.kernel.memorySub")),
    ];
    let gap = 10.0;
    let w = ((ui.available_width() - gap * 3.0) / 4.0).max(120.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (label, value, sub) in tiles {
            let (r, _) = ui.allocate_exact_size(vec2(w, 72.0), Sense::hover());
            let p = ui.painter();
            p.rect(r, CornerRadius::same(6), th.panel, Stroke::new(1.0, th.line), egui::StrokeKind::Inside);
            p.text(r.left_top() + vec2(12.0, 10.0), Align2::LEFT_TOP, label, text(12.0), th.label);
            p.text(r.left_top() + vec2(12.0, 27.0), Align2::LEFT_TOP, value, text(20.0), th.text);
            p.text(r.left_top() + vec2(12.0, 53.0), Align2::LEFT_TOP, sub, text(11.5), th.faint);
        }
    });
}

/// The empty-filter text in the kernel scope.
pub(super) const KERNEL_NO_MATCH: &str = "drivers.notes.kernelNoMatch";

/// The kernel module's detail fields, labelled and in a fixed order.
/// Shared by the side panel and "Copy details".
pub(super) fn kernel_detail_rows(d: &KernelDriver, admin: bool, signature: Option<&Signature>, unload: bool) -> Vec<(&'static str, String)> {
    let dash = || "\u{2014}".to_string();
    let load_index = match (d.load_index, d.group.is_empty()) {
        (Some(i), true) => i.to_string(),
        (Some(i), false) => format!("{i} ({})", d.group),
        (None, _) => dash(),
    };
    let mut rows = vec![
        (tr("drivers.columns.driver"), d.display.clone()),
        (tr("drivers.kernel.serviceName"), d.service.clone()),
        (tr("drivers.columns.state"), tr(d.state_label()).into()),
        (tr("drivers.kernel.kind"), d.kind.label().into()),
        (tr("drivers.columns.startType"), tr(d.start_type).into()),
        (tr("drivers.columns.version"), or_dash(&d.version)),
        (tr("drivers.columns.vendor"), or_dash(&d.vendor)),
    ];
    rows.extend(signature_rows(signature));
    rows.push((tr("drivers.kernel.loadIndex"), load_index));
    // Rows that exist only when the service has the value.
    if !d.group.is_empty() {
        rows.push((tr("drivers.kernel.loadOrderGroup"), d.group.clone()));
    }
    let depends = d.depends_on_text();
    if !depends.is_empty() {
        rows.push((tr("drivers.kernel.dependsOn"), depends));
    }
    if !d.used_by.is_empty() {
        rows.push((tr("drivers.columns.usedBy"), d.used_by.join(", ")));
    }
    rows.extend([
        (tr("drivers.kernel.memory"), d.image_size.map(fmt_size).unwrap_or_else(dash)),
        (tr("drivers.kernel.location"), d.path.clone()),
    ]);
    // Where unloading is not offered the row is left out.
    if unload {
        rows.push((tr("drivers.kernel.unload"), d.unload_note(admin).1.into()));
    }
    rows
}

pub(super) fn kernel_details(d: &KernelDriver, admin: bool, signature: Option<&Signature>, unload: bool) -> String {
    kernel_detail_rows(d, admin, signature, unload).iter().map(|(k, v)| format!("{k}: {v}\n")).collect()
}
