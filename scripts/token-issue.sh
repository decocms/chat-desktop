#!/bin/bash
# Keeps the one issue that names the design tokens the web changed (.github/workflows/design-tokens.yml, once a day).
# The issue is found by its first line, `<!-- design-tokens <key> -->`; the key is the list of tokens, so an issue a
# person closed stays closed until that list changes. Needs REPO and GH_TOKEN (issues: write).
set -euo pipefail
cd "$(dirname "$0")/.."
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT

code=0
bun scripts/web-tokens.ts check "$dir/drift.md" || code=$?
[ "$code" -le 1 ] || exit "$code" # could not compare: the run goes red, the issue stays as it is
[ -z "${GITHUB_STEP_SUMMARY:-}" ] || cat "$dir/drift.md" >> "$GITHUB_STEP_SUMMARY"

# newest first: number, state, key
gh api --paginate "repos/$REPO/issues?state=all&creator=github-actions%5Bbot%5D&per_page=100" \
  --jq '.[] | select(.pull_request == null) | . as $i | (.body // "" | capture("^<!-- design-tokens (?<key>[0-9a-f]+) -->")) | "\($i.number) \($i.state) \(.key)"' > "$dir/issues"
open=$(awk '$2 == "open" { print $1; exit }' "$dir/issues")

if [ "$code" = 0 ]; then
  if [ -n "$open" ]; then gh issue close "$open" -R "$REPO" -c "The app's tokens are the web's again."; fi
  exit 0
fi

key=$(grep '^| `--' "$dir/drift.md" | sha256sum | cut -c1-16)
{ echo "<!-- design-tokens $key -->"; cat "$dir/drift.md"; } > "$dir/body.md"
if [ -n "$open" ]; then
  gh issue edit "$open" -R "$REPO" --body-file "$dir/body.md"
elif awk -v k="$key" '$2 == "closed" && $3 == k { found = 1 } END { exit !found }' "$dir/issues"; then
  echo "a person closed the issue for these same tokens: quiet"
else
  gh issue create -R "$REPO" --title "The web's design tokens changed" --body-file "$dir/body.md"
fi
