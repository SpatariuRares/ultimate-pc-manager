//! The driver store tab: its list, its buttons and the side panel of the
//! selected package.

use super::*;

impl DriversPage {
    /// The Driver store tab: the figures, then one row per package.
    pub(super) fn store_list(&mut self, ui: &mut Ui, actions: &mut Vec<Action>, list: &StoreList, reading: bool, error: Option<&str>, idle: bool) {
        let th = theme::of_ui(ui);
        let packages = &list.packages;
        // Reading, failed or nothing reported: no figures to give.
        if let Some(note) = list_note(reading, error, packages.len(), packages.len(), false) {
            show_note(ui, &note, Scope::Store);
            return;
        }
        store_strip(ui, &list.figures);
        ui.add_space(8.0);
        self.store_actions(ui, list, idle);
        ui.add_space(10.0);
        let rows = &list.rows;
        if let Some(note) = list_note(reading, error, packages.len(), rows.len(), !self.drv_ui.search.trim().is_empty()) {
            show_note(ui, &note, Scope::Store);
            return;
        }
        let w = ui.available_width();
        let fixed = [110.0, 100.0, 90.0];
        let gap = 12.0;
        let flex = (w - fixed.iter().sum::<f32>() - gap * 6.0 - 20.0 - STORE_TICK_W).max(300.0);
        // Package, provider, class, version, date, signer, flags.
        let cols = [fixed[0] + 40.0, flex * 0.3, fixed[1], fixed[1] + 20.0, fixed[2], flex * 0.3, flex * 0.4];
        let xs: Vec<f32> = cols
            .iter()
            .scan(10.0 + STORE_TICK_W, |x, c| {
                let start = *x;
                *x += c + gap;
                Some(start)
            })
            .collect();
        let (hr, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
        let heads = [
            "drivers.columns.package",
            "drivers.columns.provider",
            "drivers.columns.class",
            "drivers.columns.version",
            "drivers.columns.date",
            "drivers.columns.signer",
            "drivers.columns.usedBy",
        ];
        for (i, h) in heads.iter().enumerate() {
            ui.painter().text(Pos2::new(hr.left() + xs[i], hr.center().y), Align2::LEFT_CENTER, tr(h), text(12.0), th.label);
        }
        ui.painter().rect_filled(Rect::from_min_size(Pos2::new(hr.left(), hr.bottom() - 1.0), vec2(w, 1.0)), CornerRadius::ZERO, th.line);
        let mut clicked = None;
        let mut toggled = None;
        egui::ScrollArea::vertical().id_salt("drv-store-list").auto_shrink([false, false]).show_rows(ui, STORE_ROW, rows.len(), |ui, range| {
            for &i in &rows[range] {
                let p = &packages[i];
                let flags = list.flags[i];
                let (r, resp) = ui.allocate_exact_size(vec2(w, STORE_ROW), Sense::click());
                let selected = self.drv_ui.selected_store.as_deref() == Some(p.published.as_str());
                parts::row_fill(ui.painter(), r, selected, resp.hovered());
                // Inbox packages get no tick box.
                if !flags.inbox {
                    let box_rect = Rect::from_min_size(Pos2::new(r.left() + 4.0, r.top() + 8.0), vec2(24.0, 24.0));
                    let on = self.drv_ui.ticked.contains(&p.published);
                    if crate::widgets::tick_box(ui, box_rect, ui.id().with(("store-tick", &p.published)), on).clicked() {
                        toggled = Some(p.clone());
                    }
                }
                let painter = ui.painter();
                let cell = |i: usize, s: &str, col: Color32| {
                    let s = fit(painter, s, &text(13.0), cols[i]);
                    painter.text(Pos2::new(r.left() + xs[i], r.top() + 13.0), Align2::LEFT_CENTER, s, text(13.0), col);
                };
                cell(0, &p.published, if selected { th.on_selected } else { th.text });
                cell(1, &p.provider, th.soft);
                cell(2, &p.class, th.soft);
                cell(3, &p.version, th.soft);
                cell(4, &or_dash(&p.date), th.soft);
                cell(5, &or_dash(&p.signer), th.soft);
                // The INF under the name; the devices under the flags.
                let faint = parts::sub_colour(&th, selected);
                painter.text(Pos2::new(r.left() + xs[0], r.top() + 30.0), Align2::LEFT_CENTER, fit(painter, &p.original, &text(11.5), cols[0]), text(11.5), faint);
                let mut x = r.left() + xs[6];
                for word in flags.words() {
                    let colour = match word {
                        store::OLD_FLAG => th.amber,
                        store::IN_USE_FLAG => th.green,
                        _ => th.faint,
                    };
                    x = painter.text(Pos2::new(x, r.top() + 13.0), Align2::LEFT_CENTER, tr(word), text(12.0), colour).right() + 8.0;
                }
                if !p.devices.is_empty() {
                    painter.text(Pos2::new(r.left() + xs[6], r.top() + 30.0), Align2::LEFT_CENTER, tn("drivers.store.devices", p.devices.len() as u64, &[]), text(11.5), faint);
                }
                if resp.clicked() {
                    clicked = Some(p.published.clone());
                }
                let details = store_details(p, flags);
                resp.context_menu(|ui| {
                    if ui.button(tr("drivers.actions.copyDetails")).clicked() {
                        actions.push(Action::Copy(details.clone()));
                        ui.close();
                    }
                });
            }
        });
        if let Some(name) = clicked {
            self.drv_ui.selected_store = Some(name);
        }
        if let Some(p) = toggled {
            self.drv_ui.ticked.toggle(&p);
        }
    }

    /// The buttons over the store's list: remove the old packages, remove
    /// the ticked ones, back the ticked ones up.
    pub(super) fn store_actions(&mut self, ui: &mut Ui, list: &StoreList, idle: bool) {
        let old: Vec<String> = list.packages.iter().zip(&list.flags).filter(|(_, f)| f.removable_old()).map(|(p, _)| p.published.clone()).collect();
        let n = self.drv_ui.ticked.len();
        let remove = if n == 0 { tr(STORE_REMOVE_LABEL).to_string() } else { tf("drivers.store.removeCount", &[("count", &n)]) };
        let offered = self.drv.offers();
        ui.horizontal(|ui| {
            if offered.remove_packages && parts::admin_button(ui, tr(REMOVE_OLD_LABEL), false, idle && !old.is_empty()).clicked() {
                self.drv_ui.confirm_remove = Some(RemoveAsk { kind: RemoveKind::Old, names: old.clone(), understood: false });
            }
            if offered.remove_packages && parts::admin_button(ui, &remove, false, idle && n > 0).clicked() {
                self.drv_ui.confirm_remove = Some(RemoveAsk { kind: RemoveKind::Selected, names: self.drv_ui.ticked.names(), understood: false });
            }
            if offered.back_up_packages && parts::admin_button(ui, tr(BACKUP_SELECTED_LABEL), false, idle && n > 0).clicked() {
                self.drv_ui.confirm_backup = Some(BackupAsk { names: Some(self.drv_ui.ticked.names()), folder: self.drv_ui.backup_folder.clone() });
            }
        });
    }

    /// The selected package's details and "Copy details".
    pub(super) fn store_side(&mut self, ui: &mut Ui, actions: &mut Vec<Action>, list: &StoreList, idle: bool) {
        let at = self.drv_ui.selected_store.as_deref().and_then(|name| list.packages.iter().position(|p| p.published == name));
        let mut ask = None;
        let offered = self.drv.offers();
        parts::SidePanel::new("drv-store-side").show(ui, at, |ui, at| {
            let th = theme::of_ui(ui);
            let (p, flags) = (&list.packages[at], list.flags[at]);
            ui.label(RichText::new(&p.published).font(display(15.0)).color(th.text));
            ui.add_space(6.0);
            egui::Grid::new("drv-store-grid").striped(false).num_columns(2).spacing([14.0, 5.0]).show(ui, |ui| {
                for (k, v) in store_detail_rows(p, flags).into_iter().skip(1) {
                    ui.label(RichText::new(k).color(th.label));
                    ui.add(egui::Label::new(v).wrap());
                    ui.end_row();
                }
            });
            if flags.inbox {
                ui.add_space(4.0);
                ui.label(RichText::new(tr(WORDS.store_inbox_note)).size(12.0).color(th.faint));
            }
            ui.add_space(8.0);
            separator(ui);
            ui.add_space(10.0);
            ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                if parts::outline_button(ui, tr("drivers.actions.copyDetails"), true).clicked() {
                    actions.push(Action::Copy(store_details(p, flags)));
                }
                // Inbox packages are never offered for removal.
                if offered.remove_packages && !flags.inbox {
                    let one = vec![p.published.clone()];
                    if parts::admin_button(ui, tr(STORE_REMOVE_LABEL), false, idle).clicked() {
                        ask = Some(RemoveAsk { kind: RemoveKind::Selected, names: one.clone(), understood: false });
                    }
                    if flags.in_use {
                        ui.label(RichText::new(tr(store::NOT_REMOVED_IN_USE)).size(12.0).color(th.faint));
                        if parts::destructive_button(ui, tr(FORCE_LABEL), idle).clicked() {
                            ask = Some(RemoveAsk { kind: RemoveKind::Forced, names: one, understood: false });
                        }
                    }
                }
            });
        });
        if ask.is_some() {
            self.drv_ui.confirm_remove = ask;
        }
    }
}

/// Height of a Driver store row: the name and the INF under it.
pub(super) const STORE_ROW: f32 = 40.0;

/// The filter box's hint on the Driver store tab.
pub(super) const STORE_FILTER_HINT: &str = "drivers.hints.store";

/// Width of the tick box column of the store's rows.
pub(super) const STORE_TICK_W: f32 = 28.0;

// The Driver store's buttons and notes: catalog keys.
pub(super) const REMOVE_OLD_LABEL: &str = "drivers.store.removeOld";
pub(super) const STORE_REMOVE_LABEL: &str = "drivers.store.remove";
pub(super) const BACKUP_SELECTED_LABEL: &str = "drivers.store.backUpSelected";
pub(super) const BACKUP_ALL_LABEL: &str = "drivers.store.backUpAll";
pub(super) const FORCE_LABEL: &str = "drivers.store.force";
pub(super) const REMOVE_SELECTED_NOTE: &str = "drivers.store.removeSelectedNote";
pub(super) const REMOVE_OLD_NOTE: &str = "drivers.store.removeOldNote";
#[cfg(test)]
pub(super) const FORCE_UNDERSTOOD: &str = "I understand, continue anyway";


/// What the strip over the store says: each figure as its value and the
/// words after it, in order. The disk figures say "unknown" when no
/// package's folder could be measured.
pub(super) fn store_figure_words(f: &StoreFigures) -> Vec<(String, &'static str)> {
    let size = |b: Option<u64>| b.map(fmt_size).unwrap_or_else(|| tr("drivers.store.unknown").into());
    let mut words = vec![
        (f.packages.to_string(), tr("drivers.store.packages")),
        (f.third_party.to_string(), tr("drivers.store.thirdParty")),
        (f.old.to_string(), tr("drivers.store.old")),
        (size(f.bytes), tr("drivers.store.used")),
    ];
    if f.freeable.is_some() {
        words.push((size(f.freeable), tr("drivers.store.canBeFreed")));
    }
    words
}

/// The Driver store's figures in a strip, with the reminder that reading
/// needs no administrator rights.
pub(super) fn store_strip(ui: &mut Ui, f: &StoreFigures) {
    let th = theme::of_ui(ui);
    crate::widgets::strip(ui, |ui| {
        ui.label(RichText::new(tr("drivers.tabs.store")).size(13.0).strong().color(th.soft));
        for (value, what) in store_figure_words(f) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new(value).size(13.0).strong().color(th.text));
                ui.label(RichText::new(what).size(13.0).color(th.label));
            });
        }
        ui.label(RichText::new(tr(WORDS.store_strip_note)).size(12.0).color(th.faint));
    });
}

/// A package's detail fields, labelled and in a fixed order. Shared by the
/// side panel (which leaves out the first, its title) and "Copy details".
pub(super) fn store_detail_rows(p: &StorePackage, flags: Flags) -> Vec<(&'static str, String)> {
    let used_by = if p.devices.is_empty() { tr("drivers.store.noDevice").to_string() } else { p.devices.iter().map(|d| d.name.as_str()).collect::<Vec<_>>().join("; ") };
    let words: Vec<&str> = flags.words().into_iter().map(tr).collect();
    vec![
        (tr("drivers.columns.package"), p.published.clone()),
        (tr("drivers.store.originalInf"), p.original.clone()),
        (tr("drivers.columns.provider"), or_dash(&p.provider)),
        (tr("drivers.columns.class"), or_dash(&p.class)),
        (tr("drivers.columns.version"), or_dash(&p.version)),
        (tr("drivers.columns.date"), or_dash(&p.date)),
        (tr("drivers.columns.signer"), or_dash(&p.signer)),
        (tr("drivers.store.size"), p.size.map(fmt_size).unwrap_or_else(|| "\u{2014}".into())),
        (tr("drivers.columns.usedBy"), used_by),
        (tr("drivers.store.flags"), if words.is_empty() { "\u{2014}".to_string() } else { words.join(", ") }),
    ]
}

pub(super) fn store_details(p: &StorePackage, flags: Flags) -> String {
    store_detail_rows(p, flags).iter().map(|(k, v)| format!("{k}: {v}\n")).collect()
}
