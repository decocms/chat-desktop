#!/bin/bash
# What the app really sends when you answer your Claude (src/askbar.rs): the app against bench/session-mock.py `asks`
# (loopback, fake tokens, temp homes: never a real account or a real request), each case's room.command bodies compared
# with what the web sends (decocms/chat web/features/composer/ComposerAsk.svelte, PermissionAsk.svelte).
#   bench/asks.sh [case,…]      (every case; the build in target/debug, or DECO_APP)
# Exits 1 when a case sent something else. One app at a time; every wait has a deadline.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
[ -x "$APP" ] || { echo "no app at $APP (cargo build, or DECO_APP=<binary>)" >&2; exit 2; }
WORK=$(mktemp -d); MOCK=; pid=
trap '[ -n "$pid" ] && kill "$pid" 2>/dev/null; [ -n "$MOCK" ] && kill "$MOCK" 2>/dev/null; rm -rf "$WORK"' EXIT
ONLY=${1:-}
fail=0
# case <name> <DECO_ROOM:room or DECO_HOME:1> <steps> <what it sends, one per line: "t key=value…">
case_() {
  local name=$1 room=$2 steps=$3 want=$4 d=$WORK/$1 end
  case ,${ONLY:-$name}, in *,$name,*) ;; *) return ;; esac
  mkdir -p "$d/home" "$d/vb"
  python3 -I "$ROOT/bench/session-mock.py" "$d/port" "$d/mock.log" asks > "$d/mock.out" 2>&1 &
  MOCK=$!; end=$((SECONDS+10))
  until [ -s "$d/port" ]; do [ $SECONDS -ge $end ] && { echo "TIMEOUT: no mock ($name)"; fail=1; return; }; sleep 0.2; done
  local origin; origin=http://127.0.0.1:$(cat "$d/port")
  printf '{"origin":"%s","client_id":"fake-client","access_token":"fake-new-access","refresh_token":"fake-new-refresh","expires_at":%s}' \
    "$origin" "$(( $(date +%s) + 3600 ))" > "$d/person.json"
  chmod 600 "$d/person.json"
  env HOME="$d/home" VIBEBOOK_HOME="$d/vb" DECO_ORIGIN="$origin" DECO_PERSON_FILE="$d/person.json" DECO_NO_BROWSER=1 \
    DECO_ACTIVE_CONVOS=0 DECO_SIZE=1200x760 LANG=pt_BR.UTF-8 "${room%%:*}=${room#*:}" DECO_PROBE=write_steps DECO_PROBE_STEPS="$steps" \
    DECO_SCREENSHOT="$d/end.png" "$APP" > "$d/app.out" 2> "$d/app.err" &
  pid=$!; end=$((SECONDS+60))
  while kill -0 "$pid" 2>/dev/null; do [ $SECONDS -ge $end ] && { echo "TIMEOUT: $name"; kill "$pid"; fail=1; break; }; sleep 0.2; done
  wait "$pid" 2>/dev/null; pid=
  kill "$MOCK" 2>/dev/null; wait "$MOCK" 2>/dev/null; MOCK=
  local got
  got=$(python3 -I - "$d/mock.log" <<'PY'
import json, sys
ids = {}
for line in open(sys.argv[1]):
    if not line.startswith("command "):
        continue
    c = json.loads(line[8:])
    t = c.pop("t")
    if t == "msg":
        assert c.pop("files") == [] and c.pop("sent_via") in ("mac", "windows", "linux") and c["client_id"], c
        # the same answer twice is the same send
        c["client_id"] = ids.setdefault(c["client_id"], len(ids) + 1)
    print(t, *(f"{k}={json.dumps(v, ensure_ascii=False)}" for k, v in sorted(c.items())))
PY
)
  if [ "$got" = "$want" ]; then echo "ok   $name"; else fail=1; printf 'FAIL %s\n  sent:\n%s\n  want:\n%s\n' "$name" "$got" "$want"; tail -3 "$d/app.err"; fi
}
W=wait:120
UP=hover:ask_option_0,wait:90   # once the item's request is on screen, past its guard (a busy machine loads it late)
msg() { echo "msg client_id=$1 reply_to=$2 text=\"$3\" thread=\"${4:-main}\""; }
RULE='approveRule.add host="loja-teste.example" tool="mcp__claude-in-chrome__navigate"'
case_ approve      DECO_ROOM:r-ask-bash "$W,tap:ask_option_0,wait:60" "$(msg 1 4 Aprovar)"
case_ deny         DECO_ROOM:r-ask-bash "$W,tap:ask_option_1,wait:60" "$(msg 1 4 Negar)"
case_ key          DECO_ROOM:r-ask-bash "$W,key:1,wait:60" "$(msg 1 4 Aprovar)"
case_ esc          DECO_ROOM:r-ask-bash "$W,key:Escape,wait:60" 'ask.dismiss id=4'
case_ close        DECO_ROOM:r-ask-bash "$W,tap:ask_close,wait:60" 'ask.dismiss id=4'
case_ always       DECO_ROOM:r-ask-site "$W,tap:ask_always,wait:60" "$RULE
$(msg 1 4 Aprovar)"
case_ rule-refused DECO_ROOM:r-ask-norule "$W,tap:ask_always,wait:60" "$RULE"
case_ retry        DECO_ROOM:r-ask-nomsg "$W,tap:ask_option_0,wait:60,tap:ask_option_0,wait:60" "$(msg 1 4 Aprovar)
$(msg 1 4 Aprovar)"
case_ typed-ok     DECO_ROOM:r-ask-bash "$W,tap:ask_option_2,wait:30,text:ok mas espera a Bia,wait:5,key:Enter,wait:60" "$(msg 1 4 "Negar: ok mas espera a Bia")"
case_ many         DECO_ROOM:r-ask-many "$W,tap:ask_option_0,wait:20,tap:ask_option_2,wait:20,tap:ask_option_0,wait:20,tap:ask_send_all,wait:60" "$(msg 1 4 Aprovar)
$(msg 2 5 Negar)
$(msg 3 6 BLACK15)"
case_ picks        DECO_ROOM:r-ask-question "$W,tap:ask_option_2,wait:10,tap:ask_option_0,wait:10,tap:ask_confirm,wait:60" "$(msg 1 4 "Início · Carrinho")"
case_ card-approve DECO_ROOM:r-ask-card "$W,tap:perm_aprovar,wait:60" "$(msg 1 4 Aprovar)"
case_ card-always  DECO_ROOM:r-ask-card "$W,tap:perm_always,wait:60" "approveRule.add host=null tool=\"Delete\"
$(msg 1 4 Aprovar)"
case_ rule-remove  DECO_ROOM:r-ask-rules "$W,key:Escape,wait:40,tap:people_button,wait:90,tap:rule_remove_0,wait:60" 'ask.dismiss id=4
approveRule.del host="loja-teste.example" tool="mcp__claude-in-chrome__navigate"'
case_ inbox        DECO_HOME:1 "$W,tap:home_card_0,$UP,tap:ask_option_0,wait:60" "$(msg 1 4 Aprovar e1)"
case_ inbox-esc    DECO_HOME:1 "$W,tap:home_card_0,$UP,key:Escape,wait:60" 'ask.dismiss id=4'
case_ nothing      DECO_ROOM:r-ask-done "$W" ""
exit $fail
