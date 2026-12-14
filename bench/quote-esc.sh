#!/bin/bash
# A reply's quote goes up to the message it answers and leaves it in the middle (not sent back down by the scroll's
# own animation), and Esc closes an expanded file without touching the composer (Valls). Against
# bench/session-mock.py `quote`: temp files and fake tokens only.
#   bench/quote-esc.sh <probe> [shot]   probe: quote_jump | esc_full_keeps_reply | esc_stage_keeps_reply
#   (the build in target/debug, or DECO_APP; `shot`: a picture instead of the verdict, 1.2 s into the jump)
# Out: bench/out/quote-esc/<probe>/ (app.out has the verdict line; shot.png with `shot`).
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
PROBE=${1:?probe}
OUT=$ROOT/bench/out/quote-esc/$PROBE
rm -rf "$OUT"; mkdir -p "$OUT/home" "$OUT/vb"
python3 -I "$ROOT/bench/session-mock.py" "$OUT/port" "$OUT/mock.log" quote &
MOCK=$!
trap 'kill $MOCK 2>/dev/null' EXIT
end=$((SECONDS+10))
until [ -s "$OUT/port" ]; do [ $SECONDS -ge $end ] && { echo "TIMEOUT: no mock"; exit 1; }; sleep 0.2; done
ORIGIN=http://127.0.0.1:$(cat "$OUT/port")
printf '{"origin":"%s","client_id":"fake-client","access_token":"fake-new-access","refresh_token":"fake-new-refresh","expires_at":%s}' \
  "$ORIGIN" "$(( $(date +%s) + 3600 ))" > "$OUT/person.json"
chmod 600 "$OUT/person.json"
SHOT=()
[ "${2:-}" = shot ] && SHOT=(DECO_SCREENSHOT="$OUT/shot.png" DECO_FLASH_AT_MS=1200)
env HOME="$OUT/home" VIBEBOOK_HOME="$OUT/vb" DECO_ORIGIN="$ORIGIN" DECO_PERSON_FILE="$OUT/person.json" DECO_THEME=light \
  DECO_NO_BROWSER=1 DECO_ACTIVE_CONVOS=0 DECO_SIZE=1200x760 LANG=${LANG:-pt_BR.UTF-8} DECO_ROOM=r-quote \
  DECO_PROBE="$PROBE" ${SHOT[@]+"${SHOT[@]}"} "$APP" > "$OUT/app.out" 2> "$OUT/app.err" &
pid=$! end=$((SECONDS+60))
while kill -0 "$pid" 2>/dev/null; do
  [ $SECONDS -ge $end ] && { echo "TIMEOUT"; kill "$pid"; break; }
  sleep 0.2
done
if [ "${2:-}" = shot ]; then
  [ -s "$OUT/shot.png" ] && echo "ok ($OUT/shot.png)" || { echo "no shot.png (see $OUT)"; exit 1; }
else
  line=$(grep '"probe"' "$OUT/app.out" | tail -1)
  echo "${line:-no verdict (see $OUT)}"
  [[ $line == *'"pass":true'* ]]
fi
