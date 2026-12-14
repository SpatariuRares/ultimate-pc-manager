#!/bin/sh
# PreToolUse (Bash): a release ships the tagged commit as is, so every
# translation must be in it. Before Claude makes the release commit
# ("chore(release): X.Y.Z") or pushes a version tag (vX.Y.Z, --tags,
# --follow-tags), check that every language in src/i18n/locales/ has every
# en.json key. If not, block the command and ask for the translate skill, which
# translates with Haiku and commits only the language files.

cmd=$(jq -r '.tool_input.command // empty')

case "$cmd" in
  *"git commit"*"chore(release):"*) ;;
  *"git push"*)
    printf '%s\n' "$cmd" | grep -Eq '(^|[[:space:]/:])v?[0-9]+\.[0-9]+\.[0-9]+([[:space:]]|$)|--tags|--follow-tags' || exit 0
    ;;
  *) exit 0 ;;
esac

cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0
report=$(sh scripts/translations-status.sh 2>&1) && exit 0

cat >&2 <<EOF
Translations are not ready for this release:
$report
Run the translate skill with the argument "commit" first (/translate commit: one Haiku subagent per language; it commits only src/i18n/locales/, so a staged version bump stays staged). Then retry this command.
EOF
exit 2
