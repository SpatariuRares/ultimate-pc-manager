---
name: i18n
description: Audit and maintain the text catalogs (src/i18n/locales/*.json). Finds keys used in code but missing from English, keys no code uses, untranslated keys per language, and placeholder mismatches. Use when adding, moving or removing interface text, translating, cleaning locale files, or auditing i18n coverage.
allowed-tools: Read, Grep, Glob, Bash
---

# i18n

Checks for the app's text catalogs. They are tests in `src/i18n/audit.rs` and
`src/i18n.rs`; there are no scripts.
Translator guide: `docs/translating.md`. Book the PC (`risorse-pc`) before any
cargo command.

| Argument | Action |
|---|---|
| `audit` (default) | `cargo test i18n` then the report below; summarize failures and what is left |
| `missing` | `cargo test i18n::audit::tests::the_code_and_the_english_catalog_agree`; list `uses "k", which en.json does not have` lines |
| `unused` | same test; list `en.json has "k", which no code uses` lines, then the report's per-language unused keys |
| `params` | same test; list `leaves [..] unfilled` / `passes [..]` lines, and `i18n::tests::every_translated_key_exists_in_english_with_the_same_placeholders` |
| `clean` | after `unused`, delete those keys from every `src/i18n/locales/*.json` (show the list first, wait for confirmation) |

Report: `cargo test i18n_report -- --ignored --nocapture` prints, per language,
the keys missing compared with `en.json` and the keys no code uses.
Without a build: `sh scripts/translations-status.sh` (missing keys only, exits 1
while any language lacks keys). To fill them, use the `translate` skill.

## Rules

- Import the lookups as `use crate::i18n::{t as tr, tf, tn};` (canonical:
  `t` clashes with the usual `let t = theme::of_ui(ui)`).
- Keys are literals in code (`tr("page.group.key")`, `tf`, `tn`, or a constant
  starting with a top-level group of `en.json`); never build a key with `format!`.
  A key built at run time escapes the audit: it is neither checked against
  `en.json` nor counted as used.
- A new key goes into `en.json` first, then the translations at the same path.
- Never rename a key only to tidy it: translators depend on stable keys.
- Keep JSON UTF-8 with literal characters (no `\u` escapes), two-space indent.
