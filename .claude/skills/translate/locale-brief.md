# Locale brief

Fill in `{LANGUAGE}`, `{CODE}`, `{NOTES}` (from the table in SKILL.md) and
`{KEYS}` (the missing keys from `translations-status.sh --json`, with their
English values), then pass the text below as the subagent's prompt. Drop the
"Review" part unless `review` was asked.

---

You are translating ONE language file of a desktop PC monitor and manager app
(Ultimate PC Manager: processes, performance, startup apps, drivers, power,
settings; UI text: buttons, labels, column headers, notifications, dialogs,
accessible names).

Repo root: the current git repository (`cd "$(git rev-parse --show-toplevel)"`).
Language: {LANGUAGE}. {NOTES}
File you own and may edit: `src/i18n/locales/{CODE}.json`. Source of truth,
never edit: `src/i18n/locales/en.json`. Touch no other file. Write helper
scripts in a temp dir (`mktemp -d`), never in the repo; run Python as
`python3 -I`.

## Add the missing keys

These keys of en.json are missing from `{CODE}.json`:

{KEYS}

Add each one, translated, at the position it has in en.json (create the parent
object if needed). Change no existing key, value, key order or formatting.

## Review (only when asked)

Compare every value of `{CODE}.json` with en.json and fix what is wrong: wrong
meaning, unnatural or literal phrasing, wrong computing terms (process, thread,
handle, service, driver, startup app, power plan, CPU, GPU, memory, disk),
grammar, agreement, orthography and diacritics, leftover English,
machine-translation artifacts. Don't reword values that are already correct.

## Rules

- Placeholders stay byte-identical: `{count}`, `{query}`, `{name}`, etc. Never
  translate the name inside the braces. Keep leading and trailing spaces.
- Plurals are sibling keys `<key>_one`, `<key>_other`: translate each form.
- `language.name` is the language's name in its own words (shown in the
  language picker).
- Keep technical and brand terms when that is the norm in the language: CPU,
  GPU, RAM, PID, SSD, NVMe, Windows, macOS, Linux, systemd, launchd.
- Reuse the file's own terminology: before translating, find how `{CODE}.json`
  already says process, setting, startup, memory, disk, end task, and use the
  same words.
- Natural, concise UI text in sentence case; long texts can break a column or a
  button, so prefer the shorter natural phrasing. Some values equal English on
  purpose (brand words, units); leave those.
- Preserve the file's formatting: two-space indent, literal UTF-8 characters
  (no `\u` escapes, `ensure_ascii=False`), trailing newline.

## Verify before you finish

With a script: the JSON is valid; every key you added exists in en.json at the
same path; for every key the `{placeholders}` equal en.json's; no value is
empty; existing values are unchanged except the ones you fixed on purpose.
Don't run cargo.

## Final answer

In English, at most 8 lines: keys added, values changed (key: old → new, only
the notable ones), and the terms you were unsure about.
