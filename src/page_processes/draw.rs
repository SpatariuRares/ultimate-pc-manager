//! Draws the Processes page: its header, the load strip, the table's
//! toolbar, the table and the selected process's details, and turns what
//! was clicked into actions, questions and a new table layout.

use super::*;

impl ProcessesPage {
    /// The page, as [`CorePage::draw`] draws it.
    pub(super) fn draw_page(&mut self, ui: &mut Ui, ctx: &PageCtx, actions: &mut Vec<Action>) {
        let t = theme::of_ui(ui);
        // The header: Process View ⌄, the filter, Refresh. Run new task
        // sits under File (Ctrl+N).
        let (mut refresh, mut view) = (false, None);
        let view_items = process_view_items(ctx.settings);
        ui.horizontal(|ui| {
            crate::core_page::page_title(ui, Core::Processes.id(), tr("processes.title"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                refresh = refresh_button(ui).clicked();
                crate::widgets::search_field(ui, &mut self.search, tr("processes.filter"), 300.0);
                view = parts::dropdown_button(ui, tr("processes.view.button"), &view_items);
            });
        });
        if refresh {
            actions.push(Action::Refresh);
        }
        if let Some(item) = view {
            actions.push(Action::ProcessView(item));
        }
        ui.add_space(10.0);

        // Follow process: the followed row stays the one selected, its tree
        // open; following ends with the process.
        if let Some(pid) = self.following.as_ref().map(|f| f.pid) {
            if ctx.snapshot.procs.iter().any(|p| p.pid == pid) {
                self.selected = Selection::only(pid);
                self.view.reveal(&ctx.snapshot.procs, pid);
            } else {
                self.following = None;
            }
        }
        // "Go to the process": open the rows above it first.
        if let (true, Some(pid)) = (self.reveal_selected, self.selected.single()) {
            self.view.reveal(&ctx.snapshot.procs, pid);
        }
        let q = self.search.trim().to_lowercase();
        // The standard columns, then those of the add-ons that are on;
        // the ones shown, in the user's order. An add-on's column is read
        // only while it shows.
        let extra = ctx.processes.columns.columns();
        let cols = columns_with(&extra, ctx.availability);
        let shown: Vec<Placed> = layout_of(&cols, &ctx.settings.process_table).into_iter().filter(|p| p.shown).collect();
        let mut figures = Figures::new();
        for p in &shown {
            if let ProcCol::Addon(id) = p.col {
                if let Some(by_pid) = ctx.processes.columns.figures(id, ctx.settings) {
                    figures.insert(id, by_pid);
                }
            }
        }
        let files = self.file_texts(ctx, &shown);
        let sort = proc_sort_in(&cols, &ctx.settings.process_table);
        let opts = ViewOptions {
            tree: ctx.settings.process_tree,
            filter: self.search.clone(),
            sort,
            figures,
            files,
            show_exited: ctx.settings.show_exited,
            hide: hide_of(ctx),
            smooth: ctx.settings.smooth_cpu,
            highlight: ctx.settings.highlight_updates,
            now: std::time::Instant::now(),
            services: ctx.snapshot.services.clone(),
        };
        let mut view = process_view::view(&ctx.snapshot.procs, &opts, &self.view);
        // Right and Left open and close the selected tree row (not while
        // the filter box has the keys).
        let keys_free = !ui.memory(|m| m.focused().is_some());
        if let (Some(pid), true) = (self.selected.single(), keys_free) {
            let (left, right) = ui.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)));
            if left || right {
                self.view.open(&view, pid, right);
                view = process_view::view(&ctx.snapshot.procs, &opts, &self.view);
            }
        }
        if keys_free {
            // Type-ahead: letters typed jump to the row whose name starts
            // with them.
            let (typed, now) = ui.input(|i| {
                let typed: String = i.events.iter().filter_map(|e| if let egui::Event::Text(s) = e { Some(s.as_str()) } else { None }).collect();
                (typed, i.time)
            });
            if !typed.is_empty() {
                if let Some(pid) = self.view.type_ahead.key(&view, &typed, now) {
                    self.selected = Selection::only(pid);
                    self.reveal_selected = true;
                }
            }
            // Delete = End task, after asking.
            if ui.input(|i| i.key_pressed(egui::Key::Delete)) {
                let ask = EndAsk::task(&rows_of(&ctx.snapshot.procs, &self.selected), ctx.availability);
                if ask.is_some() {
                    self.confirm_end = ask;
                }
            }
        }
        let lines = &view.lines;
        // Each process's icon, once read (off the UI thread).
        let icons = self.icons.textures(ui.ctx(), view.processes().filter_map(|l| crate::process_icons::key_of(&l.row)));
        // A lit row goes dark after a moment, even without a new sample.
        if view.processes().any(|l| l.lit) {
            ui.ctx().request_repaint_after(process_view::LIT_FOR);
        }
        let figures = &opts.figures;
        let files = &opts.files;

        let s = ctx.snapshot;
        let band = ProcessesBand::of(&s.procs, view.shown, &q);
        load_strip(ui, &t, &band, s, actions);
        ui.add_space(12.0);

        // The columns shown, in the user's order. CPU, Memory and the disk
        // columns carry the machine's total before their title, "46% CPU",
        // the total in its part's colour, on one line where the column has
        // room for it.
        let headers: Vec<Heading> = shown
            .iter()
            .filter_map(|p| column_of(&cols, p.col))
            .map(|&ProcColumn { col: c, title, .. }| {
                let total = match c {
                    ProcCol::Cpu => Some((crate::locale_format::Format::active().percent(s.cpu_total as f64, 0), t.cpu_ink)),
                    ProcCol::Mem => Some((crate::locale_format::Format::active().percent(pct(s.mem_used, s.mem_total), 0), t.memory_ink)),
                    ProcCol::DiskRead => Some((fmt_rate(s.disk_read_bps), t.disk_ink)),
                    ProcCol::DiskWrite => Some((fmt_rate(s.disk_write_bps), t.disk_ink)),
                    _ => None,
                };
                (c, total, tr(title))
            })
            .collect();
        // Resource values ▸ Percents: figures as a share of the machine's.
        let percents = ctx.settings.process_percents;
        let totals = Totals { mem: s.mem_total, disk_read: s.disk_read_bps, disk_write: s.disk_write_bps };
        // The items the add-ons' columns add to a process's menu.
        let links: Vec<(&'static str, &'static str)> = extra.iter().map(|(id, c)| (*id, c.menu_item)).collect();
        // Follow process: scroll to the followed row whenever a snapshot or
        // a sort moves it.
        if let Some(f) = &mut self.following {
            if f.moved(&view) {
                self.reveal_selected = true;
            }
        }
        let following = self.following.as_ref().map(|f| f.pid);
        let services = ctx.snapshot.services.clone();
        let system = ctx.processes.system;
        let mut new_sort = None;
        let mut new_sel = None;
        let mut service_sel = None;
        let mut toggle_row = None;
        let mut toggle_group = None;
        let selected = self.selected.clone();
        let reveal = std::mem::take(&mut self.reveal_selected)
            .then(|| selected.single().and_then(|pid| view.line_of(pid)))
            .flatten();
        // A service row selected shows its own line; otherwise the
        // selected processes that still run.
        let chosen = match selected.service_line(&view) {
            Some(l) => vec![&l.row],
            None => rows_of(&ctx.snapshot.procs, &selected),
        };
        // Each header cell's width as drawn (the table keeps the widths
        // to itself), its span, and a header dragged onto another.
        let mut drawn: Vec<(ProcCol, f32, egui::Rangef)> = Vec::new();
        let mut dropped: Option<(ProcCol, f32)> = None;
        let mut table_layout = ctx.settings.process_table.clone();
        // A changed set of columns starts from the saved widths.
        let keys: Vec<ProcCol> = shown.iter().map(|p| p.col).collect();
        let keys_id = egui::Id::new("processes-columns-drawn");
        let reset = ui.data_mut(|d| d.get_temp::<Vec<ProcCol>>(keys_id)).as_ref() != Some(&keys);
        ui.data_mut(|d| d.insert_temp(keys_id, keys));
        // The table's toolbar: the column chooser, then (marked additions)
        // Pause, the app's update speed and Export to CSV.
        let paused = ctx.settings.interval_ms() == 0;
        let mut speed = None;
        let mut export = false;
        ui.horizontal(|ui| {
            // Every control of the toolbar as tall as the header's buttons.
            ui.spacing_mut().interact_size.y = parts::HEADER_BUTTON_HEIGHT;
            ui.menu_button(columns_label_in(&cols, &table_layout), |ui| column_menu(ui, &cols, &mut table_layout));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                export = parts::link_button(ui, tr("processes.toolbar.export")).clicked();
                ui.add_space(12.0);
                let now = SPEEDS.get(ctx.settings.speed).map_or("", |s| tr(s.0));
                egui::ComboBox::from_id_salt("processes-speed").selected_text(now).width(150.0).show_ui(ui, |ui| {
                    for (i, (label, ms)) in SPEEDS.iter().enumerate() {
                        if *ms != 0 && ui.selectable_label(ctx.settings.speed == i, tr(label)).clicked() {
                            speed = Some(i);
                        }
                    }
                });
                ui.label(RichText::new(tr("processes.toolbar.updateSpeed")).font(t.fonts.label.clone()).color(t.label));
                ui.add_space(12.0);
                // Paused, the button resumes at the default speed.
                let (label, to) = if paused { (tr("processes.toolbar.resume"), crate::settings::Settings::default().speed) } else { (tr("processes.toolbar.pause"), SPEEDS.iter().position(|s| s.1 == 0).unwrap_or(SPEEDS.len() - 1)) };
                if parts::header_button(ui, label, true).clicked() {
                    speed = Some(to);
                }
            });
        });
        if let Some(i) = speed {
            actions.push(Action::UpdateSpeed(i));
        }
        if export {
            let text = process_csv(view.processes(), &cols, &table_layout, &totals, percents, figures, files);
            actions.push(Action::ExportCsv { file_name: concat!("processes", ".csv"), text });
        }
        ui.add_space(6.0);
        // The table, then the selected process's details under it.
        // The details' room only while one process is picked; otherwise
        // their one line, and the table takes the rest.
        let detail_h = if chosen.len() == 1 { 280.0 } else { 40.0 };
        let table_h = (ui.available_height() - detail_h - 12.0).max(120.0);
        let width = ui.available_width();
        // A filter that hides every row says how to get them back.
        let hidden_by_filter = view.shown == 0 && !q.is_empty();
        let table = ui.allocate_ui(vec2(width, table_h), |ui| {
            // The columns keep their widths; when they do not fit, the table
            // scrolls sideways.
            egui::ScrollArea::horizontal().id_salt("processes-sideways").auto_shrink([false, false]).show(ui, |ui| {
            parts::design_table(ui, |ui| {
                let mut table = egui_extras::TableBuilder::new(ui)
                    .id_salt("processes")
                    .sense(Sense::click())
                    .cell_layout(Layout::left_to_right(Align::Center));
                if reset {
                    table.reset();
                }
                if let Some(i) = reveal {
                    table = table.scroll_to_row(i, Some(Align::Center));
                }
                for p in &shown {
                    table = table.column(Column::initial(p.width).at_least(MIN_COLUMN_WIDTH).clip(true));
                }
                table
                    .resizable(true)
                    .auto_shrink([false, false])
                    .max_scroll_height(f32::INFINITY)
                    .header(36.0, |mut header| {
                        for (c, total, label) in headers.iter() {
                            header.col(|ui| {
                                let cell_rect = ui.max_rect();
                                drawn.push((*c, cell_rect.width(), cell_rect.x_range()));
                                // Drag a header to move its column; right-click
                                // for the chooser.
                                let cell = ui.interact(cell_rect, ui.id().with(("processes-header", *c)), Sense::click_and_drag());
                                let heading = parts::sort_heading_total(ui, total.as_ref().map(|(v, ink)| (v.as_str(), *ink)), label, (sort.0 == *c).then_some(sort.1));
                                if heading.clicked() || cell.clicked() {
                                    new_sort = Some(*c);
                                }
                                if cell.dragged() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                }
                                if cell.drag_stopped() {
                                    if let Some(at) = ui.ctx().pointer_interact_pos() {
                                        dropped = Some((*c, at.x));
                                    }
                                }
                                cell.union(heading).context_menu(|ui| column_menu(ui, &cols, &mut table_layout));
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(TABLE_ROW_HEIGHT, lines.len(), |mut row| {
                            let l = match &lines[row.index()] {
                                Line::Group(g) => {
                                    // A group header: its title in the Name
                                    // column; a click on its arrow or a
                                    // double-click on the row folds it.
                                    for c in &shown {
                                        row.col(|ui| {
                                            if c.col == ProcCol::Name {
                                                if parts::tree_chevron(ui, !g.folded, false).clicked() {
                                                    toggle_group = Some(g.group);
                                                }
                                                cell_text(ui, &g.group.title(g.count), CellInk::Main, false);
                                            }
                                        });
                                    }
                                    if row.response().double_clicked() {
                                        toggle_group = Some(g.group);
                                    }
                                    return;
                                }
                                Line::Process(l) => l,
                            };
                            let p = &l.row;
                            let on = selected.has(p);
                            // A service under its host: selected on its
                            // own, with no process menu (it is no process).
                            let is_service = p.service.is_some();
                            // Empty on a tree parent, which reads as a total.
                            let shows = |c| l.shows(c);
                            row.set_selected(on);
                            for c in &shown {
                                row.col(|ui| {
                                    // An exited process is tinted, neutrally:
                                    // ending is not a problem.
                                    if l.exited && !on {
                                        let half_gap = ui.spacing().item_spacing.x / 2.0;
                                        ui.painter().rect_filled(ui.max_rect().expand2(vec2(half_gap, 0.0)), 0.0, t.neutral_note);
                                    }
                                    if c.col == ProcCol::Name {
                                        ui.add_space(l.depth as f32 * parts::CHEVRON_WIDTH);
                                        if l.chevron == Chevron::Leaf {
                                            ui.add_space(parts::CHEVRON_WIDTH);
                                        } else if parts::tree_chevron(ui, l.chevron == Chevron::Open, on).clicked() {
                                            toggle_row = Some((p.pid, l.chevron == Chevron::Closed));
                                        }
                                        process_icon(ui, crate::process_icons::key_of(p).and_then(|k| icons.get(k)).copied());
                                    }
                                    if shows(c.col) {
                                        proc_cell(ui, c.col, l, on, &totals, percents, figures, files);
                                    }
                                });
                            }
                            let resp = row.response();
                            // Ctrl adds or removes a row, Shift adds the
                            // rows from the last one clicked; a right-click
                            // keeps a selection the row is part of.
                            if is_service {
                                if resp.clicked() || resp.secondary_clicked() || resp.double_clicked() {
                                    service_sel = Some(Selection::service(p));
                                }
                                return;
                            }
                            if resp.clicked() {
                                let m = resp.ctx.input(|i| i.modifiers);
                                new_sel = Some((p.pid, Pick::of(m.command || m.ctrl, m.shift)));
                            }
                            if resp.secondary_clicked() && !on {
                                new_sel = Some((p.pid, Pick::One));
                            }
                            // A double-click on a process row inspects it,
                            // like the menu's default item.
                            if resp.double_clicked() {
                                new_sel = Some((p.pid, Pick::One));
                                actions.push(Action::Inspect(p.pid));
                            }
                            resp.context_menu(|ui| {
                                let rows = if on { chosen.clone() } else { vec![p] };
                                let state = MenuState {
                                    links: &links,
                                    percents,
                                    view: &view_items,
                                    priority: None,
                                    affinity: None,
                                    shell: None,
                                    following,
                                    services: Some(&*services),
                                    windowed: None,
                                    availability: ctx.availability,
                                };
                                let state = read_menu_state(system, p, &rows, &state);
                                process_menu(ui, p, &rows, &state, actions);
                            });
                        });
                    });
            });
            });
        });
        if hidden_by_filter {
            let at = table.response.rect.left_top() + vec2(12.0, 36.0 + 14.0);
            ui.painter().text(at, egui::Align2::LEFT_TOP, tr("processes.noMatch"), t.fonts.row.clone(), t.soft);
        }
        ui.add_space(12.0);
        let mut end = None;
        ui.allocate_ui(vec2(width, detail_h), |ui| {
            if process_details(ui, &t, &chosen, &ctx.snapshot.procs, ctx.availability) {
                end = EndAsk::task(&chosen, ctx.availability);
            }
        });
        if end.is_some() {
            self.confirm_end = end;
        }
        // The widths as dragged, the column dropped on another header, and
        // the sort clicked: all saved in the settings.
        for (c, w, _) in &drawn {
            set_column_width_in(&cols, &mut table_layout, *c, *w);
        }
        if let Some((from, x)) = dropped {
            if let Some((onto, _, _)) = drawn.iter().find(|(_, _, span)| span.contains(x)) {
                move_column_in(&cols, &mut table_layout, from, *onto);
            }
        }
        if let Some(c) = new_sort {
            let now = if sort.0 == c { (c, !sort.1) } else { (c, starts_descending(c)) };
            set_proc_sort_in(&cols, &mut table_layout, now);
        }
        if table_layout != ctx.settings.process_table {
            actions.push(Action::Processes(ProcessesChange::Table(table_layout)));
        }
        if let Some((pid, pick)) = new_sel {
            self.selected.click(&view, pid, pick);
            // Picking another row stops following.
            if self.following.as_ref().is_some_and(|f| f.pid != pid || pick != Pick::One) {
                self.following = None;
            }
        }
        if let Some(s) = service_sel {
            self.selected = s;
            self.following = None;
        }
        if let Some((pid, open)) = toggle_row {
            if open {
                self.view.expanded.insert(pid);
            } else {
                self.view.expanded.remove(&pid);
            }
        }
        if let Some(g) = toggle_group {
            self.view.toggle_group(g);
        }
        // "Force quit" and "End process tree" ask first: move them into the
        // confirmation dialog.
        let mut ask = None;
        actions.retain(|a| match EndAsk::before(a) {
            Some(q) => {
                ask = Some(q);
                false
            }
            None => true,
        });
        if let Some(q) = ask {
            self.confirm_end = Some(q);
        }
        // Set priority ▸ Realtime asks first.
        let mut realtime = Vec::new();
        actions.retain(|a| match a {
            Action::Priority(pid, "Realtime") => {
                realtime.push(*pid);
                false
            }
            _ => true,
        });
        if !realtime.is_empty() {
            self.confirm_realtime = Some(realtime);
        }
        // Efficiency mode asks first while "Ask before applying Efficiency
        // mode" is on.
        if ctx.settings.ask_efficiency {
            actions.retain(|a| match a {
                Action::Efficiency(pids) => {
                    self.confirm_efficiency = Some(EfficiencyAsk { pids: pids.clone(), dont_ask: false });
                    false
                }
                _ => true,
            });
        }
    }

    /// What the Publisher and Description columns show, for the program
    /// files of the live and exited processes, while each column is among
    /// the `shown`. Asks the caches for the files not read yet (off the UI
    /// thread); those show nothing until read.
    fn file_texts(&self, ctx: &PageCtx, shown: &[Placed]) -> FileTexts {
        let mut files = FileTexts::default();
        let on = |col| shown.iter().any(|p| p.col == col);
        let exes = || ctx.snapshot.procs.iter().chain(self.view.exited_rows()).map(|p| p.exe.as_str());
        let signatures = ctx.processes.signatures;
        if on(ProcCol::Publisher) {
            signatures.ask(exes());
            files.publisher = exes().filter_map(|e| Some((e.to_string(), crate::signature::publisher(signatures.of(e)?)))).collect();
        }
        if on(ProcCol::Description) {
            self.descriptions.ask(exes());
            files.description = exes().filter_map(|e| Some((e.to_string(), self.descriptions.of(e).flatten()?))).collect();
        }
        files
    }
}

/// Whether a first click on the column sorts the largest first: the
/// columns of amounts do, the columns of words do not.
fn starts_descending(col: ProcCol) -> bool {
    !matches!(col, ProcCol::Name | ProcCol::Pid | ProcCol::Status | ProcCol::User | ProcCol::Arch | ProcCol::Cmd | ProcCol::Publisher | ProcCol::Description)
}

/// A column heading of the table: its column, the machine's total before
/// its title with the total's part colour, and its title.
type Heading<'a> = (ProcCol, Option<(String, egui::Color32)>, &'a str);
