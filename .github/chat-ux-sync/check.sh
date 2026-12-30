#!/bin/sh
# chat-ux sync: a feature pull request links the decocms/chat-ux pull request that updates its requirements, or says
# in one line why chat-ux does not change. The same file is in decocms/chat, chat-desktop, chat-ios and chat-android
# (.github/chat-ux-sync/); keep the copies identical. chat-ux is private, so this checks the format only, not that the
# linked pull request exists. Tests: test.sh in this folder.
#
# Input, from the pull_request event (.github/workflows/chat-ux-sync.yml): PR_TITLE, PR_BODY, PR_BRANCH (head ref),
# PR_AUTHOR (login), PR_AUTHOR_TYPE (User or Bot), PR_LABELS (label names, comma separated).
# Exit 0: pass, or the pull request is out of scope. Exit 1: fail.
#
# In scope (a feature): the head branch starts with feat/, uxp/, uxparity/, parity, port/ or port-, or the title starts
# with feat (feat(web): …). Out of scope: bots (dependabot, github-actions, any *[bot]) and the label chat-ux:skip.
# Pass: the body (outside HTML comments) has https://github.com/decocms/chat-ux/pull/<n> or decocms/chat-ux#<n>, or a
# line `chat-ux: n/a — <reason>` with a reason of 10 characters or more.
set -u
export LC_ALL=C

title=${PR_TITLE:-}
body=${PR_BODY:-}
branch=${PR_BRANCH:-}
author=${PR_AUTHOR:-}
author_type=${PR_AUTHOR_TYPE:-}
labels=${PR_LABELS:-}

case "$author" in
  *'[bot]') echo "chat-ux sync: skip, $author is a bot."; exit 0 ;;
esac
if [ "$author_type" = Bot ]; then
  echo "chat-ux sync: skip, $author is a bot."
  exit 0
fi
case ",$labels," in
  *,chat-ux:skip,*) echo "chat-ux sync: skip, the pull request has the label chat-ux:skip."; exit 0 ;;
esac

why=
case "$branch" in
  feat/* | uxp/* | uxparity/* | parity* | port/* | port-*) why="its branch $branch" ;;
esac
if [ -z "$why" ] && printf '%s\n' "$title" | head -n 1 | grep -qiE '^[[:space:]]*feat'; then
  why="its title starts with feat"
fi
if [ -z "$why" ]; then
  echo "chat-ux sync: skip, not a feature pull request (branch $branch, title not feat…)."
  exit 0
fi

# The body without carriage returns and without HTML comments (the template's hints are in comments).
text=$(printf '%s\n' "$body" | tr -d '\r' | awk '
  {
    out = ""; line = $0
    while (1) {
      if (inc) { i = index(line, "-->"); if (i == 0) { line = ""; break }; line = substr(line, i + 3); inc = 0 }
      else { i = index(line, "<!--"); if (i == 0) break; out = out substr(line, 1, i - 1); line = substr(line, i + 4); inc = 1 }
    }
    print out line
  }')

if printf '%s\n' "$text" | grep -qiE 'https://github\.com/decocms/chat-ux/pull/[0-9]+|decocms/chat-ux#[0-9]+'; then
  echo "chat-ux sync: pass, the body links a decocms/chat-ux pull request."
  exit 0
fi

# Lines like `chat-ux: n/a — <reason>` (also `- **chat-ux:** n/a - <reason>`): print each reason.
# shellcheck disable=SC2016 # the backticks are Markdown, not a command
reasons=$(printf '%s\n' "$text" | tr '[:upper:]' '[:lower:]' |
  sed -nE 's/^[[:space:]]*([-*+][[:space:]]+)?[*_`]*chat-ux[*_`]*[[:space:]]*:[*_`]*[[:space:]]*n\/a[*_`]*[[:space:]]*(—|–|-|:)+[[:space:]]*(.*)$/\3/p')
short=
if [ -n "$reasons" ]; then
  while IFS= read -r reason; do
    reason=$(printf '%s' "$reason" | sed -E 's/[[:space:]`*_]+$//')
    # Count characters, not bytes: drop UTF-8 continuation bytes.
    n=$(printf '%s' "$reason" | tr -d '\200-\277' | wc -c | tr -d ' ')
    case "$reason" in
      '<'*'>') short="the reason is still the placeholder" ;;
      *)
        if [ "$n" -ge 10 ]; then
          echo "chat-ux sync: pass, chat-ux: n/a with a reason."
          exit 0
        fi
        short="the reason has $n characters; write 10 or more"
        ;;
    esac
  done <<EOF
$reasons
EOF
fi

msg="This feature pull request ($why) does not link its decocms/chat-ux pull request."
[ -n "$short" ] && msg="This feature pull request ($why) has a chat-ux: n/a line, but $short."
echo "::error title=chat-ux sync::$msg"
cat <<EOF
chat-ux sync: fail. $msg
Add one of these to the pull request body (outside an HTML comment). Editing the body runs this check again.
  - The chat-ux pull request that updates the requirement on each surface that changes:
    https://github.com/decocms/chat-ux/pull/<n>  or  decocms/chat-ux#<n>
  - Or one line that says why chat-ux does not change:
    chat-ux: n/a — <reason, 10 characters or more>
How to make the chat-ux pull request: skills/chat-ux-sync/SKILL.md in decocms/chat-ux.
Not a feature at all? Add the label chat-ux:skip.
EOF
exit 1
