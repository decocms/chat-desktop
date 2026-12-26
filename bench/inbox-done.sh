#!/bin/bash
# ⌘⇧E beside the Inbox (Gui, room b1e9be13fb69 msg 8844): a thread opened from Pra você, marked done with ⌘⇧E, leaves the
# list and the row under it opens; pressed again and again, one done after another. session-mock.py `smart` with
# SMART_MORE=1 (four rows: Onboarding novo, Ícones do menu, Proposta Acme, Paleta do site). Temp files and fake tokens only.
#   bench/inbox-done.sh [theme]      (default light; the build in target/debug, or DECO_APP)
# Shots in bench/out/inbox-done/<theme>/: open.png (the first row open beside the list), done1.png (⌘⇧E: it left,
# "Ícones do menu" opens), done3.png (⌘⇧E three times: only "Paleta do site" left, open), hint.png (the status pill's
# hover: "Marcar como feita" and its keys in gray), hint-menu.png (the open row's menu: Marcar como feita ⌘⇧E).
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
THEME=${1:-light}
[[ $THEME =~ ^(light|dark)$ ]] || { echo "theme: light or dark" >&2; exit 2; }
OUT=$ROOT/bench/out/inbox-done/$THEME
rm -rf "$OUT"; mkdir -p "$OUT"
SMART_MORE=1 python3 -I "$ROOT/bench/session-mock.py" "$OUT/port" "$OUT/mock.log" smart &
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
    DECO_NO_BROWSER=1 DECO_ACTIVE_CONVOS=0 DECO_SIZE=1200x760 LANG=pt_BR.UTF-8 LC_ALL=pt_BR.UTF-8 "$@" DECO_SCREENSHOT="$OUT/$name.png" \
    "$APP" > "$d/app.out" 2> "$d/app.err" &
  local pid=$! end=$((SECONDS+60))
  while kill -0 "$pid" 2>/dev/null; do
    [ $SECONDS -ge $end ] && { echo "TIMEOUT: $name"; kill "$pid"; fail=1; break; }
    sleep 0.2
  done
  wait "$pid" 2>/dev/null
}

GO=wait:120,tap:smart_row_${ROW:-2},wait:60
E=cmd-shift:E,wait:40
shot open DECO_SMART=1 DECO_PROBE=steps DECO_PROBE_STEPS=$GO,hover:chat_panel,wait:20
shot done1 DECO_SMART=1 DECO_PROBE=steps DECO_PROBE_STEPS=$GO,$E,hover:chat_panel,wait:20
shot done3 DECO_SMART=1 DECO_PROBE=steps DECO_PROBE_STEPS=$GO,$E,$E,$E,hover:chat_panel,wait:20
shot hint DECO_SMART=1 DECO_PROBE=steps DECO_PROBE_STEPS=$GO,hover:status_pill,wait:60
shot hint-menu DECO_SMART=1 DECO_PROBE=steps DECO_PROBE_STEPS=$GO,rclick:smart_row_${ROW:-2},wait:20,hover:inbox_menu_status,wait:20
for f in open done1 done3 hint hint-menu; do [ -s "$OUT/$f.png" ] || { echo "no $f.png (see $OUT/$f)"; fail=1; }; done
[ $fail = 0 ] && echo "ok ($OUT)" || { echo "FAILED (see $OUT)"; exit 1; }
