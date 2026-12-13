//! The CSV export of the driver lists.

use super::*;

impl DriversPage {
    pub(super) fn export_drivers_csv(&mut self, devices: &[DeviceDriver], kernel: &[KernelDriver], updates: Option<&[DriverUpdate]>, signatures: &SignatureBook, update_column: bool) {
        let picked = self.context.pick_save_as(&crate::platform::CSV_FILE, "drivers.csv");
        let Some(path) = self.chosen(picked) else { return };
        let s = drivers_csv(devices, kernel, updates, signatures, update_column);
        match std::fs::write(&path, format!("\u{feff}{s}")) {
            Ok(()) => self.say(tf("drivers.say.saved", &[("path", &path)])),
            Err(e) => self.say(tf("drivers.say.notSaved", &[("error", &e)])),
        }
    }
}

/// The export's header line, in this system's words; the update column only
/// with `update_column` (the update search is offered).
pub fn csv_header(update_column: bool) -> String {
    let update_header = if update_column { format!("{},", english(WORDS.update_column)) } else { String::new() };
    format!("Kind,Name,Class/Type,Provider/Vendor,Version,Date,Status,INF/Service,{update_header}Instance ID/Path,Start type,Load index,Kernel memory (bytes),Load order group,Depends on,Signature,Problem code,Problem")
}

/// The CSV text of the export. Text cells are neutralised against spreadsheet
/// formulas; numbers (load index, kernel memory in bytes) stay plain.
/// The kernel-only columns (Start type to Depends on) are empty on device
/// rows; Signature and Problem carry both kinds' own values. The update
/// column is there only with `update_column` (the update search is offered).
pub(super) fn drivers_csv(devices: &[DeviceDriver], kernel: &[KernelDriver], updates: Option<&[DriverUpdate]>, signatures: &SignatureBook, update_column: bool) -> String {
    let mut s = format!("{}\n", csv_header(update_column));
    for d in devices {
        let u = updates.and_then(|u| u.iter().find(|x| x.device.as_deref() == Some(d.instance_id.as_str())));
        let up = match (updates, u) {
            (None, _) => "not checked".to_string(),
            (Some(_), Some(u)) if u.worth_installing() => format!("newer: {}", u.version),
            (Some(_), Some(u)) => format!("up to date (offers older {})", u.version),
            (Some(_), None) => "up to date".to_string(),
        };
        let f = ["Device", &d.name, &d.class, &d.provider, &d.version, &d.date, &d.status_in_english(), &d.inf, &up, &d.instance_id];
        let mut line: Vec<String> = f.iter().map(|x| csv_text_field(x)).collect();
        if !update_column {
            line.remove(8);
        }
        // The kernel-only columns are empty on a device row.
        line.extend(std::iter::repeat(String::new()).take(5));
        // A device with no driver INF has no signature to show.
        line.push(csv_text_field(&if d.inf.is_empty() { String::new() } else { crate::i18n::in_english(|| signature_text(device_signature(d, signatures))) }));
        let problem = problems::is_problem(d).then(|| problems::explain(d.problem));
        line.push(csv_field(&problem.map(|p| p.code.to_string()).unwrap_or_default()));
        line.push(csv_text_field(problem.map_or("", |p| english(p.explanation))));
        s.push_str(&line.join(","));
        s.push('\n');
    }
    for d in kernel {
        let depends: Vec<String> = d.depends_services.iter().cloned().chain(d.depends_groups.iter().map(|g| format!("group {g}"))).collect();
        let text = [
            "Kernel driver", &d.display, english(d.kind.key()), &d.vendor, &d.version, "", english(d.state_label()),
            &d.service, "", &d.path, english(d.start_type),
        ];
        let mut cells: Vec<String> = text.iter().map(|x| csv_text_field(x)).collect();
        if !update_column {
            cells.remove(8);
        }
        cells.push(csv_field(&d.load_index.map(|i| i.to_string()).unwrap_or_default()));
        cells.push(csv_field(&d.image_size.map(|i| i.to_string()).unwrap_or_default()));
        cells.push(csv_text_field(&d.group));
        cells.push(csv_text_field(&depends.join("; ")));
        cells.push(csv_text_field(&crate::i18n::in_english(|| signature_text(signatures.of(&d.path)))));
        // A driver service has no problem code.
        cells.extend([String::new(), String::new()]);
        s.push_str(&cells.join(","));
        s.push('\n');
    }
    s
}

/// Space Grotesk size for the version change: smaller when several are listed.
pub(super) fn n_font(n: usize) -> f32 {
    if n == 1 { 20.0 } else { 15.0 }
}
