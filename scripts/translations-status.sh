#!/bin/sh
# What a release still needs translated: the languages in src/i18n/locales/
# missing keys of en.json. Used by the translate skill and by the hook that
# guards the release commit (.claude/hooks/require-translations.sh). Needs jq;
# no cargo build, so the hook stays fast.
#
#   sh scripts/translations-status.sh          # report, exit 1 if a language lacks keys
#   sh scripts/translations-status.sh --json   # { "missingKeys": { "it": { "key": "English text" } } }
#
# Keys only in a translation, placeholders and empty texts are checked by
# `cargo test i18n`, not here.
set -eu

LOCALES=src/i18n/locales
command -v jq >/dev/null 2>&1 || { echo "translations-status: jq is required" >&2; exit 2; }
[ -f "$LOCALES/en.json" ] || { echo "translations-status: $LOCALES/en.json not found (run from the repo root)" >&2; exit 2; }

# Every language's missing keys, in en.json order, with the English text.
result=$(
  for file in "$LOCALES"/*.json; do
    code=$(basename "$file" .json)
    [ "$code" = en ] && continue
    jq -c --arg code "$code" --slurpfile en "$LOCALES/en.json" '
      . as $tr
      | [ $en[0] | paths(type == "string") as $p
          | select(($tr | try getpath($p) catch null | type) != "string")
          | { key: ($p | map(tostring) | join(".")), value: ($en[0] | getpath($p)) } ]
      | select(length > 0)
      | { ($code): from_entries }' "$file"
  done | jq -s 'add // {} | to_entries | sort_by(.key) | from_entries | { missingKeys: . }'
)

if [ "${1:-}" = "--json" ]; then
  printf '%s\n' "$result"
else
  printf '%s\n' "$result" | jq -r '
    .missingKeys
    | if length == 0 then "Translations are up to date."
      else "Languages missing keys of en.json: " + (to_entries | map("\(.key) (\(.value | length))") | join(", ")),
           (to_entries[] | "\(.key): " + (.value | keys_unsorted | join(", ")))
      end'
fi

[ "$(printf '%s\n' "$result" | jq '.missingKeys | length')" -eq 0 ]
