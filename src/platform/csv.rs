//! CSV helpers: how the app writes one field of an exported CSV file,
//! quoted when it needs to be, and with text a spreadsheet would run as a
//! formula neutralised.

/// A CSV field, quoted when it needs to be.
pub fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// A CSV text field: like [`csv_field`], but a cell starting with `=`, `+`,
/// `-` or `@` gets a leading single quote so a spreadsheet never runs it as a
/// formula. For text only; numbers keep [`csv_field`] so they are not mangled.
pub fn csv_text_field(s: &str) -> String {
    if s.starts_with(['=', '+', '-', '@']) {
        csv_field(&format!("'{s}"))
    } else {
        csv_field(s)
    }
}

#[cfg(test)]
mod csv_tests {
    use super::*;

    #[test]
    fn csv_quotes_commas() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        // Unchanged by the formula neutralisation: csv_field stays as it was.
        assert_eq!(csv_field("=1+1"), "=1+1");
        assert_eq!(csv_field("-5"), "-5");
    }

    #[test]
    fn csv_text_field_neutralises_formulas() {
        for s in ["=1+1", "+1", "-1", "@SUM(A1)"] {
            assert_eq!(csv_text_field(s), format!("'{s}"));
        }
        assert_eq!(csv_text_field("=a,b"), "\"'=a,b\"");
        assert_eq!(csv_text_field("plain"), "plain");
        assert_eq!(csv_text_field("a=b"), "a=b");
        assert_eq!(csv_text_field("a,b"), csv_field("a,b"));
        assert_eq!(csv_text_field(""), "");
    }
}
