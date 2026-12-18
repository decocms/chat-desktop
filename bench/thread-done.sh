#!/bin/bash
# ⌘⇧E on the open thread moves on to the next open one (Gui, 2026-12-17: the same key again and again clears the
# list in place). Against bench/session-mock.py `threads` (the room Produto: e1, e2, e3, e4 open, newest first): temp
# files and fake tokens only. The probe `thread_done_next` opens e2 (the second row), picks Todas and presses ⌘⇧E four
# times: e2 → e3 (the next one), e3 → e4, e4 (the last) → e1 (the one above), e1 (the only one left) → main.
#   bench/thread-done.sh      (the build in target/debug, or DECO_APP)
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
OUT=$ROOT/bench/out/thread-done
rm -rf "$OUT"; mkdir -p "$OUT/home" "$OUT/vb"
python3 -I "$ROOT/bench/session-mock.py" "$OUT/port" "$OUT/mock.log" threads &
MOCK=$!
trap 'kill $MOCK 2>/dev/null' EXIT
end=$((SECONDS+10))
until [ -s "$OUT/port" ]; do [ $SECONDS -ge $end ] && { echo "TIMEOUT: no mock"; exit 1; }; sleep 0.2; done
ORIGIN=http://127.0.0.1:$(cat "$OUT/port")
printf '{"origin":"%s","client_id":"fake-client","access_token":"fake-new-access","refresh_token":"fake-new-refresh","expires_at":%s}' \
  "$ORIGIN" "$(( $(date +%s) + 3600 ))" > "$OUT/person.json"
chmod 600 "$OUT/person.json"
env HOME="$OUT/home" VIBEBOOK_HOME="$OUT/vb" DECO_ORIGIN="$ORIGIN" DECO_PERSON_FILE="$OUT/person.json" DECO_NO_BROWSER=1 \
  DECO_ACTIVE_CONVOS=0 DECO_SIZE=1360x860 LANG=${LANG:-pt_BR.UTF-8} DECO_ROOM=r-produto DECO_EPIC=e2 DECO_PROBE=thread_done_next \
  "$APP" > "$OUT/app.out" 2> "$OUT/app.err" &
pid=$! end=$((SECONDS+60))
while kill -0 "$pid" 2>/dev/null; do
  [ $SECONDS -ge $end ] && { echo "TIMEOUT"; kill "$pid"; exit 1; }
  sleep 0.2
done
verdict=$(grep '"probe"' "$OUT/app.out")
echo "$verdict"
case "$verdict" in
  *'"pass":true'*'trail: e3 > e4 > e1 > main'*|*'trail: e3 > e4 > e1 > main'*'"pass":true'*) echo ok ;;
  *) echo "FAIL (see $OUT)"; exit 1 ;;
esac
