#!/bin/bash
# The room's list is by time alone and a clicked thread stays where it was (Gui and Gimenes, room b1e9be13fb69 thread
# 000df478): session-mock.py `threads` with e2, e3 and e4 unread, "Todas" picked. Temp files and fake tokens only.
#   bench/thread-stays.sh [theme]      (default light; the build in target/debug, or DECO_APP)
# Shots in bench/out/thread-stays/<theme>/: before.png (nothing open: newest first, the unread bold), clicked.png
# ("Relatório de uso semanal" clicked: still the third row, selected, not bold), done.png (⌘⇧E on it: done, muted, and
# the next row, "Revisar contrato de API", opens selected), done-composer.png (⌘⇧E typed in the composer: the same, no
# code block; Gui, msg 6202: the done row leaves the list, Todas too), hint-row.png and hint-row-en.png (the open row's ✓
# hovered: "Marcar como done" / "Mark as done" and ⌘⇧E in gray keys; Gui, msg 8844).
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
THEME=${1:-light}
[[ $THEME =~ ^(light|dark)$ ]] || { echo "theme: light or dark" >&2; exit 2; }
OUT=$ROOT/bench/out/thread-stays/$THEME
rm -rf "$OUT"; mkdir -p "$OUT"
THREADS_UNREAD=e2,e3,e4 python3 -I "$ROOT/bench/session-mock.py" "$OUT/port" "$OUT/mock.log" threads &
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
    DECO_NO_BROWSER=1 DECO_ACTIVE_CONVOS=0 DECO_SIZE=1200x760 LANG=pt_BR.UTF-8 LC_ALL=pt_BR.UTF-8 "$@" DECO_SCREENSHOT="$OUT/$name.png" \
    "$APP" > "$d/app.out" 2> "$d/app.err" &
  local pid=$! end=$((SECONDS+60))
  while kill -0 "$pid" 2>/dev/null; do
    [ $SECONDS -ge $end ] && { echo "TIMEOUT: $name"; kill "$pid"; fail=1; break; }
    sleep 0.2
  done
  wait "$pid" 2>/dev/null
}

ALL=wait:90,tap:filter_all,wait:20
shot before DECO_ROOM=r-produto DECO_PROBE=steps DECO_PROBE_STEPS=$ALL
shot clicked DECO_ROOM=r-produto DECO_PROBE=steps DECO_PROBE_STEPS=$ALL,tap:epic_row_e3,wait:30,hover:chat_panel,wait:30
shot done DECO_ROOM=r-produto DECO_PROBE=steps DECO_PROBE_STEPS=$ALL,tap:epic_row_e3,wait:60,cmd-shift:E,wait:30,hover:chat_panel,wait:30
shot done-composer DECO_ROOM=r-produto DECO_PROBE=steps DECO_PROBE_STEPS=$ALL,tap:epic_row_e3,wait:60,tap:composer,wait:10,text:oi,wait:10,cmd-shift:E,wait:30,hover:chat_panel,wait:30
shot hint-row DECO_ROOM=r-produto DECO_PROBE=steps DECO_PROBE_STEPS=$ALL,tap:epic_row_e3,wait:60,hover:epic_row_e3,wait:10,hover:epic_row_action,wait:60
shot hint-row-en LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8 DECO_ROOM=r-produto DECO_PROBE=steps DECO_PROBE_STEPS=$ALL,tap:epic_row_e3,wait:60,hover:epic_row_e3,wait:10,hover:epic_row_action,wait:60
for f in before clicked done done-composer hint-row hint-row-en; do [ -s "$OUT/$f.png" ] || { echo "no $f.png (see $OUT/$f)"; fail=1; }; done
[ $fail = 0 ] && echo "ok ($OUT)" || { echo "FAILED (see $OUT)"; exit 1; }
