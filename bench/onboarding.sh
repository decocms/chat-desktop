#!/bin/bash
# The first run's chat and the other first-run states (onboarding paper cuts, Dec 2026), each as a DECO_SCREENSHOT against
# bench/session-mock.py `firstrun`: a temp HOME, fake `claude` / `codex` on a temp PATH (never the real ones), no account.
#   cargo build && bench/onboarding.sh [light|dark] [case regex]     → bench/out/onboarding/<case>-<theme>.png
# Cases: login, chat-hi, chat-waiting, chat-connecting, chat-late, chat-missing, chat-codex-missing, chat-loggedout,
# chat-nocomputer, chat-online, chat-skip, chat-made, chat-settle, chat-dm, relogin-first, relogin-expired, add-empty,
# add-nomachine, add-loggedout, add-other, foot-loggedout, core-failed, panel-first; with `deco-chat doctor`
# (decocms/chat#1420, the fake core's FAKE_DOCTOR): doctor-missing, doctor-installing, doctor-loggedout, doctor-late,
# and the end that lands in a room: chat-landing, chat-landed, chat-pick.
set -u
cd "$(dirname "$0")/.."
R=$PWD; APP=$R/target/debug/deco-chat-desktop
theme=${1:-light}; filt=${2:-.*}
OUT=$R/bench/out/onboarding; mkdir -p "$OUT"
T=$(mktemp -d); [ -n "${KEEP:-}" ] || trap 'rm -rf "$T"' EXIT; [ -n "${KEEP:-}" ] && echo "runs in $T"
# fake agents: installed (`ok`), installed and never logged in (`nologin`, the same binary: the login is the HOME's files)
mkdir -p "$T/bins/ok" "$T/bins/nologin" "$T/bins/none"
for d in ok nologin; do printf '#!/bin/sh\necho ok\n' > "$T/bins/$d/claude"; chmod +x "$T/bins/$d/claude"; done
printf '#!/bin/sh\necho ok\n' > "$T/bins/ok/codex"; chmod +x "$T/bins/ok/codex"

shoot() { # <case> <pre: AGBIN=<ok|nologin|none> LOGGED=1 CORE=1 NOPERSON=1 CLI=1> <env…>
  local name=$1 pre=$2; shift 2
  local d=$T/run-$name; mkdir -p "$d/home" "$d/vb"
  local AGBIN=none LOGGED=0 CORE=0 NOPERSON=0 CLI=0; eval "$pre"
  (for kv in "$@"; do case "$kv" in FR_*=*) export "$kv";; esac; done
   exec python3 -I "$R/bench/session-mock.py" "$d/port" "$d/mock.log" firstrun) > "$d/mock.out" 2>&1 &
  local mp=$!
  until [ -s "$d/port" ]; do sleep 0.1; done
  local origin=http://127.0.0.1:$(cat "$d/port")
  printf '{"origin":"%s","client_id":"fake-client","access_token":"fake-new-access","refresh_token":"fake-new-refresh","expires_at":%s}' "$origin" $(( $(date +%s) + 3600 )) > "$d/person.json"; chmod 600 "$d/person.json"
  # a login of the fake agents: Claude Code's state file with an account, Codex's auth.json (in the temp HOME)
  if [ "$LOGGED" = 1 ]; then echo '{"oauthAccount":{"emailAddress":"ana@example.test"}}' > "$d/home/.claude.json"; mkdir -p "$d/home/.codex"; echo '{}' > "$d/home/.codex/auth.json"; fi
  [ "$CLI" = 1 ] && printf '{"access_token":"ana@example.test:fake:test","origin":"%s"}' "$origin" > "$d/vb/session.json"
  local extra=()
  [ "$NOPERSON" = 1 ] || extra+=("DECO_PERSON_FILE=$d/person.json")
  if [ "$CORE" = 1 ]; then extra+=("DECO_CHAT_TRAY_CORE=sh $R/bench/fake-core.sh" "FAKE_CORE_LOG=$d/core.log" FAKE_CORE_UPDATE=0); else extra+=(DECO_CHAT_TRAY_CLI=); fi
  env -i HOME="$d/home" VIBEBOOK_HOME="$d/vb" DECO_CHAT_HOME="$d/vb" TMPDIR="$d" PATH="$T/bins/$AGBIN:/usr/bin:/bin:/usr/sbin:/sbin" \
    LANG=pt_BR.UTF-8 DECO_NO_BROWSER=1 DECO_ACTIVE_CONVOS=0 DECO_SIZE=1360x860 DECO_ORIGIN="$origin" DECO_MACHINE_NAME="MacBook da Ana" \
    DECO_THEME="$theme" DECO_SCREENSHOT="$OUT/$name-$theme.png" "${extra[@]}" "$@" "$APP" > "$d/app.out" 2> "$d/app.err" &
  local pid=$! end=$((SECONDS + 60))
  while kill -0 $pid 2>/dev/null; do [ $SECONDS -ge $end ] && { kill $pid; echo "$name: timed out"; break; }; sleep 0.3; done
  kill $mp 2>/dev/null; wait $mp 2>/dev/null
  [ -f "$OUT/$name-$theme.png" ] && echo "$name-$theme.png"
}

run() { [[ "$1" =~ ^($filt)$ ]] && shoot "$@"; return 0; }
SK="DECO_SKELETON=1"; ROOM="DECO_ROOM=r-teste FR_ROOMS=1"
run login "NOPERSON=1" DECO_LOGIN_SCREEN=1 $SK
# the first run's chat (welcome.rs), each state with every line at once
run chat-hi "AGBIN=ok LOGGED=1" $SK DECO_ONBOARDING=chat:start FR_KINDS=none
run chat-waiting "AGBIN=ok LOGGED=1" $SK DECO_ONBOARDING=chat:claude FR_KINDS=none
run chat-connecting "AGBIN=ok LOGGED=1" $SK DECO_ONBOARDING=chat:claude FR_KINDS=claude FR_ONLINE_AFTER=never
run chat-late "AGBIN=ok LOGGED=1" $SK DECO_ONBOARDING=chat:claude@75 FR_KINDS=none
run chat-missing "" $SK DECO_ONBOARDING=chat:claude FR_KINDS=none
run chat-codex-missing "" $SK DECO_ONBOARDING=chat:codex FR_KINDS=none
run chat-loggedout "AGBIN=nologin" $SK DECO_ONBOARDING=chat:claude FR_KINDS=claude
run chat-nocomputer "AGBIN=ok LOGGED=1 CORE=1" $SK DECO_ONBOARDING=chat:claude FR_KINDS=nomachine
run chat-online "AGBIN=ok LOGGED=1" $SK DECO_ONBOARDING=chat:claude FR_KINDS=claude FR_ONLINE_AFTER=0 FR_ROOMS=2 FR_ORG=3
run chat-skip "AGBIN=ok LOGGED=1" $SK DECO_ONBOARDING=chat:skip FR_KINDS=none FR_ROOMS=0 FR_ORG=0
run chat-made "AGBIN=ok LOGGED=1" $SK "DECO_ONBOARDING=chat:skip,room=Lançamento do site" FR_KINDS=none FR_ROOMS=1 FR_ORG=0
run chat-settle "AGBIN=ok LOGGED=1" $SK DECO_ONBOARDING=chat:claude,settle=0.5 FR_KINDS=claude FR_ONLINE_AFTER=0 FR_ROOMS=2 FR_ORG=3
run chat-dm "AGBIN=ok LOGGED=1" $SK DECO_ONBOARDING=chat:claude,end FR_KINDS=claude FR_ONLINE_AFTER=0 FR_ROOMS=2 FR_ORG=3
# `deco-chat doctor --json` drives what is missing (the fake core answers it; the file checks would say otherwise)
DOC="CORE=1 CLI=1"
run doctor-missing "$DOC" $SK DECO_ONBOARDING=chat:claude FR_KINDS=none FAKE_DOCTOR=missing
run doctor-installing "$DOC" $SK DECO_ONBOARDING=chat:claude FR_KINDS=none FAKE_DOCTOR=missing DECO_ONB_FIXING=1
# one click: "Instalar o Claude Code" runs the fake `doctor --fix` (1 s), and the card moves to the login it can't do
run doctor-fixed "$DOC" $SK DECO_ONBOARDING=chat:claude FR_KINDS=none FAKE_DOCTOR=missing FAKE_DOCTOR_FIX_SECS=1 DECO_PROBE=steps "DECO_PROBE_STEPS=wait:90,tap:welcome_instalar_o_claude_code,wait:240"
run doctor-loggedout "AGBIN=ok LOGGED=1 $DOC" $SK DECO_ONBOARDING=chat:claude FR_KINDS=claude FAKE_DOCTOR=loggedout
run doctor-late "AGBIN=ok LOGGED=1 $DOC" $SK DECO_ONBOARDING=chat:claude@75 FR_KINDS=none FAKE_DOCTOR=plugin
# the end: a room made (or one of yours opened) → "Te levo pra sala" → that room
run chat-landing "AGBIN=ok LOGGED=1" $SK "DECO_ONBOARDING=chat:claude,room=Lançamento do site,stay" FR_KINDS=claude FR_ONLINE_AFTER=0 FR_ROOMS=2 FR_ORG=0
run chat-landed "AGBIN=ok LOGGED=1" "DECO_ONBOARDING=chat:claude,room=Lançamento do site" FR_KINDS=claude FR_ONLINE_AFTER=0 FR_ROOMS=2 FR_ORG=0
# who sees it (the web's rule): a new account (no room) gets the welcome; one with rooms never does; "Rever onboarding"
# (DECO_ONBOARDING=1, the 📖 menu, --onboarding) runs it from the start for anyone, line by line
run eligible-new "AGBIN=ok LOGGED=1" $SK DECO_ONBOARDING=auto FR_KINDS=none FR_ROOMS=0 FR_ORG=0
run eligible-existing "AGBIN=ok LOGGED=1" DECO_ONBOARDING=auto FR_KINDS=none FR_ROOMS=2 FR_ORG=0
run chat-forced "AGBIN=ok LOGGED=1" $SK DECO_ONBOARDING=1 FR_KINDS=none FR_ROOMS=2 FR_ORG=0
run relogin-first "LOGGED=1" $SK DECO_RELOGIN_DEMO=first
run relogin-expired "LOGGED=1" $SK DECO_RELOGIN_DEMO=needed
run add-empty "LOGGED=1" $ROOM DECO_ADD_AGENT=1 FR_KINDS=none
run add-nomachine "LOGGED=1" $ROOM DECO_ADD_AGENT=1 FR_KINDS=nomachine
run add-loggedout "AGBIN=nologin" $ROOM DECO_ADD_AGENT=1 FR_KINDS=claude
run add-other "LOGGED=1" $ROOM DECO_ADD_AGENT=other FR_KINDS=claude
run foot-loggedout "AGBIN=nologin" $ROOM FR_KINDS=claude FR_MINE=claude
run core-failed "CORE=1" $SK FAKE_CORE_FAIL=1
run panel-first "CORE=1 CLI=1" $SK DECO_TRAY_PANEL=1
