#!/bin/bash
# The room's pinned items on top of its thread list, under every pill (Gui, deco.chat b1e9be13fb69 thread 88ee3af0,
# m12181: B as Pamela made it, m12117): session-mock.py `threads` with THREADS_PINS=1 (two links and a live page).
# Temp files and fake tokens only.
#   bench/pins-top.sh [theme]      (default light; the build in target/debug, or DECO_APP)
# Fails when the probe `pins_top` does not see the first pin above the first thread in Todas, or sees a Fixados pill.
# Shots in bench/out/pins-top/<theme>/: open.png (the block open over the threads), closed.png (its header clicked:
# only "› Fixados 3", the threads right under it), empty.png (a room with no pins: "› Fixados" and + only, closed by
# default). Fails too when the probe `pins_empty` does not see that block closed, with its header and +.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
THEME=${1:-light}
[[ $THEME =~ ^(light|dark)$ ]] || { echo "theme: light or dark" >&2; exit 2; }
OUT=$ROOT/bench/out/pins-top/$THEME
rm -rf "$OUT"; mkdir -p "$OUT"
MOCK=
trap 'kill $MOCK 2>/dev/null' EXIT
mock() { # THREADS_PINS value: 1 pins, empty none
  [ -n "$MOCK" ] && kill "$MOCK" 2>/dev/null
  rm -f "$OUT/port"
  THREADS_PINS=$1 python3 -I "$ROOT/bench/session-mock.py" "$OUT/port" "$OUT/mock.log" threads &
  MOCK=$!
  local end=$((SECONDS+10))
  until [ -s "$OUT/port" ]; do [ $SECONDS -ge $end ] && { echo "TIMEOUT: no mock"; exit 1; }; sleep 0.2; done
  ORIGIN=http://127.0.0.1:$(cat "$OUT/port")
}
mock 1

fail=0
run() { # name, then env
  local name=$1; shift
  local d=$OUT/$name; mkdir -p "$d/home" "$d/vb"
  printf '{"origin":"%s","client_id":"fake-client","access_token":"fake-new-access","refresh_token":"fake-new-refresh","expires_at":%s}' \
    "$ORIGIN" "$(( $(date +%s) + 3600 ))" > "$d/person.json"
  chmod 600 "$d/person.json"
  env HOME="$d/home" VIBEBOOK_HOME="$d/vb" DECO_ORIGIN="$ORIGIN" DECO_PERSON_FILE="$d/person.json" DECO_THEME="$THEME" \
    DECO_NO_BROWSER=1 DECO_ACTIVE_CONVOS=0 DECO_SIZE=1200x760 LANG=pt_BR.UTF-8 LC_ALL=pt_BR.UTF-8 DECO_ROOM=r-produto "$@" \
    "$APP" > "$d/app.out" 2> "$d/app.err" &
  local pid=$! end=$((SECONDS+60))
  while kill -0 "$pid" 2>/dev/null; do
    [ $SECONDS -ge $end ] && { echo "TIMEOUT: $name"; kill "$pid"; fail=1; break; }
    sleep 0.2
  done
  wait "$pid" 2>/dev/null
}

run probe DECO_PROBE=pins_top
grep -q '"pass":true' "$OUT/probe/app.out" || { echo "FAIL pins_top: $(cat "$OUT/probe/app.out")"; fail=1; }
run open DECO_PROBE=steps DECO_PROBE_STEPS=wait:60,tap:filter_all,wait:20,hover:chat_panel,wait:20 DECO_SCREENSHOT="$OUT/open.png"
run closed DECO_PROBE=steps DECO_PROBE_STEPS=wait:60,tap:filter_all,wait:20,tap:pins_toggle,wait:20,hover:chat_panel,wait:20 DECO_SCREENSHOT="$OUT/closed.png"
mock ""
run empty-probe DECO_PROBE=pins_empty
grep -q '"pass":true' "$OUT/empty-probe/app.out" || { echo "FAIL pins_empty: $(cat "$OUT/empty-probe/app.out")"; fail=1; }
run empty DECO_PROBE=steps DECO_PROBE_STEPS=wait:60,hover:chat_panel,wait:20 DECO_SCREENSHOT="$OUT/empty.png"
for f in open closed empty; do [ -s "$OUT/$f.png" ] || { echo "no $f.png (see $OUT/$f)"; fail=1; }; done
[ $fail = 0 ] && echo "ok ($OUT)" || { echo "FAILED (see $OUT)"; exit 1; }
