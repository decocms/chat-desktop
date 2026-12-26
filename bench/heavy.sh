#!/bin/bash
# A large account as Gui's (session-mock.py `heavy`): 40 rooms (a third with an agent at work), the open thread with 200
# markdown messages and Claude's task in doing. The app is left alone on it; prints its mean CPU over SECS (default 30)
# after 15 s, and with FRAMES=<n> instead the UI's time per frame (main.rs `time_frames`). Temp files, fake tokens only.
#   bench/heavy.sh            (the build in target/release, or DECO_APP)
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/release/deco-chat-desktop}
SECS=${SECS:-30}
D=$(mktemp -d)
PID=
trap 'kill $PID 2>/dev/null; pkill -f "$D/port"; rm -rf "${D:?}"' EXIT
python3 -I "$ROOT/bench/session-mock.py" "$D/port" "$D/mock.log" heavy &
MOCK=$!
end=$((SECONDS+10))
until [ -s "$D/port" ]; do [ $SECONDS -ge $end ] && { echo "TIMEOUT: no mock"; exit 1; }; sleep 0.2; done
ORIGIN=http://127.0.0.1:$(cat "$D/port")
mkdir -p "$D/home" "$D/vb"
printf '{"origin":"%s","client_id":"fake-client","access_token":"fake-new-access","refresh_token":"fake-new-refresh","expires_at":%s}' \
  "$ORIGIN" "$(( $(date +%s) + 3600 ))" > "$D/person.json"
chmod 600 "$D/person.json"
run() { exec env HOME="$D/home" VIBEBOOK_HOME="$D/vb" DECO_ORIGIN="$ORIGIN" DECO_PERSON_FILE="$D/person.json" DECO_NO_BROWSER=1 \
  DECO_SIZE=1360x860 LANG=pt_BR.UTF-8 DECO_ROOM=r-heavy-0 DECO_EPIC=h-open "$@" "$APP"; }
if [ -n "${FRAMES:-}" ]; then
  (run DECO_FRAMES="$FRAMES") 2> "$D/app.err" | grep -E "^(first frame|frames)"
  exit
fi
run 2> "$D/app.err" > /dev/null &
PID=$!
sleep 15
secs() { ps -o time= -p "$PID" | awk -F: '{ if (NF == 3) print $1*3600 + $2*60 + $3; else print $1*60 + $2 }'; }
c0=$(secs)
sleep "$SECS"
c1=$(secs)
echo "app CPU, left alone on a large account with an agent at work: $(echo "($c1 - $c0) * 100 / $SECS" | bc -l | xargs printf '%.1f') % (mean of $SECS s)"
