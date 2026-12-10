#!/bin/bash
# A conversation's search (src/convo_search.rs, web RoomSearchField + RoomSearch) against bench/session-mock.py
# `groups`: temp files and fake tokens only, never the person's session file or a real server.
#   bench/dm-search.sh [theme]      (default light; the build in target/debug, or DECO_APP)
# Shots in bench/out/dm-search/<theme>/: bar.png (a group open: "Buscar na conversa" at the bar's end, before the tabs),
# results.png ("entrega": the loaded match and the server's first page, words marked, "3+ resultados", Mostrar mais),
# more.png (after Mostrar mais: "5 resultados"), people.png (the people filter open), person.png (a DM filtered by Bia:
# her chip in the field, only her lines), empty.png ("Nada encontrado nesta sala"), jump.png (a click on a hit: the
# message lit in the chat), esc.png (Esc: the field empty, the pane gone). The mock's log must have the searches.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
THEME=${1:-light}
[[ $THEME =~ ^(light|dark)$ ]] || { echo "theme: light or dark" >&2; exit 2; }
OUT=$ROOT/bench/out/dm-search/$THEME
rm -rf "$OUT"; mkdir -p "$OUT"
python3 -I "$ROOT/bench/session-mock.py" "$OUT/port" "$OUT/mock.log" groups &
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

GROUP=g-lancamento DM=dm000000000000000000b1
TYPE=wait:90,tap:convo_search_text,wait:5,text:entrega,wait:60
shot bar DECO_ROOM=$GROUP
shot results DECO_ROOM=$GROUP DECO_PROBE=steps DECO_PROBE_STEPS=$TYPE
shot more DECO_ROOM=$GROUP DECO_PROBE=steps DECO_PROBE_STEPS=$TYPE,tap:convo_search_more,wait:40
shot people DECO_ROOM=$GROUP DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:convo_search_people,wait:10
shot person DECO_ROOM=$DM DECO_PROBE=steps \
  DECO_PROBE_STEPS=wait:90,tap:convo_search_people,wait:10,tap:convo_search_option_bia@example.test,wait:60
shot empty DECO_ROOM=$DM DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:convo_search_text,wait:5,text:zzzz,wait:60
shot jump DECO_ROOM=$GROUP DECO_PROBE=steps DECO_PROBE_STEPS=$TYPE,tap:convo_search_hit,wait:20
shot esc DECO_ROOM=$GROUP DECO_PROBE=steps DECO_PROBE_STEPS=$TYPE,key:Escape,wait:20

for f in bar results more people person empty jump esc; do [ -s "$OUT/$f.png" ] || { echo "no $f.png (see $OUT/$f)"; fail=1; }; done
check() { if grep -q "$1" "$OUT/mock.log"; then echo "$2: ok"; else echo "$2: not in the mock's log"; fail=1; fi; }
check '^SEARCH g-lancamento q=entrega from= before=0 -> 5$' "first page"
check '^SEARCH g-lancamento q=entrega from= before=15 -> 2$' "Mostrar mais"
check '^SEARCH dm000000000000000000b1 q= from=bia@example.test before=0' "by person"
check '^SEARCH dm000000000000000000b1 q=zzzz from= before=0 -> 0$' "nothing found"
[ $fail = 0 ] && echo "ok ($OUT)" || { echo "FAILED (see $OUT)"; exit 1; }
