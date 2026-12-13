# Translating the app

Every interface text lives in a catalog, one JSON file per language, in
`src/i18n/locales/`. `en.json` is the reference: complete, and the fallback of
every other language, key by key.

## Adding or finishing a language

1. Copy `en.json` to `<code>.json` (`fr.json`, `pt-BR.json`); the file name is
   the language code. Nothing else changes: the build embeds every file it finds.
2. Translate the texts, never the keys. Keys are stable: the code names them.
3. Set `language.name` to the language's name in its own words (shown in
   Settings > Appearance > Language).
4. Keep every `{placeholder}` of the English text, with the same name.
5. Plurals are sibling keys with a CLDR category suffix (`rows_one`,
   `rows_other`). A language whose rule is not "one for 1, other otherwise"
   needs its rule in `i18n::plural_category`.

A key you leave out shows the English text for that key only.

## The checks

```sh
# What is left to do: per language, the keys missing compared with English
# and the keys no code uses.
cargo test i18n_report -- --ignored --nocapture

# The checks CI runs (part of `cargo test`).
cargo test i18n
```

`cargo test` fails, naming the file and line, when:

- the code uses a key `en.json` does not have (removing an English key the code
  still uses fails too);
- a translation has a key English does not have, other placeholders, or an
  empty text;
- a call fills other placeholders than the English text has;
- an English key is used by no code (delete it, from every language).

## Before a release

```sh
# Per language, the keys of en.json it lacks; exits 1 while any is missing.
# Needs only jq (no build). --json adds the English text of each key.
sh scripts/translations-status.sh
```

In Claude Code, the `translate` skill (`/translate`, or `/translate commit`)
fills the missing keys of every language with one Haiku subagent per language,
runs `cargo test i18n`, and with `commit` commits only `src/i18n/locales/`.
A project hook (`.claude/hooks/require-translations.sh`, wired in
`.claude/settings.json`) blocks the release commit (`chore(release): X.Y.Z`)
and the version-tag push while a language lacks keys.

A new language needs its catalog file and a line in the language table of
`.claude/skills/translate/SKILL.md`.

## In the code

Pages import the lookups as `use crate::i18n::{t as tr, tf, tn};` (the
canonical form: `t` clashes with the usual `let t = theme::of_ui(ui)`).
`tr("key")` gives the text, `tf("key", &[("name", &value)])` fills
placeholders, `tn("key", count, &[])` picks the plural form and writes
`{count}` with the language's figures.

Keep keys as literals. A key built at run time (`format!`) escapes the checks
above: the audit can neither verify it exists in `en.json` nor count it as used.
