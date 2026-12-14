//! Numbers, percentages, dates and byte sizes written the way a language
//! writes them: English "1,234.5" and "12/13/2026", Italian "1.234,5" and
//! "13/12/2026". Pages call [`Format::active`] so a language change shows on
//! the next frame.

/// How a language writes figures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    decimal: char,
    group: char,
    day_first: bool,
}

/// English figures, for text that must not follow the language (logs, reports).
pub const ENGLISH: Format = Format { decimal: '.', group: ',', day_first: false };
const ITALIAN: Format = Format { decimal: ',', group: '.', day_first: true };

impl Format {
    /// The format of the catalog language `code`; English for a language
    /// without its own rules.
    pub fn of(code: &str) -> Format {
        match code {
            "it" => ITALIAN,
            _ => ENGLISH,
        }
    }

    /// The format of the active language ([`crate::i18n::language`]).
    pub fn active() -> Format {
        Format::of(crate::i18n::language())
    }

    /// `value` with `decimals` decimals and its thousands grouped:
    /// "43,020", "1,234,567.89" (English), "1.234.567,89" (Italian).
    pub fn number(self, value: f64, decimals: usize) -> String {
        let text = format!("{:.*}", decimals, value.abs());
        let (int, frac) = text.split_once('.').map_or((text.as_str(), None), |(i, f)| (i, Some(f)));
        let mut out = String::new();
        for (i, c) in int.chars().enumerate() {
            if i > 0 && (int.len() - i) % 3 == 0 {
                out.push(self.group);
            }
            out.push(c);
        }
        if let Some(f) = frac {
            out.push(self.decimal);
            out.push_str(f);
        }
        if value < 0.0 && out.chars().any(|c| c.is_ascii_digit() && c != '0') {
            out.insert(0, '-');
        }
        out
    }

    /// A percentage of 0..100 with `decimals` decimals: "12.5%", "12,5%".
    pub fn percent(self, value: f64, decimals: usize) -> String {
        format!("{}%", self.number(value, decimals))
    }

    /// A size in bytes, in binary units: "512 B", "440 KB", "3.0 MB",
    /// "1.5 TB" (Italian "3,0 MB").
    pub fn bytes(self, b: u64) -> String {
        let b = b as f64;
        let k = 1024f64;
        let (value, decimals, unit) = if b >= k.powi(4) {
            (b / k.powi(4), 1, "TB")
        } else if b >= k.powi(3) {
            (b / k.powi(3), 1, "GB")
        } else if b >= k.powi(2) {
            (b / k.powi(2), 1, "MB")
        } else if b >= k {
            (b / k, 0, "KB")
        } else {
            (b, 0, "B")
        };
        format!("{} {unit}", self.number(value, decimals))
    }

    /// A rate in bytes per second: "512 B/s", "3.0 MB/s" (Italian "3,0 MB/s").
    pub fn rate(self, bytes_per_sec: f64) -> String {
        format!("{}/s", self.bytes(bytes_per_sec.max(0.0) as u64))
    }

    /// A calendar date in the language's order: "12/13/2026" (month first),
    /// "13/12/2026" (day first).
    // No page shows a calendar date yet; the pages that do adopt it.
    #[allow(dead_code)]
    pub fn date(self, year: i32, month: u32, day: u32) -> String {
        if self.day_first {
            format!("{day:02}/{month:02}/{year}")
        } else {
            format!("{month:02}/{day:02}/{year}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_writes_a_decimal_point_and_groups_thousands_with_commas() {
        let en = Format::of("en");
        assert_eq!(en.number(1_234_567.891, 2), "1,234,567.89");
        assert_eq!(en.number(43_020.0, 0), "43,020");
        assert_eq!(en.number(-0.04, 1), "0.0");
        assert_eq!(en.number(-1_500.0, 0), "-1,500");
    }

    #[test]
    fn italian_writes_a_decimal_comma_and_groups_thousands_with_dots() {
        let it = Format::of("it");
        assert_eq!(it.number(1_234_567.891, 2), "1.234.567,89");
        assert_eq!(it.number(43_020.0, 0), "43.020");
        assert_eq!(it.number(3.74, 2), "3,74");
    }

    #[test]
    fn a_language_without_its_own_rules_writes_figures_as_english() {
        assert_eq!(Format::of("fr"), Format::of("en"));
    }

    #[test]
    fn percentages_follow_the_language() {
        assert_eq!(Format::of("en").percent(12.54, 1), "12.5%");
        assert_eq!(Format::of("it").percent(12.54, 1), "12,5%");
        assert_eq!(Format::of("it").percent(99.6, 0), "100%");
    }

    #[test]
    fn byte_sizes_follow_the_language() {
        let (en, it) = (Format::of("en"), Format::of("it"));
        assert_eq!(en.bytes(512), "512 B");
        assert_eq!(en.bytes(450_560), "440 KB");
        assert_eq!(en.bytes(3 * 1_048_576 + 104_858), "3.1 MB");
        assert_eq!(it.bytes(3 * 1_048_576 + 104_858), "3,1 MB");
        assert_eq!(it.bytes(1_649_267_441_664), "1,5 TB");
        assert_eq!(it.rate(3.0 * 1_048_576.0), "3,0 MB/s");
        assert_eq!(en.rate(-5.0), "0 B/s");
    }

    #[test]
    fn dates_follow_the_language_order() {
        assert_eq!(Format::of("en").date(2026, 12, 3), "12/03/2026");
        assert_eq!(Format::of("it").date(2026, 12, 3), "03/12/2026");
    }

    #[test]
    fn the_active_format_follows_the_language_choice() {
        assert_eq!(Format::active().number(1.5, 1), "1.5");
        crate::i18n::apply_choice("it");
        assert_eq!(Format::active().number(1.5, 1), "1,5");
        crate::i18n::apply_choice("");
        assert_eq!(Format::active().number(1.5, 1), "1.5");
    }
}
