#!/bin/bash
# The menu built in Rust (the default, src/tray_menu.rs + src/app_update.rs) end to end, with bench/fake-core.sh as
# the core and a loopback "origin" (python3's http.server over a temp folder: /api/tray/latest and a fake setup.sh that
# only writes a line and exits 1). Temp HOME and CLI folder: never the person's session, the real CLI, setup.sh or
# /Applications. macOS (the scripted steps run on the root window; Linux and Windows run the unit tests).
#   bench/tray-menu.sh            (the build in target/debug; DECO_APP=<exe> for another)
# Checks: the feed's `notes` are read (the update card's bullets); a quiet check lights "Instalar atualização · deco.chat 9.9.9"; check → Procurando… → the install line;
# update → Instalando… → setup.sh ran with the full PATH and logged → "A instalação do app parou. Tentar de novo";
# "Entrar no deco.chat…" runs the CLI's `login` (the icon lights); quit stops the core. Then an update's
# app-updated.json: "Atualizado" (read before the core starts), back to "Procurar atualizações" after 30 s.
# Then the fake as the bundled CLI (`watch --app` when its help names it, else `--menu`), DECO_TRAY_MENU=0 (the core's menu, clicks to the core) and the panel's PNG, light and dark, in bench/out/tray-menu/
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
OUT=$ROOT/bench/out/tray-menu
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)
rm -rf "$OUT"; mkdir -p "$OUT/origin/api/tray" "$OUT/home" "$OUT/cli"
FAIL=0
check() { if grep -qF -- "$2" "$1"; then echo "ok: $3"; else echo "FAIL: $3 ($2 not in $1)"; FAIL=1; fi; }

cat > "$OUT/origin/setup.sh" <<EOF
echo "fake setup.sh ran, DECO_CHAT_APP=[\$DECO_CHAT_APP] PATH=\$PATH" >> "$OUT/setup-ran.txt"
exit 1
EOF
python3 -I -c '
import http.server, socketserver, sys, os, functools
h = functools.partial(http.server.SimpleHTTPRequestHandler, directory=sys.argv[1])
with socketserver.TCPServer(("127.0.0.1", 0), h) as s:
    open(sys.argv[2], "w").write(str(s.server_address[1]))
    s.serve_forever()
' "$OUT/origin" "$OUT/port" > "$OUT/origin.log" 2>&1 &
SERVER=$!
end=$((SECONDS+10))
until [ -s "$OUT/port" ]; do
  [ $SECONDS -ge $end ] && { echo "TIMEOUT: the origin never wrote its port"; kill "$SERVER"; exit 1; }
  sleep 0.2
done
ORIGIN=http://127.0.0.1:$(cat "$OUT/port")

# run <name> <steps> [extra env…]: the app with the fake core, until its last step quits it (90 s at most)
run() {
  local NAME=$1 STEPS=$2; shift 2
  local CORE="DECO_CHAT_TRAY_CORE=sh $ROOT/bench/fake-core.sh"
  [ -n "${CLI:-}" ] && CORE="DECO_CHAT_TRAY_CLI=$CLI" # the fake as the bundled CLI: probed, run as `watch --app|--menu`
  env "$CORE" FAKE_CORE_LOG="$OUT/$NAME.core.log" FAKE_CORE_UPDATE=0 \
    HOME="$OUT/home" VIBEBOOK_HOME="$OUT/cli" DECO_ORIGIN="$ORIGIN" DECO_ROOM=x DECO_SKELETON=1 DECO_TRAY_CLICK="$STEPS" "$@" \
    "$APP" > "$OUT/$NAME.log" 2>&1 &
  local PID=$! end=$((SECONDS+90))
  while kill -0 "$PID" 2>/dev/null; do
    [ $SECONDS -ge $end ] && { echo "TIMEOUT: $NAME still running, stopping it"; kill "$PID"; FAIL=1; break; }
    sleep 1
  done
}

# with what is new (release.json's `notes`, passed on by decocms/chat): a bad entry is skipped, the rest read
echo '{"version":"9.9.9","tag":"v9.9.9","assets":{},"notes":[{"version":"9.9.9","pt":["Novidade"],"en":["New"]},{"version":"x","pt":["ruim"]},{"version":"9.9.8","pt":[]},{"version":"9.9.7","pt":["Outra"]}]}' > "$OUT/origin/api/tray/latest"
run update wait,check,wait,update,wait,wait,login,wait,quit
L=$OUT/update.log
check "$L" "update: notes of 9.9.9, 9.9.7" "the feed's notes are read, the bad ones left out"
check "$L" "Entrar no deco.chat… | Instalar atualização · deco.chat 9.9.9 | Abrir o deco.chat | Sair] icon off" "a quiet check lights the install line; no CLI session: Entrar, icon off"
check "$L" "Procurando atualizações…" "check: Procurando…"
check "$L" "Instalando atualização…" "update: Instalando…"
check "$L" "A instalação do app parou. Tentar de novo" "setup.sh ended before replacing the app: the retry line"
check "$OUT/setup-ran.txt" "fake setup.sh ran" "setup.sh came from the origin and ran"
check "$OUT/setup-ran.txt" "$OUT/home/.local/bin" "setup.sh got the full PATH"
check "$OUT/cli/app-update.log" "app $VERSION -> 9.9.9: f=\$(mktemp)" "app-update.log names the update"
check "$OUT/cli/app-update.log" "exit 1" "app-update.log has setup.sh's exit"
check "$OUT/update.core.log" "login" "Entrar runs the CLI's login"
check "$L" "Abrir o deco.chat | Sair] icon on" "after the login: no Entrar, icon on"
check "$OUT/update.core.log" '{"click":"quit"}' "Sair stops the core"

echo "{\"version\":\"$VERSION\",\"tag\":\"v$VERSION\",\"assets\":{}}" > "$OUT/origin/api/tray/latest"
rm -f "$OUT/cli/session.json"
printf '{"to":"%s","at":%s}' "$VERSION" "$(($(date +%s) * 1000))" > "$OUT/cli/app-updated.json"
run updated wait,wait,wait,wait,wait,wait,wait,wait,wait,wait,wait,check,wait,quit
L=$OUT/updated.log
check "$L" "deco.chat $VERSION | Entrar no deco.chat… | Atualizado |" "after an update: Atualizado"
check "$L" "| Procurar atualizações |" "30 s later: Procurar atualizações"
check "$L" "| Procurando atualizações… |" "check: Procurando…"
if grep -q "app-updated.json was still there" "$OUT/updated.core.log"; then echo "FAIL: the core saw app-updated.json"; FAIL=1; else echo "ok: app-updated.json read before the core started"; fi
[ -e "$OUT/cli/app-updated.json" ] && { echo "FAIL: app-updated.json not deleted"; FAIL=1; }

# the fake as the bundled CLI (decocms/chat#909): `watch --app` when its help names it, else `watch --menu`
mkdir -p "$OUT/bin"
printf '#!/bin/sh\nexec sh "%s/bench/fake-core.sh" "$@"\n' "$ROOT" > "$OUT/bin/deco-chat"
chmod +x "$OUT/bin/deco-chat"
CLI=$OUT/bin/deco-chat
run app wait,quit
check "$OUT/app.core.log" "help help watch" "the bundled CLI's help is probed"
check "$OUT/app.log" "tray: deco-chat watch --app" "a CLI with --app: watch --app"
check "$OUT/app.core.log" "args: watch --app" "the CLI ran as watch --app"
check "$OUT/app.core.log" '{"click":"quit"}' "Sair tells watch --app to quit"
check "$OUT/app.log" "| Abrir o deco.chat |" "watch --app: the menu built here is drawn"
run old wait,quit FAKE_CORE_APP=0
check "$OUT/old.log" "has no --app" "a CLI without --app: probed"
check "$OUT/old.core.log" "args: watch --menu" "a CLI without --app: watch --menu"
run hatch wait,quit DECO_TRAY_MENU=0
check "$OUT/hatch.core.log" "args: watch --menu" "DECO_TRAY_MENU=0: watch --menu"
if grep -q "help watch" "$OUT/hatch.core.log"; then echo "FAIL: DECO_TRAY_MENU=0 probed the CLI"; FAIL=1; else echo "ok: DECO_TRAY_MENU=0: no probe"; fi
unset CLI

# the escape hatch: DECO_TRAY_MENU=0 draws the core's menu and sends it every click, as before
run off desktop:browser,row,quit DECO_TRAY_MENU=0 FAKE_CORE_UPDATE=1
if grep -q "tray: menu \[" "$OUT/off.log"; then echo "FAIL: DECO_TRAY_MENU=0 still built the menu"; FAIL=1; else echo "ok: DECO_TRAY_MENU=0: the core's menu"; fi
check "$OUT/off.core.log" '{"click":"open"}' "DECO_TRAY_MENU=0: the browser item goes to the core as open"
check "$OUT/off.core.log" '{"click":"update"}' "DECO_TRAY_MENU=0: the foot's row sends the core's update"
check "$OUT/off.core.log" '{"click":"quit"}' "DECO_TRAY_MENU=0: quit goes to the core"

printf '{"access_token":"ana@example.test:fake:test","origin":"http://127.0.0.1:9"}' > "$OUT/cli/session.json"
echo '{"version":"9.9.9","tag":"v9.9.9","assets":{}}' > "$OUT/origin/api/tray/latest"
for THEME in light dark; do
  env DECO_CHAT_TRAY_CORE="sh $ROOT/bench/fake-core.sh" FAKE_CORE_UPDATE=0 HOME="$OUT/home" VIBEBOOK_HOME="$OUT/cli" \
    DECO_ORIGIN="$ORIGIN" DECO_ROOM=x DECO_SKELETON=1 DECO_TRAY_PANEL=demo DECO_THEME=$THEME DECO_SCREENSHOT="$OUT/panel-$THEME.png" \
    "$APP" > "$OUT/panel-$THEME.log" 2>&1 &
  PID=$! end=$((SECONDS+60))
  while kill -0 "$PID" 2>/dev/null; do
    [ $SECONDS -ge $end ] && { echo "TIMEOUT: panel $THEME"; kill "$PID"; FAIL=1; break; }
    sleep 1
  done
  [ -s "$OUT/panel-$THEME.png" ] && echo "ok: $OUT/panel-$THEME.png" || { echo "FAIL: no panel-$THEME.png"; FAIL=1; }
done

kill "$SERVER" 2>/dev/null
[ $FAIL = 0 ] && echo "all ok" || echo "FAILED"
exit $FAIL
