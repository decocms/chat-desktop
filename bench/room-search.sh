#!/bin/bash
# A room's search and its access page (src/convo_search.rs, main.rs no_access_ui; web InboxList search + RoomSearch,
# RoomStatus) against bench/session-mock.py `groups`: temp files and fake tokens only, never the person's session file
# or a real server.
#   bench/room-search.sh [theme]      (default light; the build in target/debug, or DECO_APP)
# Shots in bench/out/room-search/<theme>/: results.png (the room "Produto": "entrega" in the sidebar's field, the Search
# pane beside the chat with "Filtrar por pessoa", the hits, Mostrar mais), people.png (the person filter open),
# person.png (filtered by Caio: his chip over the results), noaccess.png (a room that refuses you: "Sem acesso a esta
# sala…", Verificar acesso novamente, suas salas). The mock's log must have the searches.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
THEME=${1:-light}
[[ $THEME =~ ^(light|dark)$ ]] || { echo "theme: light or dark" >&2; exit 2; }
OUT=$ROOT/bench/out/room-search/$THEME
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

ROOM=r-produto
TYPE=wait:90,tap:room_search,wait:5,text:entrega,wait:200
shot results DECO_ROOM=$ROOM DECO_PROBE=steps DECO_PROBE_STEPS=$TYPE
shot people DECO_ROOM=$ROOM DECO_PROBE=steps DECO_PROBE_STEPS=$TYPE,tap:room_search_people,wait:10
shot person DECO_ROOM=$ROOM DECO_PROBE=steps DECO_PROBE_STEPS=$TYPE,tap:room_search_people,wait:10,tap:room_search_option_caio@example.test,wait:60
shot noaccess DECO_ROOM=r-fechada

for f in results people person noaccess; do [ -s "$OUT/$f.png" ] || { echo "no $f.png (see $OUT/$f)"; fail=1; }; done
check() { if grep -q "$1" "$OUT/mock.log"; then echo "$2: ok"; else echo "$2: not in the mock's log"; fail=1; fi; }
check '^SEARCH r-produto q=entrega from= before=0' "room search"
check '^SEARCH r-produto q=entrega from=caio@example.test before=0' "by person"
[ $fail = 0 ] && echo "ok ($OUT)" || { echo "FAILED (see $OUT)"; exit 1; }
