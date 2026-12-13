//! System Info: the PC cut into layers. Under its name, model and system,
//! each part is one full-width band: on the left its figure at display size
//! with its measure drawn to its true count (a tick per logical processor, a
//! cell per memory slot), on the right its details in two ruled columns, a
//! bar of how full it is beside each disk. Copy all puts the whole card on the clipboard as text, for
//! asking for help; Show as text shows that text on the page.

use egui::{vec2, Color32, Pos2, Rect, RichText, Sense, Stroke, Ui};

use crate::locale_format::Format;
use crate::core_page::{CorePage, PageCtx};
use crate::platform::Action;
use crate::sampler::Snapshot;
use crate::theme;
use crate::widgets::parts;
use crate::i18n::{t as tr, tf, tn};
use crate::widgets::{cpu_brand, display_font, fmt_uptime, level_bar, local_ip};

mod draw;
#[cfg(test)]
mod tests;

use draw::band;

/// A field's or a section's name as drawn and copied. The facts keep their
/// English names (the system report and the bands find fields by them); the
/// words are the active language's. A name with no key is drawn as it is.
pub(crate) fn label(name: &str) -> &str {
    let key = match name {
        // Sections.
        "Processor" => "systemInfo.fields.processor",
        "Memory" => "systemInfo.sections.memory",
        "Graphics" => "systemInfo.fields.graphics",
        "Storage" => "systemInfo.sections.storage",
        "Motherboard & firmware" => "systemInfo.sections.board",
        "Network" => "systemInfo.sections.network",
        "Security" => "systemInfo.sections.security",
        // Fields ("Processor", "Graphics" and "Operating system" name a
        // section and a field alike).
        "Computer name" => "systemInfo.fields.computerName",
        "Operating system" => "systemInfo.fields.operatingSystem",
        "Version" => "systemInfo.fields.version",
        "Kernel" => "systemInfo.fields.kernel",
        "Architecture" => "systemInfo.fields.architecture",
        "Cores" => "systemInfo.fields.cores",
        "Logical processors" => "systemInfo.fields.logicalProcessors",
        "Max speed" => "systemInfo.fields.maxSpeed",
        "Base speed" => "systemInfo.fields.baseSpeed",
        "Speed" => "systemInfo.fields.speed",
        "Cache" => "systemInfo.fields.cache",
        "Virtualization" => "systemInfo.fields.virtualization",
        "Usable memory" => "systemInfo.fields.usableMemory",
        "Installed memory" => "systemInfo.fields.installedMemory",
        "Memory type" => "systemInfo.fields.memoryType",
        "Slots" => "systemInfo.fields.slots",
        "Swap" => "systemInfo.fields.swap",
        "Page file" => "systemInfo.fields.pageFile",
        "Disks" => "systemInfo.fields.disks",
        "Local IP" => "systemInfo.fields.localIp",
        "Network adapters" => "systemInfo.fields.networkAdapters",
        "Up time" => "systemInfo.fields.upTime",
        "Session" => "systemInfo.fields.session",
        "Desktop" => "systemInfo.fields.desktop",
        "Vendor" => "systemInfo.fields.vendor",
        "Board" => "systemInfo.fields.board",
        "BIOS maker" => "systemInfo.fields.biosMaker",
        "BIOS" => "systemInfo.fields.bios",
        "Model" => "systemInfo.fields.model",
        "System Integrity Protection" => "systemInfo.fields.sip",
        "Gatekeeper" => "systemInfo.fields.gatekeeper",
        _ => return name,
    };
    tr(key)
}

/// "Enabled" or "Disabled", for a feature that is on or off.
pub(crate) fn on_off(on: bool) -> String {
    tr(if on { "systemInfo.values.enabled" } else { "systemInfo.values.disabled" }).to_string()
}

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
        Some(tr("systemInfo.title"))
    }

    fn draw(&mut self, ui: &mut Ui, ctx: &PageCtx, actions: &mut Vec<Action>) {
        let fields = merge_fields(base_fields(ctx.snapshot, ctx.availability), self.extra.clone().unwrap_or_else(crate::system_info::fields));
        let sections = system_sections(&fields);
        let bands = bands(&sections, ctx.snapshot);
        let (computer, identity) = (field(&fields, "Computer name"), identity(&fields));
        let text = card_text(computer, &identity, &sections);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Room for the scroll bar, which floats over the right edge.
            egui::Frame::new().inner_margin(egui::Margin { right: 16, ..Default::default() }).show(ui, |ui| self.content(ui, &bands, computer, &identity, field(&fields, "Up time"), &text, actions));
        });
    }
}

impl SystemInfoPage {
    /// The header and the bands.
    #[allow(clippy::too_many_arguments)]
    fn content(&mut self, ui: &mut Ui, bands: &[Band], computer: &str, identity: &str, up: &str, text: &str, actions: &mut Vec<Action>) {
        let t = theme::of_ui(ui);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(computer).font(display_font(ui, 30.0)).color(t.text));
                let under = if up.is_empty() { identity.to_string() } else { tf("systemInfo.header.up", &[("identity", &identity), ("up", &up)]) };
                ui.label(RichText::new(under).size(14.0).color(t.soft));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if parts::primary_button(ui, tr("systemInfo.copyAll"), true).clicked() {
                    actions.push(Action::Copy(text.to_string()));
                }
                let toggle = tr(if self.show_text { "systemInfo.hideText" } else { "systemInfo.showText" });
                if parts::header_button(ui, toggle, true).clicked() {
                    self.show_text = !self.show_text;
                }
            });
        });
        ui.add_space(14.0);
        parts::rule(ui, t.line);
        if self.show_text {
            ui.add_space(14.0);
            egui::Frame::new().fill(t.well).corner_radius(8).inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(text).monospace().size(12.0).color(t.soft));
            });
        }
        for (i, b) in bands.iter().enumerate() {
            band(ui, b, i + 1 == bands.len());
        }
    }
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
    Security,
}

/// What a band's figure measures, drawn to its true count.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Measure {
    /// One tick per logical processor, the first `lit` (the cores) bright.
    Ticks { lit: usize, total: usize },
    /// One cell per memory slot, `used` of them filled, the others empty.
    Slots { used: u32, total: u32 },
}

/// One layer of the PC: its part, its figure and the line under it, its
/// measure and its details (a value of several lines is one row per line;
/// what the figure and the line under it say is not said again).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Band {
    pub part: Part,
    pub title: String,
    pub figure: String,
    pub sub: String,
    pub measure: Option<Measure>,
    pub rows: Vec<(String, String)>,
    /// Storage's disks, one full-width row each: its words and, when its
    /// partitions can be told among the mounted drives, how full it is.
    pub disks: Vec<(String, Option<f32>)>,
}

/// "2.0 TB" for a disk sold as 2 TB: sizes in powers of 1000, as on the box.
pub(crate) fn decimal_size(b: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB", "PB"];
    let (mut v, mut i) = (b as f64, 0);
    while v >= 1000.0 && i + 1 < units.len() {
        v /= 1000.0;
        i += 1;
    }
    match i {
        0 => format!("{b} B"),
        _ if v >= 100.0 => format!("{} {}", Format::active().number(v, 0), units[i]),
        _ => format!("{} {}", Format::active().number(v, 1), units[i]),
    }
}

/// How full the physical disk `d` is, from the mounted drives on it: all
/// but their free space is taken (partitions not mounted here, such as
/// another system's, count as taken). None when none of them is mounted.
pub(crate) fn disk_fill(d: &crate::perfdata::DiskInfo, drives: &[&crate::sampler::DiskRow]) -> Option<f32> {
    let on_disk = |v: &&&crate::sampler::DiskRow| {
        let by_name = !d.device.is_empty() && v.name.trim_start_matches("/dev/").starts_with(&d.device);
        let by_letter = v.mount.chars().next().is_some_and(|c| d.letters.contains(&c.to_ascii_uppercase()));
        by_name || by_letter
    };
    let mine: Vec<&&crate::sampler::DiskRow> = drives.iter().filter(on_disk).collect();
    if mine.is_empty() || d.capacity == 0 {
        return None;
    }
    let free: u64 = mine.iter().map(|v| v.free).sum();
    Some(d.capacity.saturating_sub(free) as f32 / d.capacity as f32)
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
/// its measure, from the fields and the snapshot. Network folds into the
/// system's band.
pub(crate) fn bands(sections: &[Section], s: &Snapshot) -> Vec<Band> {
    let machine = s.machine.as_deref();
    let dot = " \u{b7} ";
    let joined = |parts: Vec<String>| parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(dot);
    // Each mounted drive once (a file system mounted at several places is
    // one drive).
    let mut drives: Vec<&crate::sampler::DiskRow> = Vec::new();
    for d in &s.disks {
        if !drives.iter().any(|seen| seen.name == d.name && !d.name.is_empty()) {
            drives.push(d);
        }
    }
    let mut out: Vec<Band> = Vec::new();
    for sec in sections {
        let get = |k: &str| sec.fields.iter().find(|(f, _)| *f == k).map(|(_, v)| v.as_str()).unwrap_or_default();
        // The first line of a value, split at its first " · ".
        let head = |k: &str| {
            let line = get(k).lines().next().unwrap_or_default();
            match line.split_once(dot) {
                Some((a, b)) => (a.to_string(), b.to_string()),
                None => (line.to_string(), String::new()),
            }
        };
        // The fields the figure and the line under it already say.
        let (part, figure, sub, measure, said): (Part, String, String, Option<Measure>, &[&str]) = match sec.title {
            "Processor" => {
                let cores: usize = get("Cores").parse().unwrap_or(0);
                let threads: usize = get("Logical processors").parse().unwrap_or(0);
                let speed = match (get("Base speed"), get("Max speed")) {
                    ("", "") => get("Speed").to_string(),
                    ("", top) => tf("systemInfo.bands.upTo", &[("speed", &top)]),
                    (base, _) => tf("systemInfo.bands.base", &[("speed", &base)]),
                };
                let sub = joined(vec![
                    if cores > 0 { tf("systemInfo.bands.cores", &[("count", &cores)]) } else { String::new() },
                    if threads > 0 { tf("systemInfo.bands.threads", &[("count", &threads)]) } else { String::new() },
                    speed,
                ]);
                let measure = (cores > 0 && threads >= cores).then_some(Measure::Ticks { lit: cores, total: threads });
                (Part::Processor, short_cpu(get("Processor")), sub, measure, &["Cores", "Logical processors"])
            }
            "Memory" => {
                let (kind, speed) = head("Memory type");
                let slots = machine.map(|m| (m.mem.used_slots, m.mem.slots)).filter(|(_, n)| *n > 0);
                let installed = get("Installed memory");
                let size = if installed.is_empty() { get("Usable memory") } else { installed };
                let figure = joined(vec![size.to_string(), kind]).replace(dot, " ");
                let mut sub = joined(vec![speed, slots.map(|(u, n)| tf("systemInfo.bands.slotsUsed", &[("used", &u), ("total", &n)])).unwrap_or_default()]);
                if sub.is_empty() && installed.is_empty() {
                    // Nothing read of the modules: say what the figure is.
                    sub = tr("systemInfo.bands.usable").into();
                }
                let said: &[&str] = if installed.is_empty() { &["Usable memory", "Memory type", "Slots"] } else { &["Installed memory", "Memory type", "Slots"] };
                (Part::Memory, figure, sub, slots.map(|(used, total)| Measure::Slots { used, total }), said)
            }
            "Graphics" => {
                let (name, rest) = head("Graphics");
                let more = get("Graphics").lines().count().saturating_sub(1);
                let sub = joined(vec![rest, if more > 0 { tf("systemInfo.bands.more", &[("count", &more)]) } else { String::new() }]);
                (Part::Graphics, short_gpu(&name), sub, None, &[])
            }
            "Storage" => {
                let physical = machine.map(|m| m.disks.as_slice()).unwrap_or_default();
                let free: u64 = drives.iter().map(|d| d.free).sum();
                let size: u64 = if physical.is_empty() { drives.iter().map(|d| d.total).sum() } else { physical.iter().map(|d| d.capacity).sum() };
                let lines: Vec<&str> = get("Disks").lines().collect();
                let count = lines.len();
                let sub = joined(vec![
                    if count > 0 { tn("systemInfo.bands.disks", count as u64, &[]) } else { String::new() },
                    if free > 0 { tf("systemInfo.bands.free", &[("size", &decimal_size(free))]) } else { String::new() },
                ]);
                let fills: Vec<Option<f32>> = if physical.len() == count { physical.iter().map(|d| disk_fill(d, &drives)).collect() } else { vec![None; count] };
                let disks = lines.iter().zip(fills).map(|(l, f)| (l.to_string(), f)).collect();
                out.push(Band { part: Part::Storage, title: label(sec.title).to_string(), figure: if size > 0 { decimal_size(size) } else { String::new() }, sub, measure: None, rows: Vec::new(), disks });
                continue;
            }
            "Motherboard & firmware" => {
                let board = board_name(get("Board"), get("Vendor"));
                let figure = [get("Model"), board.as_str(), get("Vendor")].into_iter().find(|v| !v.is_empty()).unwrap_or_default().to_string();
                let sub = if figure == get("Vendor") { String::new() } else { get("Vendor").to_string() };
                let said: &[&str] = if get("Model").is_empty() { &["Board", "Vendor"] } else { &["Model", "Vendor"] };
                (Part::Board, figure, sub, None, said)
            }
            "Operating system" => {
                let desktop = match (get("Desktop"), get("Session")) {
                    ("", "") => String::new(),
                    (d, "") => d.to_string(),
                    ("", s) => s.to_string(),
                    (d, s) => tf("systemInfo.bands.desktopOn", &[("desktop", &d), ("session", &s)]),
                };
                (Part::System, get("Operating system").to_string(), joined(vec![get("Kernel").to_string(), desktop]), None, &["Operating system", "Kernel", "Desktop", "Session"])
            }
            "Network" => {
                // Its rows join the system's band, under its own.
                let rows: Vec<(String, String)> = sec.fields.iter().map(|(k, v)| (label(k).to_string(), v.clone())).collect();
                match out.iter_mut().find(|b| b.part == Part::System) {
                    Some(system) => system.rows.extend(rows),
                    None => out.push(Band { part: Part::System, title: label(sec.title).to_string(), figure: String::new(), sub: String::new(), measure: None, rows, disks: Vec::new() }),
                }
                continue;
            }
            _ => (Part::Security, String::new(), String::new(), None, &[]),
        };
        // Each line of a value is a row of its own: "NVIDIA GeForce RTX
        // 4080" left, "16.0 GB · driver 620.85.02" right.
        let rows = sec
            .fields
            .iter()
            .filter(|(k, _)| !said.contains(k))
            .flat_map(|(k, v)| {
                let lines: Vec<&str> = v.lines().collect();
                if lines.len() > 1 || *k == "Graphics" {
                    lines.into_iter().map(|l| l.split_once(dot).map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((l.to_string(), String::new()))).collect()
                } else {
                    vec![(label(k).to_string(), v.clone())]
                }
            })
            .collect();
        out.push(Band { part, title: label(sec.title).to_string(), figure, sub, measure, rows, disks: Vec::new() });
    }
    out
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
        out.push_str(&format!("\n{}\n", label(s.title)));
        for (k, v) in &s.fields {
            let lead = format!("  {}: ", label(k));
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

/// System Info's facts as its page shows them (the snapshot's and this
/// system's own, or `extra` in their place), for the system report.
pub(crate) fn facts(s: &Snapshot, availability: crate::availability::Availability, extra: Option<Vec<(&'static str, String)>>) -> Vec<(&'static str, String)> {
    merge_fields(base_fields(s, availability), extra.unwrap_or_else(crate::system_info::fields))
}

/// The facts every system gives through the snapshot and the sensors' read
/// of the machine; a fact the system does not give is left out.
fn base_fields(s: &Snapshot, availability: crate::availability::Availability) -> Vec<(&'static str, String)> {
    let machine = s.machine.as_deref();
    let ghz = |mhz: u64| if mhz == 0 { String::new() } else { format!("{} GHz", Format::active().number(mhz as f64 / 1000.0, 2)) };
    let joined = |parts: Vec<String>, sep: &str| parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(sep);
    let dot = " \u{b7} ";
    let cache = machine.map(|m| joined([("L1", m.cpu.l1), ("L2", m.cpu.l2), ("L3", m.cpu.l3)].into_iter().filter(|(_, b)| *b > 0).map(|(n, b)| format!("{n} {}", Format::active().bytes(b))).collect(), dot));
    let virtualization = machine.and_then(|m| m.cpu.virtualization).map(on_off);
    let memory_type = machine.map(|m| joined(vec![m.mem.kind.unwrap_or_default().to_string(), m.mem.speed_mts.map(|v| format!("{v} MT/s")).unwrap_or_default()], dot));
    let slots = machine.filter(|m| m.mem.slots > 0).map(|m| tf("systemInfo.values.slotsUsed", &[("used", &m.mem.used_slots), ("total", &m.mem.slots)]));
    let graphics = machine.map(|m| {
        let gpus = m.gpus.iter().map(|g| joined(vec![g.name.clone(), if g.dedicated > 0 { Format::active().bytes(g.dedicated) } else { String::new() }, if g.driver.is_empty() { String::new() } else { tf("systemInfo.values.driver", &[("version", &g.driver)]) }], dot));
        gpus.collect::<Vec<_>>().join("\n")
    });
    // The physical disks when the sensors name them, else the mounted drives.
    let disks = match machine.filter(|m| !m.disks.is_empty()) {
        Some(m) => m.disks.iter().map(|d| joined(vec![d.model.clone(), d.bus.to_string(), decimal_size(d.capacity), if d.system { tr("systemInfo.values.systemDisk").into() } else { String::new() }], dot)).collect::<Vec<_>>(),
        None => s.disks.iter().map(|d| joined(vec![d.mount.clone(), d.fs.clone(), decimal_size(d.total)], dot)).collect(),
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
        (if machine.is_some_and(|m| m.cpu.base_is_top) { "Max speed" } else { "Base speed" }, machine.map(|m| ghz(m.cpu.base_mhz as u64))),
        ("Speed", Some(speed(s.cpu_freq_mhz, availability))),
        ("Cache", cache),
        ("Virtualization", virtualization),
        ("Usable memory", Some(Format::active().bytes(s.mem_total))),
        ("Memory type", memory_type),
        ("Slots", slots),
        (crate::system_info::SWAP_LABEL, Some(Format::active().bytes(s.swap_total))),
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
    format!("{} GHz", Format::active().number(mhz as f64 / 1000.0, 2))
}

/// A System Info section: its title and its fields.
pub(crate) struct Section<'a> {
    pub title: &'a str,
    pub fields: Vec<(&'a str, String)>,
}

/// Which card each System Info field sits in: the parts of the PC first,
/// then its system, its network and its security.
const SECTIONS: &[(&str, &[&str])] = &[
    ("Processor", &["Processor", "Architecture", "Cores", "Logical processors", "Base speed", "Max speed", "Speed", "Cache", "Virtualization"]),
    ("Memory", &["Installed memory", "Usable memory", "Memory type", "Slots", crate::system_info::SWAP_LABEL]),
    ("Graphics", &["Graphics"]),
    ("Storage", &["Disks"]),
    ("Motherboard & firmware", &["Model", "Vendor", "Board", "BIOS maker", "BIOS"]),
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
