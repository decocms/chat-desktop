#!/bin/bash
# A room the PR feed filled (room 27bb021889d1, Dec 2026: 1,400 threads, one per PR): the UI's time per frame with it open.
# session-mock.py `big`, temp files and fake tokens only.
#   bench/big-room.sh [threads] [frames]     (default 1400 and 200; the build in target/release, or DECO_APP)
# BIG_ALL=1: on the "Todas" pill (every thread a row) instead of the room's landing (Pra você).
# BIG_LONG=1: each thread line ~800 characters of Markdown, as the room's reviews (Dec 28: ~2,000 threads; 41 ms frames
# before the sidebar kept each line's parse, main.rs `Lines`). BIG_MAIN=<n>: n lines in main (default 60).
# Prints the app's "frames: … · median … · p90 … · max …" line (main.rs `time_frames`), with the room's main open.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/release/deco-chat-desktop}
N=${1:-1400}
FRAMES=${2:-200}
D=$(mktemp -d)
trap 'kill $MOCK 2>/dev/null; wait $MOCK 2>/dev/null 2>/dev/null; rm -rf "${D:?}"' EXIT
BIG_THREADS=$N python3 -I "$ROOT/bench/session-mock.py" "$D/port" "$D/mock.log" big &
MOCK=$!
end=$((SECONDS+10))
until [ -s "$D/port" ]; do [ $SECONDS -ge $end ] && { echo "TIMEOUT: no mock"; exit 1; }; sleep 0.2; done
ORIGIN=http://127.0.0.1:$(cat "$D/port")
mkdir -p "$D/home" "$D/vb"
printf '{"origin":"%s","client_id":"fake-client","access_token":"fake-new-access","refresh_token":"fake-new-refresh","expires_at":%s}' \
  "$ORIGIN" "$(( $(date +%s) + 3600 ))" > "$D/person.json"
chmod 600 "$D/person.json"
echo "$N threads:"
env HOME="$D/home" VIBEBOOK_HOME="$D/vb" DECO_ORIGIN="$ORIGIN" DECO_PERSON_FILE="$D/person.json" DECO_NO_BROWSER=1 \
  DECO_ACTIVE_CONVOS=0 DECO_SIZE=1360x860 LANG=pt_BR.UTF-8 DECO_ROOM=r-big ${BIG_ENV:-DECO_FRAMES=$FRAMES ${BIG_ALL:+DECO_PROBE=steps DECO_PROBE_STEPS=wait:5,tap:filter_all,wait:100000}} "$APP" 2> "$D/app.err" | grep -E "^(first frame|frames)"
