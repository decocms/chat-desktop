#!/bin/sh
# A stand-in for the deco.chat menu bar core (`deco-chat tray`) for tests of src/tray.rs: never run the real one from a
# test (it starts and stops the runner of Claudes). Writes one menu frame (with an update line), appends every click
# line to $FAKE_CORE_LOG, and exits on {"click":"quit"}.
#   DECO_CHAT_TRAY_CORE="sh bench/fake-core.sh" FAKE_CORE_LOG=/tmp/clicks.log cargo run
# FAKE_CORE_UPDATE=0: no update line ("Procurar atualizações"). FAKE_CORE_QUIT_AFTER=<s>: quits by itself after s seconds.
LOG="${FAKE_CORE_LOG:-/dev/null}"
if [ "${FAKE_CORE_UPDATE:-1}" = 1 ]; then
  UPDATE='{"id":"update","label":"Instalar atualização · deco.chat 9.9.9"}'
else
  UPDATE='{"id":"check","label":"Procurar atualizações"}'
fi
echo "{\"icon\":\"on\",\"menu\":[{\"id\":\"who\",\"label\":\"ana@example.test\",\"enabled\":false},{\"id\":\"version\",\"label\":\"deco.chat 0.3.0\",\"enabled\":false},{\"sep\":true},$UPDATE,{\"id\":\"open\",\"label\":\"Abrir o deco.chat\"},{\"sep\":true},{\"id\":\"quit\",\"label\":\"Sair\"}]}"
echo "started" >> "$LOG"
if [ -n "$FAKE_CORE_QUIT_AFTER" ]; then
  sleep "$FAKE_CORE_QUIT_AFTER"
  echo "quit after $FAKE_CORE_QUIT_AFTER s" >> "$LOG"
  exit 0
fi
while IFS= read -r line; do
  echo "$line" >> "$LOG"
  case "$line" in *'"quit"'*) exit 0 ;; esac
done
echo "stdin ended" >> "$LOG"
