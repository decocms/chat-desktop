#!/bin/bash
# Group conversations (src/groups.rs, decocms/chat#1094/#1098/#1104) against bench/session-mock.py `groups`: temp files and
# fake tokens only, never the person's session file or a real server.
#   bench/groups.sh [theme]      (default light; the build in target/debug, or DECO_APP)
# Shots in bench/out/groups/<theme>/: home.png (Conversas: DMs and groups mixed by time, the group faces, "Bia: …",
# Arquivadas), group.png (a group open: the DM list as its sidebar, its faces and title in the bar, no Doc, no Pessoas),
# pick1.png / pick2.png ("Nova mensagem" with one chip: the disabled button and its hint; with two: "Criar grupo com 2
# pessoas"). Then a write: two `+`, "Criar grupo" → the mock's log must have `POST /api/groups … bia,caio`, and the app
# must have opened the new group.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
THEME=${1:-light}
[[ $THEME =~ ^(light|dark)$ ]] || { echo "theme: light or dark" >&2; exit 2; }
OUT=$ROOT/bench/out/groups/$THEME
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
    DECO_NO_BROWSER=1 DECO_ACTIVE_CONVOS=0 DECO_SIZE=1200x760 LANG=${LANG:-pt_BR.UTF-8} "$@" "$APP" > "$d/app.out" 2> "$d/app.err" &
  local pid=$! end=$((SECONDS+60))
  while kill -0 "$pid" 2>/dev/null; do
    [ $SECONDS -ge $end ] && { echo "TIMEOUT: $name"; kill "$pid"; fail=1; break; }
    sleep 0.2
  done
  wait "$pid" 2>/dev/null
  [ -f "$OUT/$name.png" ] || [ "${2:-}" = "" ] || true
}

shot home DECO_HOME=1 DECO_SCREENSHOT="$OUT/home.png"
shot group DECO_ROOM=g-lancamento DECO_SCREENSHOT="$OUT/group.png"
shot pick1 DECO_HOME=1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:new_dm,wait:20,tap:dm_add,wait:20 DECO_SCREENSHOT="$OUT/pick1.png"
shot pick2 DECO_HOME=1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:new_dm,wait:20,tap:dm_add,wait:20,tap:dm_add,wait:20 DECO_SCREENSHOT="$OUT/pick2.png"
shot write DECO_HOME=1 DECO_PROBE=write_steps \
  DECO_PROBE_STEPS=wait:90,tap:new_dm,wait:20,tap:dm_add,wait:20,tap:dm_add,wait:20,tap:group_create,wait:180 DECO_SCREENSHOT="$OUT/created.png"

for f in home group pick1 pick2 created; do [ -s "$OUT/$f.png" ] || { echo "no $f.png (see $OUT/$f)"; fail=1; }; done
if grep -q '^POST /api/groups new bia@example.test,caio@example.test$' "$OUT/mock.log"; then echo "POST /api/groups: ok"; else echo "POST /api/groups: not sent as expected"; fail=1; fi
grep -h '"probe"' "$OUT"/*/app.out
[ $fail = 0 ] && echo "ok ($OUT)" || { echo "FAILED (see $OUT)"; exit 1; }
