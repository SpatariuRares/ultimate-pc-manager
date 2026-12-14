//! The Processes page's tests, with the helpers they share: sample
//! processes, [`Shown`] (the page with what the app gives it) and the
//! readers of what one frame drew or a menu holds.

use super::*;

fn proc(pid: u32, name: &str, user: &str, cpu: f32, mem: u64) -> ProcRow {
    ProcRow { pid, name: name.into(), user: user.into(), cpu, mem, ..Default::default() }
}

fn sample() -> Vec<ProcRow> {
    vec![
        proc(0, "System Idle Process", "", 90.0, 0),
        proc(4, "System", "", 0.4, 0),
        proc(35308, "chrome.exe", "spata", 0.2, 6_000_000_000),
        proc(16244, "Code.exe", "spata", 8.0, 4_300_000_000),
        proc(8944, "explorer.exe", "spata", 0.0, 470_000_000),
    ]
}

/// A page with what the app gives it: settings, the latest snapshot, a
/// recording system and the add-ons' columns. Drawing it applies the
/// settings the page asks for, as the app's handler does.
pub struct Shown {
    pub page: ProcessesPage,
    pub settings: Settings,
    pub snap: crate::sampler::Snapshot,
    signatures: Signatures,
    pub system: std::sync::Arc<crate::system_actions::RecordingActions>,
    pub addons: std::cell::RefCell<AddonHost>,
    /// The system facilities the page is given (every one by default).
    pub availability: Availability,
}

impl Shown {
    pub fn headless(settings: Settings, snap: crate::sampler::Snapshot) -> Self {
        Shown {
            page: ProcessesPage::default(),
            settings,
            snap,
            signatures: Signatures::default(),
            system: Default::default(),
            addons: std::cell::RefCell::new(AddonHost::from_section(&serde_json::json!({}), crate::availability::Availability::this_system())),
            availability: Availability::everything(),
        }
    }

    /// One frame of the page through the interface.
    pub fn page_processes(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let (cpu, mem) = (Default::default(), Default::default());
        let perf = &self.signatures;
        let inputs = ProcessInputs::new(perf, &*self.system).with_columns(&self.addons);
        let ctx = PageCtx { settings: &self.settings, snapshot: &self.snap, histories: crate::core_page::Histories { cpu: &cpu, mem: &mem, perf: &Default::default() }, system: &crate::system_lists::fake::FakeSystem::default(), processes: inputs, availability: self.availability };
        self.page.draw(ui, &ctx, actions);
        self.apply(actions);
    }

    /// A new sample, as the app delivers it: the page sees it, then it
    /// becomes the latest.
    pub fn sample(&mut self, snap: crate::sampler::Snapshot) {
        let (cpu, mem) = (Default::default(), Default::default());
        let ctx = PageCtx { settings: &self.settings, snapshot: &snap, histories: crate::core_page::Histories { cpu: &cpu, mem: &mem, perf: &Default::default() }, system: &crate::system_lists::fake::FakeSystem::default(), processes: ProcessInputs::new(&self.signatures, &*self.system), availability: self.availability };
        self.page.on_sample(&ctx);
        self.snap = snap;
    }

    /// One frame of what the page keeps open, with the texts it drew and
    /// the actions it queued.
    pub fn windows_frame(&mut self, ctx: &egui::Context) -> (Vec<String>, Vec<Action>) {
        let (cpu, mem) = (Default::default(), Default::default());
        let page_ctx = PageCtx { settings: &self.settings, snapshot: &self.snap, histories: crate::core_page::Histories { cpu: &cpu, mem: &mem, perf: &Default::default() }, system: &crate::system_lists::fake::FakeSystem::default(), processes: ProcessInputs::new(&self.signatures, &*self.system), availability: self.availability };
        let mut actions = Vec::new();
        let out = crate::test_ui::run(ctx, (1400.0, 900.0), vec![], |ui| self.page.windows(ui.ctx(), &page_ctx, &mut actions));
        (crate::test_ui::texts(&out), actions)
    }

    /// What the app's handler does with the settings the page asks for.
    pub fn apply(&mut self, actions: &mut Vec<Action>) {
        actions.retain(|a| match a {
            Action::Processes(ProcessesChange::Table(t)) => {
                self.settings.process_table = t.clone();
                false
            }
            Action::Processes(ProcessesChange::EfficiencyAskOff) => {
                self.settings.ask_efficiency = false;
                false
            }
            _ => true,
        });
    }
}

/// NordVPN.exe as the approved prototype shows it, its parent gone.
fn nordvpn() -> ProcRow {
    ProcRow {
        parent: Some(9916),
        exe: r"C:\Program Files\NordVPN\NordVPN.exe".into(),
        session: 1,
        arch: "x64",
        group: 0,
        cpu_time: std::time::Duration::from_millis(321_010),
        kernel_time: std::time::Duration::from_millis(62_400),
        user_time: std::time::Duration::from_millis(258_610),
        gpu: 0.0,
        priority: "Normal",
        base_priority: 8,
        working_set: 620_550_144,
        peak_mem: 652_420_301,
        commit: 349_175_808,
        page_faults: 414_119,
        handles: 1642,
        io_read: 1_288_490_189,
        io_write: 327_155_712,
        io_other: 50_331_648,
        io_read_ops: 91_204,
        io_write_ops: 23_877,
        ..proc(26920, "NordVPN.exe", "spata", 0.0, 620_550_144)
    }
}

/// The details pane alone, for the rows given as selected.
fn details(chosen: &[&ProcRow], procs: &[ProcRow]) -> Vec<String> {
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let t = Theme::of(theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (1400.0, 400.0), vec![], |ui| {
        process_details(ui, &t, chosen, procs, Availability::everything());
    });
    crate::test_ui::texts(&out)
}

/// What the menu's end item sends, and the question asked first, if any.
fn menu_end(label: &str) -> (Action, Option<EndAsk>) {
    let p = proc(7, "Code.exe", "spata", 0.0, 0);
    let item = END_ITEMS.iter().find(|(_, l)| tr(l) == label).expect("a menu item").0;
    let sent = item.action(&[&p]);
    let ask = EndAsk::before(&sent);
    (sent, ask)
}

/// One frame of the Processes page with `events`, keys `held` and the
/// clock at `time` seconds.
fn processes_frame(ctx: &egui::Context, app: &mut Shown, events: Vec<egui::Event>, held: egui::Modifiers, time: f64) -> egui::FullOutput {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1800.0, 900.0))),
        events,
        modifiers: held,
        time: Some(time),
        ..Default::default()
    };
    ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| app.page_processes(ui, &mut Vec::new()));
    })
}

/// A click on the row named `name`, with `held` keys down.
fn click_row(ctx: &egui::Context, app: &mut Shown, name: &str, held: egui::Modifiers, time: f64) {
    let out = processes_frame(ctx, app, vec![], held, time);
    let at = text_spots(&out).into_iter().find(|(t, _)| t == name).expect("the row").1.center();
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: held };
    processes_frame(ctx, app, vec![egui::Event::PointerMoved(at), press(true)], held, time);
    processes_frame(ctx, app, vec![press(false)], held, time);
}

fn sorted_pids(app: &Shown) -> Vec<u32> {
    app.page.selected.pids().collect()
}

/// Three processes whose disk reads and writes run in opposite orders.
fn disk_sample() -> crate::sampler::Snapshot {
    let row = |pid, name: &str, read, write| ProcRow { disk_read: read, disk_write: write, ..proc(pid, name, "spata", 1.0, 1_000_000) };
    crate::sampler::Snapshot {
        procs: vec![row(11, "reads-least.exe", 100.0, 900.0), row(12, "reads-most.exe", 900.0, 100.0), row(13, "reads-some.exe", 500.0, 500.0)],
        mem_total: 16_000_000_000,
        ..Default::default()
    }
}

/// Where each text shape was painted, by its words.
/// Every text one frame drew, with where.
fn all_text_spots(out: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
    crate::test_ui::flat_shapes(out)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(g) => Some((g.galley.text().to_string(), g.visual_bounding_rect())),
            _ => None,
        })
        .collect()
}

/// The texts of the header, then of the toolbar, table and details:
/// not the load strip's, whose "Memory", "8.0% CPU" and busiest names
/// would pass for headings and rows.
fn text_spots(out: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
    let all = all_text_spots(out);
    let strip = all.iter().find(|(t, _)| t == "Running now").map(|(_, r)| r.top());
    let toolbar = all.iter().find(|(t, _)| t.starts_with("Columns ")).map(|(_, r)| r.top());
    match (strip, toolbar) {
        (Some(from), Some(to)) => all.into_iter().filter(|(_, r)| !(r.top() >= from - 1.0 && r.top() < to - 1.0)).collect(),
        _ => all,
    }
}

/// A column heading's words end with its title (CPU, Memory and the
/// disk columns carry the machine's total before it).
fn is_heading(text: &str, title: &str) -> bool {
    text == title || text.strip_suffix(title).and_then(|v| v.strip_suffix(' ')).is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()))
}

/// The words drawn by one frame of the Processes page of `app`.
fn processes_texts(app: &mut Shown) -> Vec<String> {
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (1800.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new()));
    crate::test_ui::texts(&out).into_iter().map(|t| t.trim().to_string()).collect()
}

/// A loaded machine: 43% CPU, a quarter of 16 GB used, 1 MB/s read and
/// 2 MB/s written, the `sample()` processes.
fn loaded() -> crate::sampler::Snapshot {
    crate::sampler::Snapshot {
        procs: sample(),
        cpu_total: 43.0,
        mem_total: 16 * 1_073_741_824,
        mem_used: 4 * 1_073_741_824,
        disk_read_bps: 1_048_576.0,
        disk_write_bps: 2_097_152.0,
        ..Default::default()
    }
}

/// The colour of the first section of every text `s` one frame drew.
fn colours_of(out: &egui::FullOutput, s: &str) -> Vec<egui::Color32> {
    crate::test_ui::flat_shapes(out)
        .iter()
        .filter_map(|shape| match shape {
            egui::Shape::Text(g) if g.galley.text() == s => g.galley.job.sections.first().map(|sec| sec.format.color),
            _ => None,
        })
        .collect()
}

fn page_frame(ctx: &egui::Context, app: &mut Shown, events: Vec<egui::Event>, actions: &mut Vec<Action>) -> egui::FullOutput {
    crate::test_ui::run(ctx, (1800.0, 900.0), events, |ui| app.page_processes(ui, actions))
}

/// A process busy on the GPU, one less so and one without GPU engines.
fn gpu_sample() -> crate::sampler::Snapshot {
    let row = |pid, name: &str, cpu, gpu| ProcRow { gpu, ..proc(pid, name, "spata", cpu, 1_000_000) };
    crate::sampler::Snapshot {
        procs: vec![row(31, "gpu-some.exe", 1.0, 12.5), row(32, "gpu-none.exe", 3.0, 0.0), row(33, "gpu-most.exe", 2.0, 47.0)],
        mem_total: 16_000_000_000,
        ..Default::default()
    }
}

/// The Processes page drawn once, after svchost.exe's CPU changed
/// between two samples a moment ago.
fn page_after_a_change(settings: crate::settings::Settings) -> egui::FullOutput {
    let mut app = Shown::headless(settings, tree_sample());
    let now = std::time::Instant::now();
    let before = now.checked_sub(std::time::Duration::from_secs(1)).unwrap_or(now);
    app.page.view.track(&app.snap.procs, before, true);
    app.snap.procs[2].cpu = 40.0;
    app.page.view.track(&app.snap.procs, now, true);
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    crate::test_ui::run(&ctx, (1800.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new()))
}

/// A menu state with no add-on item, Values, Normal priority and
/// `view` as the Process View items.
fn no_view_state(view: &[parts::DropItem<ProcView>]) -> MenuState<'_> {
    MenuState { links: &[], percents: false, view, priority: Some("Normal"), affinity: None, shell: None, following: None, services: None, windowed: None, availability: Availability::everything() }
}

/// The labels of menu lines ("" for a separator).
fn labels(entries: &[MenuEntry]) -> Vec<&str> {
    entries.iter().map(|e| e.label()).collect()
}

/// The lines of the submenu called `name`.
fn submenu<'a>(entries: &'a [MenuEntry], name: &str) -> &'a [MenuEntry] {
    entries
        .iter()
        .find_map(|e| match e {
            MenuEntry::Sub { label, items } if *label == name => Some(&items[..]),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{name} in {:?}", labels(entries)))
}

/// The item called `name` among `entries`: (enabled, what it sends).
fn menu_item(entries: &[MenuEntry], name: &str) -> (bool, Vec<Action>) {
    entries
        .iter()
        .find_map(|e| match e {
            MenuEntry::Item { label, enabled, actions, .. } if label == name => Some((*enabled, actions.clone())),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{name} in {:?}", labels(entries)))
}

const WINDOWS_ONLY_ITEMS: [&str; 4] = ["Efficiency mode", "Analyze wait chain", "UAC virtualization", "Create memory dump file"];

const WINDOWS_ONLY_COLUMNS: [&str; 5] = ["GPU", "Handles", "Architecture", "Publisher", "Description"];

/// Every system facility except the Windows-only ones of Processes.
fn without_windows_only_facilities() -> Availability {
    use SystemFacility::*;
    Availability::everything_without(&[ProcessEfficiency, ProcessWaitChain, ProcessUacVirtualization, ProcessDump, ProcessGpuUsage, ProcessHandleCounts, ProcessArchitecture, FileSignatures, FileVersionInfo])
}

/// 80 background processes; the first takes `mem` bytes, the others 1000.
fn many_sample(mem: u64) -> crate::sampler::Snapshot {
    crate::sampler::Snapshot {
        procs: (0..80).map(|i| proc(1000 + i, &format!("p{i}.exe"), "spata", 0.0, if i == 0 { mem } else { 1000 })).collect(),
        mem_total: 16_000_000_000,
        ..Default::default()
    }
}

/// Code.exe's Set affinity submenu read as `affinity`.
fn affinity_menu(affinity: Option<crate::process_actions::Affinity>, rows: usize) -> Vec<MenuEntry> {
    let p = proc(7, "Code.exe", "spata", 0.0, 0);
    let q = proc(8, "node.exe", "spata", 0.0, 0);
    let state = MenuState { affinity, ..no_view_state(&[]) };
    let all = [&p, &q];
    let entries = menu_entries(&p, &all[..rows], &state);
    match entries.iter().find(|e| e.label() == "Set affinity") {
        Some(MenuEntry::Sub { items, .. }) => items.clone(),
        other => vec![other.unwrap_or_else(|| panic!("Set affinity in {:?}", labels(&entries))).clone()],
    }
}

/// An app with a child, and a background process.
fn tree_sample() -> crate::sampler::Snapshot {
    crate::sampler::Snapshot {
        procs: vec![
            ProcRow { app: true, handles: 4321, ..proc(100, "steam.exe", "spata", 1.0, 300_000_000) },
            ProcRow { parent: Some(100), ..proc(110, "steamwebhelper.exe", "spata", 1.0, 200_000_000) },
            proc(200, "svchost.exe", "SYSTEM", 1.0, 100_000_000),
        ],
        mem_total: 16_000_000_000,
        ..Default::default()
    }
}

fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }
}

/// The headings of the Processes table, left to right.
fn headings_drawn(app: &mut Shown) -> Vec<String> {
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let out = crate::test_ui::run(&ctx, (3000.0, 900.0), vec![], |ui| app.page_processes(ui, &mut Vec::new()));
    let mut found: Vec<(f32, String)> = text_spots(&out)
        .into_iter()
        .filter_map(|(text, r)| PROC_COLUMNS.iter().find(|c| is_heading(&text, tr(c.title))).map(|c| (r.left(), tr(c.title).to_string())))
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.dedup_by(|a, b| a.1 == b.1);
    found.into_iter().map(|(_, title)| title).collect()
}

const ALL_TITLES: [&str; 17] = [
    "Name", "PID", "Status", "User name", "CPU", "Memory", "Disk read", "Disk write", "Threads", "GPU", "Peak memory", "CPU time",
    "Page faults", "Handles", "Priority", "Architecture", "Command",
];

/// One frame of the Processes page with `events`, its actions kept.
fn processes_frame_into(ctx: &egui::Context, app: &mut Shown, events: Vec<egui::Event>, actions: &mut Vec<Action>) -> egui::FullOutput {
    let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1800.0, 900.0))), events, ..Default::default() };
    ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| app.page_processes(ui, actions));
    })
}

/// The actions a click on the text `label` of the Processes page queues.
fn click_text(app: &mut Shown, label: &str) -> Vec<Action> {
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let out = processes_frame_into(&ctx, app, vec![], &mut Vec::new());
    let at = text_spots(&out).into_iter().find(|(t, _)| t == label).unwrap_or_else(|| panic!("{label} is drawn")).1.center();
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let mut actions = Vec::new();
    processes_frame_into(&ctx, app, vec![egui::Event::PointerMoved(at), press(true)], &mut actions);
    processes_frame_into(&ctx, app, vec![press(false)], &mut actions);
    actions
}

/// Runs `draw` with Italian active on this thread, then goes back to
/// English (every test starts in English).
fn in_italian<R>(draw: impl FnOnce() -> R) -> R {
    crate::i18n::apply_choice("it");
    let out = draw();
    crate::i18n::apply_choice("");
    out
}

mod selection;
mod table;
mod menu;
mod columns;
mod jobs;
mod italian;
