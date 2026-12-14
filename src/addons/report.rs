//! The report itself: sections of (label, value) rows, each value tagged
//! with the kind of personal data it is, and the one pure builder that
//! turns the chosen sections into the text the preview shows, the
//! clipboard gets and the file holds (so the three cannot differ).

use serde::{Deserialize, Serialize};

/// A kind of personal data a value can be, removed by its redaction option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Personal {
    UserName,
    ComputerName,
    SerialNumber,
    MacAddress,
    IpAddress,
}

impl Personal {
    /// Every kind, in the order the options list them.
    pub const ALL: [Personal; 5] = [Personal::UserName, Personal::ComputerName, Personal::SerialNumber, Personal::MacAddress, Personal::IpAddress];

    /// The option's words ("User name"), in the active language: shown on
    /// the page only, never in the report.
    pub fn label(self) -> &'static str {
        crate::i18n::t(match self {
            Personal::UserName => "systemReport.personal.userName",
            Personal::ComputerName => "systemReport.personal.computerName",
            Personal::SerialNumber => "systemReport.personal.serialNumbers",
            Personal::MacAddress => "systemReport.personal.macAddresses",
            Personal::IpAddress => "systemReport.personal.ipAddresses",
        })
    }

    /// What the report shows in place of a removed value (English, as the
    /// whole report).
    fn removed(self) -> &'static str {
        match self {
            Personal::UserName => "[user name removed]",
            Personal::ComputerName => "[computer name removed]",
            Personal::SerialNumber => "[serial number removed]",
            Personal::MacAddress => "[MAC address removed]",
            Personal::IpAddress => "[IP address removed]",
        }
    }
}

/// One line of a section: a label and its value, tagged when the value is
/// personal data.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: String,
    pub value: String,
    pub personal: Option<Personal>,
}

impl Row {
    /// A row whose value is no personal data.
    pub fn plain(label: impl Into<String>, value: impl Into<String>) -> Self {
        Row { label: label.into(), value: value.into(), personal: None }
    }

    /// A row whose value is personal data of kind `personal`.
    pub fn personal(label: impl Into<String>, value: impl Into<String>, personal: Personal) -> Self {
        Row { label: label.into(), value: value.into(), personal: Some(personal) }
    }
}

/// A section of the report: its rows, or why it could not be read.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub title: String,
    pub rows: Vec<Row>,
    /// Why the section could not be read; its rows are then not shown.
    pub failure: Option<String>,
    /// One line saying what it holds, beside its choice ("216 apps with
    /// version and source"); empty when it says nothing more.
    pub about: String,
    /// What the report says when it has no rows ("No device has a problem.").
    pub empty: String,
}

/// What a section with no rows says, unless it says something better.
pub const NOTHING: &str = "Nothing to report.";

impl Section {
    pub fn new(title: impl Into<String>, rows: Vec<Row>) -> Self {
        Section { title: title.into(), rows, failure: None, about: String::new(), empty: NOTHING.into() }
    }

    /// A section that could not be read, saying why.
    pub fn failed(title: impl Into<String>, why: impl Into<String>) -> Self {
        Section { failure: Some(why.into()), ..Section::new(title, Vec::new()) }
    }

    /// With the line saying what it holds.
    pub fn about(mut self, about: impl Into<String>) -> Self {
        self.about = about.into();
        self
    }

    /// With what it says when it has no rows.
    pub fn empty(mut self, empty: impl Into<String>) -> Self {
        self.empty = empty.into();
        self
    }

    /// The line beside its choice: why it could not be read, else what it
    /// holds, else what it says when empty.
    pub fn summary(&self) -> &str {
        match &self.failure {
            Some(why) => why,
            None if !self.about.is_empty() => &self.about,
            None if self.rows.is_empty() => &self.empty,
            None => "",
        }
    }

    /// How many of its rows are personal data of kind `personal`.
    pub fn count(&self, personal: Personal) -> usize {
        if self.failure.is_some() {
            return 0;
        }
        self.rows.iter().filter(|r| r.personal == Some(personal)).count()
    }
}

/// Which kinds of personal data the report removes: all of them by
/// default (owner decision, 2026-12-08).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Redaction {
    pub user_name: bool,
    pub computer_name: bool,
    pub serial_number: bool,
    pub mac_address: bool,
    pub ip_address: bool,
}

impl Default for Redaction {
    fn default() -> Self {
        Redaction { user_name: true, computer_name: true, serial_number: true, mac_address: true, ip_address: true }
    }
}

impl Redaction {
    /// Whether values of kind `personal` are removed.
    pub fn removes(&self, personal: Personal) -> bool {
        *self.flag(personal)
    }

    /// The option of kind `personal`, to show and change it.
    pub fn flag_mut(&mut self, personal: Personal) -> &mut bool {
        match personal {
            Personal::UserName => &mut self.user_name,
            Personal::ComputerName => &mut self.computer_name,
            Personal::SerialNumber => &mut self.serial_number,
            Personal::MacAddress => &mut self.mac_address,
            Personal::IpAddress => &mut self.ip_address,
        }
    }

    fn flag(&self, personal: Personal) -> &bool {
        match personal {
            Personal::UserName => &self.user_name,
            Personal::ComputerName => &self.computer_name,
            Personal::SerialNumber => &self.serial_number,
            Personal::MacAddress => &self.mac_address,
            Personal::IpAddress => &self.ip_address,
        }
    }
}

/// A section the report cannot have now, and why ("The Drivers add-on is off.").
#[derive(Clone, Debug, PartialEq)]
pub struct Unavailable {
    /// The add-on that would give it, to turn it on.
    pub addon: &'static str,
    pub title: String,
    pub reason: String,
}

/// What the report is made of: the sections chosen, in order, the sections
/// not available, the redaction options, when it is made (local seconds)
/// and the app's version.
pub struct Input<'a> {
    pub sections: &'a [Section],
    pub unavailable: &'a [Unavailable],
    pub redaction: Redaction,
    pub made_at: i64,
    pub version: &'a str,
}

/// The report's text: a header saying when and by which version it was
/// made, each section with its rows (or why it could not be read), then
/// the sections that were not available.
pub fn build(input: &Input) -> String {
    let made = crate::platform::iso_text(input.made_at).replacen('T', " ", 1);
    let mut out = format!("System report\nMade {made} by Ultimate PC Manager {}\n", input.version);
    for section in input.sections {
        out.push_str(&format!("\n== {} ==\n", section.title));
        if let Some(why) = &section.failure {
            out.push_str(&format!("Could not be read: {why}\n"));
            continue;
        }
        if section.rows.is_empty() {
            out.push_str(&format!("{}\n", section.empty));
        }
        for row in &section.rows {
            let value = match row.personal {
                Some(kind) if input.redaction.removes(kind) => kind.removed().to_string(),
                _ => row.value.clone(),
            };
            // A value of several lines is indented under its label.
            let value = value.lines().collect::<Vec<_>>().join("\n    ");
            out.push_str(&format!("{}: {value}\n", row.label));
        }
    }
    if !input.unavailable.is_empty() {
        out.push_str("\n== Not available ==\n");
        for u in input.unavailable {
            out.push_str(&format!("{}: {}\n", u.title, u.reason));
        }
    }
    out
}

/// The Save dialog's dated name for a report made at `local_secs`:
/// `system-report_YYYYMMDD_HHMM.txt`.
pub fn file_name(local_secs: i64) -> String {
    let iso = crate::platform::iso_text(local_secs);
    let digits: String = iso.chars().filter(char::is_ascii_digit).collect();
    format!("system-report_{}_{}.txt", &digits[..8], &digits[8..12])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-08 14:32:05, local.
    const MADE_AT: i64 = 1_796_740_325;

    fn report(sections: &[Section], unavailable: &[Unavailable], redaction: Redaction) -> String {
        build(&Input { sections, unavailable, redaction, made_at: MADE_AT, version: "0.7.0" })
    }

    fn info() -> Section {
        Section::new(
            "System Info",
            vec![
                Row::personal("Computer name", "rachels-pc", Personal::ComputerName),
                Row::plain("Operating system", "Linux"),
                Row::personal("Local IP", "192.168.1.20", Personal::IpAddress),
                Row::personal("Serial", "SN-123", Personal::SerialNumber),
                Row::personal("Adapter", "aa:bb:cc:dd:ee:ff", Personal::MacAddress),
                Row::personal("User", "rachels", Personal::UserName),
            ],
        )
    }

    #[test]
    fn the_header_says_when_and_by_which_version() {
        let text = report(&[], &[], Redaction::default());
        assert_eq!(text, "System report\nMade 2026-12-08 14:32:05 by Ultimate PC Manager 0.7.0\n");
    }

    #[test]
    fn by_default_every_kind_of_personal_data_is_removed_and_the_rest_stays() {
        let text = report(&[info()], &[], Redaction::default());
        assert!(text.contains("Computer name: [computer name removed]\n"), "{text}");
        assert!(text.contains("Local IP: [IP address removed]\n"), "{text}");
        assert!(text.contains("Serial: [serial number removed]\n"), "{text}");
        assert!(text.contains("Adapter: [MAC address removed]\n"), "{text}");
        assert!(text.contains("User: [user name removed]\n"), "{text}");
        assert!(text.contains("Operating system: Linux\n"), "{text}");
        for secret in ["rachels", "192.168", "SN-123", "aa:bb"] {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
        }
    }

    #[test]
    fn each_option_removes_exactly_its_own_kind() {
        let values = [
            (Personal::UserName, "rachels"),
            (Personal::ComputerName, "rachels-pc"),
            (Personal::SerialNumber, "SN-123"),
            (Personal::MacAddress, "aa:bb:cc:dd:ee:ff"),
            (Personal::IpAddress, "192.168.1.20"),
        ];
        for kind in Personal::ALL {
            let mut only = Redaction { user_name: false, computer_name: false, serial_number: false, mac_address: false, ip_address: false };
            *only.flag_mut(kind) = true;
            let text = report(&[info()], &[], only);
            for (other, value) in values {
                let line = text.lines().find(|l| l.ends_with(value) || l.ends_with(other.removed())).unwrap_or_default().to_string();
                if other == kind {
                    assert!(line.ends_with(other.removed()), "{kind:?} on: {line}");
                } else {
                    // "rachels" is also the start of "rachels-pc": match the whole value.
                    assert!(text.lines().any(|l| l.ends_with(&format!(": {value}"))), "{kind:?} on keeps {other:?}: {text}");
                }
            }
        }
    }

    #[test]
    fn a_failed_section_says_why_and_the_others_still_appear() {
        let sections = [Section::failed("Drivers", "the driver list could not be read"), Section::new("Sensors", vec![Row::plain("CPU", "52 °C")])];
        let text = report(&sections, &[], Redaction::default());
        assert!(text.contains("== Drivers ==\nCould not be read: the driver list could not be read\n"), "{text}");
        assert!(text.contains("== Sensors ==\nCPU: 52 °C\n"), "{text}");
    }

    #[test]
    fn only_the_sections_given_appear_in_their_order_and_the_unavailable_ones_are_listed() {
        let sections = [Section::new("Sensors", vec![]), Section::new("System Info", vec![Row::plain("OS", "Linux")])];
        let unavailable = [Unavailable { addon: "installed-apps", title: "Installed apps".into(), reason: "The Installed Apps add-on is off.".into() }];
        let text = report(&sections, &unavailable, Redaction::default());
        let at = |s: &str| text.find(s).unwrap_or(usize::MAX);
        assert!(at("== Sensors ==") < at("== System Info ==") && at("== System Info ==") < at("== Not available =="), "{text}");
        assert!(text.contains("== Sensors ==\nNothing to report.\n"), "{text}");
        assert!(text.ends_with("== Not available ==\nInstalled apps: The Installed Apps add-on is off.\n"), "{text}");
        assert!(!text.contains("Drivers"), "an unchosen section is absent: {text}");
    }

    #[test]
    fn an_empty_section_says_its_own_words_and_its_summary_is_what_it_holds() {
        let none = Section::new("Drivers with problems", vec![]).empty("No device has a problem.");
        assert!(report(&[none.clone()], &[], Redaction::default()).contains("== Drivers with problems ==\nNo device has a problem.\n"));
        assert_eq!(none.summary(), "No device has a problem.");
        assert_eq!(Section::new("Apps", vec![Row::plain("A", "1")]).about("1 app").summary(), "1 app");
        assert_eq!(Section::failed("Apps", "Still reading").about("1 app").summary(), "Still reading");
    }

    #[test]
    fn a_section_counts_its_personal_values_of_each_kind() {
        assert_eq!(info().count(Personal::ComputerName), 1);
        assert_eq!(Section::new("Sensors", vec![Row::plain("CPU", "1")]).count(Personal::IpAddress), 0);
    }

    #[test]
    fn a_value_of_several_lines_is_indented_under_its_label() {
        let text = report(&[Section::new("System Info", vec![Row::plain("Disks", "Samsung 990\nWD Blue")])], &[], Redaction::default());
        assert!(text.contains("Disks: Samsung 990\n    WD Blue\n"), "{text}");
    }

    #[test]
    fn the_file_name_is_dated() {
        assert_eq!(file_name(MADE_AT), "system-report_20261208_1432.txt");
    }
}
