//! The key audit: a port of the Obsidian plugin's i18n scripts
//! (`find-missing-i18n-keys`, `find-unused-i18n-keys`, `check-i18n-params`)
//! as tests over `src/`.
//!
//! The code names a key in one of these forms (string literals only; a key
//! held in a variable is followed through the literal that defines it):
//! - `tr("k")`, `t("k")`, `crate::i18n::t("k")`: plain text;
//! - `tf("k", &[("name", &v)])`: placeholders filled;
//! - `tn("k", n, &[..])`: plural, read from the `k_one` / `k_other` siblings;
//! - `catalogs().t(code, "k")` (and `.tf`, `.tn`): one language's catalog;
//! - any other dotted literal under a top-level group of `en.json`
//!   (`"settings.general.speeds.fast"` in a constant).
//!
//! Test-only code, comments and this file are not scanned.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::{placeholders, Catalogs, ENGLISH};
use crate::test_ui::{literal_end, non_test_code_keeping_lines};

/// The CLDR plural categories a plural key can end with.
const PLURAL_CATEGORIES: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

/// How the code names a key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    /// `t` / `tr`: the text as written.
    Text,
    /// `tf`: placeholders filled.
    Filled,
    /// `tn`: the plural forms of the key.
    Plural,
    /// A key-shaped literal outside a call (a constant).
    Literal,
}

/// A key the code names, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyUse {
    pub key: String,
    pub file: String,
    pub line: usize,
    pub form: Form,
    /// The placeholder names passed inline (`&[("name", ..)]`); `None` when
    /// they are not visible at the call (a variable, or no call).
    pub params: Option<Vec<String>>,
}

impl KeyUse {
    fn at(&self) -> String {
        format!("{}:{}", self.file, self.line)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tok<'a> {
    Str(&'a str),
    Ident(&'a str),
    Punct(u8),
}

/// The tokens of `src` with their line, comments dropped; raw strings and
/// character literals are skipped (a key is a plain string literal).
fn tokens(src: &str) -> Vec<(Tok<'_>, usize)> {
    let b = src.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let (mut out, mut i, mut line) = (Vec::new(), 0usize, 1usize);
    while i < b.len() {
        if let Some(end) = literal_end(b, i) {
            if b[i] == b'"' && end >= i + 2 {
                out.push((Tok::Str(&src[i + 1..end - 1]), line));
            }
            line += b[i..end].iter().filter(|c| **c == b'\n').count();
            i = end;
        } else if ident(b[i]) {
            let start = i;
            while i < b.len() && ident(b[i]) {
                i += 1;
            }
            out.push((Tok::Ident(&src[start..i]), line));
        } else {
            if b[i] == b'\n' {
                line += 1;
            } else if !b[i].is_ascii_whitespace() {
                out.push((Tok::Punct(b[i]), line));
            }
            i += 1;
        }
    }
    out
}

/// Whether `s` has the shape of a catalog key: words joined by dots.
fn key_shaped(s: &str) -> bool {
    !s.is_empty()
        && s.split('.').all(|part| part.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

/// The placeholder names of the `&[("name", ..), ..]` that starts at
/// `toks[at]`; `None` when the argument is anything else.
fn inline_params(toks: &[(Tok, usize)], at: usize) -> Option<Vec<String>> {
    if toks.get(at).map(|t| t.0) != Some(Tok::Punct(b'&')) || toks.get(at + 1).map(|t| t.0) != Some(Tok::Punct(b'[')) {
        return None;
    }
    let (mut names, mut depth) = (Vec::new(), 0usize);
    for (j, (tok, _)) in toks.iter().enumerate().skip(at + 2) {
        match tok {
            Tok::Punct(b'(' | b'[' | b'{') => {
                if depth == 0 && *tok == Tok::Punct(b'(') {
                    if let (Some((Tok::Str(name), _)), Some((Tok::Punct(b','), _))) = (toks.get(j + 1), toks.get(j + 2)) {
                        names.push((*name).to_owned());
                    }
                }
                depth += 1;
            }
            Tok::Punct(b')' | b']' | b'}') => {
                if depth == 0 {
                    return Some(names);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

/// The index just past the first `,` at the top level of the call whose
/// arguments start at `toks[at]`; `None` when the call closes first.
fn after_first_argument(toks: &[(Tok, usize)], at: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (j, (tok, _)) in toks.iter().enumerate().skip(at) {
        match tok {
            Tok::Punct(b'(' | b'[' | b'{') => depth += 1,
            Tok::Punct(b')' | b']' | b'}') if depth == 0 => return None,
            Tok::Punct(b')' | b']' | b'}') => depth -= 1,
            Tok::Punct(b',') if depth == 0 => return Some(j + 1),
            _ => {}
        }
    }
    None
}

/// Every key `src` (the file `file`) names, in order. `groups` are the
/// top-level groups of `en.json`, which a dotted literal outside a call must
/// start with to count as a key.
pub fn key_uses(file: &str, src: &str, groups: &BTreeSet<String>) -> Vec<KeyUse> {
    let code = non_test_code_keeping_lines(&src.replace("\r\n", "\n"));
    let toks = tokens(&code);
    let mut uses = Vec::new();
    let mut in_call = BTreeSet::new();
    for (i, (tok, _)) in toks.iter().enumerate() {
        let Tok::Ident(name) = tok else { continue };
        let form = match *name {
            "t" | "tr" => Form::Text,
            "tf" => Form::Filled,
            "tn" => Form::Plural,
            _ => continue,
        };
        if toks.get(i + 1).map(|t| t.0) != Some(Tok::Punct(b'(')) {
            continue;
        }
        let before = i.checked_sub(1).map(|j| toks[j].0);
        if before == Some(Tok::Ident("fn")) {
            continue;
        }
        let method = before == Some(Tok::Punct(b'.'));
        let at = if method { after_first_argument(&toks, i + 2) } else { Some(i + 2) };
        let Some(at) = at else { continue };
        let Some((Tok::Str(key), line)) = toks.get(at) else { continue };
        if !key_shaped(key) || (method && !key.contains('.')) {
            continue;
        }
        let params = match form {
            Form::Text => Some(Vec::new()),
            Form::Filled => (toks.get(at + 1).map(|t| t.0) == Some(Tok::Punct(b','))).then(|| inline_params(&toks, at + 2)).flatten(),
            _ => after_first_argument(&toks, at + 2).and_then(|p| inline_params(&toks, p)),
        };
        in_call.insert(at);
        uses.push(KeyUse { key: (*key).to_owned(), file: file.to_owned(), line: *line, form, params });
    }
    for (i, (tok, line)) in toks.iter().enumerate() {
        let Tok::Str(s) = tok else { continue };
        let group = s.split('.').next().unwrap_or("");
        if !in_call.contains(&i) && s.contains('.') && key_shaped(s) && groups.contains(group) {
            uses.push(KeyUse { key: (*s).to_owned(), file: file.to_owned(), line: *line, form: Form::Literal, params: None });
        }
    }
    uses.sort_by_key(|u| u.line);
    uses
}

/// What the audit finds.
#[derive(Debug, Default)]
pub struct Report {
    /// Keys the code names that `en.json` does not have.
    pub missing_from_english: Vec<KeyUse>,
    /// Calls whose placeholders do not match the English text.
    pub placeholder_issues: Vec<String>,
    /// Per language (English excluded): the English keys it does not translate.
    pub untranslated: BTreeMap<String, Vec<String>>,
    /// Per language: its keys that no code uses.
    pub unused: BTreeMap<String, Vec<String>>,
}

/// `key` without its plural suffix (`rows_one` -> `rows`), when it has one.
fn plural_base(key: &str) -> Option<&str> {
    PLURAL_CATEGORIES.iter().find_map(|c| key.strip_suffix(c)?.strip_suffix('_'))
}

/// Audits `files` (`(path, source)`) against `catalogs`.
pub fn audit(catalogs: &Catalogs, files: &[(String, String)]) -> Report {
    let english: HashMap<&str, &str> = catalogs.entries(ENGLISH).into_iter().collect();
    let groups: BTreeSet<String> = english.keys().filter(|k| k.contains('.')).filter_map(|k| k.split('.').next()).map(str::to_owned).collect();
    let uses: Vec<KeyUse> = files.iter().flat_map(|(file, src)| key_uses(file, src, &groups)).collect();
    let plural_forms = |key: &str| -> Vec<&str> { PLURAL_CATEGORIES.iter().filter_map(|c| english.get(format!("{key}_{c}").as_str()).copied()).collect() };
    let mut report = Report::default();
    for u in &uses {
        let expected: BTreeSet<String> = match u.form {
            Form::Plural => {
                let forms = plural_forms(&u.key);
                if !english.contains_key(format!("{}_other", u.key).as_str()) {
                    report.missing_from_english.push(u.clone());
                    continue;
                }
                forms.iter().flat_map(|t| placeholders(t)).filter(|p| p != "count").collect()
            }
            _ => {
                // A constant may hold the base of a plural key, for `tn`.
                if u.form == Form::Literal && english.contains_key(format!("{}_other", u.key).as_str()) {
                    continue;
                }
                let Some(text) = english.get(u.key.as_str()) else {
                    // A one-dot literal outside a call is likely a file name
                    // (`"settings.json"`), not a key.
                    if u.form != Form::Literal || u.key.matches('.').count() >= 2 {
                        report.missing_from_english.push(u.clone());
                    }
                    continue;
                };
                placeholders(text).into_iter().collect()
            }
        };
        let Some(passed) = &u.params else { continue };
        let passed: BTreeSet<String> = passed.iter().filter(|p| !(u.form == Form::Plural && *p == "count")).cloned().collect();
        let call = match u.form {
            Form::Text => "tr",
            Form::Filled => "tf",
            _ => "tn",
        };
        let missing: Vec<&String> = expected.difference(&passed).collect();
        let extra: Vec<&String> = passed.difference(&expected).collect();
        if !missing.is_empty() {
            report.placeholder_issues.push(format!("{}: {call}(\"{}\") leaves {missing:?} unfilled", u.at(), u.key));
        }
        if !extra.is_empty() {
            report.placeholder_issues.push(format!("{}: {call}(\"{}\") passes {extra:?}, which the English text does not have", u.at(), u.key));
        }
    }
    let used: BTreeSet<&str> = uses.iter().map(|u| u.key.as_str()).collect();
    let is_used = |key: &str| used.contains(key) || plural_base(key).is_some_and(|b| used.contains(b));
    for code in catalogs.codes() {
        let own = catalogs.entries(code);
        report.unused.insert(code.to_owned(), own.iter().map(|(k, _)| *k).filter(|k| !is_used(k)).map(str::to_owned).collect());
        if code != ENGLISH {
            let mut missing: Vec<String> = english.keys().filter(|k| !catalogs.has_key(code, k)).map(|k| (*k).to_owned()).collect();
            missing.sort();
            report.untranslated.insert(code.to_owned(), missing);
        }
    }
    report
}

impl Report {
    /// What fails the build: keys missing from English, wrong placeholders,
    /// and English keys no code uses.
    pub fn failures(&self) -> Vec<String> {
        let mut out: Vec<String> = self.missing_from_english.iter().map(|u| match u.form {
            Form::Plural => format!("{}: uses \"{}\", but en.json has no \"{}_other\"", u.at(), u.key, u.key),
            _ => format!("{}: uses \"{}\", which en.json does not have", u.at(), u.key),
        }).collect();
        out.extend(self.placeholder_issues.iter().cloned());
        out.extend(self.unused.get(ENGLISH).into_iter().flatten().map(|k| format!("en.json has \"{k}\", which no code uses")));
        out
    }

    /// The translators' list: per language, the keys missing compared with
    /// English and the keys no code uses.
    pub fn summary(&self) -> String {
        let mut out = String::new();
        let list = |out: &mut String, title: String, keys: &[String]| {
            out.push_str(&format!("{title}: {}\n", keys.len()));
            for k in keys {
                out.push_str(&format!("  - {k}\n"));
            }
        };
        for (code, keys) in &self.untranslated {
            list(&mut out, format!("{code}.json: keys missing compared with en.json"), keys);
        }
        for (code, keys) in &self.unused {
            list(&mut out, format!("{code}.json: keys no code uses"), keys);
        }
        out
    }
}

/// Every `.rs` file under `src/` but this one, `(path from the crate root
/// with `/`, source)`.
fn crate_sources() -> Vec<(String, String)> {
    fn walk(dir: &std::path::Path, root: &std::path::Path, out: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir).expect("read src/").filter_map(Result::ok).map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(&path, root, out);
            } else if path.extension().is_some_and(|x| x == "rs") {
                let rel = path.strip_prefix(root).unwrap_or(&path).components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
                if rel != "src/i18n/audit.rs" {
                    out.push((rel, std::fs::read_to_string(&path).expect("read a source file")));
                }
            }
        }
    }
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut out = Vec::new();
    walk(&root.join("src"), &root, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn groups() -> BTreeSet<String> {
        ["settings", "language"].iter().map(|s| (*s).to_owned()).collect()
    }

    fn keys(uses: &[KeyUse]) -> Vec<(&str, usize, Form)> {
        uses.iter().map(|u| (u.key.as_str(), u.line, u.form)).collect()
    }

    #[test]
    fn the_scan_finds_every_call_form_with_its_line() {
        let src = "fn a() {\n    ui.label(tr(\"settings.title\"));\n    crate::i18n::t(\"settings.search\");\n    tf(\"settings.noMatch\", &[(\"query\", &q)]);\n    \
                   tn(\"processes.count\", n as u64, &[(\"folder\", &f)]);\n    catalogs().t(code, \"language.name\");\n}\n";
        let uses = key_uses("src/a.rs", src, &groups());
        assert_eq!(
            keys(&uses),
            vec![
                ("settings.title", 2, Form::Text),
                ("settings.search", 3, Form::Text),
                ("settings.noMatch", 4, Form::Filled),
                ("processes.count", 5, Form::Plural),
                ("language.name", 6, Form::Text),
            ]
        );
        assert_eq!(uses[2].params, Some(vec!["query".to_owned()]));
        assert_eq!(uses[3].params, Some(vec!["folder".to_owned()]));
    }

    #[test]
    fn a_key_in_a_constant_counts_when_it_starts_with_a_catalog_group() {
        let src = "const SPEEDS: [(&str, u64); 2] = [(\"settings.general.speeds.fast\", 250), (\"com.apple.helper\", 1)];\nconst F: &str = \"config.json\";\n";
        assert_eq!(keys(&key_uses("src/s.rs", src, &groups())), vec![("settings.general.speeds.fast", 1, Form::Literal)]);
    }

    #[test]
    fn comments_test_code_definitions_and_dynamic_keys_are_not_uses() {
        let src = "// tr(\"settings.ghost\")\n/* tf(\"settings.ghost2\", &[]) */\npub fn t(key: &str) -> &str { key }\nfn b() { tr(key); tr(s.0); }\n\
                   #[cfg(test)]\nmod tests { fn x() { tr(\"settings.testOnly\"); c.t(\"en\", \"greet.plain\"); } }\nfn c() { tr(\"settings.after\"); }\n";
        assert_eq!(keys(&key_uses("src/b.rs", src, &groups())), vec![("settings.after", 7, Form::Text)]);
    }

    #[test]
    fn windows_line_endings_give_the_same_lines() {
        let src = "fn a() {\r\n    // note\r\n    tr(\"settings.title\");\r\n}\r\n";
        assert_eq!(keys(&key_uses("src/a.rs", src, &groups())), vec![("settings.title", 3, Form::Text)]);
    }

    #[test]
    fn a_params_argument_held_in_a_variable_is_not_checked() {
        let uses = key_uses("src/a.rs", "fn a() { tf(\"settings.noMatch\", params); }", &groups());
        assert_eq!(uses[0].params, None);
    }

    const EN: &str = r#"{
        "settings": { "title": "Settings", "noMatch": "No match for {query}", "dead": "Nobody", "speeds": { "fast": "Fast" } },
        "rows_one": "{count} row in {folder}",
        "rows_other": "{count} rows in {folder}"
    }"#;
    const IT: &str = r#"{ "settings": { "title": "Impostazioni", "dead": "Nessuno" } }"#;

    fn sample_audit(src: &str) -> Report {
        let catalogs = Catalogs::from_sources(&[("en", EN), ("it", IT)]);
        audit(&catalogs, &[("src/page.rs".to_owned(), src.to_owned())])
    }

    const GOOD: &str = "fn a() {\n tr(\"settings.title\");\n tf(\"settings.noMatch\", &[(\"query\", &q)]);\n tn(\"rows\", 2, &[(\"folder\", &f)]);\n tr(\"settings.dead\");\n}\nconst S: &str = \"settings.speeds.fast\";\n";

    #[test]
    fn a_tree_that_uses_every_key_rightly_has_no_failures() {
        assert_eq!(sample_audit(GOOD).failures(), Vec::<String>::new());
    }

    #[test]
    fn a_key_absent_from_english_fails_with_its_place() {
        let failures = sample_audit(&format!("{GOOD}fn b() {{\n tr(\"settings.gone\");\n tn(\"files\", 1, &[]);\n}}\n")).failures();
        assert_eq!(
            failures,
            vec![
                "src/page.rs:9: uses \"settings.gone\", which en.json does not have".to_owned(),
                "src/page.rs:10: uses \"files\", but en.json has no \"files_other\"".to_owned(),
            ]
        );
    }

    #[test]
    fn a_file_name_under_a_group_is_not_a_missing_key_but_a_deeper_literal_is() {
        let failures = sample_audit(&format!("{GOOD}const P: &str = \"settings.json\";\nconst K: &str = \"settings.speeds.slow\";\n")).failures();
        assert_eq!(failures, vec!["src/page.rs:9: uses \"settings.speeds.slow\", which en.json does not have".to_owned()]);
    }

    #[test]
    fn a_constant_naming_a_plural_key_counts_as_using_its_forms() {
        let catalogs = Catalogs::from_sources(&[("en", r#"{ "queue": { "doing_one": "{count} item", "doing_other": "{count} items" } }"#)]);
        let report = audit(&catalogs, &[("src/page.rs".to_owned(), "fn key() -> &'static str { \"queue.doing\" }".to_owned())]);
        assert_eq!(report.failures(), Vec::<String>::new());
    }

    #[test]
    fn removing_an_english_key_the_code_uses_fails() {
        let catalogs = Catalogs::from_sources(&[("en", r#"{ "settings": { "noMatch": "No match for {query}" } }"#)]);
        let report = audit(&catalogs, &[("src/page.rs".to_owned(), "fn a() { tr(\"settings.title\"); tf(\"settings.noMatch\", &[(\"query\", &q)]); }".to_owned())]);
        assert_eq!(report.failures(), vec!["src/page.rs:1: uses \"settings.title\", which en.json does not have".to_owned()]);
    }

    #[test]
    fn placeholders_passed_must_match_the_english_text() {
        let src = "fn a() {\n tr(\"settings.title\");\n tf(\"settings.noMatch\", &[(\"qeury\", &q)]);\n tn(\"rows\", 2, &[]);\n tr(\"settings.dead\");\n}\nconst S: &str = \"settings.speeds.fast\";\n";
        assert_eq!(
            sample_audit(src).failures(),
            vec![
                "src/page.rs:3: tf(\"settings.noMatch\") leaves [\"query\"] unfilled".to_owned(),
                "src/page.rs:3: tf(\"settings.noMatch\") passes [\"qeury\"], which the English text does not have".to_owned(),
                "src/page.rs:4: tn(\"rows\") leaves [\"folder\"] unfilled".to_owned(),
            ]
        );
        let plain = sample_audit("fn a() { tr(\"settings.noMatch\"); }").failures();
        assert!(plain.contains(&"src/page.rs:1: tr(\"settings.noMatch\") leaves [\"query\"] unfilled".to_owned()), "{plain:?}");
    }

    #[test]
    fn the_summary_lists_per_language_the_missing_and_the_unused_keys() {
        let report = sample_audit("fn a() { tr(\"settings.title\"); }");
        assert_eq!(report.untranslated["it"], vec!["rows_one", "rows_other", "settings.noMatch", "settings.speeds.fast"]);
        assert_eq!(report.unused["en"], vec!["rows_one", "rows_other", "settings.dead", "settings.noMatch", "settings.speeds.fast"]);
        assert_eq!(report.unused["it"], vec!["settings.dead"]);
        let summary = report.summary();
        assert!(summary.contains("it.json: keys missing compared with en.json: 4\n  - rows_one\n"), "{summary}");
        assert!(summary.contains("it.json: keys no code uses: 1\n  - settings.dead\n"), "{summary}");
        assert!(report.failures().contains(&"en.json has \"settings.dead\", which no code uses".to_owned()));
    }

    /// The build check: every key `src/` names is in `en.json` with its
    /// placeholders, and every English key is used.
    #[test]
    fn the_code_and_the_english_catalog_agree() {
        let report = audit(super::super::catalogs(), &crate_sources());
        let failures = report.failures();
        assert!(failures.is_empty(), "the text catalog and the code disagree:\n{}", failures.join("\n"));
    }

    /// The translators' report: `cargo test i18n_report -- --ignored --nocapture`.
    #[test]
    #[ignore = "a report to read, run on demand"]
    fn i18n_report() {
        let report = audit(super::super::catalogs(), &crate_sources());
        println!("{}", report.summary());
        for f in report.failures() {
            println!("FAIL {f}");
        }
    }
}
