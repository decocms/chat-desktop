#!/bin/bash
# The cube's hover list (src/threads_hover.rs; web ThreadsHover) against bench/session-mock.py `rail`: temp files and fake
# tokens only, never the person's session file or a real server.
#   bench/threads-hover.sh [theme]      (default light; the build in target/debug, or DECO_APP)
# Shots in bench/out/threads-hover/<theme>/: list.png (the pointer on the cube), crossed.png (then on a row), left.png
# (then away: closed), esc.png (Esc: closed), again.png (opened twice: one read), opened.png (a click on a row: its room),
# current.png (the panel again, that thread marked),
# empty.png, failed.png, slow.png (still loading), passing.png (the pointer only crossed the cube),
# keys*.png (the same by keyboard). The mock's log says how many reads each run made.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
THEME=${1:-light}
[[ $THEME =~ ^(light|dark)$ ]] || { echo "theme: light or dark" >&2; exit 2; }
OUT=$ROOT/bench/out/threads-hover/$THEME
rm -rf "$OUT"; mkdir -p "$OUT"
fail=0
shot() { # name, reads expected, steps, the mock's answer
  local name=$1 want=$2 steps=$3 d=$OUT/$1; mkdir -p "$d/home" "$d/vb"
  THREADS=${4:-} python3 -I "$ROOT/bench/session-mock.py" "$d/port" "$d/mock.log" rail &
  local mock=$! end=$((SECONDS+10))
  until [ -s "$d/port" ]; do [ $SECONDS -ge $end ] && { echo "TIMEOUT: no mock"; exit 1; }; sleep 0.2; done
  local origin=http://127.0.0.1:$(cat "$d/port")
  printf '{"origin":"%s","client_id":"fake-client","access_token":"fake-new-access","refresh_token":"fake-new-refresh","expires_at":%s}' \
    "$origin" "$(( $(date +%s) + 3600 ))" > "$d/person.json"
  chmod 600 "$d/person.json"
  env HOME="$d/home" VIBEBOOK_HOME="$d/vb" DECO_ORIGIN="$origin" DECO_PERSON_FILE="$d/person.json" DECO_THEME="$THEME" \
    DECO_NO_BROWSER=1 DECO_SIZE=1200x760 LC_ALL= LC_MESSAGES= LANG=pt_BR.UTF-8 DECO_ROOM=room-expiry DECO_PROBE=steps \
    DECO_PROBE_STEPS="$steps" DECO_SCREENSHOT="$OUT/$name.png" "$APP" > "$d/app.out" 2> "$d/app.err" &
  local pid=$!
  end=$((SECONDS+60))
  while kill -0 "$pid" 2>/dev/null; do
    [ $SECONDS -ge $end ] && { echo "TIMEOUT: $name"; kill "$pid"; fail=1; break; }
    sleep 0.2
  done
  wait "$pid" 2>/dev/null
  kill "$mock" 2>/dev/null; wait "$mock" 2>/dev/null
  [ -s "$OUT/$name.png" ] || { echo "no $name.png (see $d)"; fail=1; }
  local reads; reads=$(grep -c '^GET /api/inbox' "$d/mock.log")
  [ "$reads" = "$want" ] && echo "$name: ok ($reads reads)" || { echo "$name: $reads reads, not $want"; fail=1; }
}
OPEN=wait:90,hover:rail_home,wait:60
shot list 1 "$OPEN"
shot crossed 1 "$OPEN,hover:threads_hover_2,wait:60"
shot left 1 "$OPEN,hover:composer,wait:60"
shot esc 1 "$OPEN,key:Escape,wait:60"
shot again 1 "$OPEN,hover:composer,wait:60,hover:rail_home,wait:60"
shot opened 1 "$OPEN,tap:threads_hover_0,wait:60"
shot current 1 "$OPEN,tap:threads_hover_0,wait:60,hover:composer,wait:60,hover:rail_home,wait:60"
shot empty 1 "$OPEN" empty
shot failed 1 "$OPEN" failed
shot slow 1 "$OPEN" slow
shot passing 0 "wait:90,hover:rail_home,hover:composer,wait:60"
# the keyboard: the cube is the second stop from a clean focus; → opens, the arrows move, Enter opens, Esc closes
KEYS=wait:90,key:Escape,wait:3,key:Tab,wait:3,key:Tab,wait:3,key:ArrowRight,wait:40
shot keys 1 "$KEYS,key:ArrowDown,wait:20"
shot keys_enter 1 "$KEYS,key:ArrowDown,wait:5,key:Enter,wait:60"
shot keys_esc 1 "$KEYS,key:Escape,wait:20"
# a click and Enter on a row read its room (the closed runs read only the one they started in)
for f in opened keys_enter; do
  [ "$(grep -c 'rpc room.get' "$OUT/$f/mock.log")" = 2 ] || { echo "$f: no other room was read"; fail=1; }
done
[ $fail = 0 ] && echo "ok ($OUT)" || { echo "FAILED (see $OUT)"; exit 1; }
