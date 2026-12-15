//! The window's frame around the pages: keyboard shortcuts, the menu bar, the
//! sidebar, the status bar and the page headers.

use super::*;

impl TaskApp {
    /// The keyboard shortcuts: F5 refreshes once per press,
    /// Ctrl+N opens Run new task (File), keeping the text of one already open.
    pub(super) fn shortcuts(&mut self, ctx: &egui::Context) {
        // A held key repeats; only a fresh press refreshes.
        let f5 = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::F5, pressed: true, repeat: false, .. })));
        if f5 {
            self.refresh_now();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&RUN_NEW_TASK)) {
            self.run_dialog.get_or_insert_with(String::new);
        }
        // The close-window shortcut the app handles itself (macOS's Cmd+W)
        // closes as X does and follows the same setting.
        if let Some(shortcut) = crate::window_state::CLOSE_WINDOW_SHORTCUT {
            if ctx.input_mut(|i| i.consume_shortcut(&shortcut)) {
                crate::window_state::close_window(ctx);
            }
        }
    }

    /// The single entry point of the window's close requests: true when
    /// this frame's request quits the app (the close guards below then run
    /// as they always did). With the close button set to minimize, a
    /// request that is not a quit ([`crate::window_state::quit`], File ›
    /// Exit) is cancelled and the window is minimized instead; the app keeps
    /// running as when minimized by hand.
    pub(super) fn close_request(&mut self, ctx: &egui::Context) -> bool {
        if !ctx.input(|i| i.viewport().close_requested()) {
            return false;
        }
        let minimize = self.settings.close_button == crate::settings::CloseButton::Minimize && !self.closing && !crate::window_state::quit_requested(ctx);
        if minimize {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        !minimize
    }

    /// Asks before closing while an add-on works (e.g. a series of
    /// installs). Once confirmed, the add-ons stop as when turned off and
    /// the window closes when their current steps end. `quit`: the window
    /// asked to close this frame ([`TaskApp::close_request`]).
    pub(super) fn guard_close(&mut self, ctx: &egui::Context, quit: bool) {
        if quit {
            if self.closing {
                if !self.addons.can_close() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
            } else if self.addons.request_close() {
                // Unsaved work is asked about first (see `close_question`);
                // the next close request comes here again.
                let questions = self.addons.close_questions();
                if !questions.is_empty() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    self.close_questions = Some(questions);
                }
            }
        }
        if self.closing && self.addons.can_close() {
            crate::window_state::quit(ctx);
        }
        let Some(questions) = self.close_questions.clone() else { return };
        let sub = self.sub_text();
        let mut answer = None;
        egui::Window::new(tr("shell.close.title"))
            .id(egui::Id::new("close-the-app"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                if self.closing {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(tr("shell.close.closing"));
                    });
                    return;
                }
                for q in &questions {
                    ui.label(RichText::new(q).color(sub));
                }
                ui.horizontal(|ui| {
                    use crate::widgets::parts::{outline_button, primary_button};
                    if primary_button(ui, tr("shell.close.close"), true).clicked() {
                        answer = Some(true);
                    }
                    if outline_button(ui, tr("shell.close.cancel"), true).clicked() {
                        answer = Some(false);
                    }
                });
            });
        match answer {
            Some(true) => {
                self.addons.close();
                self.closing = true;
                ctx.request_repaint();
            }
            Some(false) => {
                self.close_questions = None;
                crate::window_state::forget_quit(ctx);
            }
            None => {}
        }
    }

    /// The classic menu bar: File, View, Help.
    pub(super) fn menu_bar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        egui::TopBottomPanel::top("menu")
            .frame(egui::Frame::new().fill(self.theme().page).inner_margin(egui::Margin::symmetric(4, 2)))
            .show(ctx, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    ui.menu_button(tr("shell.menu.file"), |ui| {
                        if ui.add(egui::Button::new(tr("shell.run.title")).shortcut_text(ui.ctx().format_shortcut(&RUN_NEW_TASK))).clicked() {
                            self.run_dialog.get_or_insert_with(String::new);
                            ui.close();
                        }
                        if ui.button(Core::Settings.label()).clicked() {
                            self.page = Page::Core(Core::Settings);
                            ui.close();
                        }
                        ui.separator();
                        if ui.button(tr("shell.menu.exit")).clicked() {
                            crate::window_state::quit(ui.ctx());
                        }
                    });
                    ui.menu_button(tr("shell.menu.view"), |ui| {
                        if ui.button(tr("shell.menu.refreshNow")).clicked() {
                            self.refresh_now();
                            ui.close();
                        }
                        ui.menu_button(tr("shell.menu.updateSpeed"), |ui| {
                            for (i, (label, _)) in SPEEDS.iter().enumerate() {
                                let mark = if self.settings.speed == i { "\u{2022} " } else { "   " };
                                if ui.button(format!("{mark}{}", tr(label))).clicked() {
                                    self.set_speed(i);
                                    ui.close();
                                }
                            }
                        });
                        let mut top = self.settings.always_on_top;
                        if ui.checkbox(&mut top, tr("shell.menu.alwaysOnTop")).changed() {
                            self.settings.always_on_top = top;
                            self.settings.save();
                        }
                        let mut dark = self.settings.dark;
                        if ui.checkbox(&mut dark, tr("shell.menu.darkMode")).changed() {
                            self.settings.set_dark(dark);
                            self.settings.save();
                        }
                    });
                    if self.page == Page::Core(Core::Performance) {
                        let histories = Histories { cpu: &self.cpu_hist, mem: &self.mem_hist, perf: &self.ph };
                        let processes = ProcessInputs::new(&self.signatures, &*self.actions);
                        let ctx = PageCtx { settings: &self.settings, snapshot: &self.snap, histories, system: &*self.system, processes, availability: self.availability };
                        self.pages.performance.menu(ui, &ctx, actions);
                    }
                    // An add-on's own menu, when it belongs in the menu bar.
                    if let Page::Addon(id) = self.page {
                        let mut page = PageContext::new(&self.settings, &self.snap);
                        self.addons.menu_bar_menu(id, ui, &mut page);
                        actions.append(&mut page.actions);
                    }
                    ui.menu_button(tr("shell.menu.help"), |ui| {
                        ui.label("Ultimate PC Manager");
                        ui.label(RichText::new(tr("shell.menu.tagline")).color(self.sub_text()));
                    });
                });
            });
    }

    pub(super) fn nav_panel(&mut self, ctx: &egui::Context) {
        let theme = self.theme();
        let fill = theme.sidebar;
        let line = theme.line;
        egui::SidePanel::left("nav")
            .exact_width(210.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(fill).inner_margin(egui::Margin { left: 14, right: 14, top: 10, bottom: 8 }).stroke(Stroke::new(1.0, line)))
            .show(ctx, |ui| {
                // Bottom first: Settings, and the logo above it.
                egui::TopBottomPanel::bottom("nav_bottom")
                    .frame(egui::Frame::new().fill(fill))
                    .show_inside(ui, |ui| {
                        logo(ui);
                        ui.add_space(14.0);
                        let p = Page::Core(Core::Settings);
                        let label = page_name(&self.addons, p);
                        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                        let ink = nav_entry_back(ui, r, self.page == p, resp.hovered());
                        self.page_icon(ui.painter(), Pos2::new(r.left() + 12.0, r.center().y), p, ink);
                        let font = fitting_font(ui, label, 13.0, r.width() - 28.0);
                        ui.painter().text(Pos2::new(r.left() + 26.0, r.center().y), egui::Align2::LEFT_CENTER, label, font, ink);
                        let selected = self.page == p;
                        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, label));
                        if resp.clicked() {
                            self.page = p;
                        }
                    });
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    // The core first, then an "Add-ons" heading and the add-ons that are on.
                    for item in nav_items(&self.addons) {
                        if item.heading {
                            nav_heading(ui, tr("shell.nav.addons"));
                        }
                        self.nav_item(ui, item.page, item.name);
                    }
                });
            });
    }

    pub(super) fn nav_item(&mut self, ui: &mut Ui, p: Page, name: &str) {
        let selected = self.page == p || (self.page == Page::Addon(SYSTEM_REPORT) && p == Page::Core(Core::SystemInfo));
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 41.6), Sense::click());
        let ink = nav_entry_back(ui, rect.shrink2(vec2(0.0, 4.0)), selected, resp.hovered());
        let painter = ui.painter();
        let c = Pos2::new(rect.left() + 12.0, rect.center().y);
        self.page_icon(painter, c, p, ink);
        painter.text(
            Pos2::new(rect.left() + 35.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            name,
            egui::FontId::proportional(13.0),
            ink,
        );
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, name));
        let resp = resp.on_hover_text(name);
        if resp.clicked() {
            self.page = p;
            match p {
                Page::Core(Core::Services) if !self.pages.services.is_loaded() => self.reload_services(),
                Page::Core(Core::Startup) if !self.pages.startup.is_loaded() => self.reload_startup(),
                _ => {}
            }
        }
    }

    /// The status line: health dot, process count, IP address and
    /// sample counter on the left; on the right, the area where the add-ons
    /// that are on draw their controls.
    pub(super) fn status_bar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let s = &self.snap;
        let paused = self.settings.interval_ms() == 0;
        let providers = ProviderState::of(s);
        let shown = self.message.as_ref().and_then(|(m, at)| Some((m, MESSAGE_SHOWN_FOR.checked_sub(at.elapsed()).filter(|left| !left.is_zero())?)));
        let msg = shown.map(|(m, left)| {
            // A frame when the message goes, not at the next sample.
            ctx.request_repaint_after(left);
            m.clone()
        });
        // Settings › Add-ons keeps its status line here while it is open.
        let note = (self.page == Page::Core(Core::Settings) && self.pages.settings.showing_addons())
            .then(|| crate::addons::overview::Overview::of(&self.addons, None).status());
        let theme = self.theme();
        let [state, procs, ip, generation] = status_parts(paused, providers, s.procs.len(), &local_ip(), s.seq);
        let mut page = PageContext::new(&self.settings, &self.snap);
        let addons = &mut self.addons;
        egui::TopBottomPanel::bottom("status")
            .exact_height(44.0)
            .frame(egui::Frame::new().fill(theme.panel).inner_margin(egui::Margin::symmetric(16, 0)).stroke(Stroke::new(1.0, theme.line)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, health_colour(&theme, paused, providers));
                    let words = |text: String, color: Color32| RichText::new(text).font(theme.fonts.label.clone()).color(color);
                    let dot = " \u{00b7} ";
                    let gap = ui.spacing().item_spacing.x;
                    ui.add_space(gap);
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.label(words(format!("{state}{dot}{procs}{dot}"), theme.label));
                    ui.label(words(ip, theme.link));
                    ui.label(words(format!("{dot}{generation}"), theme.label));
                    if let Some(m) = msg {
                        ui.label(words(format!("{dot}{m}"), theme.link));
                    } else if let Some(n) = note {
                        ui.label(words(format!("{dot}{n}"), theme.label));
                    }
                    // The areas of the add-ons that are on, right to left.
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        addons.status_bar_areas(ui, &mut page);
                    });
                });
            });
        actions.append(&mut page.actions);
    }

    /// A page's icon: the core's from the shared set, an add-on's its own.
    /// The page's icon from `assets/icons`; a page without one (a test
    /// add-on) gets a plain square outline in `ink`.
    pub fn page_icon(&self, painter: &egui::Painter, center: Pos2, page: Page, ink: Color32) {
        if !crate::widgets::icons::draw(painter, center, page.id()) {
            crate::widgets::plain_icon(painter, center, ink);
        }
    }

    /// The page of a migrated add-on: the app's header, then the add-on
    /// draws the rest through the host.
    pub(super) fn addon_page(&mut self, ui: &mut Ui, id: &str, actions: &mut Vec<Action>) {
        if id == SYSTEM_REPORT {
            self.report_header(ui, page_name(&self.addons, self.page), actions);
        } else {
            self.addon_header(ui, id, actions);
        }
        let mut page = PageContext::new(&self.settings, &self.snap);
        let addons = &mut self.addons;
        Self::page_body(ui, |ui| {
            addons.ui(id, ui, &mut page);
        });
        actions.append(&mut page.actions);
    }

    pub(super) fn report_header(&mut self, ui: &mut Ui, title: &str, actions: &mut Vec<Action>) {
        let (label, action) = if self.page == Page::Addon(SYSTEM_REPORT) {
            (tr("systemReport.back"), Action::OpenCore(Core::SystemInfo))
        } else {
            (tr("systemReport.generate"), Action::OpenPage(SYSTEM_REPORT))
        };
        // Keep the action on its own line when the standard controls need the space.
        let compact = ui.available_width() < 850.0;
        let mut clicked = false;
        self.header_with(ui, title, None, |_, ui| {
            if !compact {
                clicked = crate::widgets::parts::header_button(ui, label, true).clicked();
            }
        });
        if compact {
            clicked = crate::widgets::parts::header_button(ui, label, true).clicked();
            ui.add_space(10.0);
        }
        if clicked {
            actions.push(action);
        }
    }

    pub(super) fn addon_header(&mut self, ui: &mut Ui, id: &str, actions: &mut Vec<Action>) {
        // The add-on's own menu, if it has one, sits in the header.
        let subtitle = self.addons.subtitle(id);
        self.header_with(ui, page_name(&self.addons, self.page), subtitle, |app, ui| {
            let mut page = PageContext::new(&app.settings, &app.snap);
            app.addons.header_menu(id, ui, &mut page);
            app.addons.header_status(id, ui, &mut page);
            actions.append(&mut page.actions);
        });
    }

    pub fn header(&mut self, ui: &mut Ui, title: &str) {
        self.header_with(ui, title, None, |_, _| {});
    }

    /// The header: the title, then `subtitle` next to it, with `extra`
    /// drawn right to left after Refresh and "+ Run new task" (an add-on's
    /// menu and status).
    pub(super) fn header_with(&mut self, ui: &mut Ui, title: &str, subtitle: Option<&str>, mut extra: impl FnMut(&mut Self, &mut Ui)) {
        let (mut refresh, mut run) = (false, false);
        ui.horizontal(|ui| {
            crate::core_page::page_title(ui, self.page.id(), title);
            if let Some(sub) = subtitle {
                ui.label(RichText::new(sub).color(ui.visuals().weak_text_color()));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                refresh = refresh_button(ui).clicked();
                run = crate::widgets::run_task_button(ui).clicked();
                extra(self, ui);
            });
        });
        if refresh {
            self.refresh_now();
        }
        if run {
            self.run_dialog = Some(String::new());
        }
        ui.add_space(10.0);
    }
}
