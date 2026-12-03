#!/bin/bash
# The person session expiring while the app is open (person.rs Expired), against bench/session-mock.py: temp files and
# fake tokens only, never the person's session file or a real server.
#   bench/session-expiry.sh [all | <mode> <theme> [probe] [shot]]      (default: all, the build in target/debug)
# Modes: refuse (the refresh token is dead: the "Sua sessão expirou · Entrar de novo" bar, the session file forgotten),
# down (the token endpoint answers 503: not expired, the file stays), dead (nothing listens: "Offline", not expired),
# relogin (refused, then DECO_PROBE=session_relogin clicks "Entrar de novo" and this script answers the loopback
# callback as the browser would: /realtime reconnects and the room is read again over /api/rpc with the new token, no
# relaunch).
# Output: bench/out/session/<mode>-<theme>/{shot.png,app.out,app.err,mock.log}.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}

run() {
  local MODE=$1 THEME=$2 PROBE=${3:-} SHOT=${4:-}
  # names that go into a path that is deleted: only the documented ones
  [[ $MODE =~ ^(refuse|down|dead|relogin)$ && $THEME =~ ^(light|dark)$ ]] && [[ ( $MODE = relogin && $PROBE = session_relogin ) || ( $MODE != relogin && -z $PROBE ) ]] || { echo "unknown mode/theme/probe: $*" >&2; return 2; }
  local OUT=$ROOT/bench/out/session/$MODE-$THEME${PROBE:+-probe}
  rm -rf "$OUT"; mkdir -p "$OUT/home" "$OUT/vb" "$OUT/cache/rooms/ana@example.test"
  local MOCK_PID= ORIGIN=http://127.0.0.1:9
  if [ "$MODE" != dead ]; then
    python3 -I "$ROOT/bench/session-mock.py" "$OUT/port" "$OUT/mock.log" "$MODE" &
    MOCK_PID=$!
    local end=$((SECONDS+10))
    until [ -s "$OUT/port" ]; do
      [ $SECONDS -ge $end ] && { echo "TIMEOUT: the mock never wrote its port"; kill "$MOCK_PID"; return 1; }
      sleep 0.2
    done
    ORIGIN=http://127.0.0.1:$(cat "$OUT/port")
  fi
  # the CLI session only names the account (its rooms' cache); the person's ran out an hour ago, its refresh token fake
  printf '{"origin":"%s","access_token":"ana@example.test:fakegrant:fakesecret","expires_at":%s}' "$ORIGIN" "$(( ($(date +%s) + 30*86400) * 1000 ))" > "$OUT/vb/session.json"
  printf '{"origin":"%s","client_id":"fake-client","access_token":"fake-old-access","refresh_token":"fake-old-refresh","expires_at":%s}' "$ORIGIN" "$(( $(date +%s) - 3600 ))" > "$OUT/person.json"
  chmod 600 "$OUT/person.json"
  local NOW; NOW=$(date -u +%Y-%m-%dT%H:%M:%SZ)
  cat > "$OUT/cache/rooms/ana@example.test/room-expiry.json" <<EOF
{"room_id":"room-expiry","title":"Sala de teste","doc":"# Sala de teste\n\nO que já estava aqui continua visível com a sessão expirada.","epics":[],
 "messages":[
  {"id":1,"at":"$NOW","from":"Bia Teste <bia@example.test>","text":"Bom dia! Subi a versão nova do app."},
  {"id":2,"at":"$NOW","from":"Ana Teste <ana@example.test>","text":"Valeu, vou testar agora."},
  {"id":3,"at":"$NOW","from":"Bia Teste <bia@example.test>","text":"Me conta se o login segura depois de uma hora."}],
 "pins":[],"members":["ana@example.test @ana","bia@example.test @bia"]}
EOF
  local ENVV=(HOME="$OUT/home" VIBEBOOK_HOME="$OUT/vb" DECO_ORIGIN="$ORIGIN" DECO_PERSON_FILE="$OUT/person.json"
    DECO_CACHE_DIR="$OUT/cache" DECO_ROOM=room-expiry DECO_THEME="$THEME" DECO_NO_BROWSER=1 LANG=${LANG:-pt_BR.UTF-8})
  [ -n "$PROBE" ] && ENVV+=(DECO_PROBE="$PROBE")
  { [ -z "$PROBE" ] || [ -n "$SHOT" ]; } && ENVV+=(DECO_SCREENSHOT="$OUT/shot.png")
  env "${ENVV[@]}" "$APP" > "$OUT/app.out" 2> "$OUT/app.err" &
  local APP_PID=$! end=$((SECONDS+60)) answered=
  while kill -0 "$APP_PID" 2>/dev/null; do
    if [ $SECONDS -ge $end ]; then echo "TIMEOUT: the app did not finish in 60 s"; kill "$APP_PID"; break; fi
    if [ "$MODE" = relogin ] && [ -z "$answered" ] && grep -q '^LOGIN_URL ' "$OUT/app.out"; then
      # what the browser does after the consent: the loopback callback with a code and the app's state
      local url cb
      url=$(grep '^LOGIN_URL ' "$OUT/app.out" | head -1 | cut -d' ' -f2)
      cb=$(python3 -I -c 'import sys,urllib.parse as u; q=u.parse_qs(u.urlparse(sys.argv[1]).query); print(q["redirect_uri"][0]+"?code=fake-code&state="+u.quote(q["state"][0]))' "$url")
      curl -s -o /dev/null "$cb"; answered=1
    fi
    sleep 0.2
  done
  wait "$APP_PID" 2>/dev/null
  [ -n "$MOCK_PID" ] && { kill "$MOCK_PID"; wait "$MOCK_PID" 2>/dev/null; }
  local file; file=$([ -f "$OUT/person.json" ] && echo kept || echo forgotten)
  local expired; expired=$(grep -c 'refused the refresh' "$OUT/app.err")
  echo "$MODE/$THEME: expired=$expired session-file=$file $(grep -h '"probe"' "$OUT/app.out")"
  [ -f "$OUT/mock.log" ] && sort "$OUT/mock.log" | uniq -c | sed 's/^/    /'
  case $MODE in
    refuse) [ "$expired" = 1 ] && [ "$file" = forgotten ] ;;
    down | dead) [ "$expired" = 0 ] && [ "$file" = kept ] ;;
    relogin) grep -q '"pass":true' "$OUT/app.out" && grep -q 'GET /realtime new' "$OUT/mock.log" && grep -q 'POST /api/rpc room.get new' "$OUT/mock.log" ;;
    *) false ;;
  esac && echo "    ok" || { echo "    FAILED (see $OUT)"; return 1; }
}

if [ "${1:-all}" = all ]; then
  fail=0
  run refuse light || fail=1
  run refuse dark || fail=1
  run down light || fail=1
  run dead light || fail=1
  run relogin light session_relogin || fail=1
  exit $fail
fi
run "$@"
