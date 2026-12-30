#!/bin/bash
# "Ditar texto" (src/dictation.rs) in the app against bench/session-mock.py's `/stt`: temp homes and fake tokens only,
# never the person's session or the real microphone (a scripted run's voice is DECO_CALL_AUDIO, a generated tone).
# Needs a display: CI runs it on Linux under Xvfb (calls.yml); a macOS runner draws no frames.
#   bench/dictation.sh [out dir]   (default bench/out/dictation; the app in DECO_APP, else target/debug: build it with
#                                   `--features calls`, or every run says "Não deu para ditar.")
# Each run clicks through the composer, and the mock's log must have what the app sent and nothing more:
#   menu : + → Ditar texto, 1.5 s, Parar de ditar → one POST /stt with a WAV, lang=pt and the room's prompt; the text
#          lands in the field (the PNG), nothing sent as a message
#   mic  : the same from the field's mic
#   esc  : Esc while it listens → no /stt, no message
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
OUT=${1:-$ROOT/bench/out/dictation}
rm -rf "$OUT"; mkdir -p "$OUT"; OUT=$(cd "$OUT" && pwd)
[ -x "$APP" ] || { echo "no app at $APP" >&2; exit 2; }
python3 -I - "$OUT/tone.wav" <<'PY'
import math, struct, sys, wave
w = wave.open(sys.argv[1], "wb"); w.setnchannels(1); w.setsampwidth(2); w.setframerate(16000)
w.writeframes(b"".join(struct.pack("<h", int(9000 * math.sin(2 * math.pi * 440 * i / 16000))) for i in range(16000)))
w.close()
PY
MOCK=
trap '[ -n "$MOCK" ] && kill "$MOCK" 2>/dev/null' EXIT
fail=0

run() { # name, steps
  local name=$1 steps=$2
  local d=$OUT/$name; mkdir -p "$d/home" "$d/vb"
  python3 -I "$ROOT/bench/session-mock.py" "$d/port" "$d/mock.log" groups > "$d/mock.out" 2>&1 &
  MOCK=$!
  local end=$((SECONDS+10))
  until [ -s "$d/port" ]; do [ $SECONDS -ge $end ] && { echo "TIMEOUT: no mock for $name"; fail=1; return; }; sleep 0.2; done
  local origin; origin=http://127.0.0.1:$(cat "$d/port")
  printf '{"origin":"%s","client_id":"fake-client","access_token":"fake-new-access","refresh_token":"fake-new-refresh","expires_at":%s}' \
    "$origin" "$(( $(date +%s) + 3600 ))" > "$d/person.json"
  chmod 600 "$d/person.json"
  env HOME="$d/home" VIBEBOOK_HOME="$d/vb" DECO_ORIGIN="$origin" DECO_PERSON_FILE="$d/person.json" DECO_THEME=light \
    DECO_NO_BROWSER=1 DECO_ACTIVE_CONVOS=0 DECO_SIZE=1360x860 LANG=pt_BR.UTF-8 DECO_ROOM=r-produto DECO_PROBE=steps \
    DECO_CALL_AUDIO="$OUT/tone.wav" DECO_PROBE_STEPS="$steps" DECO_SCREENSHOT="$d.png" "$APP" > "$d/app.out" 2> "$d/app.err" &
  local pid=$!; end=$((SECONDS+90))
  while kill -0 "$pid" 2>/dev/null; do
    [ $SECONDS -ge $end ] && { echo "TIMEOUT: $name"; kill "$pid"; fail=1; break; }
    sleep 0.2
  done
  wait "$pid" 2>/dev/null
  kill "$MOCK" 2>/dev/null; wait "$MOCK" 2>/dev/null; MOCK=
  [ -s "$d.png" ] || { echo "FAIL $name: no picture"; tail -5 "$d/app.err"; fail=1; }
  grep -h '^dictation' "$d/app.err" | sed "s/^/     $name: /"
}
has() { if grep -qE -- "$2" "$OUT/$1/mock.log"; then echo "ok   $1: $3"; else echo "FAIL $1: $3"; fail=1; fi; }
hasnt() { if grep -qE -- "$2" "$OUT/$1/mock.log"; then echo "FAIL $1: $3"; fail=1; else echo "ok   $1: $3"; fi; }

STT='^POST /api/books/r-produto/stt\?lang=pt&prompt=Conversa%20no%20deco\.chat'
# frames are not time: each wait is long enough at the probe's pace, the stop comes after the tone was heard
run menu "wait:90,tap:composer_more,wait:20,tap:composer_dictate,wait:240,tap:dictation_stop,wait:240"
has menu "$STT.* audio/wav [0-9]+ bytes b'RIFF'" "one transcription, a WAV, the room's prompt"
hasnt menu '"t": "msg"' "nothing is sent"
run mic "wait:90,tap:composer_mic,wait:240,tap:dictation_stop,wait:240"
has mic "$STT.* audio/wav [0-9]+ bytes b'RIFF'" "the mic dictates the same"
hasnt mic '"t": "msg"' "nothing is sent"
run esc "wait:90,tap:composer_mic,wait:240,key:Escape,wait:120"
hasnt esc '/stt' "Esc throws the audio away: no transcription"
hasnt esc '"t": "msg"' "nothing is sent"
echo "pictures: $OUT/*.png"
exit $fail
