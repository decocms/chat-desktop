#!/bin/bash
# The buttons inside a message (Valls): a card's links (→ a place in the room, ↗ a site), a card's buttons once answered
# (the picked one filled with ✓) and an agent's choices, all the same DS pill as the web's (decocms/chat
# web/features/chat-interactive/pill.ts). Against bench/session-mock.py `pills`: temp files and fake tokens only.
#   bench/pills.sh [theme]      (default light; the build in target/debug, or DECO_APP)
# Shot: bench/out/pills/<theme>/room.png.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
THEME=${1:-light}
[[ $THEME =~ ^(light|dark)$ ]] || { echo "theme: light or dark" >&2; exit 2; }
OUT=$ROOT/bench/out/pills/$THEME
rm -rf "$OUT"; mkdir -p "$OUT/home" "$OUT/vb"
python3 -I "$ROOT/bench/session-mock.py" "$OUT/port" "$OUT/mock.log" pills &
MOCK=$!
trap 'kill $MOCK 2>/dev/null' EXIT
end=$((SECONDS+10))
until [ -s "$OUT/port" ]; do [ $SECONDS -ge $end ] && { echo "TIMEOUT: no mock"; exit 1; }; sleep 0.2; done
ORIGIN=http://127.0.0.1:$(cat "$OUT/port")
printf '{"origin":"%s","client_id":"fake-client","access_token":"fake-new-access","refresh_token":"fake-new-refresh","expires_at":%s}' \
  "$ORIGIN" "$(( $(date +%s) + 3600 ))" > "$OUT/person.json"
chmod 600 "$OUT/person.json"
env HOME="$OUT/home" VIBEBOOK_HOME="$OUT/vb" DECO_ORIGIN="$ORIGIN" DECO_PERSON_FILE="$OUT/person.json" DECO_THEME="$THEME" \
  DECO_NO_BROWSER=1 DECO_ACTIVE_CONVOS=0 DECO_SIZE=1200x760 LANG=${LANG:-pt_BR.UTF-8} DECO_ROOM=r-pills \
  DECO_SCREENSHOT="$OUT/room.png" "$APP" > "$OUT/app.out" 2> "$OUT/app.err" &
pid=$! end=$((SECONDS+60))
while kill -0 "$pid" 2>/dev/null; do
  [ $SECONDS -ge $end ] && { echo "TIMEOUT"; kill "$pid"; break; }
  sleep 0.2
done
[ -s "$OUT/room.png" ] && echo "ok ($OUT/room.png)" || { echo "no room.png (see $OUT)"; exit 1; }
