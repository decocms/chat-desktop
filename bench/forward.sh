#!/bin/bash
# Forwarding messages (src/forward.rs, src/forward_ui.rs; web features/forward) against bench/session-mock.py `forward`:
# temp files and fake tokens only, never the person's session file, clipboard or a real server.
#   bench/forward.sh [out dir]      (default bench/out/forward; the build in target/debug, or DECO_APP)
# Each run picks messages by clicks and keys, and the mock's log must have what the app sent and nothing more:
#   send   : one message, then a Shift+click range with two files → the DM with Bia: both files read and uploaded there,
#            the counts event, and the `msg` only once Enter is pressed (the package after "Encaminhado de Produto")
#   wait   : the same without Enter: no command
#   thread : to a thread of this same room, by the arrows and Enter
#   search : a thread of another room, found by the search
#   copy   : Copiar: the event says clipboard; no file is read
#   refuse : a file that fails: nothing uploaded, no event, the picker says which
#   esc    : Esc in the picker keeps the selection, Esc again ends it: nothing sent
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
OUT=${1:-$ROOT/bench/out/forward}
rm -rf "$OUT"; mkdir -p "$OUT"; OUT=$(cd "$OUT" && pwd)
[ -x "$APP" ] || { echo "no app at $APP" >&2; exit 2; }
MOCK=
trap '[ -n "$MOCK" ] && kill "$MOCK" 2>/dev/null' EXIT
fail=0
START=wait:90,hover:target,wait:5,tap:tb_forward,wait:15

run() { # name, message to start on, steps, then env for the mock
  local name=$1 msg=$2 steps=$3; shift 3
  local d=$OUT/$name; mkdir -p "$d/home" "$d/vb"
  env "$@" python3 -I "$ROOT/bench/session-mock.py" "$d/port" "$d/mock.log" forward > "$d/mock.out" 2>&1 &
  MOCK=$!
  local end=$((SECONDS+10))
  until [ -s "$d/port" ]; do [ $SECONDS -ge $end ] && { echo "TIMEOUT: no mock for $name"; fail=1; return; }; sleep 0.2; done
  local origin; origin=http://127.0.0.1:$(cat "$d/port")
  printf '{"origin":"%s","client_id":"fake-client","access_token":"fake-new-access","refresh_token":"fake-new-refresh","expires_at":%s}' \
    "$origin" "$(( $(date +%s) + 3600 ))" > "$d/person.json"
  chmod 600 "$d/person.json"
  env HOME="$d/home" VIBEBOOK_HOME="$d/vb" DECO_ORIGIN="$origin" DECO_PERSON_FILE="$d/person.json" DECO_THEME=light \
    DECO_NO_BROWSER=1 DECO_ACTIVE_CONVOS=0 DECO_SIZE=1360x860 LANG=pt_BR.UTF-8 DECO_ROOM=r-produto DECO_PROBE=write_steps \
    DECO_PROBE_MSG="$msg" DECO_PROBE_STEPS="$steps" DECO_SCREENSHOT="$d.png" "$APP" > "$d/app.out" 2> "$d/app.err" &
  local pid=$!; end=$((SECONDS+90))
  while kill -0 "$pid" 2>/dev/null; do
    [ $SECONDS -ge $end ] && { echo "TIMEOUT: $name"; kill "$pid"; fail=1; break; }
    sleep 0.2
  done
  wait "$pid" 2>/dev/null
  kill "$MOCK" 2>/dev/null; wait "$MOCK" 2>/dev/null; MOCK=
  [ -s "$d.png" ] || { echo "FAIL $name: no picture"; tail -5 "$d/app.err"; fail=1; }
}
has() { if grep -qE -- "$2" "$OUT/$1/mock.log"; then echo "ok   $1: $3"; else echo "FAIL $1: $3"; fail=1; fi; }
hasnt() { if grep -qE -- "$2" "$OUT/$1/mock.log"; then echo "FAIL $1: $3"; fail=1; else echo "ok   $1: $3"; fi; }

DM=dm000000000000000000b1
FIND=tap:forward_open,wait:20,text:bia,wait:60 # the DM with Bia, by name: the list is longer than the picker
RANGE=$START,shift-tap:forward_pick_36,wait:10,$FIND
run send 32 "$RANGE,tap:forward_to_$DM:main,wait:150,key:Enter,wait:60"
has send '^GET /api/books/r-produto/files/f-print new$' "the picture is read from the source room"
has send '^GET /api/books/r-produto/files/f-plano new$' "the PDF too"
has send "^UPLOAD /api/books/$DM/files new plano-do-evento.png image/png " "the picture is uploaded to the destination"
has send "^UPLOAD /api/books/$DM/files new plano.pdf application/pdf 23 " "the PDF too"
has send '^FORWARDED /api/books/r-produto/forwarded new \{"files":2,"n":3,"range":true,"thread":false,"to":"dm"\}$' "the counts event: 3 messages (not the reminder), 2 files"
has send '^command .*"files": \["up-plano-do-evento.png", "up-plano.pdf"\].*"t": "msg".*"text": "Encaminhado de Produto\\n> \*\*Ana Teste\*\* · ..:.., ../../....\\n> Consegui! Fechei o orçamento com o salão\.\\n>\\n> Ficou em duas parcelas\.\\n>\\n> \*\*Bia' "Enter sends it as a message"
has send '^command .*> Anexos: plano-do-evento.png, plano.pdf"' "with the files' names at the end"
hasnt send 'Lembrete: confirmar' "the reminder in the range stays out"

run wait 32 "$RANGE,tap:forward_to_$DM:main,wait:150"
has wait "^UPLOAD /api/books/$DM/files new plano.pdf " "the files wait in the composer"
hasnt wait '^command .*"t": "msg"' "nothing is sent before Enter"

run thread 34 "$START,tap:forward_open,wait:20,key:ArrowDown,wait:3,key:Enter,wait:60,key:Enter,wait:60"
has thread '^FORWARDED .*\{"files":0,"n":1,"range":false,"thread":true,"to":"same"\}$' "the counts event: a thread of this room"
has thread '^command .*"t": "msg".*"text": "Encaminhado de Produto\\n> .*Boa! A primeira é em dezembro\?", "thread": "e1"' "Enter sends it in that thread"

run search 34 "$START,tap:forward_open,wait:20,text:pagam,wait:90,tap:forward_to_room-expiry:x1,wait:90"
has search '^GET /api/search\?q=pagam new$' "the threads are searched"
has search '^FORWARDED .*"thread":true,"to":"room"\}$' "the counts event: a thread of another room"

run copy 36 "$START,tap:forward_pick_34,wait:5,tap:forward_copy,wait:30"
has copy '^FORWARDED .*\{"files":2,"n":2,"range":false,"thread":false,"to":"clipboard"\}$' "the counts event: clipboard"
hasnt copy '^command .*"t": "msg"|^UPLOAD ' "nothing is sent"

run refuse 36 "$START,$FIND,tap:forward_to_$DM:main,wait:60" FORWARD_FAIL=f-plano
has refuse '^GET /api/books/r-produto/files/f-plano new$' "the PDF was asked for, and failed"
hasnt refuse '^UPLOAD |^FORWARDED |^command .*"t": "msg"' "a file that fails: nothing goes"

run esc 34 "$START,tap:forward_open,wait:20,key:Escape,wait:10,tap:forward_pick_32,wait:5,key:Escape,wait:20"
hasnt esc '^UPLOAD |^FORWARDED |^command .*"t": "msg"' "Esc: nothing goes"

[ $fail = 0 ] && echo "ok ($OUT)" || { echo "FAILED (see $OUT)"; exit 1; }
