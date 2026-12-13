---
name: translate
description: Translate the app's interface text with Claude Haiku, one subagent per language. Adds the keys of src/i18n/locales/en.json missing from each language file. Run it before a release: a hook blocks the release commit ("chore(release): X.Y.Z") and the version-tag push until every language has every key. Argument `commit` commits the result; `review` also reviews every existing value.
model: haiku
---

# Translate

The app has one text catalog per language in `src/i18n/locales/<code>.json`;
`en.json` is the reference. This skill brings every other language up to date
with `en.json`, one Haiku subagent per language. The catalog format, plurals
and placeholders are in `docs/translating.md`; the key audit is the `i18n`
skill.

Work from the repo root (`cd "$(git rev-parse --show-toplevel)"`). Other
sessions may share this working tree: touch only the language files, never
`en.json`.

## Steps

1. **What is out of date**: `sh scripts/translations-status.sh --json`. It
   lists, per language, the `en.json` keys it misses with their English text
   (`missingKeys`). If it is empty and `$ARGUMENTS` has no `review`, say so and
   stop.

2. **One subagent per language**, `model: "haiku"`,
   `subagent_type: "general-purpose"`, all launched in one message. Give each
   [locale-brief.md](locale-brief.md), filled in from the table below (with
   `review`, every language gets one, missing keys or not).

3. **Verify**, and fix before going on. Book the PC first (`risorse-pc` skill):
   - `cargo test i18n` passes (placeholders, no key English lacks, no empty text)
   - `sh scripts/translations-status.sh` exits 0

4. **Commit** (only with `commit` in `$ARGUMENTS`; otherwise list the changed
   files and stop). Commit only the language files, so changes already staged
   by someone else (such as the release's version bump) stay out of it:
   ```bash
   git add src/i18n/locales
   git commit -m "chore(i18n): update translations" -- src/i18n/locales
   ```
   No AI attribution or Co-Authored-By trailer.

5. **Report** in the user's language: per language what was added or changed,
   and the terms each subagent was unsure about (they come back in their final
   answers). Don't paste whole files.

## Languages

| Code | Language | Notes |
| --- | --- | --- |
| it | Italian | Informal "tu", as the file already uses |
| ro | Romanian | Comma-below ș ț (not cedilla ş ţ); informal "tu" |
| zh | Simplified Chinese | Mainland terms (zh-CN); no spaces around Latin words is fine; keep full-width punctuation in sentences |
| fr | French | "vous"; non-breaking space before : ; ? ! is not needed in UI labels |
| es | Spanish | Neutral Spanish, informal "tú" |

A new language needs only its catalog file (`docs/translating.md`) and a line
in this table. A language file not in the table is still translated: use its
code to name the language.
