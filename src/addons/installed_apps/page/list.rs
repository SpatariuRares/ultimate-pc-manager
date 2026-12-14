//! The list of apps: its header, rows, ticks and context menus.

use super::*;

impl AppsPage {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apps_list(&mut self, ui: &mut Ui, group: ListGroup, mut shown: Vec<&App>, total: usize, listing: bool, no_source: bool, t: i64) {
        let th = theme::of_ui(ui);
        match list_note(listing, shown.len(), total, &self.apps_ui.search, group, no_source) {
            Some(ListNote::Instead(title, detail)) => {
                ui.label(RichText::new(title).color(th.label));
                if let Some(detail) = detail {
                    ui.label(RichText::new(detail).size(12.0).color(th.faint));
                }
                return;
            }
            Some(ListNote::Above(title, detail)) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(title).color(th.label));
                    ui.label(RichText::new(detail).size(12.0).color(th.faint));
                });
                ui.add_space(4.0);
            }
            None => {}
        }
        let SortOrder { column: sort, desc } = self.apps_ui.sort;
        sort_shown(&mut shown, sort, desc);

        let w = ui.available_width();
        let gap = 12.0;
        // No Last opened column where the system records no use.
        let fixed = [if apps::USE_RECORDED { 118.0 } else { 0.0 }, 84.0];
        let gaps = if apps::USE_RECORDED { 3.0 } else { 2.0 };
        let flex = (w - 30.0 - fixed.iter().sum::<f32>() - gap * gaps - 10.0).max(220.0);
        let cols = [flex * 0.56, flex * 0.44, fixed[0], fixed[1]];
        let x0 = 30.0;
        let xs: Vec<f32> = cols
            .iter()
            .scan(x0, |x, c| {
                let start = *x;
                *x += c + gap;
                Some(start)
            })
            .collect();

        // Header: names that sort when clicked.
        let (hr, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
        let heads: [(&str, Option<Sort>); 4] = [
            (tr("installedApps.page.columns.application"), Some(Sort::Name)),
            (tr("installedApps.page.columns.version"), Some(Sort::Version)),
            (tr("installedApps.page.columns.lastOpened"), Some(Sort::LastUsed)),
            (tr("installedApps.page.columns.size"), Some(Sort::Size)),
        ];
        for (i, (h, s)) in heads.iter().enumerate() {
            if i == 2 && !apps::USE_RECORDED {
                continue;
            }
            let on = s.is_some_and(|s| s == sort);
            let pos = if i == 3 { Pos2::new(hr.left() + xs[i] + cols[i], hr.center().y) } else { Pos2::new(hr.left() + xs[i], hr.center().y) };
            let align = if i == 3 { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
            let r = ui.painter().text(pos, align, *h, text(12.0), if on { th.text } else { th.label });
            if on {
                // After the words; before them in the right-aligned Size column.
                let x = if i == 3 { r.left() - 9.0 } else { r.right() + 9.0 };
                crate::widgets::parts::sort_mark(ui.painter(), Pos2::new(x, r.center().y), desc);
            }
            if let Some(s) = s {
                let resp = ui.interact(r.expand(4.0), ui.id().with(("apps-head", i)), Sense::click());
                let resp = if i == 2 { resp.on_hover_text(tr("installedApps.page.columns.lastOpenedHint")) } else { resp };
                if resp.clicked() {
                    self.apps_ui.click_heading(*s);
                }
            }
        }
        // Tick all shown.
        let all_ticked = shown.iter().all(|a| self.apps_ui.checked.contains(&a.key));
        let tick_all = Rect::from_center_size(Pos2::new(hr.left() + 15.0, hr.center().y), vec2(14.0, 14.0));
        let tresp = ui.interact(tick_all.expand(4.0), ui.id().with("apps-tick-all"), Sense::click()).on_hover_text(tr("installedApps.page.tickAll"));
        tick_box(ui.painter(), tick_all, all_ticked, tresp.hovered());
        if tresp.clicked() {
            for a in &shown {
                if all_ticked {
                    self.apps_ui.checked.remove(&a.key);
                } else {
                    self.apps_ui.checked.insert(a.key.clone());
                }
            }
        }
        ui.painter().rect_filled(Rect::from_min_size(Pos2::new(hr.left(), hr.bottom() - 1.0), vec2(w, 1.0)), CornerRadius::ZERO, th.line);

        // Updates: three groups. Other list_groups: one plain list.
        let mut sections: Vec<(Option<Group>, Vec<&App>)> = Vec::new();
        if group == ListGroup::Updates && apps::USE_RECORDED {
            for g in [Group::Recent, Group::Unused, Group::Tools] {
                let v: Vec<&App> = shown.iter().copied().filter(|a| group_of(a, t) == g).collect();
                if !v.is_empty() {
                    sections.push((Some(g), v));
                }
            }
        } else {
            sections.push((None, shown.clone()));
        }
        // Nothing selected (or it is gone): the first row shown.
        if self.apps_ui.selected.as_ref().is_none_or(|k| !shown.iter().any(|a| &a.key == k)) {
            self.apps_ui.selected = sections.first().and_then(|(_, v)| v.first()).map(|a| a.key.clone());
        }

        let largest = shown.iter().map(|a| a.size()).max().unwrap_or(0);
        let searching = !self.apps_ui.search.trim().is_empty();
        let mut clicked: Option<String> = None;
        let mut toggled: Option<String> = None;
        let mut menu_uninstall: Option<String> = None;
        let mut copy: Option<String> = None;
        let mut open: Option<String> = None;
        let scroll_id = match group {
            ListGroup::Updates => "apps-list-updates",
            ListGroup::All => "apps-list-all",
            ListGroup::Store => "apps-list-store",
        };
        egui::ScrollArea::vertical().id_salt(scroll_id).auto_shrink([false, false]).show(ui, |ui| {
            for (g, rows) in &sections {
                let mut limit = rows.len();
                if let Some(g) = g {
                    let (title, col, hint) = match g {
                        Group::Recent => (tr("installedApps.page.sections.recent"), th.text, ""),
                        Group::Unused => (tr("installedApps.page.sections.unused"), th.amber, tr("installedApps.page.sections.unusedHint")),
                        Group::Tools => (tr("installedApps.page.sections.tools"), th.text, tr("installedApps.page.sections.toolsHint")),
                    };
                    let (gr, gresp) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
                    let title_r = ui.painter().text(Pos2::new(gr.left() + 10.0, gr.bottom() - 7.0), Align2::LEFT_BOTTOM, title, FontId::proportional(13.5), col);
                    ui.painter().text(Pos2::new(title_r.right() + 8.0, gr.bottom() - 7.0), Align2::LEFT_BOTTOM, rows.len().to_string(), text(12.0), th.faint);
                    ui.painter().text(Pos2::new(gr.right() - 10.0, gr.bottom() - 7.0), Align2::RIGHT_BOTTOM, hint, text(12.0), th.faint);
                    if self.apps_ui.scroll_to_group == Some(*g) {
                        gresp.scroll_to_me(Some(Align::Min));
                        self.apps_ui.scroll_to_group = None;
                    }
                    // A search shows every match, folded groups included.
                    match g {
                        _ if searching => {}
                        Group::Recent if !self.apps_ui.show_all_recent => limit = rows.len().min(RECENT_ROWS),
                        Group::Tools if !self.apps_ui.show_tools => limit = 0,
                        _ => {}
                    }
                }
                for a in rows.iter().take(limit) {
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 42.0), Sense::click());
                    let selected = self.apps_ui.selected.as_deref() == Some(a.key.as_str());
                    let ticked = self.apps_ui.checked.contains(&a.key);
                    let p = ui.painter();
                    parts::row_fill(p, r, selected, resp.hovered());
                    let tick_rect = Rect::from_center_size(Pos2::new(r.left() + 15.0, r.center().y), vec2(14.0, 14.0));
                    let over_tick = resp.hover_pos().is_some_and(|pos| pos.x < r.left() + 28.0);
                    tick_box(p, tick_rect, ticked, over_tick);
                    let name = display_name(&a.name, &a.version);
                    let y1 = r.top() + 13.0;
                    let y2 = r.top() + 30.0;
                    let n = fit(p, &name, &text(13.5), cols[0]);
                    p.text(Pos2::new(r.left() + xs[0], y1), Align2::LEFT_CENTER, n, text(13.5), if selected { th.on_selected } else { th.text });
                    let mut pubs = if a.publisher.is_empty() { kind_words(a).to_string() } else { a.publisher.clone() };
                    if a.held {
                        pubs.push_str(&format!(" \u{00b7} {}", tr("installedApps.page.held")));
                    }
                    if let Some(installation) = a.installation.name() {
                        pubs.push_str(&format!(" \u{00b7} {installation}"));
                    }
                    let s = fit(p, &pubs, &text(11.5), cols[0]);
                    p.text(Pos2::new(r.left() + xs[0], y2), Align2::LEFT_CENTER, s, text(11.5), parts::sub_colour(&th, selected));
                    // Version, and the newer one when winget has it.
                    let vx = r.left() + xs[1];
                    if a.has_update() {
                        let from = fit(p, &a.version, &text(13.0), cols[1] * 0.45);
                        let fr = p.text(Pos2::new(vx, r.center().y), Align2::LEFT_CENTER, from, text(13.0), th.label);
                        let arrow_right = fr.right() + 18.0;
                        crate::widgets::icons::draw_glyph(p, Pos2::new(fr.right() + 12.0, r.center().y), 12.0, "arrow-right", crate::widgets::icons::Ink::Theme);
                        let to = fit(p, &a.available, &text(13.0), (vx + cols[1] - arrow_right - 6.0).max(30.0));
                        p.text(Pos2::new(arrow_right + 6.0, r.center().y), Align2::LEFT_CENTER, to, text(13.0), th.amber);
                    } else {
                        let v = fit(p, &a.version, &text(13.0), cols[1]);
                        p.text(Pos2::new(vx, r.center().y), Align2::LEFT_CENTER, v, text(13.0), th.soft);
                    }
                    let (used, col) = match a.last_used {
                        Some(s) if unused(a, t) => (ago(s, t), th.amber),
                        Some(s) => (ago(s, t), th.soft),
                        None => ("\u{2014}".to_string(), th.faint),
                    };
                    if apps::USE_RECORDED {
                        p.text(Pos2::new(r.left() + xs[2], r.center().y), Align2::LEFT_CENTER, used, text(13.0), col);
                    }
                    // Size: brighter once measured in the folder.
                    let size = a.size();
                    if size > 0 {
                        let right = r.left() + xs[3] + cols[3];
                        // Shade in proportion to the largest app shown, so big apps stand out.
                        let shade = size_shade(size, largest);
                        let cell = Rect::from_min_max(Pos2::new(r.left() + xs[3] - 6.0, r.top() + 5.0), Pos2::new(right + 6.0, r.bottom() - 5.0));
                        p.rect_filled(cell, CornerRadius::same(3), th.primary.gamma_multiply(0.55 * shade));
                        p.text(Pos2::new(right, r.center().y), Align2::RIGHT_CENTER, fmt_size(size), text(13.0), if a.size_measured.is_some() { th.soft } else { th.faint });
                    }
                    if resp.clicked() {
                        if over_tick {
                            toggled = Some(a.key.clone());
                        } else {
                            clicked = Some(a.key.clone());
                        }
                    }
                    let key = a.key.clone();
                    let folder = a.folder();
                    let details = details_text(a);
                    let blocked = a.uninstall_blocker().is_some();
                    let can_uninstall = self.context.availability().is_available(SystemFacility::UninstallRegistry);
                    resp.context_menu(|ui| {
                        if can_uninstall && ui.add_enabled(!blocked, egui::Button::new(tr("installedApps.page.uninstallMenu"))).clicked() {
                            menu_uninstall = Some(key.clone());
                            ui.close();
                        }
                        if let Some(dir) = &folder {
                            if ui.button(tr("installedApps.page.openFolder")).clicked() {
                                open = Some(dir.clone());
                                ui.close();
                            }
                        }
                        if ui.button(tr("installedApps.page.copyDetails")).clicked() {
                            copy = Some(details.clone());
                            ui.close();
                        }
                    });
                }
                if let Some(g) = g {
                    let more = match g {
                        _ if searching => None,
                        Group::Recent if rows.len() > RECENT_ROWS => Some(if self.apps_ui.show_all_recent { tr("installedApps.page.showFewer").to_string() } else { tf("installedApps.page.showMore", &[("count", &(rows.len() - RECENT_ROWS))]) }),
                        Group::Tools => Some(if self.apps_ui.show_tools { tr("installedApps.page.showFewer").to_string() } else { tf("installedApps.page.showAll", &[("count", &rows.len())]) }),
                        _ => None,
                    };
                    if let Some(label) = more {
                        ui.horizontal(|ui| {
                            ui.add_space(10.0);
                            if ui.link(RichText::new(label).size(12.5)).clicked() {
                                match g {
                                    Group::Recent => self.apps_ui.show_all_recent = !self.apps_ui.show_all_recent,
                                    _ => self.apps_ui.show_tools = !self.apps_ui.show_tools,
                                }
                            }
                        });
                    }
                    ui.add_space(4.0);
                }
            }
        });
        if let Some(k) = toggled {
            if !self.apps_ui.checked.remove(&k) {
                self.apps_ui.checked.insert(k);
            }
        }
        if let Some(k) = clicked {
            self.apps_ui.selected = Some(k);
        }
        if let Some(k) = menu_uninstall {
            self.apps_ui.confirm_uninstall = Some(vec![k]);
        }
        if let Some(c) = copy {
            ui.ctx().copy_text(c);
            self.say(tr("installedApps.page.detailsCopied"));
        }
        if let Some(dir) = open {
            self.open_folder(&dir);
        }
    }
}
