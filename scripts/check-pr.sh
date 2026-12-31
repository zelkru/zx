#!/bin/sh
# Checks the commits since a base against CONTRIBUTING.md.
# Usage: check-pr.sh <base>. PR_TITLE and PR_BODY are checked too when they are set.
set -eu
base=${1:?usage: check-pr.sh <base>}
status=0

form='^(feat|fix|docs|style|refactor|perf|test|build|ci|chore|revert)\([A-Za-z0-9._/-]+\)!?: [^ ]'
tools='claude( (code|opus|sonnet|haiku|fable)[^<]*)?|(github )?copilot[^<]*|cursor( agent)?|(openai )?codex|chatgpt|gemini[^<]*|devin[^<]*|aider[^<]*|windsurf'
credit="^co-authored-by: *($tools) *(<|\$)|^co-authored-by:.*(@anthropic\.com|@openai\.com|@cursor\.com)|noreply@anthropic\.com|generated (with|by|using) \[?($tools)"
files='(^|/)(CLAUDE(\.local)?\.md|AGENTS\.md|GEMINI\.md|\.cursorrules|\.windsurfrules|\.mcp\.json|copilot-instructions\.md)$|(^|/)\.(claude|agents|cursor|gemini|codex)/'

fail() {
  echo "error: $1"
  status=1
}

check_subject() { # where, subject
  printf '%s\n' "$2" | grep -qE "$form" || fail "$1 must read 'type(scope): description', got: $2"
}

check_credit() { # where, text
  found=$(printf '%s\n' "$2" | tr -d '\r' | grep -iE "$credit" || true)
  [ -z "$found" ] || fail "$1 credits an AI tool: $found"
}

commits=$(git rev-list --no-merges "$base..HEAD")
for commit in $commits; do
  name="commit $(git rev-parse --short "$commit")"
  check_subject "$name" "$(git log -1 --format=%s "$commit")"
  check_credit "$name" "$(git log -1 --format=%B "$commit")"
  added=$(git -c core.quotePath=false diff-tree --root -r --no-commit-id --name-only --diff-filter=d "$commit" | grep -iE "$files" || true)
  [ -z "$added" ] || fail "$name has assistant files: $added"
done

if [ -n "${PR_TITLE:-}" ]; then
  check_subject "the title" "$PR_TITLE"
fi
check_credit "the description" "${PR_BODY:-}"

[ "$status" -ne 0 ] || echo "ok: $(printf '%s' "$commits" | grep -c . || true) commits checked"
exit "$status"
