//! The text catalog: every interface string by key, one JSON file per
//! language in `src/i18n/locales/` (embedded at build time by `build.rs`).
//!
//! A port of the Obsidian plugin's `LocalizationService`, with the same
//! catalog format so its tooling works on these files:
//! - nested objects, read with dotted keys (`"settings.title"`);
//! - `{name}` placeholders, filled from the values passed; one with no
//!   value stays as written;
//! - a key missing from a language falls back to the English text for that
//!   key only; a key missing from English too gives the key itself.
//!
//! Plurals are sibling keys with a CLDR category suffix, the values staying
//! plain strings: `"rows_one": "{count} row"`, `"rows_other": "{count} rows"`.
//! [`tn`] picks the category of the language for the count (English and
//! Italian: `one` for 1, `other` otherwise), falls back to `_other`, then to
//! English, and fills `{count}`.

#[cfg(test)]
mod audit;

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;

/// The reference language: complete, and the fallback of every other one.
pub const ENGLISH: &str = "en";

/// The values of a string's placeholders, by name.
pub type Params<'a> = &'a [(&'a str, &'a dyn Display)];

/// The embedded catalog files: `(code, JSON text)`, sorted by code.
const SOURCES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/locales.rs"));

/// One language's texts, flattened to dotted keys.
struct Language {
    code: String,
    texts: HashMap<String, String>,
}

/// Every language's catalog. English is always among them (empty when its
/// file is missing).
pub struct Catalogs {
    languages: Vec<Language>,
}

impl Catalogs {
    /// The catalogs of `sources`, `(code, JSON text)`. A file that is not a
    /// JSON object gives an empty catalog (its texts fall back to English).
    pub fn from_sources(sources: &[(&str, &str)]) -> Self {
        let mut languages: Vec<Language> = sources
            .iter()
            .map(|(code, json)| {
                let mut texts = HashMap::new();
                if let Ok(serde_json::Value::Object(tree)) = serde_json::from_str::<serde_json::Value>(json) {
                    flatten(&tree, "", &mut texts);
                }
                Language { code: (*code).to_owned(), texts }
            })
            .collect();
        if !languages.iter().any(|l| l.code == ENGLISH) {
            languages.push(Language { code: ENGLISH.to_owned(), texts: HashMap::new() });
        }
        Catalogs { languages }
    }

    /// The language codes, in the order of the sources.
    pub fn codes(&self) -> Vec<&str> {
        self.languages.iter().map(|l| l.code.as_str()).collect()
    }

    fn language(&self, code: &str) -> Option<&Language> {
        self.languages.iter().find(|l| l.code == code)
    }

    /// The text of `key` in `code` itself, without the English fallback.
    fn own<'a>(&'a self, code: &str, key: &str) -> Option<&'a str> {
        self.language(code)?.texts.get(key).map(String::as_str)
    }

    /// Whether `code` translates `key` itself (no fallback).
    #[allow(dead_code)] // the key audit (#366) and tests
    pub fn has_key(&self, code: &str, key: &str) -> bool {
        self.own(code, key).is_some()
    }

    /// The text of `key` in `code`, else in English, else the key.
    pub fn t<'a>(&'a self, code: &str, key: &'a str) -> &'a str {
        self.own(code, key).or_else(|| self.own(ENGLISH, key)).unwrap_or(key)
    }

    /// [`Catalogs::t`] with its placeholders filled from `params`.
    pub fn tf(&self, code: &str, key: &str, params: Params) -> String {
        interpolate(self.t(code, key), params)
    }

    /// The plural form of `key` for `count` (see the module notes), with
    /// `{count}` written in `code`'s figures and `params` filled in.
    pub fn tn(&self, code: &str, key: &str, count: u64, params: Params) -> String {
        let suffixed = |code: &str, category: &str| self.own(code, &format!("{key}_{category}"));
        let text = suffixed(code, plural_category(code, count))
            .or_else(|| suffixed(code, "other"))
            .or_else(|| suffixed(ENGLISH, plural_category(ENGLISH, count)))
            .or_else(|| suffixed(ENGLISH, "other"))
            .unwrap_or(key);
        let shown = crate::locale_format::Format::of(code).number(count as f64, 0);
        let mut all: Vec<(&str, &dyn Display)> = vec![("count", &shown)];
        all.extend_from_slice(params);
        interpolate(text, &all)
    }

    /// Every key of `code`'s own catalog with its text.
    #[cfg(test)]
    pub fn entries(&self, code: &str) -> Vec<(&str, &str)> {
        let mut entries: Vec<(&str, &str)> = self.language(code).map(|l| l.texts.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()).unwrap_or_default();
        entries.sort();
        entries
    }
}

/// Adds the string leaves of `tree` to `out` under their dotted keys;
/// numbers and booleans are written out, arrays and nulls skipped.
fn flatten(tree: &serde_json::Map<String, serde_json::Value>, prefix: &str, out: &mut HashMap<String, String>) {
    for (key, value) in tree {
        let path = if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
        match value {
            serde_json::Value::String(s) => {
                out.insert(path, s.clone());
            }
            serde_json::Value::Number(n) => {
                out.insert(path, n.to_string());
            }
            serde_json::Value::Bool(b) => {
                out.insert(path, b.to_string());
            }
            serde_json::Value::Object(child) => flatten(child, &path, out),
            _ => {}
        }
    }
}

/// `template` with every `{name}` that has a value in `params` replaced;
/// the others stay as written.
fn interpolate(template: &str, params: Params) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let name_len = after.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(after.len());
        let name = &after[..name_len];
        let closed = after[name_len..].starts_with('}');
        match params.iter().find(|(n, _)| *n == name).filter(|_| closed && !name.is_empty()) {
            Some((_, value)) => {
                out.push_str(&value.to_string());
                rest = &after[name_len + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The placeholders of `text`, sorted: the names between braces.
#[allow(dead_code)] // the key audit (#366) and tests
pub fn placeholders(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let name_len = after.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(after.len());
        if name_len > 0 && after[name_len..].starts_with('}') {
            found.push(after[..name_len].to_owned());
        }
        rest = after;
    }
    found.sort();
    found
}

/// The CLDR plural category of `count` in language `code`. English and
/// Italian (and, until a language needs its own rule, every other one):
/// `one` for 1, `other` otherwise.
pub fn plural_category(code: &str, count: u64) -> &'static str {
    let _ = code;
    if count == 1 {
        "one"
    } else {
        "other"
    }
}

/// The language shown: the Settings `choice` (a code, empty to follow the
/// system), else the `system` locale, else English. A locale matches a
/// catalog by its full code, then by its language alone (`it-IT`,
/// `it_IT.UTF-8` → `it`), ignoring case.
pub fn resolve<'a>(choice: &str, system: Option<&str>, codes: &[&'a str]) -> &'a str {
    let find = |locale: &str| -> Option<&'a str> {
        let locale = locale.split('.').next().unwrap_or("").replace('_', "-");
        if locale.is_empty() {
            return None;
        }
        let primary = locale.split('-').next().unwrap_or("");
        codes.iter().copied().find(|c| c.eq_ignore_ascii_case(&locale)).or_else(|| codes.iter().copied().find(|c| c.eq_ignore_ascii_case(primary)))
    };
    find(choice).or_else(|| system.and_then(find)).unwrap_or(ENGLISH)
}

/// The app's catalogs, parsed once from the embedded files.
pub fn catalogs() -> &'static Catalogs {
    static CATALOGS: OnceLock<Catalogs> = OnceLock::new();
    CATALOGS.get_or_init(|| Catalogs::from_sources(SOURCES))
}

/// The active language: one for the whole app. In tests each test thread
/// has its own, so a test that switches language leaves the others in
/// English.
mod active {
    #[cfg(not(test))]
    static CODE: std::sync::RwLock<&'static str> = std::sync::RwLock::new(super::ENGLISH);

    #[cfg(not(test))]
    pub fn get() -> &'static str {
        CODE.read().map(|c| *c).unwrap_or(super::ENGLISH)
    }

    #[cfg(not(test))]
    pub fn set(code: &'static str) {
        if let Ok(mut c) = CODE.write() {
            *c = code;
        }
    }

    #[cfg(test)]
    thread_local! {
        static CODE: std::cell::Cell<&'static str> = const { std::cell::Cell::new(super::ENGLISH) };
    }

    #[cfg(test)]
    pub fn get() -> &'static str {
        CODE.with(|c| c.get())
    }

    #[cfg(test)]
    pub fn set(code: &'static str) {
        CODE.with(|c| c.set(code));
    }
}

/// The active language's code (English inside [`in_english`]).
pub fn language() -> &'static str {
    if ENGLISH_HERE.with(|e| e.get()) {
        return ENGLISH;
    }
    active::get()
}

thread_local! {
    /// Set on this thread while [`in_english`] runs.
    static ENGLISH_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with every text and figure in English on this thread only,
/// whatever the active language: for output that must stay English (the
/// system report, meant for support). Other threads are not affected.
pub fn in_english<R>(f: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            ENGLISH_HERE.with(|e| e.set(self.0));
        }
    }
    let _restore = Restore(ENGLISH_HERE.with(|e| e.replace(true)));
    f()
}

/// The English text of `key`, whatever the active language: for words that
/// must stay English (matched against what a system tool writes, or shown in
/// a report meant for support). The one English-override lookup; see also
/// [`in_english`] for whole blocks of output.
pub fn english(key: &str) -> &str {
    catalogs().t(ENGLISH, key)
}

/// Makes the language of the Settings `choice` (empty: the system's, see
/// [`resolve`]) the active one. Pages drawn after it show its texts.
pub fn apply_choice(choice: &str) {
    let codes = catalogs().codes();
    let code = resolve(choice, system_locale().as_deref(), &codes);
    active::set(code);
}

/// The system's UI language (`it-IT`), if it reports one.
#[cfg(not(test))]
pub fn system_locale() -> Option<String> {
    sys_locale::get_locale()
}

#[cfg(test)]
thread_local! {
    static SYSTEM: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// In tests the system has no language (English) unless a test sets one
/// with [`fake_system_locale`], for its own thread.
#[cfg(test)]
pub fn system_locale() -> Option<String> {
    SYSTEM.with(|s| s.borrow().clone())
}

/// Makes this test thread's system report `locale`.
#[cfg(test)]
pub fn fake_system_locale(locale: Option<&str>) {
    SYSTEM.with(|s| *s.borrow_mut() = locale.map(str::to_owned));
}

/// The language shown in its own words (`language.name` of its catalog).
pub fn language_name(code: &str) -> &str {
    catalogs().t(code, "language.name")
}

/// The text of `key` in the active language (English fallback, else the
/// key).
pub fn t(key: &str) -> &str {
    catalogs().t(language(), key)
}

/// [`t`] with its `{placeholders}` filled: `tf("settings.noMatch", &[("query", &q)])`.
pub fn tf(key: &str, params: Params) -> String {
    catalogs().tf(language(), key, params)
}

/// The plural form of `key` for `count` in the active language, with
/// `{count}` (in the language's figures) and `params` filled: `tn("rows", 3, &[])`.
pub fn tn(key: &str, count: u64, params: Params) -> String {
    catalogs().tn(language(), key, count, params)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: &str = r#"{
        "greet": { "hello": "Hello {name}!", "count": "{n} of {total}", "plain": "Plain" },
        "onlyEn": "Only in English",
        "num": 42,
        "group": { "child": "x" },
        "rows_one": "{count} row",
        "rows_other": "{count} rows",
        "files_one": "{count} file in {folder}",
        "files_other": "{count} files in {folder}"
    }"#;
    const XX: &str = r#"{
        "greet": { "hello": "Ciao {name}!" },
        "rows_one": "{count} riga",
        "rows_other": "{count} righe",
        "files_other": "{count} file in {folder}"
    }"#;

    fn catalogs() -> Catalogs {
        Catalogs::from_sources(&[("en", EN), ("xx", XX)])
    }

    #[test]
    fn nested_keys_give_the_english_text() {
        let c = catalogs();
        assert_eq!(c.t("en", "greet.plain"), "Plain");
        assert_eq!(c.t("en", "onlyEn"), "Only in English");
    }

    #[test]
    fn a_missing_key_gives_the_key_itself() {
        let c = catalogs();
        assert_eq!(c.t("en", "greet.missing"), "greet.missing");
        assert_eq!(c.t("en", "greet.plain.deeper"), "greet.plain.deeper");
        assert_eq!(c.t("xx", "ghost"), "ghost");
    }

    #[test]
    fn a_number_leaf_is_written_out_and_a_group_gives_its_key() {
        let c = catalogs();
        assert_eq!(c.t("en", "num"), "42");
        assert_eq!(c.t("en", "group"), "group");
    }

    #[test]
    fn placeholders_are_filled_from_strings_and_numbers() {
        let c = catalogs();
        assert_eq!(c.tf("en", "greet.hello", &[("name", &"Claude")]), "Hello Claude!");
        assert_eq!(c.tf("en", "greet.count", &[("n", &0), ("total", &5)]), "0 of 5");
    }

    #[test]
    fn a_placeholder_without_a_value_stays_as_written() {
        let c = catalogs();
        assert_eq!(c.tf("en", "greet.count", &[("n", &1)]), "1 of {total}");
        assert_eq!(c.t("en", "greet.hello"), "Hello {name}!");
    }

    #[test]
    fn a_translated_key_gives_the_translation() {
        assert_eq!(catalogs().tf("xx", "greet.hello", &[("name", &"Z")]), "Ciao Z!");
    }

    #[test]
    fn a_key_missing_from_a_language_falls_back_to_english_for_that_key_only() {
        let c = catalogs();
        assert_eq!(c.t("xx", "onlyEn"), "Only in English");
        assert_eq!(c.t("xx", "greet.plain"), "Plain");
        assert_eq!(c.t("xx", "greet.hello"), "Ciao {name}!");
    }

    #[test]
    fn a_language_without_a_catalog_falls_back_to_english() {
        assert_eq!(catalogs().tf("zz", "greet.hello", &[("name", &"A")]), "Hello A!");
    }

    #[test]
    fn has_key_reports_only_the_languages_own_keys() {
        let c = catalogs();
        assert!(c.has_key("xx", "greet.hello"));
        assert!(!c.has_key("xx", "onlyEn"));
        assert!(!c.has_key("xx", "greet.hello.deeper"));
    }

    #[test]
    fn plurals_pick_the_form_of_the_count_in_each_language() {
        let c = catalogs();
        assert_eq!(c.tn("en", "rows", 1, &[]), "1 row");
        assert_eq!(c.tn("en", "rows", 0, &[]), "0 rows");
        assert_eq!(c.tn("en", "rows", 3, &[]), "3 rows");
        assert_eq!(c.tn("xx", "rows", 1, &[]), "1 riga");
        assert_eq!(c.tn("xx", "rows", 2, &[]), "2 righe");
    }

    #[test]
    fn a_plural_takes_other_placeholders_and_falls_back_form_by_form() {
        let c = catalogs();
        assert_eq!(c.tn("en", "files", 1, &[("folder", &"Logs")]), "1 file in Logs");
        // xx has only the `other` form: it is used for one too.
        assert_eq!(c.tn("xx", "files", 1, &[("folder", &"Logs")]), "1 file in Logs");
        assert_eq!(c.tn("zz", "rows", 5, &[]), "5 rows");
        assert_eq!(c.tn("en", "ghost", 5, &[]), "ghost");
    }

    #[test]
    fn a_plural_writes_its_count_with_the_figures_of_its_language() {
        let c = Catalogs::from_sources(&[("en", EN), ("it", XX)]);
        assert_eq!(c.tn("en", "rows", 1234, &[]), "1,234 rows");
        assert_eq!(c.tn("it", "rows", 1234, &[]), "1.234 righe");
        assert_eq!(c.tn("it", "rows", 7, &[]), "7 righe");
    }

    #[test]
    fn english_gives_the_english_text_whatever_the_active_language() {
        apply_choice("it");
        assert_eq!(english("settings.title"), "Settings");
        assert_eq!(t("settings.title"), "Impostazioni");
        apply_choice("en");
    }

    #[test]
    fn the_settings_choice_wins_then_the_system_then_english() {
        let codes = ["en", "it", "pt-BR"];
        assert_eq!(resolve("en", Some("it-IT"), &codes), "en");
        assert_eq!(resolve("", Some("it-IT"), &codes), "it");
        assert_eq!(resolve("", Some("it_IT.UTF-8"), &codes), "it");
        assert_eq!(resolve("", Some("pt-br"), &codes), "pt-BR");
        assert_eq!(resolve("", Some("fr-FR"), &codes), "en");
        assert_eq!(resolve("", None, &codes), "en");
        assert_eq!(resolve("de", Some("it"), &codes), "it", "a choice with no catalog follows the system");
    }

    #[test]
    fn chinese_system_locales_resolve_to_the_chinese_catalog() {
        let codes = ["en", "it", "zh"];
        for locale in ["zh-CN", "zh-Hans-CN", "zh_CN.UTF-8", "zh"] {
            assert_eq!(resolve("", Some(locale), &codes), "zh", "{locale}");
        }
        assert!(super::catalogs().codes().contains(&"zh"), "the Chinese catalog is embedded");
    }

    #[test]
    fn the_embedded_catalogs_are_english_and_italian() {
        let codes = super::catalogs().codes();
        assert!(codes.contains(&"en") && codes.contains(&"it"), "{codes:?}");
        assert_eq!(language_name("en"), "English");
        assert_eq!(language_name("it"), "Italiano");
    }

    /// The seam of the spec: every key of every language exists in
    /// English, keeps its placeholders, and is not empty.
    #[test]
    fn every_translated_key_exists_in_english_with_the_same_placeholders() {
        let all = super::catalogs();
        let english: HashMap<&str, &str> = all.entries(ENGLISH).into_iter().collect();
        assert!(!english.is_empty(), "the English catalog has texts");
        for code in all.codes().into_iter().filter(|c| *c != ENGLISH) {
            for (key, text) in all.entries(code) {
                let Some(en) = english.get(key) else {
                    panic!("{code}.json has {key:?}, which en.json does not have");
                };
                assert_eq!(placeholders(text), placeholders(en), "{code}.json {key:?} keeps the placeholders of English");
                assert!(en.trim().is_empty() || !text.trim().is_empty(), "{code}.json {key:?} is empty");
            }
        }
    }

    #[test]
    fn the_app_follows_an_italian_system_until_a_language_is_chosen() {
        fake_system_locale(Some("it-IT"));
        apply_choice("");
        assert_eq!(language(), "it");
        assert_eq!(t("settings.title"), "Impostazioni");
        apply_choice("en");
        assert_eq!(t("settings.title"), "Settings");
        fake_system_locale(None);
        apply_choice("");
        assert_eq!(language(), "en");
    }
}
