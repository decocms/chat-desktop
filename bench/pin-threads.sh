#!/bin/bash
# Pinned threads (Gui #10652; web ThreadMenu "Fixar thread", inbox.ts inboxOrder) against bench/session-mock.py
# `threads`: temp files and fake tokens only, never the person's session file or a real server.
#   bench/pin-threads.sh [theme]      (default light; the build in target/debug, or DECO_APP)
# Shots in bench/out/pin-threads/<theme>/: list.png (the A/B test pinned: first row, its pin before the time),
# menu.png (a right click on it: "Desafixar thread"), unpinned.png (after it: back in its place by time, no pin). The
# mock's log must have the epic.pin command.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
THEME=${1:-light}
[[ $THEME =~ ^(light|dark)$ ]] || { echo "theme: light or dark" >&2; exit 2; }
OUT=$ROOT/bench/out/pin-threads/$THEME
rm -rf "$OUT"; mkdir -p "$OUT"
python3 -I "$ROOT/bench/session-mock.py" "$OUT/port" "$OUT/mock.log" threads &
MOCK=$!
trap 'kill $MOCK 2>/dev/null' EXIT
end=$((SECONDS+10))
until [ -s "$OUT/port" ]; do [ $SECONDS -ge $end ] && { echo "TIMEOUT: no mock"; exit 1; }; sleep 0.2; done
ORIGIN=http://127.0.0.1:$(cat "$OUT/port")

fail=0
shot() { # name, then env
  local name=$1; shift
  local d=$OUT/$name; mkdir -p "$d/home" "$d/vb"
  printf '{"origin":"%s","client_id":"fake-client","access_token":"fake-new-access","refresh_token":"fake-new-refresh","expires_at":%s}' \
    "$ORIGIN" "$(( $(date +%s) + 3600 ))" > "$d/person.json"
  chmod 600 "$d/person.json"
  env HOME="$d/home" VIBEBOOK_HOME="$d/vb" DECO_ORIGIN="$ORIGIN" DECO_PERSON_FILE="$d/person.json" DECO_THEME="$THEME" \
    DECO_NO_BROWSER=1 DECO_ACTIVE_CONVOS=0 DECO_SIZE=1200x760 LANG=${LANG:-pt_BR.UTF-8} "$@" DECO_SCREENSHOT="$OUT/$name.png" \
    "$APP" > "$d/app.out" 2> "$d/app.err" &
  local pid=$! end=$((SECONDS+60))
  while kill -0 "$pid" 2>/dev/null; do
    [ $SECONDS -ge $end ] && { echo "TIMEOUT: $name"; kill "$pid"; fail=1; break; }
    sleep 0.2
  done
  wait "$pid" 2>/dev/null
}

ROOM=r-loja000000
shot list DECO_ROOM=$ROOM DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:filter_all,wait:10
shot menu DECO_ROOM=$ROOM DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:filter_all,wait:10,rclick:epic_row,wait:20
shot unpinned DECO_ROOM=$ROOM DECO_PROBE=write_steps \
  DECO_PROBE_STEPS=wait:90,tap:filter_all,wait:10,rclick:epic_row,wait:20,tap:thread_menu_pin,wait:30

for f in list menu unpinned; do [ -s "$OUT/$f.png" ] || { echo "no $f.png (see $OUT/$f)"; fail=1; }; done
if grep -q '^COMMAND {"id": "p1", "pinned": false, "t": "epic.pin"}$' "$OUT/mock.log"; then echo "epic.pin: ok"; else echo "epic.pin: not in the mock's log"; fail=1; fi
[ $fail = 0 ] && echo "ok ($OUT)" || { echo "FAILED (see $OUT)"; exit 1; }
