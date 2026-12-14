#!/bin/sh
# Files longer than a line limit (default 600), longest first. Looks at the
# files git tracks plus untracked ones not ignored, skipping binary files,
# lock files, logs and the translation catalogs (src/i18n/locales/).
#
#   sh scripts/long-files.sh             # every text file over 600 lines
#   sh scripts/long-files.sh 400         # over 400 lines
#   sh scripts/long-files.sh 600 rs md   # only .rs and .md files
#
# Exits 1 when at least one file is over the limit, 0 otherwise.
set -eu

LIMIT=${1:-600}
case $LIMIT in
  ''|*[!0-9]*) echo "long-files: the limit must be a number, got '$LIMIT'" >&2; exit 2 ;;
esac
[ $# -gt 0 ] && shift

git rev-parse --show-toplevel >/dev/null 2>&1 || { echo "long-files: run inside a git repository" >&2; exit 2; }
cd "$(git rev-parse --show-toplevel)"

result=$(
  git ls-files --cached --others --exclude-standard |
    while IFS= read -r file; do
      [ -f "$file" ] || continue
      case $file in (*.lock|*.log|src/i18n/locales/*) continue ;; esac   # generated or data
      if [ $# -gt 0 ]; then
        match=0
        for ext in "$@"; do
          case $file in (*."$ext") match=1 ;; esac
        done
        [ $match -eq 1 ] || continue
      fi
      grep -Iq . "$file" 2>/dev/null || continue   # binary or empty
      lines=$(wc -l < "$file" | tr -d ' ')
      [ "$lines" -gt "$LIMIT" ] && printf '%7d  %s\n' "$lines" "$file"
    done | sort -rn
) || true

if [ -z "$result" ]; then
  echo "No file over $LIMIT lines."
  exit 0
fi

echo "$result"
echo "$(printf '%s\n' "$result" | wc -l | tr -d ' ') file(s) over $LIMIT lines."
exit 1
