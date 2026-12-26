#!/bin/bash
# A doc's room app first laid out below the fold still opens when scrolled in (decocms/chat-desktop: "Saúde e custos"
# stayed blank in the doc while it opened in the Apps panel). Against bench/session-mock.py `doc-apps`: the doc embeds
# apps/alto.html (blue) at its top and apps/baixo.html (green) under 30 paragraphs; the probe scrolls the doc down.
#   bench/doc-apps.sh [theme]   (default dark; the build in target/debug, or DECO_APP). macOS only (inline webviews).
# Shot: bench/out/doc-apps/<theme>/doc.png; passes when the green app's pixels are in it (python3 + Pillow).
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
THEME=${1:-dark}
OUT=$ROOT/bench/out/doc-apps/$THEME
rm -rf "$OUT"; mkdir -p "$OUT/home" "$OUT/vb"
python3 -I "$ROOT/bench/session-mock.py" "$OUT/port" "$OUT/mock.log" doc-apps &
MOCK=$!
trap 'kill $MOCK 2>/dev/null' EXIT
end=$((SECONDS+10))
until [ -s "$OUT/port" ]; do [ $SECONDS -ge $end ] && { echo "TIMEOUT: no mock"; exit 1; }; sleep 0.2; done
ORIGIN=http://127.0.0.1:$(cat "$OUT/port")
printf '{"origin":"%s","client_id":"fake-client","access_token":"fake-new-access","refresh_token":"fake-new-refresh","expires_at":%s}' \
  "$ORIGIN" "$(( $(date +%s) + 3600 ))" > "$OUT/person.json"
chmod 600 "$OUT/person.json"
env HOME="$OUT/home" VIBEBOOK_HOME="$OUT/vb" DECO_ORIGIN="$ORIGIN" DECO_PERSON_FILE="$OUT/person.json" DECO_THEME="$THEME" \
  DECO_NO_BROWSER=1 DECO_ACTIVE_CONVOS=0 DECO_SIZE=1200x760 LANG=${LANG:-pt_BR.UTF-8} DECO_ROOM=r-docapps \
  DECO_PROBE=steps DECO_PROBE_STEPS=wait:120,scroll:doc_text@-4000,wait:60,scroll:doc_text@-4000,wait:120 \
  DECO_SCREENSHOT="$OUT/doc.png" "$APP" > "$OUT/app.out" 2> "$OUT/app.err" &
pid=$! end=$((SECONDS+60))
while kill -0 "$pid" 2>/dev/null; do
  [ $SECONDS -ge $end ] && { echo "TIMEOUT"; kill "$pid"; break; }
  sleep 0.2
done
[ -s "$OUT/doc.png" ] || { echo "no doc.png (see $OUT)"; exit 1; }
python3 -I - "$OUT/doc.png" <<'PY' || exit 1
import sys
try:
    from PIL import Image
except ImportError:
    print(f"no Pillow: look at {sys.argv[1]}"); sys.exit(0)
im = Image.open(sys.argv[1]).convert("RGB")
px = im.get_flattened_data() if hasattr(im, "get_flattened_data") else im.getdata()
green = sum(1 for r, g, b in px if r < 30 and 150 < g < 190 and 120 < b < 160)
print(("ok" if green > 2000 else "FAIL: the app below the fold is blank") + f" ({green} green px, {sys.argv[1]})")
sys.exit(green <= 2000)
PY
