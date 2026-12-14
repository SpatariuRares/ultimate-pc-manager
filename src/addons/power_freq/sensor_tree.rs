//! The sensor tree: how it is shown (open rows, search) and its rows.

use super::*;

/// How the tree is shown: what the user opened or closed and searched,
/// plus the clock, interval and temperature unit of this frame.
#[derive(Clone, Debug, Default)]
pub struct View {
    /// When the tree is drawn; `None` = nothing is stale.
    pub now: Option<Instant>,
    /// The update interval; 0 (paused) = nothing is stale.
    pub interval_ms: u64,
    pub fahrenheit: bool,
    /// "Find": only sensors whose name holds this (any case).
    pub find: String,
    /// Keys of the closed rows (everything is open by default).
    pub collapsed: BTreeSet<String>,
    /// Leave out the readings without a value (and groups left empty).
    pub hide_unavailable: bool,
}

const ROOT: &str = "d:pc";

fn device_key(d: &Device) -> String {
    format!("d:{}", d.key)
}

fn group_key(d: &Device, g: Group) -> String {
    format!("g:{}/{}", d.key, g.name())
}

impl View {
    /// Opens a closed row, closes an open one.
    pub fn toggle(&mut self, key: &str) {
        if !self.collapsed.remove(key) {
            self.collapsed.insert(key.to_string());
        }
    }

    /// Opens every row ("Expand all").
    pub fn expand_all(&mut self) {
        self.collapsed.clear();
    }

    /// Closes This PC and every device and group of the frame.
    pub fn collapse_all(&mut self, frame: &Frame) {
        self.collapsed.insert(ROOT.into());
        for d in &frame.devices {
            self.collapsed.insert(device_key(&d.device));
            for g in &d.groups {
                self.collapsed.insert(group_key(&d.device, g.group));
            }
        }
    }

    fn is_open(&self, key: &str) -> bool {
        !self.collapsed.contains(key)
    }

    fn is_stale(&self, r: &Reading) -> bool {
        let limit = Duration::from_millis(self.interval_ms) * STALE_INTERVALS;
        self.interval_ms > 0 && self.now.is_some_and(|now| now.saturating_duration_since(r.at) > limit)
    }

    fn matches(&self, r: &Reading) -> bool {
        let found = self.find.is_empty() || r.name.to_lowercase().contains(&self.find.trim().to_lowercase());
        found && !(self.hide_unavailable && r.value.is_none())
    }

    /// The Value / Min / Avg / Max of a reading as shown.
    fn cells(&self, r: &Reading, stats: &Stats) -> (String, String, String, String, bool) {
        let stale = self.is_stale(r);
        let mut value = r.text_in(self.fahrenheit);
        if stale {
            value.push_str(&stale_suffix());
        }
        let (min, avg, max) = match (r.kind, stats.min_max(&r.id), stats.avg(&r.id)) {
            (Kind::Measure, Some((lo, hi)), Some(avg)) => (r.unit.format_in(lo, self.fahrenheit), r.unit.format_in(avg, self.fahrenheit), r.unit.format_in(hi, self.fahrenheit)),
            _ => (String::new(), String::new(), String::new()),
        };
        (value, min, avg, max, stale)
    }
}

/// What a stale value ends with (" (stale)").
pub(super) fn stale_suffix() -> String {
    format!(" {}", tr("powerFreq.tree.stale"))
}

/// The tree of a frame with the Min/Max seen so far and everything open;
/// `None` while waiting for the first frame.
#[cfg(test)]
pub fn tree(frame: Option<&Frame>, stats: &Stats) -> Option<Vec<Row>> {
    tree_view(frame, stats, &View::default())
}

/// The tree as `view` shows it; `None` while waiting for the first frame.
/// Devices other than This PC sit under a This PC row. A group row sums up
/// its first reading with a value (Clocks: Core Average). While "Find"
/// holds text, the matching sensors show through closed rows.
pub fn tree_view(frame: Option<&Frame>, stats: &Stats, view: &View) -> Option<Vec<Row>> {
    let frame = frame?;
    let finding = !view.find.trim().is_empty();
    let root_open = view.is_open(ROOT);
    let mut rows = vec![Row { kind: Some(DeviceKind::ThisPc), ..Row::heading(0, tr("powerFreq.tree.thisPc"), ROOT.into(), root_open) }];
    if !root_open && !finding {
        return Some(rows);
    }
    for d in &frame.devices {
        let mut device_rows = Vec::new();
        let this_pc = d.device.kind == DeviceKind::ThisPc;
        let depth = if this_pc { 0 } else { 1 };
        let dkey = device_key(&d.device);
        let device_open = this_pc || view.is_open(&dkey);
        let why_empty = if this_pc { None } else { nothing_to_read(d) };
        if (device_open || finding) && why_empty.is_none() {
            for g in &d.groups {
                let gkey = group_key(&d.device, g.group);
                let shown: Vec<&Reading> = g.readings.iter().filter(|r| view.matches(r)).collect();
                if (finding || view.hide_unavailable) && shown.is_empty() {
                    continue;
                }
                let mut heading = Row::heading(depth + 1, g.group.name(), gkey.clone(), view.is_open(&gkey));
                heading.group = Some(g.group);
                if let Some(first) = g.readings.iter().find(|r| r.value.is_some()).or(g.readings.first()) {
                    let (value, min, avg, max, stale) = view.cells(first, stats);
                    (heading.value, heading.min, heading.avg, heading.max, heading.stale, heading.unavailable) = (value, min, avg, max, stale, first.value.is_none());
                }
                device_rows.push(heading);
                if view.is_open(&gkey) || finding {
                    for r in shown {
                        let (value, min, avg, max, stale) = view.cells(r, stats);
                        device_rows.push(Row { depth: depth + 2, sensor: r.name.clone(), value, min, avg, max, unavailable: r.value.is_none(), key: String::new(), expanded: None, group: None, stale, id: r.id.clone(), kind: None, empty: false });
                    }
                }
            }
        }
        let nothing_shown = !d.groups.iter().flat_map(|g| &g.readings).any(|r| view.matches(r));
        if (finding && device_rows.is_empty()) || (view.hide_unavailable && nothing_shown) {
            continue;
        }
        if !this_pc {
            let mut heading = Row::heading(1, &d.device.name, dkey, device_open);
            heading.kind = Some(d.device.kind);
            if d.device.kind == DeviceKind::Gpu {
                heading.value = crate::sensors::gpu::summary(d);
            }
            if let Some(why) = why_empty {
                (heading.value, heading.unavailable, heading.empty) = (why, true, true);
            }
            rows.push(heading);
        }
        rows.extend(device_rows);
    }
    Some(rows)
}

/// Why a device has nothing to read ("No battery in this PC"), when none
/// of its readings has a value and they all say the same.
fn nothing_to_read(d: &DeviceNode) -> Option<String> {
    let mut all = d.groups.iter().flat_map(|g| &g.readings);
    let first = all.next()?;
    let why = first.text();
    (first.value.is_none() && all.all(|r| r.value.is_none() && r.text() == why)).then_some(why)
}

/// The drawn icon and colour of a group row (and the dots of its sensors).
pub(super) fn group_look(g: Group) -> (Glyph, Hue) {
    match g {
        Group::Temperatures => (Glyph::Thermometer, Hue::Orange),
        Group::Utilization => (Glyph::Gauge, Hue::Green),
        Group::Clocks => (Glyph::Clock, Hue::Red),
        Group::Limits => (Glyph::Sliders, Hue::Orange),
        Group::IdleStates => (Glyph::Gauge, Hue::Blue),
        Group::Speed => (Glyph::Trend, Hue::Blue),
        Group::Powers => (Glyph::Bolt, Hue::Yellow),
        Group::Voltages => (Glyph::Wave, Hue::Violet),
        Group::Levels => (Glyph::Sliders, Hue::Teal),
        Group::Smart => (Glyph::ShieldCheck, Hue::Green),
        Group::General => (Glyph::Info, Hue::Grey),
        Group::Fans => (Glyph::Fan, Hue::Teal),
    }
}

/// The drawn icon of a device row.
pub(super) fn device_glyph(k: DeviceKind) -> Glyph {
    match k {
        DeviceKind::ThisPc => Glyph::Monitor,
        DeviceKind::Cpu => Glyph::Chip,
        DeviceKind::Gpu => Glyph::GraphicsCard,
        DeviceKind::Npu => Glyph::Hexagon,
        DeviceKind::Motherboard => Glyph::Board,
        DeviceKind::Memory => Glyph::MemoryStick,
        DeviceKind::Disk => Glyph::Drive,
        DeviceKind::Battery => Glyph::Battery,
        DeviceKind::ThermalZone => Glyph::Thermometer,
    }
}
