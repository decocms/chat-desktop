#!/bin/sh
# Tests of check.sh (chat-ux sync). Run: sh .github/chat-ux-sync/test.sh. The same file is in decocms/chat,
# chat-desktop, chat-ios and chat-android; keep the copies identical.
set -u
here=$(cd "$(dirname "$0")" && pwd)
failed=0
count=0

# case <name> <expected exit code> <text the output must contain>; reads TITLE BODY BRANCH AUTHOR TYPE LABELS.
case_() {
  count=$((count + 1))
  out=$(PR_TITLE=$TITLE PR_BODY=$BODY PR_BRANCH=$BRANCH PR_AUTHOR=$AUTHOR PR_AUTHOR_TYPE=$TYPE PR_LABELS=$LABELS \
    sh "$here/check.sh" 2>&1)
  code=$?
  if [ "$code" -ne "$2" ]; then
    echo "FAIL $1: exit $code, expected $2"
    printf '%s\n' "$out" | sed 's/^/  /'
    failed=$((failed + 1))
  elif ! printf '%s\n' "$out" | grep -qF -- "$3"; then
    echo "FAIL $1: output has no \"$3\""
    printf '%s\n' "$out" | sed 's/^/  /'
    failed=$((failed + 1))
  else
    echo "ok   $1"
  fi
}
reset() {
  TITLE='feat(web): a new thing'
  BODY='## What
Adds a thing.'
  BRANCH='feat/new-thing'
  AUTHOR='someone'
  TYPE='User'
  LABELS=''
}
nl='
'
cr=$(printf '\r')

reset; BODY="Spec: https://github.com/decocms/chat-ux/pull/321"
case_ "pass: chat-ux pull request URL" 0 "pass, the body links"
reset; BODY="## What${nl}Spec in decocms/chat-ux#45."
case_ "pass: decocms/chat-ux#<n>" 0 "pass, the body links"
reset
case_ "fail: feature without a chat-ux link" 1 "chat-ux: n/a — <reason"
reset; BODY="See decocms/chat#12 and https://github.com/decocms/chat-ux/pulls"
case_ "fail: links that are not a chat-ux pull request" 1 "does not link"
reset; BODY="chat-ux: n/a — infra de CI"
case_ "n/a: with a reason" 0 "pass, chat-ux: n/a"
reset; BODY="## chat-ux${nl}- **chat-ux:** n/a - nothing a person sees changes"
case_ "n/a: list item, bold, hyphen" 0 "pass, chat-ux: n/a"
reset; BODY="Chat-UX: N/A: refactor only, same screens"
case_ "n/a: upper case, colon" 0 "pass, chat-ux: n/a"
reset; BODY="chat-ux: n/a — ci"
case_ "n/a: reason too short" 1 "has 2 characters"
reset; BODY="chat-ux: n/a — <reason, 10 characters or more>"
case_ "n/a: placeholder reason" 1 "placeholder"
reset; BODY="chat-ux: n/a — ação só"
case_ "n/a: counts characters, not bytes" 1 "has 7 characters"
reset; BODY="chat-ux: n/a — só infraestrutura"
case_ "n/a: accented reason" 0 "pass, chat-ux: n/a"
reset; BODY="## chat-ux${cr}${nl}chat-ux: n/a — infra de CI${cr}${nl}"
case_ "n/a: CRLF body" 0 "pass, chat-ux: n/a"
reset; BODY="<!-- chat-ux: n/a — template hint, not an answer -->${nl}chat-ux:"
case_ "fail: n/a only inside an HTML comment" 1 "does not link"
reset; BODY="<!--${nl}https://github.com/decocms/chat-ux/pull/1${nl}-->"
case_ "fail: link only inside a multi-line HTML comment" 1 "does not link"
reset; BODY="<!-- hint --> decocms/chat-ux#9"
case_ "pass: link after a comment on the same line" 0 "pass, the body links"
reset; LABELS="bug,chat-ux:skip"
case_ "skip: label chat-ux:skip" 0 "label chat-ux:skip"
reset; LABELS="chat-ux:skipped"
case_ "fail: a label that only looks like chat-ux:skip" 1 "does not link"
reset; AUTHOR='dependabot[bot]'; TYPE='Bot'; BRANCH='dependabot/npm/x'; TITLE='feat: bump x'
case_ "skip: dependabot" 0 "is a bot"
reset; AUTHOR='github-actions[bot]'; TYPE='Bot'
case_ "skip: github-actions" 0 "is a bot"
reset; AUTHOR='release-app'; TYPE='Bot'
case_ "skip: any Bot account" 0 "is a bot"
reset; BRANCH='fix/thing'; TITLE='fix(web): the thing'
case_ "skip: not a feature (fix)" 0 "not a feature"
reset; BRANCH='ci-ok'; TITLE='ci: one more check'
case_ "skip: not a feature (ci)" 0 "not a feature"
reset; BRANCH='warn-pass2-aviso'; TITLE='feat(ds): the Aviso'
case_ "fail: feature by its title only" 1 "its title starts with feat"
for b in uxp/takeover-79 uxparity/plan parity/web-1524 parity1015/android parity-1815-one port/x port-1545-notified; do
  reset; BRANCH=$b; TITLE='Something people see'
  case_ "fail: feature by its branch $b" 1 "its branch $b"
done
reset; BRANCH='feature-flags'; TITLE='Remove a flag'
case_ "skip: feature-flags is not feat/" 0 "not a feature"

echo "$((count - failed)) of $count passed"
[ "$failed" -eq 0 ]
