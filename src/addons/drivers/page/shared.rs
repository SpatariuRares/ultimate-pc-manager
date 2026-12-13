//! Helpers the page's views share: fonts, sizes and dates, driver kinds, the
//! list notes, the filter rows and small panels.

use super::*;

pub(super) fn text(size: f32) -> FontId {
    FontId::proportional(size)
}

pub(super) fn fmt_size(b: u64) -> String {
    let mut v = b as f64;
    let mut unit = "B";
    for u in ["KB", "MB", "GB"] {
        if v < 1024.0 {
            break;
        }
        v /= 1024.0;
        unit = u;
    }
    let f = crate::locale_format::Format::active();
    if unit == "B" { format!("{} B", f.number(v, 0)) } else { format!("{} {unit}", f.number(v, 1)) }
}

/// Days since 1970-01-01 → (year, month, day).
pub(super) fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}

pub(super) fn today() -> (i64, u32, u32) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    civil((secs / 86_400) as i64)
}

/// Whole years between a "yyyy-mm-dd" date and `today`.
pub(super) fn years_between(s: &str, today: (i64, u32, u32)) -> Option<i64> {
    let (y, m, d) = parse_date(s)?;
    let (ty, tm, td) = today;
    Some(ty - y - if (tm, td) < (m, d) { 1 } else { 0 })
}

/// Windows' own drivers carry the placeholder date 2006-06-21; showing it
/// makes them look ancient, so the date reads "With Windows" (`words`):
/// what the date reads, where the system dates its own drivers so.
pub(super) fn shipped_with_system(d: &DeviceDriver, words: &PageWords) -> Option<&'static str> {
    words.shipped_with_system.filter(|_| !d.third_party() && parse_date(&d.date).is_some_and(|(y, _, _)| y <= 2006)).map(tr)
}

/// How old a third-party driver is, when it is at least `threshold` years
/// old on `today`: the page then says "check the maker".
pub(super) fn check_the_maker(d: &DeviceDriver, today: (i64, u32, u32), threshold: i64) -> Option<i64> {
    years_between(&d.date, today).filter(|y| d.third_party() && *y >= threshold)
}

/// The kind of device, in words people use, for grouping the list.
/// Its catalog key: translated where drawn.
pub(super) fn kind_of(class: &str) -> &'static str {
    match class.to_ascii_lowercase().as_str() {
        "display" => DISPLAY_KIND,
        "net" | "netservice" | "nettrans" | "netclient" => "drivers.kinds.network",
        "media" | "audioendpoint" | "audioprocessingobject" => "drivers.kinds.sound",
        "hidclass" | "keyboard" | "mouse" | "xnacomposite" | "xboxcomposite" => "drivers.kinds.input",
        "bluetooth" => "drivers.kinds.bluetooth",
        "camera" | "image" => "drivers.kinds.cameras",
        "printer" | "printqueue" | "wsdprintdevice" => "drivers.kinds.printers",
        "scsiadapter" | "hdc" | "diskdrive" | "volume" | "volumesnapshot" | "scmdisk" => "drivers.kinds.storage",
        "usb" | "usbdevice" => "drivers.kinds.usb",
        "system" | "processor" | "computer" | "firmware" => "drivers.kinds.system",
        "softwarecomponent" | "softwaredevice" => "drivers.kinds.software",
        "monitor" => "drivers.kinds.monitors",
        "securitydevices" | "smartcardreader" => "drivers.kinds.security",
        "ports" => "drivers.kinds.ports",
        _ => "drivers.kinds.other",
    }
}

/// The kind of the graphics cards.
pub(super) const DISPLAY_KIND: &str = "drivers.kinds.display";

pub(super) fn kind_rank(kind: &str) -> usize {
    [
        DISPLAY_KIND,
        "drivers.kinds.network",
        "drivers.kinds.sound",
        "drivers.kinds.input",
        "drivers.kinds.bluetooth",
        "drivers.kinds.cameras",
        "drivers.kinds.printers",
        "drivers.kinds.storage",
        "drivers.kinds.usb",
        "drivers.kinds.monitors",
        "drivers.kinds.ports",
        "drivers.kinds.security",
        "drivers.kinds.system",
        "drivers.kinds.software",
        "drivers.kinds.other",
    ]
    .iter()
    .position(|k| *k == kind)
    .unwrap_or(99)
}

/// What a driver list says in place of its rows when it has none to show.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum ListNote {
    /// The first read is still running.
    Reading,
    /// The read failed, for this reason.
    Failed(String),
    /// Windows reported no drivers at all.
    NothingReported,
    /// The scope or filter leaves nothing.
    FilteredOut,
    /// The search leaves nothing.
    NoMatch,
}

impl ListNote {
    /// The title and the detail line for `scope`.
    pub(super) fn texts(&self, scope: Scope) -> (String, Option<String>) {
        if scope == Scope::Store {
            return self.store_texts();
        }
        let kernel = scope == Scope::Kernel;
        let title = match self {
            ListNote::Reading if kernel => tr(WORDS.kernel_reading),
            ListNote::Reading => tr("drivers.notes.reading"),
            ListNote::Failed(reason) => return (tr("drivers.notes.failed").into(), Some(reason.clone())),
            ListNote::NothingReported => return (tr("drivers.notes.nothingReported").into(), Some(tr(WORDS.nothing_reported).into())),
            ListNote::FilteredOut if kernel => tr("drivers.notes.noMatchingDrivers"),
            ListNote::FilteredOut if scope == Scope::Problems => tr("drivers.notes.noProblem"),
            ListNote::FilteredOut => tr("drivers.notes.noDriversHere"),
            ListNote::NoMatch if kernel => tr(KERNEL_NO_MATCH),
            ListNote::NoMatch => tr("drivers.notes.noMatch"),
        };
        (title.into(), None)
    }
}

impl ListNote {
    /// The title and the detail line on the Driver store tab.
    pub(super) fn store_texts(&self) -> (String, Option<String>) {
        let title = match self {
            ListNote::Reading => tr("drivers.notes.storeReading"),
            ListNote::Failed(reason) => return (tr("drivers.notes.storeFailed").into(), Some(reason.clone())),
            ListNote::NothingReported => return (tr("drivers.notes.storeNothingReported").into(), Some(tr(WORDS.store_nothing_reported).into())),
            ListNote::FilteredOut => tr("drivers.notes.noPackagesHere"),
            ListNote::NoMatch => tr(STORE_NO_MATCH),
        };
        (title.into(), None)
    }
}

/// The empty-filter text on the Driver store tab.
pub(super) const STORE_NO_MATCH: &str = "drivers.notes.storeNoMatch";

/// The note a list shows while `shown` of the `total` drivers its read
/// returned are listed (`total` before scope, filter and search); `error`
/// is why that read failed.
pub(super) fn list_note(listing: bool, error: Option<&str>, total: usize, shown: usize, searching: bool) -> Option<ListNote> {
    Some(if shown > 0 {
        return None;
    } else if listing && total == 0 {
        ListNote::Reading
    } else if let Some(e) = error {
        ListNote::Failed(e.to_string())
    } else if total == 0 {
        ListNote::NothingReported
    } else if searching {
        ListNote::NoMatch
    } else {
        ListNote::FilteredOut
    })
}

/// Draws the note in place of a list's rows.
/// The filter hints of the two lists.
pub(super) const DEVICE_FILTER_HINT: &str = "drivers.hints.device";
pub(super) const KERNEL_FILTER_HINT: &str = "drivers.hints.kernel";

/// The filter hint of the Filter drivers tab.
pub(super) const FILTER_NAME_HINT: &str = "drivers.hints.filter";

/// How many filters a read found (the tab's count).
pub(super) fn filters_count(read: &FilterRead) -> usize {
    match read {
        FilterRead::Filters(list) => list.len(),
        _ => 0,
    }
}

/// The filters whose name contains the lowercase text `q` (empty: all).
pub(super) fn filter_rows<'a>(list: &'a [FilterDriver], q: &str) -> Vec<&'a FilterDriver> {
    list.iter().filter(|f| q.is_empty() || f.name.to_lowercase().contains(q)).collect()
}

/// What the Filter drivers tab says in place of its rows: the title and the
/// detail line; None when there are rows to show.
pub(super) fn filter_note(read: Option<&FilterRead>, shown: usize, searching: bool) -> Option<(String, Option<String>)> {
    match read {
        None => Some((tr("drivers.notes.filtersReading").into(), None)),
        Some(FilterRead::NeedsAdmin) => Some((tr(filters::NEEDS_ADMIN).into(), None)),
        Some(FilterRead::Failed(why)) => Some((tr("drivers.notes.filtersFailed").into(), Some(why.clone()))),
        Some(FilterRead::Filters(_)) if shown > 0 => None,
        Some(FilterRead::Filters(_)) if searching => Some((tr("drivers.notes.filtersNoMatch").into(), None)),
        Some(FilterRead::Filters(_)) => Some((tr("drivers.notes.noFilters").into(), None)),
    }
}

/// What the side panel says while nothing is selected, where there is no
/// update search (with one: `WORDS.updates.select_hint`).
pub(super) const DEVICE_EMPTY_NO_SEARCH: &str = "drivers.panel.selectDevice";
pub(super) const KERNEL_EMPTY: &str = "drivers.panel.selectKernel";

/// "N devices have a problem" with its "Show them" link, while no job runs;
/// true when the link was clicked.
pub(super) fn problem_count_line(ui: &mut Ui, problem_count: usize, idle: bool) -> bool {
    if problem_count == 0 || !idle {
        return false;
    }
    let th = theme::of_ui(ui);
    ui.horizontal(|ui| {
        ui.label(RichText::new(problems::band_text(problem_count)).strong().color(th.red));
        ui.link(tr("drivers.band.showThem")).clicked()
    })
    .inner
}

/// The last job's message (or the refusal of another one) and the
/// restart a driver change still needs.
pub(super) fn job_lines(ui: &mut Ui, told: Option<(&str, bool)>, reboot: bool) {
    let th = theme::of_ui(ui);
    if let Some((m, err)) = told {
        ui.label(RichText::new(m).size(12.5).color(if err { th.red } else { th.green }));
    }
    if reboot {
        ui.label(RichText::new(tr(WORDS.restart_to_finish)).size(12.5).strong().color(th.amber));
    }
}

pub(super) fn empty_panel(ui: &mut Ui, text: &str) {
    let th = theme::of_ui(ui);
    parts::SidePanel::new("drv-side").show(ui, Some(()), |ui, ()| {
        ui.add(egui::Label::new(RichText::new(text).color(th.label)).wrap());
    });
}

/// What "Open file location" does for `path`: File Explorer selects the
/// file, or the status bar says why it cannot.
pub(super) fn reveal(path: &str, exists: impl Fn(&std::path::Path) -> bool) -> Action {
    if path.trim().is_empty() {
        return Action::Say(tr("drivers.say.noPath").into());
    }
    let file = std::path::PathBuf::from(path);
    if exists(&file) {
        Action::ShowInExplorer(file)
    } else {
        Action::Say(tf("drivers.say.fileNotFound", &[("path", &path)]))
    }
}

pub(super) fn show_note(ui: &mut Ui, note: &ListNote, scope: Scope) {
    let th = theme::of_ui(ui);
    let (title, detail) = note.texts(scope);
    let red = matches!(note, ListNote::Failed(_));
    ui.label(RichText::new(title).color(if red { th.red } else { th.label }));
    if let Some(detail) = detail {
        ui.label(RichText::new(detail).size(12.0).color(th.faint));
    }
}

/// Graphics makers publish newer drivers on their own site first.
pub(super) fn maker_downloads(d: &DeviceDriver) -> Option<(&'static str, &'static str)> {
    if kind_of(&d.class) != DISPLAY_KIND {
        return None;
    }
    let p = d.provider.to_lowercase();
    if p.contains("nvidia") {
        Some(("NVIDIA", "https://www.nvidia.com/Download/index.aspx"))
    } else if p.contains("advanced micro") || p == "amd" {
        Some(("AMD", "https://www.amd.com/en/support/download/drivers.html"))
    } else if p.contains("intel") {
        Some(("Intel", "https://www.intel.com/content/www/us/en/download-center/home.html"))
    } else {
        None
    }
}
