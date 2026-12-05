//! System Info: the PC cut into layers. Under its name, model and system,
//! each part is one full-width band: on the left its figure at display size
//! with its measure drawn to its true count (a tick per logical processor, a
//! cell per memory slot, the disks' fill), on the right its details in two
//! ruled columns. Copy all puts the whole card on the clipboard as text, for
//! asking for help; Show as text shows that text on the page.

use egui::{vec2, Color32, Pos2, Rect, RichText, Sense, Stroke, Ui};

use crate::core_page::{CorePage, PageCtx};
use crate::platform::Action;
use crate::sampler::Snapshot;
use crate::theme::{self, Mode};
use crate::widgets::parts;
use crate::widgets::{cpu_brand, display_font, fmt_bytes, fmt_uptime, level_bar, local_ip};

/// System Info keeps no state: every fact comes from the snapshot, plus on
/// Linux the facts read from `/proc`, `/sys` and `/etc` ([`crate::system_info::linux`]).
/// `extra` stands in for those facts in tests.
#[derive(Default)]
pub struct SystemInfoPage {
    extra: Option<Vec<(&'static str, String)>>,
    /// Show as text: the card's text, as Copy all copies it, under the header.
    show_text: bool,
}

/// `fields` with each of `extra` replacing the field of its name, else appended.
pub(crate) fn merge_fields(mut fields: Vec<(&'static str, String)>, extra: Vec<(&'static str, String)>) -> Vec<(&'static str, String)> {
    for (k, v) in extra {
        match fields.iter_mut().find(|(n, _)| *n == k) {
            Some(slot) => slot.1 = v,
            None => fields.push((k, v)),
        }
    }
    fields
}

impl SystemInfoPage {
    /// The page showing `facts` in place of the machine's own, field by
    /// field (see [`merge_fields`]): tests draw the same facts anywhere.
    #[cfg(test)]
    pub(crate) fn over(facts: Vec<(&'static str, String)>) -> Self {
        SystemInfoPage { extra: Some(facts), show_text: false }
    }
}

impl CorePage for SystemInfoPage {
    fn title(&self) -> Option<&'static str> {
        Some("System Info")
    }

    fn draw(&mut self, ui: &mut Ui, ctx: &PageCtx, actions: &mut Vec<Action>) {
        let fields = merge_fields(base_fields(ctx.snapshot, ctx.availability), self.extra.clone().unwrap_or_else(crate::system_info::fields));
        let sections = system_sections(&fields);
        let bands = bands(&sections, ctx.snapshot);
        let (computer, identity) = (field(&fields, "Computer name"), identity(&fields));
        let text = card_text(computer, &identity, &sections);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let t = theme::of_ui(ui);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(computer).font(display_font(ui, 30.0)).color(t.text));
                    ui.label(RichText::new(&identity).size(14.0).color(t.soft));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if parts::primary_button(ui, "Copy all", true).clicked() {
                        actions.push(Action::Copy(text.clone()));
                    }
                    let toggle = if self.show_text { "Hide text" } else { "Show as text" };
                    if parts::header_button(ui, toggle, true).clicked() {
                        self.show_text = !self.show_text;
                    }
                });
            });
            ui.add_space(14.0);
            rule(ui, t.line);
            if self.show_text {
                ui.add_space(14.0);
                egui::Frame::new().fill(t.well).corner_radius(8).inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&text).monospace().size(12.0).color(t.soft));
                });
            }
            for (i, b) in bands.iter().enumerate() {
                band(ui, b, i + 1 == bands.len());
            }
        });
    }
}

/// A 1 px rule across the width left in `ui`.
fn rule(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, color));
}

/// The part a band shows, which sets its colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Part {
    Processor,
    Memory,
    Graphics,
    Storage,
    Board,
    System,
    Network,
    Security,
}

/// What a band's figure measures, drawn to its true count.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Measure {
    /// One tick per logical processor, the first `lit` (the cores) bright.
    Ticks { lit: usize, total: usize },
    /// One cell per memory slot, `used` of them filled, the others empty.
    Slots { used: u32, total: u32 },
    /// How full the drives are, 0..=1.
    Fill(f32),
}

/// One layer of the PC: its part, its figure and the line under it, its
/// measure and its details (a value of several lines is one row per line).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Band {
    pub part: Part,
    pub title: String,
    pub figure: String,
    pub sub: String,
    pub measure: Option<Measure>,
    pub rows: Vec<(String, String)>,
}

/// "Ryzen 5 7600X" for "AMD Ryzen 5 7600X 6-Core Processor": the
/// processor's name without its maker, marks and trailing words.
pub(crate) fn short_cpu(name: &str) -> String {
    let mut n = name.replace("(R)", "").replace("(TM)", "").replace("(tm)", "");
    if let Some(at) = n.find(" CPU @") {
        n.truncate(at);
    }
    for tail in [" Processor", " with Radeon Graphics", " CPU"] {
        if let Some(stripped) = n.trim_end().strip_suffix(tail) {
            n = stripped.to_string();
        }
    }
    let mut words: Vec<&str> = n.split_whitespace().filter(|w| !matches!(*w, "AMD" | "Intel")).collect();
    // "6-Core", "8-Core" at the end.
    if words.last().is_some_and(|w| w.ends_with("-Core")) {
        words.pop();
    }
    words.join(" ")
}

/// "RTX 4070" for "NVIDIA GeForce RTX 4070": the card's name without its
/// maker's words.
pub(crate) fn short_gpu(name: &str) -> String {
    let n = name.replace("(R)", "").replace("(TM)", "");
    n.split_whitespace().filter(|w| !matches!(*w, "NVIDIA" | "GeForce" | "AMD" | "Intel" | "Corporation")).collect::<Vec<_>>().join(" ")
}

/// The card's sections as bands: each part's figure, the line under it and
/// its measure, from the fields and the snapshot.
pub(crate) fn bands(sections: &[Section], s: &Snapshot) -> Vec<Band> {
    let machine = s.machine.as_deref();
    let dot = " \u{b7} ";
    let joined = |parts: Vec<String>| parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(dot);
    sections
        .iter()
        .map(|sec| {
            let get = |k: &str| sec.fields.iter().find(|(f, _)| *f == k).map(|(_, v)| v.as_str()).unwrap_or_default();
            // The first line of a value, split at its first " · ".
            let head = |k: &str| {
                let line = get(k).lines().next().unwrap_or_default();
                match line.split_once(dot) {
                    Some((a, b)) => (a.to_string(), b.to_string()),
                    None => (line.to_string(), String::new()),
                }
            };
            let (part, figure, sub, measure) = match sec.title {
                "Processor" => {
                    let cores: usize = get("Cores").parse().unwrap_or(0);
                    let threads: usize = get("Logical processors").parse().unwrap_or(0);
                    let speed = if get("Base speed").is_empty() { get("Speed").to_string() } else { format!("base {}", get("Base speed")) };
                    let sub = joined(vec![
                        if cores > 0 { format!("{cores} cores") } else { String::new() },
                        if threads > 0 { format!("{threads} threads") } else { String::new() },
                        speed,
                    ]);
                    let measure = (cores > 0 && threads >= cores).then_some(Measure::Ticks { lit: cores, total: threads });
                    (Part::Processor, short_cpu(get("Processor")), sub, measure)
                }
                "Memory" => {
                    let (kind, speed) = head("Memory type");
                    let slots = machine.map(|m| (m.mem.used_slots, m.mem.slots)).filter(|(_, n)| *n > 0);
                    let sub = joined(vec![speed, slots.map(|(u, n)| format!("{u} of {n} slots used")).unwrap_or_default()]);
                    let figure = joined(vec![get("Installed memory").to_string(), kind]).replace(dot, " ");
                    (Part::Memory, figure, sub, slots.map(|(used, total)| Measure::Slots { used, total }))
                }
                "Graphics" => {
                    let (name, rest) = head("Graphics");
                    let more = get("Graphics").lines().count().saturating_sub(1);
                    let sub = joined(vec![rest, if more > 0 { format!("plus {more} more") } else { String::new() }]);
                    (Part::Graphics, short_gpu(&name), sub, None)
                }
                "Storage" => {
                    let disks = machine.map(|m| m.disks.as_slice()).unwrap_or_default();
                    let (total, free) = s.disks.iter().fold((0u64, 0u64), |(t, f), d| (t + d.total, f + d.free));
                    let size = if disks.is_empty() { total } else { disks.iter().map(|d| d.capacity).sum() };
                    // As many disks as the card lists (macOS lists its own).
                    let count = get("Disks").lines().count();
                    let noun = if count == 1 { "disk" } else { "disks" };
                    let sub = joined(vec![if count > 0 { format!("{count} {noun}") } else { String::new() }, if total > 0 { format!("{} free", fmt_bytes(free)) } else { String::new() }]);
                    let fill = (total > 0).then(|| Measure::Fill((total - free.min(total)) as f32 / total as f32));
                    (Part::Storage, if size > 0 { fmt_bytes(size) } else { String::new() }, sub, fill)
                }
                "Motherboard & firmware" => {
                    let board = board_name(get("Board"), get("Vendor"));
                    let figure = [get("Model"), board.as_str(), get("Vendor")].into_iter().find(|v| !v.is_empty()).unwrap_or_default().to_string();
                    let sub = joined(vec![if get("Model").is_empty() { get("Vendor").to_string() } else { String::new() }, get("BIOS").to_string()]);
                    (Part::Board, figure, sub, None)
                }
                "Operating system" => {
                    let desktop = match (get("Desktop"), get("Session")) {
                        ("", "") => String::new(),
                        (d, "") => d.to_string(),
                        ("", s) => s.to_string(),
                        (d, s) => format!("{d} on {s}"),
                    };
                    (Part::System, get("Operating system").to_string(), joined(vec![get("Kernel").to_string(), desktop]), None)
                }
                "Network" => {
                    let n = get("Network adapters");
                    let sub = match n {
                        "" => String::new(),
                        "1" => "1 adapter".into(),
                        n => format!("{n} adapters"),
                    };
                    (Part::Network, get("Local IP").to_string(), sub, None)
                }
                _ => (Part::Security, String::new(), String::new(), None),
            };
            // Each line of a value is a row of its own: "Samsung SSD 980 PRO
            // 2TB" left, "NVMe · 2.0 TB · system disk" right.
            let rows = sec
                .fields
                .iter()
                .flat_map(|(k, v)| {
                    let lines: Vec<&str> = v.lines().collect();
                    if lines.len() > 1 || matches!(*k, "Graphics" | "Disks") {
                        lines.into_iter().map(|l| l.split_once(dot).map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((l.to_string(), String::new()))).collect()
                    } else {
                        vec![(k.to_string(), v.clone())]
                    }
                })
                .collect();
            Band { part, title: sec.title.to_string(), figure, sub, measure, rows }
        })
        .collect()
}

/// A band's colour: the part's own, as on Performance's graphs.
fn part_colour(t: &theme::Theme, part: Part) -> Color32 {
    match part {
        Part::Processor => t.graphs.cpu,
        Part::Memory => t.graphs.memory,
        Part::Graphics => t.graphs.gpu,
        Part::Storage => t.graphs.disk,
        Part::Network => t.graphs.network,
        Part::System => t.primary,
        Part::Board => t.soft,
        Part::Security => t.green,
    }
}

/// The width of a band's figure column.
const FIGURE_W: f32 = 300.0;

/// One band: the figure column, then the details, then a rule unless `last`.
fn band(ui: &mut Ui, b: &Band, last: bool) {
    let t = theme::of_ui(ui);
    let colour = part_colour(&t, b.part);
    let wide = ui.available_width() >= 760.0;
    ui.add_space(16.0);
    let figure_column = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(RichText::new(&b.title).size(12.0).color(t.label));
        if !b.figure.is_empty() {
            let size = if b.figure.chars().count() > 18 { 22.0 } else { 30.0 };
            let ink = if t.mode == Mode::Dark { colour } else { t.text };
            ui.add(egui::Label::new(RichText::new(&b.figure).font(display_font(ui, size)).color(ink)).wrap());
        }
        if !b.sub.is_empty() {
            ui.add(egui::Label::new(RichText::new(&b.sub).size(13.0).color(t.soft)).wrap());
        }
        if let Some(m) = b.measure {
            ui.add_space(8.0);
            measure(ui, m, colour, FIGURE_W.min(ui.available_width()));
        }
    };
    if wide {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(FIGURE_W);
                figure_column(ui);
            });
            ui.add_space(32.0);
            ui.vertical(|ui| details(ui, &b.rows));
        });
    } else {
        ui.vertical(|ui| {
            figure_column(ui);
            ui.add_space(10.0);
            details(ui, &b.rows);
        });
    }
    ui.add_space(16.0);
    if !last {
        rule(ui, t.line);
    }
}

/// A measure under a figure, `width` wide.
fn measure(ui: &mut Ui, m: Measure, colour: Color32, width: f32) {
    match m {
        Measure::Fill(f) => {
            level_bar(ui, width, f, colour);
        }
        Measure::Ticks { lit, total } => cells(ui, width, 8.0, total, |p, r, i| {
            p.rect_filled(r, 2, if i < lit { colour } else { colour.gamma_multiply(0.3) });
        }),
        Measure::Slots { used, total } => cells(ui, width.min(total as f32 * 40.0), 14.0, total as usize, |p, r, i| {
            if i < used as usize {
                p.rect_filled(r, 2, colour);
            } else {
                // An empty slot: a dashed outline.
                let r = r.shrink(0.5);
                let stroke = Stroke::new(1.0, colour.gamma_multiply(0.5));
                for (a, b) in [(r.left_top(), r.right_top()), (r.right_top(), r.right_bottom()), (r.right_bottom(), r.left_bottom()), (r.left_bottom(), r.left_top())] {
                    p.extend(egui::Shape::dashed_line(&[a, b], stroke, 3.0, 2.0));
                }
            }
        }),
    }
}

/// `n` cells across `width`, `height` tall, 3 px apart, each drawn by `paint`.
fn cells(ui: &mut Ui, width: f32, height: f32, n: usize, paint: impl Fn(&egui::Painter, Rect, usize)) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    if n == 0 {
        return;
    }
    let gap = if n > 32 { 1.0 } else { 3.0 };
    let w = ((width - gap * (n - 1) as f32) / n as f32).max(1.0);
    let p = ui.painter();
    for i in 0..n {
        let x = rect.left() + i as f32 * (w + gap);
        paint(p, Rect::from_min_size(Pos2::new(x, rect.top()), vec2(w, height)), i);
    }
}

/// A band's details: label left, value right, a faint rule under each, in
/// two columns where there is room.
fn details(ui: &mut Ui, rows: &[(String, String)]) {
    let t = theme::of_ui(ui);
    let width = ui.available_width();
    let columns = if width >= 560.0 { 2 } else { 1 };
    let gap = 40.0;
    let col_w = (width - gap * (columns - 1) as f32) / columns as f32;
    for chunk in rows.chunks(columns) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (i, (k, v)) in chunk.iter().enumerate() {
                if i > 0 {
                    ui.add_space(gap);
                }
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 16.0;
                        ui.label(RichText::new(k).size(13.0).color(t.soft));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                            ui.add(egui::Label::new(RichText::new(v).size(13.0).color(t.text)).wrap());
                        });
                    });
                    ui.add_space(6.0);
                    rule(ui, t.line.gamma_multiply(0.6));
                    ui.add_space(6.0);
                });
            }
        });
    }
}

/// The value of the field `name`, empty when there is none.
fn field<'a>(fields: &'a [(&str, String)], name: &str) -> &'a str {
    fields.iter().find(|(k, _)| *k == name).map(|(_, v)| v.as_str()).unwrap_or_default()
}

/// What the PC is, under its name: its model, or else its maker and board,
/// and its system: "MacBook Air (Mac16,12) · macOS Tahoe", "ASUS TUF GAMING
/// B650-PLUS · CachyOS".
fn identity(fields: &[(&str, String)]) -> String {
    let model = match field(fields, "Model") {
        "" => [field(fields, "Vendor"), &board_name(field(fields, "Board"), field(fields, "Vendor"))].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "),
        model => model.to_string(),
    };
    [model.as_str(), field(fields, "Operating system")].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" \u{b7} ")
}

/// The board's own name, without its maker's company name in front:
/// "TUF GAMING B650-PLUS" for "ASUSTeK COMPUTER INC. TUF GAMING B650-PLUS"
/// made by "ASUS".
pub(crate) fn board_name(board: &str, vendor: &str) -> String {
    const COMPANY: [&str; 10] = ["COMPUTER", "INC.", "Inc.", "INC", "Co.,", "Ltd.", "LTD.", "Corporation", "Technology", "International"];
    let mut words = board.split_whitespace().peekable();
    let vendor = vendor.split_whitespace().next().unwrap_or_default().to_lowercase();
    if !vendor.is_empty() && words.peek().is_some_and(|w| w.to_lowercase().starts_with(&vendor)) {
        words.next();
        while words.peek().is_some_and(|w| COMPANY.contains(w)) {
            words.next();
        }
    }
    words.collect::<Vec<_>>().join(" ")
}

/// The card as text, for the clipboard: the name and what the PC is, then
/// each section's title and its fields, a value of several lines indented
/// under its first.
pub(crate) fn card_text(computer: &str, identity: &str, sections: &[Section]) -> String {
    let mut out = format!("{computer}\n{identity}\n");
    for s in sections {
        out.push_str(&format!("\n{}\n", s.title));
        for (k, v) in &s.fields {
            let lead = format!("  {k}: ");
            let indent = " ".repeat(lead.chars().count());
            for (i, line) in v.lines().enumerate() {
                out.push_str(if i == 0 { &lead } else { &indent });
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

/// The facts every system gives through the snapshot and the sensors' read
/// of the machine; a fact the system does not give is left out.
fn base_fields(s: &Snapshot, availability: crate::availability::Availability) -> Vec<(&'static str, String)> {
    let machine = s.machine.as_deref();
    let ghz = |mhz: u64| if mhz == 0 { String::new() } else { format!("{:.2} GHz", mhz as f64 / 1000.0) };
    let joined = |parts: Vec<String>, sep: &str| parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(sep);
    let dot = " \u{b7} ";
    let cache = machine.map(|m| joined([("L1", m.cpu.l1), ("L2", m.cpu.l2), ("L3", m.cpu.l3)].into_iter().filter(|(_, b)| *b > 0).map(|(n, b)| format!("{n} {}", fmt_bytes(b))).collect(), dot));
    let virtualization = machine.and_then(|m| m.cpu.virtualization).map(|on| if on { "Enabled" } else { "Disabled" }.to_string());
    let memory_type = machine.map(|m| joined(vec![m.mem.kind.unwrap_or_default().to_string(), m.mem.speed_mts.map(|v| format!("{v} MT/s")).unwrap_or_default()], dot));
    let slots = machine.filter(|m| m.mem.slots > 0).map(|m| format!("{} of {} used", m.mem.used_slots, m.mem.slots));
    let graphics = machine.map(|m| {
        let gpus = m.gpus.iter().map(|g| joined(vec![g.name.clone(), if g.dedicated > 0 { fmt_bytes(g.dedicated) } else { String::new() }, if g.driver.is_empty() { String::new() } else { format!("driver {}", g.driver) }], dot));
        gpus.collect::<Vec<_>>().join("\n")
    });
    // The physical disks when the sensors name them, else the mounted drives.
    let disks = match machine.filter(|m| !m.disks.is_empty()) {
        Some(m) => m.disks.iter().map(|d| joined(vec![d.model.clone(), d.bus.to_string(), fmt_bytes(d.capacity), if d.system { "system disk".into() } else { String::new() }], dot)).collect::<Vec<_>>(),
        None => s.disks.iter().map(|d| joined(vec![d.mount.clone(), d.fs.clone(), fmt_bytes(d.total)], dot)).collect(),
    }
    .join("\n");
    let fields = [
        ("Computer name", sysinfo::System::host_name()),
        ("Operating system", sysinfo::System::long_os_version()),
        ("Version", sysinfo::System::os_version()),
        ("Kernel", sysinfo::System::kernel_version()),
        ("Architecture", Some(sysinfo::System::cpu_arch())),
        ("Processor", Some(cpu_brand())),
        ("Cores", machine.map(|m| m.cpu.cores as usize).filter(|c| *c > 0).or_else(sysinfo::System::physical_core_count).map(|c| c.to_string())),
        ("Logical processors", Some(s.cpu_per_core.len().to_string())),
        ("Base speed", machine.map(|m| ghz(m.cpu.base_mhz as u64))),
        ("Speed", Some(speed(s.cpu_freq_mhz, availability))),
        ("Cache", cache),
        ("Virtualization", virtualization),
        ("Installed memory", Some(fmt_bytes(s.mem_total))),
        ("Memory type", memory_type),
        ("Slots", slots),
        (crate::system_info::SWAP_LABEL, Some(fmt_bytes(s.swap_total))),
        ("Graphics", graphics),
        ("Disks", Some(disks)),
        ("Local IP", Some(local_ip())),
        ("Network adapters", Some(s.net.len().to_string())),
        ("Up time", Some(fmt_uptime(s.uptime))),
    ];
    fields.into_iter().filter_map(|(k, v)| v.filter(|v| !v.is_empty()).map(|v| (k, v))).collect()
}

/// The processor's clock as System Info shows it; empty when the system
/// does not give it (no clocks, or a speed of 0).
fn speed(mhz: u64, availability: crate::availability::Availability) -> String {
    if mhz == 0 || !availability.is_available(crate::availability::SystemFacility::CpuClocks) {
        return String::new();
    }
    format!("{:.2} GHz", mhz as f64 / 1000.0)
}

/// A System Info section: its title and its fields.
pub(crate) struct Section<'a> {
    pub title: &'a str,
    pub fields: Vec<(&'a str, String)>,
}

/// Which card each System Info field sits in: the parts of the PC first,
/// then its system, its network and its security.
const SECTIONS: &[(&str, &[&str])] = &[
    ("Processor", &["Processor", "Architecture", "Cores", "Logical processors", "Base speed", "Speed", "Cache", "Virtualization"]),
    ("Memory", &["Installed memory", "Memory type", "Slots", crate::system_info::SWAP_LABEL]),
    ("Graphics", &["Graphics"]),
    ("Storage", &["Disks"]),
    ("Motherboard & firmware", &["Model", "Vendor", "Board", "BIOS"]),
    ("Operating system", &["Computer name", "Operating system", "Version", "Kernel", "Session", "Desktop", "Up time"]),
    ("Network", &["Local IP", "Network adapters"]),
    ("Security", &["System Integrity Protection", "Gatekeeper"]),
];

/// The page's fields in their cards; a card with no field is left out.
pub(crate) fn system_sections<'a>(fields: &[(&'a str, String)]) -> Vec<Section<'a>> {
    SECTIONS
        .iter()
        .map(|(title, keys)| Section {
            title,
            fields: keys.iter().filter_map(|k| fields.iter().find(|(f, _)| f == k).cloned()).collect(),
        })
        .filter(|s| !s.fields.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_page::testing::draw;
    use crate::sampler::{NetRow, Snapshot};
    use crate::settings::Settings;
    use crate::theme;

    fn snapshot() -> Snapshot {
        Snapshot {
            cpu_per_core: vec![0.0; 12],
            cpu_freq_mhz: 3_600,
            mem_total: 16 * 1024 * 1024 * 1024,
            swap_total: 4 * 1024 * 1024 * 1024,
            uptime: 90_061,
            net: vec![NetRow::default(), NetRow::default()],
            seq: 3,
            ..Default::default()
        }
    }

    /// The page with the snapshot's fields only: no facts of the machine
    /// the tests run on.
    fn snapshot_page() -> SystemInfoPage {
        SystemInfoPage::over(Vec::new())
    }

    #[test]
    fn it_draws_the_machine_facts_of_a_snapshot_without_the_app() {
        let drawn = draw(&mut snapshot_page(), &Settings::default(), &snapshot());
        let has = |t: &str| drawn.texts.iter().any(|s| s == t);
        for card in ["Operating system", "Processor", "Memory", "Network"] {
            assert!(has(card), "card {card}: {:?}", drawn.texts);
        }
        assert!(has("Logical processors") && has("12"), "{:?}", drawn.texts);
        assert!(has("Speed") && has("3.60 GHz"), "{:?}", drawn.texts);
        assert!(has("Installed memory") && has("16.0 GB"), "{:?}", drawn.texts);
        assert!(has("Network adapters") && has("2"), "{:?}", drawn.texts);
        assert!(has("Up time"), "{:?}", drawn.texts);
    }

    /// A machine as the sensors read it: one GPU, two disks, the memory's
    /// type and slots and the processor's caches.
    fn machine_snapshot() -> Snapshot {
        use crate::perfdata::{CpuInfo, DiskInfo, GpuInfo, MemInfo, StaticInfo};
        const GB: u64 = 1024 * 1024 * 1024;
        let machine = StaticInfo {
            cpu: CpuInfo { cores: 6, l1: 384 * 1024, l2: 6 * 1024 * 1024, l3: 32 * 1024 * 1024, base_mhz: 4_700, virtualization: Some(true), ..Default::default() },
            mem: MemInfo { speed_mts: Some(6_000), kind: Some("DDR5"), used_slots: 2, slots: 4, ..Default::default() },
            disks: vec![
                DiskInfo { model: "Samsung SSD 980 PRO 2TB".into(), bus: "NVMe", capacity: 2 * 1024 * GB, system: true, ..Default::default() },
                DiskInfo { model: "WDC WD40EZRZ".into(), bus: "SATA", capacity: 4 * 1024 * GB, ..Default::default() },
            ],
            gpus: vec![GpuInfo { name: "NVIDIA GeForce RTX 4070".into(), dedicated: 12 * GB, driver: "560.35".into(), ..Default::default() }],
            ..Default::default()
        };
        Snapshot { machine: Some(std::sync::Arc::new(machine)), ..snapshot() }
    }

    /// The page with a host name, a board and a system, and no other fact
    /// of the machine the tests run on.
    fn named_page() -> SystemInfoPage {
        SystemInfoPage::over(vec![
            ("Computer name", "workstation".into()),
            ("Operating system", "Ubuntu 24.04.1 LTS".into()),
            ("Vendor", "ASUS".into()),
            ("Board", "ASUSTeK COMPUTER INC. PRIME B450M-A".into()),
            ("Processor", "AMD Ryzen 5 7600X 6-Core Processor".into()),
        ])
    }

    #[test]
    fn the_card_gives_each_part_its_figures_not_counts() {
        let drawn = draw(&mut named_page(), &Settings::default(), &machine_snapshot());
        let has = |t: &str| drawn.texts.iter().any(|s| s == t);
        for t in [
            "workstation",
            "ASUS PRIME B450M-A \u{b7} Ubuntu 24.04.1 LTS",
            "Graphics",
            "RTX 4070",
            "NVIDIA GeForce RTX 4070",
            "12.0 GB \u{b7} driver 560.35",
            "Samsung SSD 980 PRO 2TB",
            "NVMe \u{b7} 2.0 TB \u{b7} system disk",
            "WDC WD40EZRZ",
            "SATA \u{b7} 4.0 TB",
            "Ryzen 5 7600X",
            "16.0 GB DDR5",
            "6000 MT/s \u{b7} 2 of 4 slots used",
            "2 of 4 used",
            "Base speed",
            "4.70 GHz",
            "L1 384 KB \u{b7} L2 6.0 MB \u{b7} L3 32.0 MB",
            "Virtualization",
            "Enabled",
            "Copy all",
        ] {
            assert!(has(t), "{t}: {:?}", drawn.texts);
        }
        assert!(!has("Drives"), "a count of drives says less than the drives: {:?}", drawn.texts);
    }

    #[test]
    fn each_part_has_its_figure_and_its_measure_drawn_to_its_true_count() {
        let snap = Snapshot { disks: vec![crate::sampler::DiskRow { total: 1000, free: 250, ..Default::default() }], ..machine_snapshot() };
        let mut fields = base_fields(&snap, crate::availability::Availability::everything());
        fields = merge_fields(fields, vec![("Processor", "AMD Ryzen 5 7600X 6-Core Processor".into()), ("Vendor", "ASUS".into()), ("Board", "ASUSTeK COMPUTER INC. PRIME B450M-A".into()), ("BIOS", "AMI 3801".into())]);
        let bands = bands(&system_sections(&fields), &snap);
        let of = |p: Part| bands.iter().find(|b| b.part == p).unwrap_or_else(|| panic!("{p:?} in {bands:?}"));
        let cpu = of(Part::Processor);
        assert_eq!((cpu.figure.as_str(), cpu.sub.as_str()), ("Ryzen 5 7600X", "6 cores \u{b7} 12 threads \u{b7} base 4.70 GHz"));
        assert_eq!(cpu.measure, Some(Measure::Ticks { lit: 6, total: 12 }), "a tick per logical processor, the cores bright");
        let mem = of(Part::Memory);
        assert_eq!((mem.figure.as_str(), mem.measure), ("16.0 GB DDR5", Some(Measure::Slots { used: 2, total: 4 })));
        let gpu = of(Part::Graphics);
        assert_eq!((gpu.figure.as_str(), gpu.sub.as_str()), ("RTX 4070", "12.0 GB \u{b7} driver 560.35"));
        let disk = of(Part::Storage);
        assert_eq!((disk.figure.as_str(), disk.sub.as_str(), disk.measure), ("6.0 TB", "2 disks \u{b7} 250 B free", Some(Measure::Fill(0.75))));
        assert!(disk.rows.contains(&("WDC WD40EZRZ".to_string(), "SATA \u{b7} 4.0 TB".to_string())), "one row per disk: {:?}", disk.rows);
        let board = of(Part::Board);
        assert_eq!((board.figure.as_str(), board.sub.as_str()), ("PRIME B450M-A", "ASUS \u{b7} AMI 3801"));
    }

    #[test]
    fn a_part_the_system_does_not_describe_has_no_measure() {
        let fields = base_fields(&snapshot(), crate::availability::Availability::everything());
        let bands = bands(&system_sections(&fields), &snapshot());
        let mem = bands.iter().find(|b| b.part == Part::Memory).expect("memory");
        assert_eq!(mem.measure, None, "no slots read, no empty slots drawn");
        assert!(!bands.iter().any(|b| b.part == Part::Graphics), "no GPU read, no Graphics band");
    }

    #[test]
    fn names_lose_their_makers_words_but_keep_the_model() {
        assert_eq!(short_cpu("AMD Ryzen 5 7600X 6-Core Processor"), "Ryzen 5 7600X");
        assert_eq!(short_cpu("Intel(R) Core(TM) i7-12700K"), "Core i7-12700K");
        assert_eq!(short_cpu("Intel(R) Core(TM) i5-8250U CPU @ 1.60GHz"), "Core i5-8250U");
        assert_eq!(short_cpu("Apple M4"), "Apple M4");
        assert_eq!(short_gpu("NVIDIA GeForce RTX 4070"), "RTX 4070");
        assert_eq!(short_gpu("AMD Radeon RX 7800 XT"), "Radeon RX 7800 XT");
        assert_eq!(board_name("ASUSTeK COMPUTER INC. TUF GAMING B650-PLUS", "ASUS"), "TUF GAMING B650-PLUS");
        assert_eq!(board_name("Micro-Star International Co., Ltd. MAG B550 TOMAHAWK", "MSI"), "Micro-Star International Co., Ltd. MAG B550 TOMAHAWK", "a maker name it cannot match stays");
        assert_eq!(board_name("PRIME B450M-A", "ASUS"), "PRIME B450M-A");
    }

    #[test]
    fn show_as_text_shows_what_copy_all_copies_and_hide_text_hides_it() {
        use crate::list_pages::testing::{click, texts, Env};
        let mut env = Env::new();
        env.snapshot = machine_snapshot();
        let ui = crate::test_ui::context(theme::Mode::Dark);
        let mut page = named_page();
        let is_card = |w: &String| w.starts_with("workstation\n") && w.contains("\nProcessor\n");
        assert!(!texts(&ui, &mut page, &env.ctx()).iter().any(is_card));
        click(&ui, &mut page, &env.ctx(), "Show as text");
        assert!(texts(&ui, &mut page, &env.ctx()).iter().any(is_card), "the card's text on the page");
        click(&ui, &mut page, &env.ctx(), "Hide text");
        assert!(!texts(&ui, &mut page, &env.ctx()).iter().any(is_card));
    }

    #[test]
    fn copy_all_puts_the_whole_card_on_the_clipboard_as_text() {
        use crate::list_pages::testing::{click, Env};
        let mut env = Env::new();
        env.snapshot = machine_snapshot();
        let ui = crate::test_ui::context(theme::Mode::Dark);
        let actions = click(&ui, &mut named_page(), &env.ctx(), "Copy all");
        let [Action::Copy(text)] = actions.as_slice() else { panic!("one copy: {actions:?}") };
        assert!(text.starts_with("workstation\nASUS PRIME B450M-A \u{b7} Ubuntu 24.04.1 LTS\n"), "{text}");
        for line in [
            "\nProcessor\n",
            "  Base speed: 4.70 GHz\n",
            "\nGraphics\n  Graphics: NVIDIA GeForce RTX 4070 \u{b7} 12.0 GB \u{b7} driver 560.35\n",
            "  Disks: Samsung SSD 980 PRO 2TB \u{b7} NVMe \u{b7} 2.0 TB \u{b7} system disk\n         WDC WD40EZRZ \u{b7} SATA \u{b7} 4.0 TB\n",
            "  Installed memory: 16.0 GB\n",
        ] {
            assert!(text.contains(line), "{line:?} in:\n{text}");
        }
    }

    #[test]
    fn it_asks_nothing_of_the_app() {
        assert!(draw(&mut snapshot_page(), &Settings::default(), &snapshot()).actions.is_empty());
    }

    #[test]
    fn system_info_keeps_every_field_in_one_card() {
        let keys = [
            "Computer name", "Operating system", "Version", "Kernel", "Architecture", "Processor", "Cores",
            "Logical processors", "Speed", "Base speed", "Cache", "Virtualization", "Installed memory", "Memory type", "Slots",
            crate::system_info::SWAP_LABEL, "Graphics", "Disks", "Local IP", "Network adapters", "Up time", "Vendor", "Board", "BIOS",
        ];
        let fields: Vec<(&str, String)> = keys.iter().map(|k| (*k, format!("value of {k}"))).collect();
        let sections = system_sections(&fields);
        let shown: Vec<(&str, String)> = sections.iter().flat_map(|s| s.fields.clone()).collect();
        assert_eq!(shown.len(), keys.len());
        for k in keys {
            assert_eq!(shown.iter().filter(|(f, v)| *f == k && *v == format!("value of {k}")).count(), 1, "{k}");
        }
        let titles: Vec<&str> = sections.iter().map(|s| s.title).collect();
        assert_eq!(titles, ["Processor", "Memory", "Graphics", "Storage", "Motherboard & firmware", "Operating system", "Network"]);
    }

    fn linux_page(tree: &str, env: &'static [(&'static str, &'static str)]) -> SystemInfoPage {
        let lookup = move |k: &str| env.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        let extra = crate::system_info::linux::LinuxFacts::read(&crate::fs_root::fixture(tree), &lookup).fields();
        SystemInfoPage::over(extra)
    }

    #[test]
    fn on_linux_the_page_shows_the_facts_read_through_the_root() {
        let mut page = linux_page("desktop", &[("XDG_SESSION_TYPE", "wayland"), ("XDG_CURRENT_DESKTOP", "GNOME")]);
        let drawn = draw(&mut page, &Settings::default(), &snapshot());
        let has = |t: &str| drawn.texts.iter().any(|s| s == t);
        for t in ["Board", "Ubuntu 24.04.1 LTS", "6.8.0-45-generic", "Wayland", "GNOME", "workstation", "1:01:01:01", "ASUS", "American Megatrends Inc. 3801"] {
            assert!(has(t), "{t}: {:?}", drawn.texts);
        }
        assert!(has("Logical processors"), "the snapshot's own fields stay");
    }

    #[test]
    fn on_linux_a_fact_the_system_does_not_expose_is_hidden() {
        let drawn = draw(&mut linux_page("arm-board", &[]), &Settings::default(), &snapshot());
        let has = |t: &str| drawn.texts.iter().any(|s| s == t);
        assert!(has("Raspberry Pi 4 Model B Rev 1.4"), "{:?}", drawn.texts);
        for t in ["Session", "Desktop", "Vendor", "BIOS"] {
            assert!(!has(t), "{t} must not be drawn: {:?}", drawn.texts);
        }
    }

    fn mac_page() -> SystemInfoPage {
        use crate::system_info::macos::{disk_line, parse_hardware, MacFacts, Security};
        use crate::system_info::macos::tests::{sysctl, NOW, PROFILE};
        let disks = vec![disk_line("APPLE SSD AP0512Z", "NVMe", 500_277_790_720)];
        let extra = MacFacts::read(&sysctl, NOW, parse_hardware(PROFILE), Security { sip: Some(true), gatekeeper: Some(true) }, disks).fields();
        SystemInfoPage::over(extra)
    }

    #[test]
    fn on_macos_the_page_shows_the_system_the_mac_its_disks_and_its_security() {
        let snap = Snapshot { cpu_freq_mhz: 0, ..snapshot() };
        let drawn = draw(&mut mac_page(), &Settings::default(), &snap);
        let has = |t: &str| drawn.texts.iter().any(|s| s == t);
        for t in [
            "macOS Tahoe", "26.6.1 (25G76)", "Darwin 25.6.0", "studio.local", "1:01:01:01", "MacBook Air (Mac16,12)", "Apple M4", "16 GB",
            "LPDDR5", "APPLE SSD AP0512Z", "NVMe \u{b7} 465.9 GB",
        ] {
            assert!(has(t), "{t}: {:?}", drawn.texts);
        }
        // The Security card is the last one; how far the test frame draws depends on
        // the system's fonts, so the card is checked in the sections, not on screen.
        let fields = mac_page().extra.unwrap();
        let security = system_sections(&fields).into_iter().find(|c| c.title == "Security").expect("a Security card");
        assert_eq!(security.fields, [("System Integrity Protection", "Enabled".to_string()), ("Gatekeeper", "Enabled".to_string())]);
        for t in ["Vendor", "BIOS", "Session", "Desktop", "\u{2014}"] {
            assert!(!has(t), "{t} must not be drawn: {:?}", drawn.texts);
        }
    }

    #[test]
    fn a_clock_speed_the_system_does_not_give_is_left_out_not_zero() {
        let drawn = draw(&mut mac_page(), &Settings::default(), &Snapshot { cpu_freq_mhz: 0, ..snapshot() });
        assert!(!drawn.texts.iter().any(|s| s == "Speed" || s == "0.00 GHz"), "{:?}", drawn.texts);
    }

    #[test]
    fn without_the_processor_clocks_the_speed_is_left_out() {
        use crate::availability::{Availability, SystemFacility};
        let without_clocks = Availability::everything_without(&[SystemFacility::CpuClocks]);
        let drawn = crate::core_page::testing::draw_as(&mut snapshot_page(), &Settings::default(), &snapshot(), without_clocks);
        assert!(!drawn.texts.iter().any(|s| s == "Speed" || s == "3.60 GHz"), "{:?}", drawn.texts);
        assert!(drawn.texts.iter().any(|s| s == "Cores"), "the rest stays: {:?}", drawn.texts);
    }

    #[test]
    fn extra_facts_replace_the_field_of_their_name_and_add_the_others() {
        let merged = merge_fields(vec![("Kernel", "old".into()), ("Cores", "4".into())], vec![("Kernel", "new".into()), ("Board", "b".into())]);
        assert_eq!(merged, [("Kernel", "new".to_string()), ("Cores", "4".to_string()), ("Board", "b".to_string())]);
    }
}
