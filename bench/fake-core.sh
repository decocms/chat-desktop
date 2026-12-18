#!/bin/sh
# A stand-in for the deco.chat menu bar core (`deco-chat tray`) for tests of src/tray.rs and src/panel.rs: never run the
# real one from a test (it starts and stops the runner of Claudes). Writes menu frames as the core does (account,
# version, the update line, open, quit), appends every click line to $FAKE_CORE_LOG, and exits on {"click":"quit"}.
#   DECO_CHAT_TRAY_CORE="sh bench/fake-core.sh" FAKE_CORE_LOG=/tmp/clicks.log cargo run
# The update line walks the core's states: FAKE_CORE_UPDATE=1 (default) starts at "Instalar atualização · deco.chat
# 9.9.9", 0 at "Procurar atualizações"; a click on check shows "Procurando…" for 1 s, then the update (or "Atualizado"
# with FAKE_CORE_LATEST=1); a click on update shows "Instalando atualização…". LANG=en*: English labels, as the core's.
# FAKE_CORE_QUIT_AFTER=<s>: quits by itself after s seconds.
# `login` (the menu built in Rust, the default, runs the core's words + `login` for "Entrar no deco.chat…"):
# writes a fake CLI session (test token, never a real one) into $VIBEBOOK_HOME, deletes its needs-login.json, logs
# "login", exits (FAKE_LOGIN_FAIL=1: exits 1, nothing written).
# FAKE_CORE_FAIL=1: the core fails at start as when herdr-core `hc` can't run (a line on stderr, exit 1), unless
# $FAKE_CORE_FAIL_ONCE (a file) exists: then it deletes it, fails, and the next start works ("Tentar de novo").
LOG="${FAKE_CORE_LOG:-/dev/null}"
if [ "${FAKE_CORE_FAIL:-0}" = 1 ] && [ "${1:-}" != login ] && [ "${1:-}" != help ] && [ "${1:-}" != call ]; then
  if [ -z "${FAKE_CORE_FAIL_ONCE:-}" ] || [ -e "$FAKE_CORE_FAIL_ONCE" ]; then
    [ -n "${FAKE_CORE_FAIL_ONCE:-}" ] && rm -f "$FAKE_CORE_FAIL_ONCE"
    echo "fail at start" >> "$LOG"
    echo "deco-chat: herdr-core (hc) did not start: exit status 127" >&2
    exit 1
  fi
fi
# As the bundled CLI (DECO_CHAT_TRAY_CLI, a wrapper that runs this): `help watch` names --app unless FAKE_CORE_APP=0
# (a CLI before decocms/chat#909); `watch --app` prints nothing and ends with its stdin or a quit line.
if [ "${1:-}" = help ]; then
  echo "help $*" >> "$LOG"
  if [ "${FAKE_CORE_APP:-1}" = 1 ]; then
    echo "  deco-chat watch [--verbose] [--json] [--menu | --app]"
  else
    echo "  deco-chat watch [--verbose] [--json] [--menu]"
  fi
  [ -n "${FAKE_DOCTOR:-}" ] && echo "  deco-chat doctor [--json] [--fix]"
  exit 0
fi
[ $# -gt 0 ] && [ "$1" != login ] && echo "args: $*" >> "$LOG"
# `doctor --json [--fix]` (decocms/chat#1420, the app's doctor.rs): FAKE_DOCTOR unset answers as a CLI before it
# (no such command, exit 1); else the report of a computer where Claude Code is `missing` (not installed, --fix can),
# `loggedout` (installed, `claude auth login`), `plugin` (logged in, the plugin missing) or `ok`. --fix sleeps
# FAKE_DOCTOR_FIX_SECS (default 2) and answers FAKE_DOCTOR_FIXED's report (default `loggedout`: Claude Code installed,
# its login is the person's; later reports keep it).
if [ "${1:-}" = doctor ]; then
  echo "doctor $*" >> "$LOG"
  if [ -z "${FAKE_DOCTOR:-}" ]; then echo "deco-chat: unknown command doctor" >&2; exit 1; fi
  # what --fix did stays fixed (a file in the fake CLI's home), as on a real computer
  kept=${VIBEBOOK_HOME:-/tmp}/fake-doctor-fixed
  state=$FAKE_DOCTOR
  [ -f "$kept" ] && state=$(cat "$kept")
  case " $* " in *" --fix "*) sleep "${FAKE_DOCTOR_FIX_SECS:-2}"; state=${FAKE_DOCTOR_FIXED:-loggedout}; echo "$state" > "$kept" ;; esac
  line() { printf '    {"id":"%s","status":"%s","title":"%s","detail":"%s"%s,"fixable":%s},\n' "$@"; }
  {
    echo '{"ok":false,"version":"1.10.170","checks":['
    line cli ok "deco-chat CLI" "1.10.170 (app)" "" false
    line node ok "Node.js" "24.24.0" "" false
    line login ok "deco.chat login" "ana@example.test" "" false
    case $state in
      missing) line claude fail "Claude Code" "not installed, and Codex is not either" ',"fix":"deco-chat doctor --fix (or: curl -fsSL https://claude.ai/install.sh | bash)"' true ;;
      *) line claude ok "Claude Code" "2.1.352 at ~/.local/bin/claude" "" false
         case $state in
           loggedout) line claude-login fail "Claude Code login" "not logged in" ',"fix":"claude auth login"' false ;;
           *) line claude-login ok "Claude Code login" "logged in" "" false ;;
         esac
         case $state in
           plugin) line claude-plugin fail "deco-chat plugin (Claude Code)" "not installed" ',"fix":"deco-chat doctor --fix"' true ;;
           *) line claude-plugin ok "deco-chat plugin (Claude Code)" "1.10.170" "" false ;;
         esac ;;
    esac
    echo '    {"id":"codex","status":"skip","title":"Codex","detail":"not installed (optional)","fixable":false}'
    echo ']}'
  }
  exit 1
fi
if [ "${1:-} ${2:-}" = "watch --app" ]; then
  echo "started --app" >> "$LOG"
  while IFS= read -r line; do
    echo "$line" >> "$LOG"
    case "$line" in *'"quit"'*) exit 0 ;; esac
  done
  echo "stdin ended" >> "$LOG"
  exit 0
fi
if [ "${1:-}" = login ]; then
  # FAKE_LOGIN_FAIL=1: the browser login did not finish (the card's "Não deu para reconectar")
  [ "${FAKE_LOGIN_FAIL:-0}" = 1 ] && echo "login failed" >> "$LOG" && exit 1
  # a login that worked deletes the CLI's needs-login.json, as the real one does
  [ -n "${VIBEBOOK_HOME:-}" ] && rm -f "$VIBEBOOK_HOME/needs-login.json"
  [ -n "${VIBEBOOK_HOME:-}" ] && printf '{"access_token":"ana@example.test:fake:test","origin":"http://127.0.0.1:9"}' > "$VIBEBOOK_HOME/session.json"
  echo "login" >> "$LOG"
  exit 0
fi
# The menu built in Rust reads (and deletes) an update's app-updated.json before it starts the core.
[ -n "${VIBEBOOK_HOME:-}" ] && [ -f "$VIBEBOOK_HOME/app-updated.json" ] && echo "app-updated.json was still there" >> "$LOG"
case "${LANG:-}" in
  en*) CHECK="Check for updates"; LOOKING="Checking…"; LATEST="Up to date"; INSTALL="Install update · deco.chat 9.9.9"
       INSTALLING="Installing update…"; OPEN="Open deco.chat"; QUIT="Quit" ;;
  *) CHECK="Procurar atualizações"; LOOKING="Procurando…"; LATEST="Atualizado"; INSTALL="Instalar atualização · deco.chat 9.9.9"
     INSTALLING="Instalando atualização…"; OPEN="Abrir o deco.chat"; QUIT="Sair" ;;
esac
# frame <update item json>
frame() {
  echo "{\"icon\":\"on\",\"menu\":[{\"id\":\"who\",\"label\":\"ana@example.test\",\"enabled\":false},{\"id\":\"version\",\"label\":\"deco.chat 0.3.0\",\"enabled\":false},{\"sep\":true},$1,{\"id\":\"open\",\"label\":\"$OPEN\"},{\"sep\":true},{\"id\":\"quit\",\"label\":\"$QUIT\"}]}"
}
if [ "${FAKE_CORE_UPDATE:-1}" = 1 ]; then
  frame "{\"id\":\"update\",\"label\":\"$INSTALL\"}"
else
  frame "{\"id\":\"check\",\"label\":\"$CHECK\"}"
fi
echo "started" >> "$LOG"
if [ -n "$FAKE_CORE_QUIT_AFTER" ]; then
  sleep "$FAKE_CORE_QUIT_AFTER"
  echo "quit after $FAKE_CORE_QUIT_AFTER s" >> "$LOG"
  exit 0
fi
while IFS= read -r line; do
  echo "$line" >> "$LOG"
  case "$line" in
    *'"quit"'*) exit 0 ;;
    *'"check"'*)
      frame "{\"id\":\"check\",\"label\":\"$LOOKING\",\"enabled\":false}"
      sleep 1
      if [ "${FAKE_CORE_LATEST:-0}" = 1 ]; then
        frame "{\"id\":\"check\",\"label\":\"$LATEST\",\"enabled\":false}"
      else
        frame "{\"id\":\"update\",\"label\":\"$INSTALL\"}"
      fi ;;
    *'"update"'*) frame "{\"id\":\"update\",\"label\":\"$INSTALLING\",\"enabled\":false}" ;;
  esac
done
echo "stdin ended" >> "$LOG"
