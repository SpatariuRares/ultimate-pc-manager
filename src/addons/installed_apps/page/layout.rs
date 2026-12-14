//! The page's layout: the status band, the sources band and the update
//! cards above the list.

use super::*;

impl AppsPage {
    /// Draws the page below the app's header (title, Refresh).
    pub fn ui(&mut self, ui: &mut Ui) {
        let th = theme::of_ui(ui);
        self.opened();
        let st = self.apps.lock();
        let (list, hidden) = in_view(&st.apps, self.all_packages);
        let listing = st.listing;
        let measuring = st.measuring;
        let checked_at = st.checked_at.clone();
        // Newer versions are known: winget was asked, or the list's own
        // sources reported them.
        let checked = st.winget.is_some() || st.sources_checked;
        let busy = st.busy.clone();
        let waiting = st.waiting;
        let as_root = st.as_root;
        let message = st.message.clone();
        let output = st.output.clone();
        // The sources that could not be read, named under the list.
        let unread: Vec<String> = st.unread.iter().map(|u| format!("{}: {}.", u.source.label(), u.why)).collect();
        // And those that could not check for newer versions.
        let unchecked: Vec<String> = st.unchecked.iter().map(|u| format!("{}: {}.", u.source.label(), u.why)).collect();
        let no_source = st.no_source;
        drop(st);
        let idle = busy.is_none();
        let t = now();
        self.apps_ui.checked.retain(|k| list.iter().any(|a| &a.key == k));
        let n_updates = list.iter().filter(|a| a.has_update()).count();
        let group = self.apps_ui.list_group.unwrap_or(if checked && n_updates > 0 { ListGroup::Updates } else { ListGroup::All });

        // ------------------------------------------------ actions (the app's header has the title and Refresh)
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Room on the right for the chevron.
                let more = ui.add(egui::Button::new(format!("{}      ", tr("installedApps.page.moreActions"))).min_size(vec2(0.0, 32.0)));
                let c = Pos2::new(more.rect.right() - 16.0, more.rect.center().y);
                crate::widgets::parts::chevron_down(ui.painter(), c);
                egui::Popup::menu(&more).show(|ui| {
                    ui.set_min_width(260.0);
                    if ui.add(egui::Button::new(tr("installedApps.page.exportCsv")).min_size(vec2(0.0, 30.0))).clicked() {
                        self.export_apps_csv(&list);
                        ui.close();
                    }
                    if let Some((label, url)) = WORDS.settings_link {
                        if ui.add(egui::Button::new(tr(label)).min_size(vec2(0.0, 30.0))).clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                            ui.close();
                        }
                    }
                });
            });
        });
        ui.add_space(8.0);

        // The updates come from winget: without it there is nothing to check.
        if self.context.availability().is_available(SystemFacility::Winget) {
            self.apps_band(ui, &list, checked, &checked_at, busy.as_deref(), waiting, message.as_ref(), t, idle);
        } else if apps::PACKAGE_VIEW {
            // The sources check right after reading the list: until then
            // the band says so, not that none of them can.
            let busy = busy.as_deref().or((listing && !checked).then_some(tr("installedApps.page.checkingNewer")));
            self.sources_band(ui, &list, checked, busy, (waiting, as_root), message.as_ref());
        }
        if !output.is_empty() {
            egui::CollapsingHeader::new(RichText::new(tr("installedApps.page.output")).color(th.label)).id_salt("apps-output").show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                    ui.label(RichText::new(&output).monospace().size(11.0));
                });
            });
        }
        ui.add_space(12.0);

        // ------------------------------------------------ group row
        let n_store = list.iter().filter(|a| a.source.is_store()).count();
        ui.horizontal(|ui| {
            let mut list_groups = Vec::new();
            if checked {
                list_groups.push((ListGroup::Updates, tr("installedApps.page.groups.updates"), n_updates));
            }
            list_groups.push((ListGroup::All, tr("installedApps.page.groups.all"), list.len()));
            list_groups.push((ListGroup::Store, tr("installedApps.page.groups.store"), n_store));
            if let Some(s) = parts::scope_group(ui, group, &list_groups).clicked {
                self.apps_ui.list_group = Some(s);
            }
            ui.add_space(10.0);
            let mut note = String::new();
            if listing {
                note = tr("installedApps.page.readingList").into();
            } else if let Some((done, all)) = measuring {
                note = tf("installedApps.page.measuring", &[("done", &done), ("all", &all)]);
            }
            if !note.is_empty() {
                ui.spinner();
                ui.label(RichText::new(note).size(12.0).color(th.label));
            } else if hidden > 0 {
                ui.label(RichText::new(tn("installedApps.page.hidden", hidden as u64, &[])).size(12.0).color(th.label));
                if ui.link(RichText::new(tr("installedApps.page.showAllPackages")).size(12.0)).clicked() {
                    self.all_packages = true;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                crate::widgets::search_field(ui, &mut self.apps_ui.search, tr("installedApps.page.search"), 240.0);
            });
        });
        ui.add_space(10.0);

        // ------------------------------------------------ list + side panel
        let q = self.apps_ui.search.trim().to_lowercase();
        let shown: Vec<&App> = list
            .iter()
            .filter(|a| match group {
                ListGroup::Updates => a.has_update(),
                ListGroup::All => true,
                ListGroup::Store => a.source.is_store(),
            })
            .filter(|a| q.is_empty() || matches_search(a, &q))
            .collect();
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let side_w = 370.0f32.min(area.width() * 0.38);
        // The unread and unchecked sources' lines take the bottom of the list's column.
        let lines = if unread.is_empty() { 0 } else { unread.len() + 1 } + unchecked.len();
        let notes_h = if lines == 0 { 0.0 } else { 8.0 + 18.0 * lines as f32 };
        let list_rect = Rect::from_min_max(area.min, Pos2::new(area.right() - side_w - 16.0, (area.bottom() - notes_h).max(area.top())));
        let side_rect = Rect::from_min_max(Pos2::new(area.right() - side_w, area.top()), area.max);
        let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list_rect));
        let mut side_ui = ui.new_child(egui::UiBuilder::new().max_rect(side_rect));
        self.apps_list(&mut list_ui, group, shown, list.len(), listing, no_source, t);
        if lines > 0 {
            let notes_rect = Rect::from_min_max(Pos2::new(list_rect.left(), list_rect.bottom() + 8.0), Pos2::new(list_rect.right(), area.bottom()));
            let mut notes_ui = ui.new_child(egui::UiBuilder::new().max_rect(notes_rect));
            if !unread.is_empty() {
                notes_ui.label(RichText::new(tr("installedApps.page.incomplete")).size(12.0).color(th.amber));
            }
            for line in unread.iter().chain(&unchecked) {
                notes_ui.label(RichText::new(line).size(12.0).color(th.label));
            }
        }
        self.apps_side(&mut side_ui, &list, checked, t, idle);
        self.apps_dialogs(ui, &list);
    }

    /// The status band: the page's answer and its main actions.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apps_band(&mut self, ui: &mut Ui, list: &[App], checked: bool, checked_at: &str, busy: Option<&str>, waiting: bool, message: Option<&(String, bool)>, t: i64, idle: bool) {
        let th = theme::of_ui(ui);
        let updates: Vec<&App> = list.iter().filter(|a| a.has_update()).collect();
        let n = updates.len();
        let headline = match busy {
            Some(b) => b.to_string(),
            None if !checked => tr("installedApps.page.band.notChecked").into(),
            None if n == 0 => tr("installedApps.page.band.upToDate").into(),
            None => tn("installedApps.newer", n as u64, &[]),
        };
        let mark = match busy {
            Some(_) => Mark::Busy,
            None if !checked => Mark::None,
            None if n == 0 => Mark::Tick,
            None => Mark::Dot(th.amber),
        };
        let note = tf("installedApps.page.band.checkedAt", &[("time", &short_time(checked_at))]);
        let mut band = StatusBand::new(mark, &headline).actions_width(170.0);
        if checked && busy.is_none() {
            band = band.note(&note);
        }
        if busy.is_some() {
            band = band.sub(tr("installedApps.page.band.keepUsing"));
        } else if !checked {
            band = band.sub(tr("installedApps.page.band.checkExplain"));
        }
        band.show(ui, |ui, area| match area {
            BandArea::Body => {
                if let Some((m, err)) = message.filter(|_| busy.is_none()) {
                    ui.label(RichText::new(m).size(12.5).color(if *err { th.red } else { th.green }));
                }
            }
            BandArea::Actions => {
                if waiting {
                    if parts::outline_button(ui, tr("installedApps.page.band.stopWaiting"), true).clicked() {
                        self.apps.stop_waiting();
                    }
                } else if !checked {
                    if parts::primary_button(ui, tr("installedApps.page.band.check"), idle).clicked() {
                        self.apps.check_updates();
                    }
                } else if ui.add_enabled(idle, egui::Button::new(RichText::new(tr("installedApps.page.band.checkAgain")).color(th.link)).min_size(vec2(0.0, 30.0))).clicked() {
                    self.apps.check_updates();
                }
            }
            BandArea::Below => {
                if checked && !updates.is_empty() && busy.is_none() {
                    self.update_cards(ui, &th, &updates, t, idle);
                }
            }
        });
    }

    /// The status band where the list's own sources report newer versions
    /// (Linux): what is running and how it ended; Stop while a command the
    /// user's stop can end runs (`waiting`), else that a command running
    /// as root (`as_root`) can't be stopped from here.
    pub(super) fn sources_band(&mut self, ui: &mut Ui, list: &[App], checked: bool, busy: Option<&str>, (waiting, as_root): (bool, bool), message: Option<&(String, bool)>) {
        let th = theme::of_ui(ui);
        let n = list.iter().filter(|a| a.has_update()).count();
        let headline = match busy {
            Some(b) => b.to_string(),
            None if !checked => tr("installedApps.page.band.sourcesNotChecked").into(),
            None if n == 0 => tr("installedApps.page.band.packagesUpToDate").into(),
            None => tn("installedApps.newer", n as u64, &[]),
        };
        let mark = match busy {
            Some(_) => Mark::Busy,
            None if !checked => Mark::None,
            None if n == 0 => Mark::Tick,
            None => Mark::Dot(th.amber),
        };
        let mut band = StatusBand::new(mark, &headline).actions_width(170.0);
        if busy.is_some() {
            band = band.sub(if as_root { tr("installedApps.page.band.asRoot") } else { tr("installedApps.page.band.keepUsing") });
        } else if !checked {
            band = band.sub(tr("installedApps.page.band.sourcesExplain"));
        }
        band.show(ui, |ui, area| match area {
            BandArea::Body => {
                if let Some((m, err)) = message.filter(|_| busy.is_none()) {
                    ui.label(RichText::new(m).size(12.5).color(if *err { th.red } else { th.green }));
                }
            }
            BandArea::Actions => {
                if waiting {
                    if parts::outline_button(ui, tr("installedApps.page.band.stop"), true).clicked() {
                        self.apps.stop_waiting();
                    }
                } else if checked && busy.is_none() && n > 0 && parts::primary_button(ui, &tf("installedApps.page.band.updateAll", &[("count", &n)]), true).clicked() {
                    self.update_all(list);
                }
            }
            BandArea::Below => {}
        });
    }

    /// The band's cards: the updates split by use, each with its action.
    pub(super) fn update_cards(&mut self, ui: &mut Ui, th: &Theme, updates: &[&App], t: i64, idle: bool) {
        ui.add_space(4.0);
        let in_group = |g: Group| -> Vec<&App> { updates.iter().copied().filter(|a| group_of(a, t) == g).collect() };
        let groups: Vec<(Group, Vec<&App>)> = [Group::Recent, Group::Tools, Group::Unused].into_iter().map(|g| (g, in_group(g))).filter(|(_, v)| !v.is_empty()).collect();
        let card_h = self.apps_ui.card_h;
        let mut tallest = 0.0f32;
        ui.columns(groups.len(), |cols| {
            for (i, (g, apps_in)) in groups.iter().enumerate() {
                // Not justified: wrapped text would be stretched.
                cols[i].with_layout(Layout::top_down(Align::Min), |ui| {
                    let n = apps_in.len();
                    let card = egui::Frame::new()
                        .fill(th.panel)
                        .stroke(Stroke::new(1.0, if *g == Group::Recent { th.primary } else { th.line }))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(16, 14))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            // As tall as the tallest card last frame.
                            ui.set_min_height((card_h - 30.0).max(100.0));
                            ui.spacing_mut().item_spacing.y = 8.0;
                            let (title, count_col) = match g {
                                Group::Recent => (tr("installedApps.page.cards.recent"), th.text),
                                Group::Tools => (tr("installedApps.page.cards.tools"), th.text),
                                Group::Unused => (tr("installedApps.page.cards.unused"), th.amber),
                            };
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(n.to_string()).font(th.fonts.figure_large.clone()).color(count_col));
                                ui.label(RichText::new(title).strong().color(th.text));
                            });
                            let mut sorted = apps_in.clone();
                            match g {
                                Group::Recent => sorted.sort_by_key(|a| std::cmp::Reverse(a.last_used)),
                                _ => sorted.sort_by_key(|a| display_name(&a.name, &a.version).to_lowercase()),
                            }
                            let names: Vec<String> = sorted.iter().map(|a| short_name(&a.name, &a.version)).collect();
                            let body = match g {
                                Group::Recent => format!("{}.", name_list(&names, 6)),
                                Group::Tools => tf("installedApps.page.cards.toolsBody", &[("names", &name_list(&names, 5))]),
                                Group::Unused => {
                                    let size: u64 = apps_in.iter().map(|a| a.size()).sum();
                                    tn("installedApps.page.cards.unusedBody", n as u64, &[("names", &name_list(&names, 4)), ("size", &fmt_size(size))])
                                }
                            };
                            ui.add(egui::Label::new(RichText::new(body).color(th.soft)).wrap());
                            ui.horizontal_wrapped(|ui| match g {
                                Group::Recent => {
                                    let label = if n == 1 { tf("installedApps.page.cards.updateOne", &[("name", &names[0])]) } else { tf("installedApps.page.cards.updateThese", &[("count", &n)]) };
                                    if parts::primary_button(ui, &label, idle).clicked() {
                                        self.apps_ui.confirm_update = Some(sorted.iter().map(|a| a.key.clone()).collect());
                                    }
                                    ui.label(RichText::new(tr("installedApps.page.cards.permission")).size(11.5).color(th.label));
                                }
                                _ => {
                                    if parts::outline_button(ui, &tf("installedApps.page.cards.review", &[("count", &n)]), true).clicked() {
                                        self.apps_ui.list_group = Some(ListGroup::Updates);
                                        self.apps_ui.search.clear();
                                        if *g == Group::Tools {
                                            self.apps_ui.show_tools = true;
                                        }
                                        self.apps_ui.scroll_to_group = Some(*g);
                                        self.apps_ui.selected = sorted.first().map(|a| a.key.clone());
                                    }
                                }
                            });
                        });
                    tallest = tallest.max(card.response.rect.height());
                });
            }
        });
        if tallest > card_h + 0.5 {
            // The other cards grow to match on the next frame.
            self.apps_ui.card_h = tallest;
            ui.ctx().request_repaint();
        }
    }
}
