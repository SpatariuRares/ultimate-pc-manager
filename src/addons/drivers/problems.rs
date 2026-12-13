//! Devices with a problem: which devices count as one, and what Windows'
//! Configuration Manager problem codes mean, in plain words, with a
//! suggested action.

use super::engine::DeviceDriver;

/// What the page can offer for a problem, when it has the matching action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Update or reinstall the driver (Windows Update's offer for the device).
    Driver,
    /// Restart the device.
    Restart,
    /// Enable the device.
    Enable,
}

impl Fix {
    /// The suggestion as the page words it.
    /// Its catalog key.
    pub fn text(self) -> &'static str {
        match self {
            Fix::Driver => "drivers.problems.fixDriver",
            Fix::Restart => "drivers.problems.fixRestart",
            Fix::Enable => "drivers.problems.fixEnable",
        }
    }
}

/// A problem code in plain words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Problem {
    pub code: u32,
    /// Its catalog key.
    pub explanation: &'static str,
    /// What to try; none when nothing the page does helps.
    pub fix: Option<Fix>,
}

/// The documented Configuration Manager problem codes (CM_PROB_*), each
/// with a short explanation and a suggestion.
const TABLE: &[(u32, &str, Option<Fix>)] = &[
    (1, "drivers.problems.code1", Some(Fix::Driver)),
    (3, "drivers.problems.code3", Some(Fix::Restart)),
    (10, "drivers.problems.code10", Some(Fix::Driver)),
    (12, "drivers.problems.code12", None),
    (14, "drivers.problems.code14", Some(Fix::Restart)),
    (16, "drivers.problems.code16", None),
    (18, "drivers.problems.code18", Some(Fix::Driver)),
    (19, "drivers.problems.code19", Some(Fix::Driver)),
    (21, "drivers.problems.code21", None),
    (22, "drivers.problems.code22", Some(Fix::Enable)),
    (24, "drivers.problems.code24", Some(Fix::Driver)),
    (28, "drivers.problems.code28", Some(Fix::Driver)),
    (29, "drivers.problems.code29", None),
    (31, "drivers.problems.code31", Some(Fix::Driver)),
    (32, "drivers.problems.code32", Some(Fix::Driver)),
    (33, "drivers.problems.code33", None),
    (34, "drivers.problems.code34", None),
    (35, "drivers.problems.code35", None),
    (36, "drivers.problems.code36", None),
    (37, "drivers.problems.code37", Some(Fix::Driver)),
    (38, "drivers.problems.code38", Some(Fix::Restart)),
    (39, "drivers.problems.code39", Some(Fix::Driver)),
    (40, "drivers.problems.code40", Some(Fix::Driver)),
    (41, "drivers.problems.code41", Some(Fix::Driver)),
    (42, "drivers.problems.code42", Some(Fix::Restart)),
    (43, "drivers.problems.code43", Some(Fix::Restart)),
    (44, "drivers.problems.code44", Some(Fix::Restart)),
    (45, "drivers.problems.code45", None),
    (46, "drivers.problems.code46", None),
    (47, "drivers.problems.code47", None),
    (48, "drivers.problems.code48", Some(Fix::Driver)),
    (49, "drivers.problems.code49", None),
    (50, "drivers.problems.code50", Some(Fix::Driver)),
    (51, "drivers.problems.code51", None),
    (52, "drivers.problems.code52", Some(Fix::Driver)),
    (53, "drivers.problems.code53", None),
    (54, "drivers.problems.code54", Some(Fix::Restart)),
];

/// What a problem code means. A code the table does not know still gets a
/// sentence naming it, and no suggestion.
pub fn explain(code: u32) -> Problem {
    match TABLE.iter().find(|(c, _, _)| *c == code) {
        Some(&(code, explanation, fix)) => Problem { code, explanation, fix },
        None => Problem { code, explanation: "drivers.problems.unknown", fix: None },
    }
}

/// A device has a problem when it is plugged in and the Configuration
/// Manager gave it a problem code. A disconnected device is not a problem.
pub fn is_problem(d: &DeviceDriver) -> bool {
    d.present && d.problem != 0
}

/// The system report's row: the code and what it means, in English (the
/// report stays English).
pub fn row_text(d: &DeviceDriver) -> String {
    let p = explain(d.problem);
    format!("Code {}: {}", p.code, crate::i18n::catalogs().t(crate::i18n::ENGLISH, p.explanation))
}

/// The page row's second line: the code and what it means.
pub fn shown_row_text(d: &DeviceDriver) -> String {
    let p = explain(d.problem);
    crate::i18n::tf("drivers.problems.code", &[("code", &p.code), ("explanation", &crate::i18n::t(p.explanation))])
}

/// The status band's sentence for `n` devices with a problem.
pub fn band_text(n: usize) -> String {
    crate::i18n::tn("drivers.problems.band", n as u64, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(problem: u32, present: bool) -> DeviceDriver {
        DeviceDriver { name: "Dev".into(), present, problem, ..Default::default() }
    }

    #[test]
    fn the_documented_codes_are_explained_in_plain_words() {
        assert_eq!(crate::i18n::t(explain(10).explanation), "The device cannot start.");
        assert_eq!(crate::i18n::t(explain(28).explanation), "No driver is installed.");
        assert_eq!(crate::i18n::t(explain(43).explanation), "Windows stopped the device because it reported problems.");
        assert_eq!(crate::i18n::t(explain(22).explanation), "The device is disabled.");
        // Every documented code, 1 to 54, is in the table or is one Windows never reports.
        for code in [1, 3, 10, 12, 14, 16, 18, 19, 21, 22, 24, 28, 29, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54] {
            assert!(TABLE.iter().any(|(c, _, _)| *c == code), "code {code} is explained");
        }
    }

    #[test]
    fn suggestions_name_the_action_to_try() {
        assert_eq!(explain(10).fix.map(Fix::text).map(crate::i18n::t), Some("Update or reinstall the driver"));
        assert_eq!(explain(28).fix, Some(Fix::Driver));
        assert_eq!(explain(43).fix.map(Fix::text).map(crate::i18n::t), Some("Restart the device"));
        assert_eq!(explain(22).fix.map(Fix::text).map(crate::i18n::t), Some("Enable the device"));
        assert_eq!(explain(12).fix, None, "nothing the page does frees resources");
    }

    #[test]
    fn an_unknown_code_is_still_named_and_suggests_nothing() {
        let p = explain(9999);
        assert_eq!((p.code, p.fix), (9999, None));
        assert_eq!(row_text(&device(9999, true)), "Code 9999: Windows reported a problem with this device.");
    }

    #[test]
    fn a_connected_device_with_a_code_is_a_problem_and_a_disconnected_one_is_not() {
        assert!(is_problem(&device(10, true)));
        assert!(!is_problem(&device(0, true)), "working");
        assert!(!is_problem(&device(45, false)), "not connected");
        assert!(!is_problem(&device(22, false)));
    }

    #[test]
    fn the_row_and_band_words() {
        assert_eq!(row_text(&device(10, true)), "Code 10: The device cannot start.");
        assert_eq!(band_text(1), "1 device has a problem");
        assert_eq!(band_text(3), "3 devices have a problem");
    }
}
